// #475: Explicit, dedicated tests for MerchantNonce idempotency —
// the core guarantee that two create_invoice calls from the same merchant
// carrying the same non-zero nonce cannot result in two separate invoices.
//
// Coverage here is intentionally narrow: each test documents one facet of
// the nonce deduplication invariant in isolation, so failures point directly
// at the property that broke rather than surfacing as a side-effect of a
// broader scenario (such as the cancellation-specific edge case in #58).

use invoice::{
    BatchInvoiceItem, InvoiceContract, InvoiceContractClient, InvoiceError, MaybeAddress,
    MaybeBytes,
};
use soroban_sdk::{testutils::Address as _, vec, Address, Env};

extern crate std;

const USDC: i128 = 10_000_000;

fn setup() -> (Env, Address, InvoiceContractClient<'static>) {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let contract_id = env.register_contract(None, InvoiceContract);
    let client = InvoiceContractClient::new(&env, &contract_id);
    client.initialize(&admin);
    (env, admin, client)
}

fn create(client: &InvoiceContractClient, merchant: &Address, nonce: u64) -> u64 {
    client.create_invoice(
        merchant,
        &USDC,
        &USDC,
        &3600,
        &MaybeBytes::None,
        &MaybeBytes::None,
        &nonce,
        &MaybeAddress::None,
    )
}

/// Attempt a create_invoice call and return the contract error.
/// Panics if the call unexpectedly succeeds.
fn expect_err(client: &InvoiceContractClient, merchant: &Address, nonce: u64) -> InvoiceError {
    client
        .try_create_invoice(
            merchant,
            &USDC,
            &USDC,
            &3600,
            &MaybeBytes::None,
            &MaybeBytes::None,
            &nonce,
            &MaybeAddress::None,
        )
        .unwrap_err()
        .unwrap()
}

// --- Core property ---------------------------------------------------------

/// The fundamental guarantee: a second create_invoice call from the same
/// merchant with the same non-zero nonce is rejected with DuplicateNonce.
/// This is the foundational invariant that prevents duplicate invoice creation
/// across concurrent-looking calls.
#[test]
fn test_duplicate_nonce_same_merchant_rejected() {
    let (env, _admin, client) = setup();
    let merchant = Address::generate(&env);

    create(&client, &merchant, 1);
    let err = expect_err(&client, &merchant, 1);
    assert_eq!(err, InvoiceError::DuplicateNonce);
}

/// The original invoice survives the duplicate attempt — the first call's
/// result is intact and fetchable after the second call is rejected.
#[test]
fn test_original_invoice_survives_duplicate_attempt() {
    let (env, _admin, client) = setup();
    let merchant = Address::generate(&env);

    let id = create(&client, &merchant, 99);
    let _ = expect_err(&client, &merchant, 99);

    let invoice = client.get_invoice(&id);
    assert_eq!(invoice.id, id);
    assert_eq!(invoice.merchant, merchant);
    assert_eq!(invoice.merchant_nonce, 99);
}

/// The duplicate attempt must not create a second invoice — the total invoice
/// count must remain 1, not 2, after the rejected call.
#[test]
fn test_duplicate_nonce_does_not_increment_invoice_count() {
    let (env, _admin, client) = setup();
    let merchant = Address::generate(&env);

    create(&client, &merchant, 7);
    let _ = expect_err(&client, &merchant, 7);

    assert_eq!(client.get_invoice_count(), 1);
}

// --- Nonce isolation -------------------------------------------------------

/// Nonce deduplication is scoped to (merchant, nonce) — a different merchant
/// using the same nonce value must succeed independently. Nonces are not global.
#[test]
fn test_same_nonce_different_merchants_both_succeed() {
    let (env, _admin, client) = setup();
    let merchant_a = Address::generate(&env);
    let merchant_b = Address::generate(&env);

    let id_a = create(&client, &merchant_a, 42);
    let id_b = create(&client, &merchant_b, 42);

    assert_ne!(id_a, id_b, "each merchant must get a distinct invoice ID");
    assert_eq!(client.get_invoice(&id_a).merchant, merchant_a);
    assert_eq!(client.get_invoice(&id_b).merchant, merchant_b);
}

/// Multiple distinct nonce values from the same merchant must all succeed.
/// Only an identical (merchant, nonce) pair is rejected.
#[test]
fn test_different_nonces_same_merchant_all_succeed() {
    let (env, _admin, client) = setup();
    let merchant = Address::generate(&env);

    let id1 = create(&client, &merchant, 1);
    let id2 = create(&client, &merchant, 2);
    let id3 = create(&client, &merchant, 3);

    assert_eq!(client.get_invoice_count(), 3);
    assert_ne!(id1, id2);
    assert_ne!(id2, id3);
}

// --- Sentinel value --------------------------------------------------------

/// Nonce 0 is the "no nonce" sentinel. The contract skips deduplication
/// entirely for zero-nonce calls, so two calls with nonce=0 both produce
/// independent invoices without any DuplicateNonce error.
#[test]
fn test_zero_nonce_is_exempt_from_deduplication() {
    let (env, _admin, client) = setup();
    let merchant = Address::generate(&env);

    let id1 = create(&client, &merchant, 0);
    let id2 = create(&client, &merchant, 0);

    assert_ne!(
        id1, id2,
        "both zero-nonce calls must produce distinct invoices"
    );
    assert_eq!(client.get_invoice_count(), 2);
}

// --- Persistence across state transitions ----------------------------------

/// The nonce record persists even after the original invoice is paid —
/// the deduplication key outlives the invoice lifecycle state.
#[test]
fn test_nonce_rejected_after_invoice_is_paid() {
    let (env, admin, client) = setup();
    let merchant = Address::generate(&env);
    let payer = Address::generate(&env);

    let id = create(&client, &merchant, 55);
    client.mark_paid(&admin, &id, &payer, &MaybeBytes::None, &MaybeAddress::None);

    let err = expect_err(&client, &merchant, 55);
    assert_eq!(err, InvoiceError::DuplicateNonce);
}

// --- Batch creation --------------------------------------------------------

fn batch_item(
    env: &Env,
    merchant: &Address,
    nonce: u64,
) -> BatchInvoiceItem {
    BatchInvoiceItem {
        merchant: merchant.clone(),
        amount: USDC,
        currency: USDC,
        due_date: 3600,
        memo: MaybeBytes::None,
        metadata: MaybeBytes::None,
        nonce,
        payer: MaybeAddress::None,
    }
}

/// A batch containing two items with the same (merchant, nonce) pair must be
/// rejected with DuplicateNonce.
///
/// Observed rollback behaviour: the batch is validated and applied atomically
/// within a single contract invocation. When the duplicate is detected the
/// whole invocation traps/returns an error, so no state written earlier in the
/// batch survives — the invoice count is unchanged and no nonce entries are
/// persisted for the earlier items. A subsequent single create_invoice using
/// the earlier item's nonce therefore still succeeds.
#[test]
fn test_batch_duplicate_nonce_within_same_batch_rejected() {
    let (env, _admin, client) = setup();
    let merchant = Address::generate(&env);

    let items = vec![
        &env,
        batch_item(&env, &merchant, 11),
        batch_item(&env, &merchant, 11),
    ];

    let err = client
        .try_batch_create_invoice(&merchant, &items)
        .unwrap_err()
        .unwrap();
    assert_eq!(err, InvoiceError::DuplicateNonce);

    // Rollback: nothing from the batch was committed.
    assert_eq!(client.get_invoice_count(), 0);

    // The nonce from the first (rolled-back) item is still free to use.
    let id = create(&client, &merchant, 11);
    assert_eq!(client.get_invoice(&id).merchant_nonce, 11);
    assert_eq!(client.get_invoice_count(), 1);
}

/// A nonce consumed by an earlier batch call cannot be reused in a later
/// batch call from the same merchant.
#[test]
fn test_batch_duplicate_nonce_across_separate_batch_calls_rejected() {
    let (env, _admin, client) = setup();
    let merchant = Address::generate(&env);

    let first = vec![&env, batch_item(&env, &merchant, 21)];
    let ids = client.batch_create_invoice(&merchant, &first);
    assert_eq!(ids.len(), 1);
    assert_eq!(client.get_invoice_count(), 1);

    let second = vec![
        &env,
        batch_item(&env, &merchant, 22),
        batch_item(&env, &merchant, 21),
    ];
    let err = client
        .try_batch_create_invoice(&merchant, &second)
        .unwrap_err()
        .unwrap();
    assert_eq!(err, InvoiceError::DuplicateNonce);

    // Rollback: the fresh nonce 22 in the rejected batch was not committed.
    assert_eq!(client.get_invoice_count(), 1);
    let id = create(&client, &merchant, 22);
    assert_eq!(client.get_invoice(&id).merchant_nonce, 22);
    assert_eq!(client.get_invoice_count(), 2);
}

/// Nonce uniqueness is scoped per merchant: two different merchants may use
/// the same nonce value in their respective batches.
#[test]
fn test_batch_same_nonce_different_merchants_allowed() {
    let (env, _admin, client) = setup();
    let merchant_a = Address::generate(&env);
    let merchant_b = Address::generate(&env);

    let items_a = vec![&env, batch_item(&env, &merchant_a, 33)];
    let items_b = vec![&env, batch_item(&env, &merchant_b, 33)];

    let ids_a = client.batch_create_invoice(&merchant_a, &items_a);
    let ids_b = client.batch_create_invoice(&merchant_b, &items_b);

    assert_eq!(ids_a.len(), 1);
    assert_eq!(ids_b.len(), 1);
    assert_ne!(ids_a.get(0).unwrap(), ids_b.get(0).unwrap());
    assert_eq!(client.get_invoice_count(), 2);
    assert_eq!(
        client.get_invoice(&ids_a.get(0).unwrap()).merchant,
        merchant_a
    );
    assert_eq!(
        client.get_invoice(&ids_b.get(0).unwrap()).merchant,
        merchant_b
    );
}
