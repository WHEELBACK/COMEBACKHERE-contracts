/// Tests for #594: standardised block reason codes.
///
/// Verifies that every BlockReason variant can be stored and retrieved via
/// block_address / get_block_reason, that block_address_until also stores a
/// reason, and that blocking without a reason leaves get_block_reason returning
/// None.
use compliance::{BlockReason, ComplianceContract, ComplianceContractClient};
use soroban_sdk::{testutils::Address as _, Address, Env};

fn setup(env: &Env) -> (ComplianceContractClient, Address) {
    env.mock_all_auths();
    let admin = Address::generate(env);
    let id = env.register_contract(None, ComplianceContract);
    let client = ComplianceContractClient::new(env, &id);
    client.initialize(&admin);
    (client, admin)
}

// ---------------------------------------------------------------------------
// No reason (None)
// ---------------------------------------------------------------------------

/// Blocking an address without a reason stores no reason — get_block_reason
/// returns None.
#[test]
fn block_address_without_reason_stores_none() {
    let env = Env::default();
    let (client, admin) = setup(&env);
    let subject = Address::generate(&env);

    client.block_address(&admin, &subject, &None);

    assert_eq!(client.get_block_reason(&subject), None);
}

// ---------------------------------------------------------------------------
// BlockReason::Sanctions
// ---------------------------------------------------------------------------

#[test]
fn block_address_sanctions_reason_is_stored_and_retrieved() {
    let env = Env::default();
    let (client, admin) = setup(&env);
    let subject = Address::generate(&env);

    client.block_address(&admin, &subject, &Some(BlockReason::Sanctions));

    assert_eq!(
        client.get_block_reason(&subject),
        Some(BlockReason::Sanctions)
    );
}

// ---------------------------------------------------------------------------
// BlockReason::Fraud
// ---------------------------------------------------------------------------

#[test]
fn block_address_fraud_reason_is_stored_and_retrieved() {
    let env = Env::default();
    let (client, admin) = setup(&env);
    let subject = Address::generate(&env);

    client.block_address(&admin, &subject, &Some(BlockReason::Fraud));

    assert_eq!(client.get_block_reason(&subject), Some(BlockReason::Fraud));
}

// ---------------------------------------------------------------------------
// BlockReason::ManualReview
// ---------------------------------------------------------------------------

#[test]
fn block_address_manual_review_reason_is_stored_and_retrieved() {
    let env = Env::default();
    let (client, admin) = setup(&env);
    let subject = Address::generate(&env);

    client.block_address(&admin, &subject, &Some(BlockReason::ManualReview));

    assert_eq!(
        client.get_block_reason(&subject),
        Some(BlockReason::ManualReview)
    );
}

// ---------------------------------------------------------------------------
// BlockReason::CourtOrder
// ---------------------------------------------------------------------------

#[test]
fn block_address_court_order_reason_is_stored_and_retrieved() {
    let env = Env::default();
    let (client, admin) = setup(&env);
    let subject = Address::generate(&env);

    client.block_address(&admin, &subject, &Some(BlockReason::CourtOrder));

    assert_eq!(
        client.get_block_reason(&subject),
        Some(BlockReason::CourtOrder)
    );
}

// ---------------------------------------------------------------------------
// BlockReason::Other
// ---------------------------------------------------------------------------

#[test]
fn block_address_other_reason_is_stored_and_retrieved() {
    let env = Env::default();
    let (client, admin) = setup(&env);
    let subject = Address::generate(&env);

    client.block_address(&admin, &subject, &Some(BlockReason::Other));

    assert_eq!(client.get_block_reason(&subject), Some(BlockReason::Other));
}

// ---------------------------------------------------------------------------
// block_address_until with reason
// ---------------------------------------------------------------------------

/// block_address_until stores both the expiry timestamp and the reason code.
#[test]
fn block_address_until_with_sanctions_reason_is_stored_and_retrieved() {
    let env = Env::default();
    let (client, admin) = setup(&env);
    let subject = Address::generate(&env);

    let unblock_at: u64 = 9_999_999;
    client.block_address_until(&admin, &subject, &unblock_at, &Some(BlockReason::Sanctions));

    assert_eq!(
        client.get_block_reason(&subject),
        Some(BlockReason::Sanctions)
    );
    // Confirm the address is actually blocked.
    assert!(!client.is_allowed(&subject));
}

/// block_address_until without a reason stores no reason.
#[test]
fn block_address_until_without_reason_stores_none() {
    let env = Env::default();
    let (client, admin) = setup(&env);
    let subject = Address::generate(&env);

    let unblock_at: u64 = 9_999_999;
    client.block_address_until(&admin, &subject, &unblock_at, &None);

    assert_eq!(client.get_block_reason(&subject), None);
}

// ---------------------------------------------------------------------------
// Reason survives is_blocked check
// ---------------------------------------------------------------------------

/// After blocking with a reason, is_blocked returns true and get_block_reason
/// still returns the stored reason.
#[test]
fn blocked_address_reason_survives_is_blocked_check() {
    let env = Env::default();
    let (client, admin) = setup(&env);
    let subject = Address::generate(&env);

    client.block_address(&admin, &subject, &Some(BlockReason::Fraud));

    assert!(client.is_blocked(&subject));
    assert_eq!(client.get_block_reason(&subject), Some(BlockReason::Fraud));
}

// ---------------------------------------------------------------------------
// Reason on non-blocked address
// ---------------------------------------------------------------------------

/// An address that has never been blocked has no reason stored.
#[test]
fn never_blocked_address_has_no_reason() {
    let env = Env::default();
    let (client, _admin) = setup(&env);
    let subject = Address::generate(&env);

    assert_eq!(client.get_block_reason(&subject), None);
}

// ---------------------------------------------------------------------------
// Lifecycle coverage for get_block_reason (#1085)
// ---------------------------------------------------------------------------

/// Permanent block: get_block_reason returns exactly Some(reason) and the
/// address stays blocked.
#[test]
fn permanent_block_returns_some_reason() {
    let env = Env::default();
    let (client, admin) = setup(&env);
    let subject = Address::generate(&env);

    client.block_address(&admin, &subject, &Some(BlockReason::CourtOrder));

    assert_eq!(
        client.get_block_reason(&subject),
        Some(BlockReason::CourtOrder)
    );
    assert!(!client.is_allowed(&subject));
}

/// Timed block: while the block is active, get_block_reason returns the stored
/// reason and the address is not allowed.
#[test]
fn timed_block_returns_some_reason_while_active() {
    let env = Env::default();
    let (client, admin) = setup(&env);
    let subject = Address::generate(&env);

    env.ledger().set_timestamp(1_000);
    let unblock_at: u64 = 5_000;
    client.block_address_until(&admin, &subject, &unblock_at, &Some(BlockReason::Fraud));

    assert_eq!(client.get_block_reason(&subject), Some(BlockReason::Fraud));
    assert!(!client.is_allowed(&subject));
}

/// clear_address removes the stored reason, so get_block_reason returns None
/// and the address is allowed again.
#[test]
fn clear_address_clears_block_reason() {
    let env = Env::default();
    let (client, admin) = setup(&env);
    let subject = Address::generate(&env);

    client.block_address(&admin, &subject, &Some(BlockReason::Sanctions));
    assert_eq!(
        client.get_block_reason(&subject),
        Some(BlockReason::Sanctions)
    );

    client.clear_address(&admin, &subject);

    assert_eq!(client.get_block_reason(&subject), None);
    assert!(client.is_allowed(&subject));
}

/// Surprising behavior: after a timed block naturally expires, the address is
/// allowed again but get_block_reason still returns the stored reason.
///
/// get_block_reason reads the raw BlockReason storage key and does not consult
/// BlockedUntil, so natural expiry does not clear the reason. Callers must
/// check is_allowed / is_blocked to know whether the block is still in force.
#[test]
fn timed_block_reason_persists_after_natural_expiry() {
    let env = Env::default();
    let (client, admin) = setup(&env);
    let subject = Address::generate(&env);

    env.ledger().set_timestamp(1_000);
    let unblock_at: u64 = 5_000;
    client.block_address_until(&admin, &subject, &unblock_at, &Some(BlockReason::ManualReview));

    // Advance past the expiry timestamp.
    env.ledger().set_timestamp(unblock_at + 1);

    assert!(client.is_allowed(&subject));
    assert_eq!(
        client.get_block_reason(&subject),
        Some(BlockReason::ManualReview)
    );
}

/// Unknown address: never blocked, so get_block_reason returns None.
#[test]
fn unknown_address_returns_none_reason() {
    let env = Env::default();
    let (client, _admin) = setup(&env);
    let unknown = Address::generate(&env);

    assert_eq!(client.get_block_reason(&unknown), None);
    assert!(client.is_allowed(&unknown));
}

/// Blocking without a reason returns None from get_block_reason while the
/// address is still blocked.
#[test]
fn block_without_reason_returns_none_while_blocked() {
    let env = Env::default();
    let (client, admin) = setup(&env);
    let subject = Address::generate(&env);

    client.block_address(&admin, &subject, &None);

    assert_eq!(client.get_block_reason(&subject), None);
    assert!(!client.is_allowed(&subject));
}
