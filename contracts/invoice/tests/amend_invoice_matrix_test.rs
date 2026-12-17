//! Integration test matrix for `amend_invoice` covering every `InvoiceStatus`
//! variant crossed with admin and merchant callers, plus amended-amount
//! validation and authorization checks.

use comebackhere_invoice::{
    Invoice, InvoiceClient, InvoiceError, InvoiceStatus, InvoiceAmountUpdatedEvent,
};
use soroban_sdk::{
    testutils::{Address as _, Events as _, Ledger as _},
    token, Address, Env, IntoVal, Symbol, TryFromVal, Val, Vec,
};

/// USDC has 7 decimal places on Stellar.
const USDC_FACTOR: i128 = 10_000_000;

fn setup() -> (Env, InvoiceClient<'static>, Address, Address, Address, Address) {
    let env = Env::default();
    env.mock_all_auths();

    let contract_id = env.register_contract(None, Invoice);
    let client = InvoiceClient::new(&env, &contract_id);

    let admin = Address::generate(&env);
    let merchant = Address::generate(&env);
    let payer = Address::generate(&env);

    let token_admin = Address::generate(&env);
    let token_id = env.register_stellar_asset_contract(token_admin.clone());
    let token = token::StellarAssetClient::new(&env, &token_id);
    token.mint(&payer, &(1000 * USDC_FACTOR));

    client.initialize(&admin, &token_id);

    (env, client, admin, merchant, payer, token_id)
}

fn create_invoice(
    env: &Env,
    client: &InvoiceClient,
    merchant: &Address,
    payer: &Address,
) -> u64 {
    let amount = 100 * USDC_FACTOR;
    let gross = 110 * USDC_FACTOR;
    let due_date = env.ledger().timestamp() + 86_400;
    client.create_invoice(
        merchant,
        &amount,
        &gross,
        &due_date,
        &Symbol::new(env, "desc"),
        payer,
    )
}

/// Drive an invoice into the requested status using the appropriate contract
/// calls, returning the invoice id.
fn drive_to_status(
    env: &Env,
    client: &InvoiceClient,
    admin: &Address,
    merchant: &Address,
    payer: &Address,
    status: InvoiceStatus,
) -> u64 {
    let id = create_invoice(env, client, merchant, payer);

    match status {
        InvoiceStatus::Pending => {}
        InvoiceStatus::Paid => {
            client.mark_paid(&id, payer);
        }
        InvoiceStatus::Expired => {
            // Advance ledger time past the due date.
            env.ledger().set_timestamp(env.ledger().timestamp() + 2 * 86_400);
            client.expire_invoice(&id);
        }
        InvoiceStatus::Cancelled => {
            client.cancel_invoice(&id, merchant);
        }
        InvoiceStatus::RefundRequested => {
            client.mark_paid(&id, payer);
            client.request_refund(&id, payer);
        }
        InvoiceStatus::Released => {
            client.mark_paid(&id, payer);
            client.release_escrow(&id, admin);
        }
        InvoiceStatus::Refunded => {
            client.mark_paid(&id, payer);
            client.request_refund(&id, payer);
            client.approve_refund(&id, admin);
            client.process_refund(&id, admin);
        }
    }

    id
}

/// Whether `amend_invoice` is expected to succeed for the given status.
fn amend_allowed(status: InvoiceStatus) -> bool {
    matches!(status, InvoiceStatus::Pending)
}

fn all_statuses() -> [InvoiceStatus; 7] {
    [
        InvoiceStatus::Pending,
        InvoiceStatus::Paid,
        InvoiceStatus::Expired,
        InvoiceStatus::Cancelled,
        InvoiceStatus::RefundRequested,
        InvoiceStatus::Released,
        InvoiceStatus::Refunded,
    ]
}

#[test]
fn amend_invoice_status_and_role_matrix() {
    for status in all_statuses() {
        for is_admin in [true, false] {
            let (env, client, admin, merchant, payer, _token_id) = setup();
            let id = drive_to_status(&env, &client, &admin, &merchant, &payer, status);

            let caller = if is_admin { admin.clone() } else { merchant.clone() };

            let new_amount = 120 * USDC_FACTOR;
            let new_gross = 130 * USDC_FACTOR;

            let result = client.try_amend_invoice(&id, &caller, &new_amount, &new_gross);

            if amend_allowed(status) {
                assert!(
                    result.is_ok(),
                    "amend_invoice should succeed for status {:?} caller admin={}",
                    status,
                    is_admin
                );

                let invoice = client.get_invoice(&id);
                assert_eq!(invoice.amount_usdc, new_amount);
                assert_eq!(invoice.gross_usdc, new_gross);

                // Verify the InvoiceAmountUpdatedEvent was emitted with old/new values.
                let events = env.events().all();
                let mut found = false;
                for (contract, topics, data) in events.iter() {
                    if contract != client.address {
                        continue;
                    }
                    let topic0: Option<Symbol> =
                        Symbol::try_from_val(&env, &topics.get(0).unwrap_or(Val::VOID)).ok();
                    if topic0 != Some(Symbol::new(&env, "InvoiceAmountUpdatedEvent")) {
                        continue;
                    }
                    let event: InvoiceAmountUpdatedEvent =
                        InvoiceAmountUpdatedEvent::try_from_val(&env, &data).unwrap();
                    if event.invoice_id == id {
                        assert_eq!(event.old_amount_usdc, 100 * USDC_FACTOR);
                        assert_eq!(event.new_amount_usdc, new_amount);
                        assert_eq!(event.old_gross_usdc, 110 * USDC_FACTOR);
                        assert_eq!(event.new_gross_usdc, new_gross);
                        found = true;
                    }
                }
                assert!(
                    found,
                    "InvoiceAmountUpdatedEvent not emitted for status {:?} admin={}",
                    status, is_admin
                );
            } else {
                assert!(
                    result.is_err(),
                    "amend_invoice should fail for status {:?} caller admin={}",
                    status,
                    is_admin
                );
                let err = result.unwrap_err().unwrap();
                assert_eq!(
                    err,
                    InvoiceError::InvalidStatus,
                    "unexpected error for status {:?} admin={}",
                    status,
                    is_admin
                );
            }
        }
    }
}

#[test]
fn amend_invoice_rejects_unauthorized_third_party() {
    let (env, client, _admin, merchant, payer, _token_id) = setup();
    let id = create_invoice(&env, &client, &merchant, &payer);
    let stranger = Address::generate(&env);

    let result = client.try_amend_invoice(&id, &stranger, &(120 * USDC_FACTOR), &(130 * USDC_FACTOR));
    assert!(result.is_err(), "third-party caller must be rejected");
    let err = result.unwrap_err().unwrap();
    assert_eq!(err, InvoiceError::Unauthorized);
}

#[test]
fn amend_invoice_enforces_amount_precision() {
    let (env, client, admin, merchant, payer, _token_id) = setup();
    let id = create_invoice(&env, &client, &merchant, &payer);

    // Below USDC_FACTOR precision.
    let result = client.try_amend_invoice(&id, &admin, &(USDC_FACTOR - 1), &(110 * USDC_FACTOR));
    assert!(result.is_err());
    assert_eq!(result.unwrap_err().unwrap(), InvoiceError::AmountPrecision);

    // Gross below precision.
    let result = client.try_amend_invoice(&id, &admin, &(100 * USDC_FACTOR), &(USDC_FACTOR - 1));
    assert!(result.is_err());
    assert_eq!(result.unwrap_err().unwrap(), InvoiceError::AmountPrecision);
}

#[test]
fn amend_invoice_rejects_zero_and_negative_amounts() {
    let (env, client, admin, merchant, payer, _token_id) = setup();
    let id = create_invoice(&env, &client, &merchant, &payer);

    // Zero amount.
    let result = client.try_amend_invoice(&id, &admin, &0, &(110 * USDC_FACTOR));
    assert!(result.is_err());
    assert_eq!(result.unwrap_err().unwrap(), InvoiceError::InvalidAmount);

    // Negative amount.
    let result = client.try_amend_invoice(&id, &admin, &(-(USDC_FACTOR)), &(110 * USDC_FACTOR));
    assert!(result.is_err());
    assert_eq!(result.unwrap_err().unwrap(), InvoiceError::InvalidAmount);

    // Zero gross.
    let result = client.try_amend_invoice(&id, &admin, &(100 * USDC_FACTOR), &0);
    assert!(result.is_err());
    assert_eq!(result.unwrap_err().unwrap(), InvoiceError::InvalidAmount);
}

#[test]
fn amend_invoice_rejects_gross_less_than_amount() {
    let (env, client, admin, merchant, payer, _token_id) = setup();
    let id = create_invoice(&env, &client, &merchant, &payer);

    let result = client.try_amend_invoice(
        &id,
        &admin,
        &(120 * USDC_FACTOR),
        &(110 * USDC_FACTOR),
    );
    assert!(result.is_err());
    assert_eq!(result.unwrap_err().unwrap(), InvoiceError::InvalidAmount);
}