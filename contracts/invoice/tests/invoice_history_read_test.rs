//! #1136: get_invoice_history read entrypoint.
//!
//! Covers:
//! - an invoice with a single status transition.
//! - an invoice with several transitions.
//! - NotFound for an unknown invoice ID.

use invoice::{InvoiceContract, InvoiceContractClient, InvoiceStatus, MaybeAddress, MaybeBytes};
use soroban_sdk::{testutils::Address as _, Address, Env};

const AMOUNT: i128 = 10_000_000;
const GROSS: i128 = 10_250_000;

fn setup() -> (Env, Address, InvoiceContractClient<'static>) {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let contract_id = env.register(InvoiceContract, ());
    let client = InvoiceContractClient::new(&env, &contract_id);
    client.initialize(&admin);
    (env, admin, client)
}

fn create_invoice(client: &InvoiceContractClient, merchant: &Address) -> u64 {
    client.create_invoice(
        merchant,
        &AMOUNT,
        &GROSS,
        &3600,
        &MaybeBytes::None,
        &MaybeBytes::None,
        &0,
        &MaybeAddress::None,
    )
}

#[test]
fn not_found_for_unknown_invoice() {
    let (_env, _admin, client) = setup();
    let result = client.try_get_invoice_history(&9999);
    assert!(result.is_err());
}

#[test]
fn single_transition_after_mark_paid() {
    let (env, admin, client) = setup();
    let merchant = Address::generate(&env);
    let payer = Address::generate(&env);
    let id = create_invoice(&client, &merchant);

    client.mark_paid(&admin, &id, &payer, &MaybeBytes::None, &MaybeAddress::None);

    let history = client.get_invoice_history(&id);
    assert_eq!(history.len(), 1);
    let entry = history.get(0).unwrap();
    assert_eq!(entry.from, InvoiceStatus::Pending);
    assert_eq!(entry.to, InvoiceStatus::Paid);
}

#[test]
fn several_transitions_through_refund_flow() {
    let (env, admin, client) = setup();
    let merchant = Address::generate(&env);
    let payer = Address::generate(&env);
    let id = create_invoice(&client, &merchant);

    client.mark_paid(&admin, &id, &payer, &MaybeBytes::None, &MaybeAddress::None);
    client.request_refund(&payer, &id);
    client.approve_refund(&admin, &id);

    let history = client.get_invoice_history(&id);
    assert_eq!(history.len(), 3);

    assert_eq!(history.get(0).unwrap().from, InvoiceStatus::Pending);
    assert_eq!(history.get(0).unwrap().to, InvoiceStatus::Paid);

    assert_eq!(history.get(1).unwrap().from, InvoiceStatus::Paid);
    assert_eq!(history.get(1).unwrap().to, InvoiceStatus::RefundRequested);

    assert_eq!(history.get(2).unwrap().from, InvoiceStatus::RefundRequested);
    assert_eq!(history.get(2).unwrap().to, InvoiceStatus::Refunded);
}
