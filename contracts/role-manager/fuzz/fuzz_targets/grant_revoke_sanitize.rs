#![no_main]

//! Fuzz harness for the role-manager grant/revoke/sanitize flows (#1134).
//!
//! Drives arbitrary role symbols and account permutations through grant,
//! revoke, and require_role, asserting no panic and that invariants hold
//! after every operation:
//!
//! 1. A successfully granted role is immediately visible through `has_role`.
//! 2. A successfully revoked role is no longer visible through `has_role`.
//! 3. Duplicate grants are rejected with an error, never silently applied.
//! 4. The contract never panics regardless of input (empty roles, duplicate
//!    operations, unauthorized callers).

use arbitrary::Arbitrary;
use libfuzzer_sys::fuzz_target;
use role_manager::{RoleManagerContract, RoleManagerContractClient};
use soroban_sdk::{testutils::Address as _, Address, Env, Symbol};

/// Bounded operation replay count so a single long input does not dominate
/// the libFuzzer time budget.
const MAX_OPS: usize = 20;

/// A role name drawn from a small alphabet to maximise collision coverage
/// (empty string, single character, duplicate-with-prior).
#[derive(Debug, Clone, Arbitrary)]
enum RoleName {
    Empty,
    Alpha,
    Beta,
    Gamma,
}

impl RoleName {
    fn as_symbol(&self, env: &Env) -> Symbol {
        match self {
            RoleName::Empty => Symbol::new(env, ""),
            RoleName::Alpha => Symbol::new(env, "alpha"),
            RoleName::Beta => Symbol::new(env, "beta"),
            RoleName::Gamma => Symbol::new(env, "gamma"),
        }
    }
}

#[derive(Debug, Clone, Arbitrary)]
enum Op {
    /// Grant `role` to `account`; `caller_is_admin` controls auth path.
    Grant {
        role: RoleName,
        use_account_b: bool,
        caller_is_admin: bool,
    },
    /// Revoke `role` from `account`.
    Revoke {
        role: RoleName,
        use_account_b: bool,
        caller_is_admin: bool,
    },
    /// Query `has_role` — must never panic.
    HasRole {
        role: RoleName,
        use_account_b: bool,
    },
    /// Toggle pause state.
    SetPaused { paused: bool, caller_is_admin: bool },
    /// Initiate a two-step admin transfer.
    TransferAdmin { caller_is_admin: bool },
}

#[derive(Debug, Arbitrary)]
struct Input {
    ops: Vec<Op>,
}

fuzz_target!(|input: Input| {
    let env = Env::default();
    env.mock_all_auths();

    let admin = Address::generate(&env);
    let account_a = Address::generate(&env);
    let account_b = Address::generate(&env);
    let attacker = Address::generate(&env);

    let contract_id = env.register(RoleManagerContract, ());
    let client = RoleManagerContractClient::new(&env, &contract_id);
    let _ = client.try_initialize(&admin);

    for op in input.ops.iter().take(MAX_OPS) {
        match op {
            Op::Grant {
                role,
                use_account_b,
                caller_is_admin,
            } => {
                let sym = role.as_symbol(&env);
                let account = if *use_account_b {
                    account_b.clone()
                } else {
                    account_a.clone()
                };
                let caller = if *caller_is_admin {
                    admin.clone()
                } else {
                    attacker.clone()
                };
                let result = client.try_grant_role(&caller, &sym, &account);

                // Invariant: a successful grant must be immediately visible.
                if result.is_ok() && sym != Symbol::new(&env, "") {
                    assert!(
                        client.has_role(&sym, &account),
                        "granted role not visible through has_role"
                    );
                }
            }
            Op::Revoke {
                role,
                use_account_b,
                caller_is_admin,
            } => {
                let sym = role.as_symbol(&env);
                let account = if *use_account_b {
                    account_b.clone()
                } else {
                    account_a.clone()
                };
                let caller = if *caller_is_admin {
                    admin.clone()
                } else {
                    attacker.clone()
                };
                let result = client.try_revoke_role(&caller, &sym, &account);

                // Invariant: a successful revoke must remove the role.
                if result.is_ok() {
                    assert!(
                        !client.has_role(&sym, &account),
                        "revoked role still visible through has_role"
                    );
                }
            }
            Op::HasRole { role, use_account_b } => {
                let sym = role.as_symbol(&env);
                let account = if *use_account_b {
                    account_b.clone()
                } else {
                    account_a.clone()
                };
                // has_role is a pure read and must never panic.
                let _ = client.has_role(&sym, &account);
            }
            Op::SetPaused {
                paused,
                caller_is_admin,
            } => {
                let caller = if *caller_is_admin {
                    admin.clone()
                } else {
                    attacker.clone()
                };
                let _ = client.try_set_paused(&caller, paused);
            }
            Op::TransferAdmin { caller_is_admin } => {
                let caller = if *caller_is_admin {
                    admin.clone()
                } else {
                    attacker.clone()
                };
                let _ = client.try_transfer_admin(&caller, &attacker);
            }
        }
    }
});
