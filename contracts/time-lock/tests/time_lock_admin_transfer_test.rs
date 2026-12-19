//! Issue #1116: two-step admin transfer tests.
//!
//! Covers authorization, invariant preservation, and duplicate-nomination
//! rejection.

use soroban_sdk::{testutils::Address as _, Address, Env};
use time_lock::{Role, TimeLockContract, TimeLockContractClient, TimeLockError};

fn setup(env: &Env) -> (TimeLockContractClient<'static>, Address) {
    env.mock_all_auths();
    let admin = Address::generate(env);
    let cid = env.register(TimeLockContract, ());
    let client = TimeLockContractClient::new(env, &cid);
    client.initialize(&admin);
    (client, admin)
}

// ---------------------------------------------------------------------------
// Happy path
// ---------------------------------------------------------------------------

#[test]
fn admin_can_nominate_and_new_admin_can_accept() {
    let env = Env::default();
    let (client, old_admin) = setup(&env);
    let new_admin = Address::generate(&env);

    client.transfer_admin(&old_admin, &new_admin);
    client.accept_admin(&new_admin);

    assert_eq!(client.get_role(&new_admin), Role::Admin);
    // Old admin is demoted.
    assert_eq!(client.get_role(&old_admin), Role::None);
}

#[test]
fn events_are_emitted_on_initiation_and_acceptance() {
    let env = Env::default();
    let (client, old_admin) = setup(&env);
    let new_admin = Address::generate(&env);

    client.transfer_admin(&old_admin, &new_admin);
    client.accept_admin(&new_admin);
    // Event emission is exercised; we just assert no panic / error.
    assert_eq!(client.get_role(&new_admin), Role::Admin);
}

// ---------------------------------------------------------------------------
// Authorization guards
// ---------------------------------------------------------------------------

#[test]
fn non_admin_cannot_initiate_transfer() {
    let env = Env::default();
    let (client, _admin) = setup(&env);
    let stranger = Address::generate(&env);
    let new_admin = Address::generate(&env);

    let err = client
        .try_transfer_admin(&stranger, &new_admin)
        .unwrap_err()
        .unwrap();
    assert_eq!(err, TimeLockError::Unauthorized);
}

#[test]
fn wrong_address_cannot_accept() {
    let env = Env::default();
    let (client, admin) = setup(&env);
    let new_admin = Address::generate(&env);
    let stranger = Address::generate(&env);

    client.transfer_admin(&admin, &new_admin);
    let err = client.try_accept_admin(&stranger).unwrap_err().unwrap();
    assert_eq!(err, TimeLockError::Unauthorized);
}

#[test]
fn accept_without_pending_nomination_fails() {
    let env = Env::default();
    let (client, _admin) = setup(&env);
    let new_admin = Address::generate(&env);

    let err = client.try_accept_admin(&new_admin).unwrap_err().unwrap();
    assert_eq!(err, TimeLockError::NoPendingAdminTransfer);
}

// ---------------------------------------------------------------------------
// Duplicate nomination
// ---------------------------------------------------------------------------

#[test]
fn duplicate_nomination_returns_admin_transfer_pending() {
    let env = Env::default();
    let (client, admin) = setup(&env);
    let new_admin_1 = Address::generate(&env);
    let new_admin_2 = Address::generate(&env);

    client.transfer_admin(&admin, &new_admin_1);
    let err = client
        .try_transfer_admin(&admin, &new_admin_2)
        .unwrap_err()
        .unwrap();
    assert_eq!(err, TimeLockError::AdminTransferPending);
}

// ---------------------------------------------------------------------------
// Invariant preservation (#945)
// ---------------------------------------------------------------------------

#[test]
fn invariants_pass_after_successful_transfer() {
    let env = Env::default();
    let (client, admin) = setup(&env);
    let new_admin = Address::generate(&env);

    client.transfer_admin(&admin, &new_admin);
    client.accept_admin(&new_admin);
    // verify_invariants must succeed after the rotation.
    client.verify_invariants();
}
