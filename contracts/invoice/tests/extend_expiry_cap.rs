//! Integration tests for `extend_expiry` maximum duration cap enforcement.
//!
//! Covers:
//! - overflow near `u64::MAX` returns `ExpiryOverflow`
//! - exact cap (`MAX_EXPIRY_SECONDS`) succeeds
//! - cap plus one is rejected
//! - extending terminal-status invoices returns `NotPending`
//! - a valid extension emits `invoice_expiry_extended` with the expected payload

use comebackhere_invoice::{
    Invoice, InvoiceError, InvoiceExpiryExtendedEvent, InvoiceStatus, MAX_EXPIRY_SECONDS,
};
use soroban_sdk::{
    testutils::{Address as _, Events as _},
    Address, Env, IntoVal, Symbol, TryFromVal,
};

/// Helper: register the contract and return (env, client, admin, token).
fn setup() -> (
    Env,
    comebackhere_invoice::InvoiceContractClient<'static>,
    Address,
    Address,
) {
    let env = Env::default();
    env.mock_all_auths();

    let contract_id = env.register_contract(None, comebackhere_invoice::InvoiceContract);
    let client = comebackhere_invoice::InvoiceContractClient::new(&env, &contract_id);

    let admin = Address::generate(&env);
    let token = Address::generate(&env);

    client.initialize(&admin, &token);

    (env, client, admin, token)
}

/// Helper: create a pending invoice with the given expiry and return its id.
fn create_pending_invoice(
    env: &Env,
    client: &comebackhere_invoice::InvoiceContractClient,
    admin: &Address,
    expires_at: u64,
) -> u64 {
    let payer = Address::generate(env);
    let recipient = Address::generate(env);

    client.create_invoice(
        admin,
        &payer,
        &recipient,
        &1_000i128,
        &expires_at,
        &Symbol::new(env, "test"),
    )
}

#[test]
fn extend_expiry_overflow_near_u64_max_returns_expiry_overflow() {
    let (env, client, admin, _token) = setup();

    // Create an invoice whose expiry is already near u64::MAX.
    let near_max = u64::MAX - 10;
    let id = create_pending_invoice(&env, &client, &admin, near_max);

    // Adding u64::MAX seconds must overflow and be rejected.
    let result = client.try_extend_expiry(&admin, &id, &u64::MAX);
    assert_eq!(result, Err(Ok(InvoiceError::ExpiryOverflow)));

    // The stored invoice must be unchanged.
    let invoice = client.get_invoice(&id);
    assert_eq!(invoice.expires_at, near_max);
}

#[test]
fn extend_expiry_overflow_with_max_additional_seconds_returns_expiry_overflow() {
    let (env, client, admin, _token) = setup();

    // A normal expiry, but an additional duration of u64::MAX overflows.
    let expires_at = 1_000u64;
    let id = create_pending_invoice(&env, &client, &admin, expires_at);

    let result = client.try_extend_expiry(&admin, &id, &u64::MAX);
    assert_eq!(result, Err(Ok(InvoiceError::ExpiryOverflow)));

    let invoice = client.get_invoice(&id);
    assert_eq!(invoice.expires_at, expires_at);
}

#[test]
fn extend_expiry_exact_cap_succeeds() {
    let (env, client, admin, _token) = setup();

    let expires_at = 1_000u64;
    let id = create_pending_invoice(&env, &client, &admin, expires_at);

    // Extending by exactly MAX_EXPIRY_SECONDS must succeed.
    let result = client.try_extend_expiry(&admin, &id, &MAX_EXPIRY_SECONDS);
    assert!(result.is_ok());

    let invoice = client.get_invoice(&id);
    assert_eq!(invoice.expires_at, expires_at + MAX_EXPIRY_SECONDS);
}

#[test]
fn extend_expiry_cap_plus_one_is_rejected() {
    let (env, client, admin, _token) = setup();

    let expires_at = 1_000u64;
    let id = create_pending_invoice(&env, &client, &admin, expires_at);

    // Extending by MAX_EXPIRY_SECONDS + 1 must be rejected.
    let result = client.try_extend_expiry(&admin, &id, &(MAX_EXPIRY_SECONDS + 1));
    assert_eq!(result, Err(Ok(InvoiceError::ExpiryOverflow)));

    let invoice = client.get_invoice(&id);
    assert_eq!(invoice.expires_at, expires_at);
}

#[test]
fn extend_expiry_terminal_status_invoices_return_not_pending() {
    let (env, client, admin, _token) = setup();

    // Paid invoice.
    let paid_id = create_pending_invoice(&env, &client, &admin, 1_000u64);
    client.mark_paid(&admin, &paid_id);
    assert_eq!(client.get_invoice(&paid_id).status, InvoiceStatus::Paid);
    let result = client.try_extend_expiry(&admin, &paid_id, &100u64);
    assert_eq!(result, Err(Ok(InvoiceError::NotPending)));

    // Expired invoice.
    let expired_id = create_pending_invoice(&env, &client, &admin, 1_000u64);
    client.mark_expired(&admin, &expired_id);
    assert_eq!(
        client.get_invoice(&expired_id).status,
        InvoiceStatus::Expired
    );
    let result = client.try_extend_expiry(&admin, &expired_id, &100u64);
    assert_eq!(result, Err(Ok(InvoiceError::NotPending)));

    // Cancelled invoice.
    let cancelled_id = create_pending_invoice(&env, &client, &admin, 1_000u64);
    client.cancel_invoice(&admin, &cancelled_id);
    assert_eq!(
        client.get_invoice(&cancelled_id).status,
        InvoiceStatus::Cancelled
    );
    let result = client.try_extend_expiry(&admin, &cancelled_id, &100u64);
    assert_eq!(result, Err(Ok(InvoiceError::NotPending)));
}

#[test]
fn extend_expiry_emits_event_with_expected_payload() {
    let (env, client, admin, _token) = setup();

    let old_expires_at = 1_000u64;
    let additional = 500u64;
    let id = create_pending_invoice(&env, &client, &admin, old_expires_at);

    client.extend_expiry(&admin, &id, &additional);

    let invoice = client.get_invoice(&id);
    let new_expires_at = old_expires_at + additional;
    assert_eq!(invoice.expires_at, new_expires_at);

    // Locate the `invoice_expiry_extended` event and assert its payload.
    let events = env.events().all();
    let expected_event = InvoiceExpiryExtendedEvent {
        id,
        old_expires_at,
        new_expires_at,
    };

    let mut found = false;
    for (contract, topics, data) in events.iter() {
        if contract != client.address {
            continue;
        }
        // Topics: (symbol, ...) — check the event name topic.
        let topic0: Option<Symbol> = topics
            .get(0)
            .and_then(|v| Symbol::try_from_val(&env, &v).ok());
        if topic0 != Some(Symbol::new(&env, "invoice_expiry_extended")) {
            continue;
        }

        let payload: InvoiceExpiryExtendedEvent =
            InvoiceExpiryExtendedEvent::try_from_val(&env, &data)
                .expect("event data should decode to InvoiceExpiryExtendedEvent");

        assert_eq!(payload.id, expected_event.id);
        assert_eq!(payload.old_expires_at, expected_event.old_expires_at);
        assert_eq!(payload.new_expires_at, expected_event.new_expires_at);
        found = true;
    }

    assert!(found, "expected invoice_expiry_extended event to be emitted");
}