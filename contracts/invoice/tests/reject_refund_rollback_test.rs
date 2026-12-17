//! Regression tests for `reject_refund` state rollback (#1148).

use invoice::{InvoiceContract, InvoiceContractClient, InvoiceError, InvoiceStatus, MaybeAddress, MaybeBytes};
use soroban_sdk::{testutils::{Address as _, Events}, Address, Env};

fn setup() -> (Env, Address, Address, InvoiceContractClient<'static>, u64) {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let client = InvoiceContractClient::new(&env, &env.register_contract(None, InvoiceContract));
    client.initialize(&admin);
    let merchant = Address::generate(&env);
    let payer = Address::generate(&env);
    let id = client.create_invoice(&merchant, &10_000_000, &10_250_000, &3600, &MaybeBytes::None, &MaybeBytes::None, &0, &MaybeAddress::None);
    client.mark_paid(&admin, &id, &payer, &MaybeBytes::None, &MaybeAddress::None);
    (env, admin, payer, client, id)
}

#[test]
fn reject_restores_paid_without_touching_payment_fields() {
    let (env, admin, payer, client, id) = setup();
    let paid = client.get_invoice(&id);
    client.request_refund(&payer, &id);
    client.reject_refund(&admin, &id);
    let after = client.get_invoice(&id);
    assert_eq!(after.status, InvoiceStatus::Paid);
    assert_eq!(after.payer, paid.payer);
    assert_eq!(after.paid_at, paid.paid_at);
    assert_eq!(after.amount_usdc, paid.amount_usdc);
    assert!(!env.events().all().is_empty());
}

#[test]
fn reject_requires_refund_requested_status() {
    let (_env, admin, _payer, client, id) = setup();
    let err = client.try_reject_refund(&admin, &id).unwrap_err().unwrap();
    assert_eq!(err, InvoiceError::NotRefundRequested);
}

#[test]
fn reject_requires_admin() {
    let (env, _admin, payer, client, id) = setup();
    client.request_refund(&payer, &id);
    assert_eq!(
        client.try_reject_refund(&Address::generate(&env), &id).unwrap_err().unwrap(),
        InvoiceError::Unauthorized
    );
}

#[test]
fn second_reject_fails() {
    let (_env, admin, payer, client, id) = setup();
    client.request_refund(&payer, &id);
    client.reject_refund(&admin, &id);
    assert_eq!(
        client.try_reject_refund(&admin, &id).unwrap_err().unwrap(),
        InvoiceError::NotRefundRequested
    );
}
