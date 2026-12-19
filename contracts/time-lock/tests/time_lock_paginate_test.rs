//! Issue #1117: paginated lock enumeration tests.
//!
//! Covers empty, partial, full, and past-end pages, as well as page-size
//! boundary validation.

use soroban_sdk::{
    testutils::{Address as _, Ledger as _},
    Address, Env,
};
use time_lock::{Role, TimeLockContract, TimeLockContractClient, TimeLockError};

fn setup(env: &Env) -> (TimeLockContractClient<'static>, Address, Address) {
    env.mock_all_auths();
    let admin = Address::generate(env);
    let cid = env.register(TimeLockContract, ());
    let client = TimeLockContractClient::new(env, &cid);
    client.initialize(&admin);
    let operator = Address::generate(env);
    client.set_role(&admin, &operator, &Role::Operator);
    (client, admin, operator)
}

fn create_lock(
    client: &TimeLockContractClient,
    env: &Env,
    operator: &Address,
) -> u64 {
    let beneficiary = Address::generate(env);
    client.create_lock(operator, &beneficiary, &1_000, &3600)
}

// ---------------------------------------------------------------------------
// Empty store
// ---------------------------------------------------------------------------

#[test]
fn page_on_empty_store_returns_empty_vec() {
    let env = Env::default();
    let (client, _admin, _op) = setup(&env);

    let page = client.get_locks_page(&1, &10);
    assert!(page.is_empty());
}

// ---------------------------------------------------------------------------
// start_id past the end
// ---------------------------------------------------------------------------

#[test]
fn start_id_past_end_returns_empty_vec() {
    let env = Env::default();
    let (client, _admin, op) = setup(&env);

    create_lock(&client, &env, &op);
    create_lock(&client, &env, &op);

    // start_id = 100 is beyond the two locks.
    let page = client.get_locks_page(&100, &10);
    assert!(page.is_empty());
}

// ---------------------------------------------------------------------------
// Partial page
// ---------------------------------------------------------------------------

#[test]
fn partial_page_returns_correct_subset() {
    let env = Env::default();
    let (client, _admin, op) = setup(&env);

    // Create 5 locks.
    for _ in 0..5 {
        create_lock(&client, &env, &op);
    }

    // Request ids 3..=5 (page_size = 3, start_id = 3).
    let page = client.get_locks_page(&3, &3);
    assert_eq!(page.len(), 3);
    assert_eq!(page.get(0).unwrap().id, 3);
    assert_eq!(page.get(1).unwrap().id, 4);
    assert_eq!(page.get(2).unwrap().id, 5);
}

// ---------------------------------------------------------------------------
// Full page (page_size == lock_count)
// ---------------------------------------------------------------------------

#[test]
fn full_page_returns_all_locks() {
    let env = Env::default();
    let (client, _admin, op) = setup(&env);

    for _ in 0..4 {
        create_lock(&client, &env, &op);
    }

    let page = client.get_locks_page(&1, &4);
    assert_eq!(page.len(), 4);
    for i in 0..4u32 {
        assert_eq!(page.get(i).unwrap().id, (i + 1) as u64);
    }
}

// ---------------------------------------------------------------------------
// Page overrun — fewer locks than page_size
// ---------------------------------------------------------------------------

#[test]
fn page_size_larger_than_remaining_locks_returns_what_exists() {
    let env = Env::default();
    let (client, _admin, op) = setup(&env);

    create_lock(&client, &env, &op);
    create_lock(&client, &env, &op);

    // Ask for 10 starting from id 2; only id 2 exists.
    let page = client.get_locks_page(&2, &10);
    assert_eq!(page.len(), 1);
    assert_eq!(page.get(0).unwrap().id, 2);
}

// ---------------------------------------------------------------------------
// Boundary validation
// ---------------------------------------------------------------------------

#[test]
fn zero_page_size_returns_error() {
    let env = Env::default();
    let (client, _admin, _op) = setup(&env);

    let err = client.try_get_locks_page(&1, &0).unwrap_err().unwrap();
    assert_eq!(err, TimeLockError::InvalidPageSize);
}

#[test]
fn page_size_51_returns_error() {
    let env = Env::default();
    let (client, _admin, _op) = setup(&env);

    let err = client.try_get_locks_page(&1, &51).unwrap_err().unwrap();
    assert_eq!(err, TimeLockError::InvalidPageSize);
}

#[test]
fn max_page_size_50_is_accepted() {
    let env = Env::default();
    let (client, _admin, _op) = setup(&env);

    // Even on an empty store, page_size = 50 must be valid.
    let page = client.get_locks_page(&1, &50);
    assert!(page.is_empty());
}
