//! Single source of truth for the compliance contract's pause-blocking policy.
//!
//! `lib.rs`'s doc comments state, entrypoint by entrypoint, whether that
//! entrypoint is gated behind `require_not_paused`. That policy is scattered
//! across many individual doc comments, so nothing previously verified the
//! *whole picture* is internally consistent — a future change to a single
//! `require_not_paused` call site could silently contradict what the doc
//! comments still claim, and no single test would catch it.
//!
//! This file is that single test: one table, one row per admin-mutating
//! entrypoint, each asserted against the pause-gating behavior documented on
//! it in `lib.rs`. If an entrypoint's gating changes without this table (and
//! the doc comment it mirrors) being updated to match, this test fails.

use compliance::{BlockReason, ComplianceContract, ComplianceContractClient, ComplianceError};
use soroban_sdk::{testutils::Address as _, Address, Env};

/// One cell of the pause-policy matrix: what a given caller role may do with a
/// given mutating entrypoint while the contract is paused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    /// The call succeeds while paused (emergency policy or role management).
    Allowed,
    /// The call is rejected with `ComplianceError::ContractPaused`.
    Paused,
    /// The call is rejected by authorization before reaching the pause gate.
    Unauthorized,
}

/// The eight mutating entrypoints named in the pause-policy matrix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Entrypoint {
    AllowAddress,
    BlockAddress,
    BulkBlockAddresses,
    ClearAddress,
    RevokeAllow,
    SetOperator,
    TransferAdmin,
    SweepExpired,
}

const ALL_ENTRYPOINTS: [Entrypoint; 8] = [
    Entrypoint::AllowAddress,
    Entrypoint::BlockAddress,
    Entrypoint::BulkBlockAddresses,
    Entrypoint::ClearAddress,
    Entrypoint::RevokeAllow,
    Entrypoint::SetOperator,
    Entrypoint::TransferAdmin,
    Entrypoint::SweepExpired,
];

/// Expected outcome for `(entrypoint, caller_is_admin)` while paused.
///
/// Admin callers are the ones the documented policy in `lib.rs` describes:
/// allow-side mutations are pause-gated, block/clear paths are permitted
/// under the emergency policy, and role management is orthogonal to pause.
///
/// Operator callers are authorized for the allow/block/clear/sweep paths but
/// never for admin/role management (`set_operator`, `transfer_admin`), which
/// must fail authorization regardless of pause state.
fn expected_outcome(entrypoint: Entrypoint, caller_is_admin: bool) -> Outcome {
    match entrypoint {
        Entrypoint::AllowAddress | Entrypoint::RevokeAllow => Outcome::Paused,
        Entrypoint::BlockAddress | Entrypoint::BulkBlockAddresses | Entrypoint::ClearAddress => {
            Outcome::Allowed
        }
        Entrypoint::SweepExpired => Outcome::Allowed,
        Entrypoint::SetOperator | Entrypoint::TransferAdmin => {
            if caller_is_admin {
                Outcome::Allowed
            } else {
                Outcome::Unauthorized
            }
        }
    }
}

/// Invoke `entrypoint` as `caller` and classify the result.
fn invoke(
    env: &Env,
    client: &ComplianceContractClient<'_>,
    caller: &Address,
    entrypoint: Entrypoint,
) -> Outcome {
    let target = Address::generate(env);
    let mut batch = soroban_sdk::Vec::new(env);
    batch.push_back(target.clone());

    let result = match entrypoint {
        Entrypoint::AllowAddress => client.try_allow_address(caller, &target),
        Entrypoint::BlockAddress => client.try_block_address(caller, &target, &None),
        Entrypoint::BulkBlockAddresses => client.try_bulk_block_addresses(caller, &batch),
        Entrypoint::ClearAddress => client.try_clear_address(caller, &target),
        Entrypoint::RevokeAllow => client.try_revoke_allow(caller, &target),
        Entrypoint::SetOperator => client.try_set_operator(caller, &target),
        Entrypoint::TransferAdmin => client.try_transfer_admin(caller, &target),
        Entrypoint::SweepExpired => client.try_sweep_expired(caller, &0),
    };

    match result {
        Ok(_) => Outcome::Allowed,
        Err(Ok(ComplianceError::ContractPaused)) => Outcome::Paused,
        Err(Ok(ComplianceError::Unauthorized)) => Outcome::Unauthorized,
        Err(other) => panic!("unexpected error for {entrypoint:?}: {other:?}"),
    }
}

/// Full matrix: every mutating entrypoint, for both an admin caller and an
/// operator caller, while the contract is paused.
#[test]
fn pause_policy_matrix_admin_and_operator() {
    for entrypoint in ALL_ENTRYPOINTS {
        for caller_is_admin in [true, false] {
            let Ctx { env, admin, client } = setup();
            let operator = Address::generate(&env);
            client.set_operator(&admin, &operator);
            client.pause_with_reason(&admin, &soroban_sdk::symbol_short!("maint"));

            let caller = if caller_is_admin { admin.clone() } else { operator.clone() };
            let actual = invoke(&env, &client, &caller, entrypoint);
            let expected = expected_outcome(entrypoint, caller_is_admin);

            assert_eq!(
                actual, expected,
                "entrypoint {entrypoint:?} as {} while paused",
                if caller_is_admin { "admin" } else { "operator" }
            );
        }
    }
}

/// The emergency policy for block/clear paths must be identical for admin and
/// operator callers: both are permitted while paused.
#[test]
fn emergency_block_and_clear_paths_permitted_for_both_roles() {
    for caller_is_admin in [true, false] {
        let Ctx { env, admin, client } = setup();
        let operator = Address::generate(&env);
        client.set_operator(&admin, &operator);
        client.pause_with_reason(&admin, &soroban_sdk::symbol_short!("maint"));

        let caller = if caller_is_admin { admin.clone() } else { operator.clone() };
        let addr = Address::generate(&env);

        client.block_address(&caller, &addr, &None);
        assert!(client.is_blocked(&addr));

        let mut batch = soroban_sdk::Vec::new(&env);
        batch.push_back(addr.clone());
        client.bulk_block_addresses(&caller, &batch);
        assert!(client.is_blocked(&addr));

        client.clear_address(&caller, &addr);
        assert!(!client.is_blocked(&addr));
    }
}

/// Allow-side mutations are pause-gated for both admin and operator callers,
/// and succeed again once the contract is unpaused.
#[test]
fn allow_side_mutations_paused_for_both_roles() {
    for caller_is_admin in [true, false] {
        let Ctx { env, admin, client } = setup();
        let operator = Address::generate(&env);
        client.set_operator(&admin, &operator);
        client.pause_with_reason(&admin, &soroban_sdk::symbol_short!("maint"));

        let caller = if caller_is_admin { admin.clone() } else { operator.clone() };
        let addr = Address::generate(&env);

        assert_eq!(
            client.try_allow_address(&caller, &addr),
            Err(Ok(ComplianceError::ContractPaused))
        );
        assert_eq!(
            client.try_revoke_allow(&caller, &addr),
            Err(Ok(ComplianceError::ContractPaused))
        );

        client.unpause(&admin);
        client.allow_address(&caller, &addr);
        assert!(client.is_allowed(&addr));
    }
}

/// Role management is admin-only: an operator caller is rejected with
/// `Unauthorized` even while paused, while the admin caller is permitted.
#[test]
fn role_management_distinguishes_admin_from_operator_while_paused() {
    let Ctx { env, admin, client } = setup();
    let operator = Address::generate(&env);
    client.set_operator(&admin, &operator);
    client.pause_with_reason(&admin, &soroban_sdk::symbol_short!("maint"));

    let new_operator = Address::generate(&env);
    assert_eq!(
        client.try_set_operator(&operator, &new_operator),
        Err(Ok(ComplianceError::Unauthorized))
    );
    assert_eq!(
        client.try_transfer_admin(&operator, &new_operator),
        Err(Ok(ComplianceError::Unauthorized))
    );

    client.set_operator(&admin, &new_operator);
    let new_admin = Address::generate(&env);
    client.transfer_admin(&admin, &new_admin);
    client.accept_admin(&new_admin);
}

struct Ctx {
    env: Env,
    admin: Address,
    client: ComplianceContractClient<'static>,
}

fn setup() -> Ctx {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let id = env.register_contract(None, ComplianceContract);
    let client = ComplianceContractClient::new(&env, &id);
    client.initialize(&admin);
    Ctx { env, admin, client }
}

/// Documented (per `lib.rs`) as permitted while paused — the emergency
/// remediation path, plus admin/role-management entrypoints that are
/// orthogonal to the allow/block mutations pause is meant to stop.
#[test]
fn entrypoints_documented_as_permitted_while_paused_are_not_blocked() {
    let Ctx { env, admin, client } = setup();
    let addr = Address::generate(&env);
    client.pause_with_reason(&admin, &soroban_sdk::symbol_short!("maint"));

    // block_address: "permitted while paused (emergency policy)".
    client.block_address(&admin, &addr, &None);
    assert!(client.is_blocked(&addr));

    // block_address_until: "Permitted while paused (emergency policy)".
    let addr2 = Address::generate(&env);
    client.block_address_until(&admin, &addr2, &(env.ledger().timestamp() + 1000), &None);
    assert!(client.is_blocked(&addr2));

    // bulk_block_addresses: same emergency policy as block_address, batched.
    let addr3 = Address::generate(&env);
    let mut batch = soroban_sdk::Vec::new(&env);
    batch.push_back(addr3.clone());
    client.bulk_block_addresses(&admin, &batch);
    assert!(client.is_blocked(&addr3));

    // clear_address: "Permitted even while paused (emergency policy)".
    client.clear_address(&admin, &addr);
    assert!(!client.is_blocked(&addr));

    // Admin/role management: not gated by pause per their doc comments.
    let new_admin = Address::generate(&env);
    client.transfer_admin(&admin, &new_admin);
    client.accept_admin(&new_admin);

    client.set_operator(&new_admin, &Address::generate(&env));

    let swept = client.sweep_expired(&new_admin, &0);
    assert_eq!(swept, 0);
}

/// Documented as gated behind `require_not_paused` — every allow-side mutation
/// that grants or extends access. All of these must return
/// `ComplianceError::ContractPaused` while paused.
#[test]
fn entrypoints_documented_as_pause_gated_are_blocked() {
    let Ctx { env, admin, client } = setup();
    let addr = Address::generate(&env);
    client.pause_with_reason(&admin, &soroban_sdk::symbol_short!("maint"));

    assert_eq!(
        client.try_allow_address(&admin, &addr),
        Err(Ok(ComplianceError::ContractPaused))
    );
    assert_eq!(
        client.try_allow_address_with_tier(&admin, &addr, &1),
        Err(Ok(ComplianceError::ContractPaused))
    );
    assert_eq!(
        client.try_allow_address_until(&admin, &addr, &(env.ledger().timestamp() + 1000)),
        Err(Ok(ComplianceError::ContractPaused))
    );
    let mut batch = soroban_sdk::Vec::new(&env);
    batch.push_back(addr.clone());
    assert_eq!(
        client.try_bulk_allow_addresses(&admin, &batch),
        Err(Ok(ComplianceError::ContractPaused))
    );
    assert_eq!(
        client.try_revoke_allow(&admin, &addr),
        Err(Ok(ComplianceError::ContractPaused))
    );

    // Confirm the pause is real and not a setup mistake: the same calls
    // succeed immediately after unpausing.
    client.unpause(&admin);
    client.allow_address(&admin, &addr);
    assert!(client.is_allowed(&addr));
}

/// `block_address`'s own reason-tracking sibling must honor the same
/// emergency-policy exemption even when combining both optional parameters
/// (`reason` and `unblock_at`).
#[test]
fn block_address_until_with_reason_bypasses_pause() {
    let Ctx { env, admin, client } = setup();
    let addr = Address::generate(&env);
    client.pause_with_reason(&admin, &soroban_sdk::symbol_short!("maint"));

    let reason = BlockReason::Sanctions;
    client.block_address_until(
        &admin,
        &addr,
        &(env.ledger().timestamp() + 500),
        &Some(reason.clone()),
    );
    assert!(client.is_blocked(&addr));
    assert_eq!(client.get_block_reason(&addr), Some(reason));
}
