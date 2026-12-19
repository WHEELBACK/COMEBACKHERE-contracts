//! Issue #1118: unit regression tests for schema registration and ID boundary
//! cases found during fuzz analysis.
//!
//! These cover the EventEmitterError codes exercised by the
//! `schema_registration` fuzz target so they can run in CI without a full
//! fuzz corpus.

use event_emitter::{EventEmitterContract, EventEmitterContractClient, EventEmitterError};
use soroban_sdk::{testutils::Address as _, Address, Env};

fn setup() -> (Env, Address, EventEmitterContractClient<'static>) {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let id = env.register_contract(None, EventEmitterContract);
    let client = EventEmitterContractClient::new(&env, &id);
    client.initialize(&admin);
    (env, admin, client)
}

// ---------------------------------------------------------------------------
// Boundary ID cases
// ---------------------------------------------------------------------------

#[test]
fn set_emitted_amount_with_settlement_id_zero_succeeds() {
    // settlement_id = 0 is a valid key; the contract must not panic.
    let (_env, admin, client) = setup();
    client.set_emitted_amount(&admin, &0, &100);
    assert_eq!(client.get_emitted_amount(&0), 100);
}

#[test]
fn set_emitted_amount_with_max_settlement_id_succeeds() {
    let (_env, admin, client) = setup();
    client.set_emitted_amount(&admin, &u64::MAX, &500);
    assert_eq!(client.get_emitted_amount(&u64::MAX), 500);
}

// ---------------------------------------------------------------------------
// Negative / zero amount guards (map to EventEmitterError::InvalidAmount)
// ---------------------------------------------------------------------------

#[test]
fn set_emitted_amount_negative_returns_invalid_amount() {
    let (_env, admin, client) = setup();
    let err = client
        .try_set_emitted_amount(&admin, &1, &(-1))
        .unwrap_err()
        .unwrap();
    assert_eq!(err, EventEmitterError::InvalidAmount);
}

#[test]
fn emit_partial_settlement_negative_total_returns_invalid_amount() {
    let (_env, admin, client) = setup();
    let err = client
        .try_emit_partial_settlement(&admin, &1, &(-10))
        .unwrap_err()
        .unwrap();
    assert_eq!(err, EventEmitterError::InvalidAmount);
}

// ---------------------------------------------------------------------------
// Duplicate-settlement (seed: same ID emitted twice with decreasing total)
// ---------------------------------------------------------------------------

#[test]
fn duplicate_emit_with_lower_total_returns_underflow() {
    // Seed: duplicate settlement ID; second emit has a lower total.
    let (_env, admin, client) = setup();
    client.set_emitted_amount(&admin, &42, &200);
    client.emit_partial_settlement(&admin, &42, &300); // stores emitted_amount = 300
    // Now try to emit with total = 100 < 300 — must return Underflow, not panic.
    let err = client
        .try_emit_partial_settlement(&admin, &42, &100)
        .unwrap_err()
        .unwrap();
    assert_eq!(err, EventEmitterError::Underflow);
    // State is unchanged.
    assert_eq!(client.get_emitted_amount(&42), 300);
}

#[test]
fn duplicate_id_set_emitted_amount_overwrites_cleanly() {
    // Setting a new amount for an existing ID must succeed and overwrite.
    let (_env, admin, client) = setup();
    client.set_emitted_amount(&admin, &7, &100);
    client.set_emitted_amount(&admin, &7, &200);
    assert_eq!(client.get_emitted_amount(&7), 200);
}

// ---------------------------------------------------------------------------
// Zero-amount emit (seed: deprecated/zero amount)
// ---------------------------------------------------------------------------

#[test]
fn emit_partial_settlement_with_zero_total_on_fresh_id_returns_zero_remainder() {
    // A fresh ID has emitted_amount = 0; total = 0 ⟹ remainder = 0, no error.
    let (_env, admin, client) = setup();
    let remainder = client.emit_partial_settlement(&admin, &99, &0);
    assert_eq!(remainder, 0);
}

// ---------------------------------------------------------------------------
// Unauthorized agent cannot register schema-related amounts
// ---------------------------------------------------------------------------

#[test]
fn unauthorized_caller_cannot_set_emitted_amount() {
    let (_env, _admin, client) = setup();
    let stranger = Address::generate(&_env);
    let err = client
        .try_set_emitted_amount(&stranger, &1, &100)
        .unwrap_err()
        .unwrap();
    assert_eq!(err, EventEmitterError::Unauthorized);
}
