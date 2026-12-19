//! Tests for #1146: get_merchant_invoice_count read entrypoint.
//!
//! Verifies:
//! * Returns 0 for an unknown merchant.
//! * Returns 1 after a single invoice is created.
//! * Returns the correct count after multiple invoices are created.

use invoice::{InvoiceContract, InvoiceContractClient, MaybeAddress, MaybeBytes};
use soroban_sdk::{testutils::Address as _, Address, Env};

extern crate std;

fn setup() -> (Env, Address, InvoiceContractClient<'static>) {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let id = env.register_contract(None, InvoiceContract);
    let client = InvoiceContractClient::new(&env, &id);
    client.initialize(&admin);
    (env, admin, client)
}

fn create_invoice(env: &Env, client: &InvoiceContractClient, merchant: &Address) -> u64 {
    client.create_invoice(
        merchant,
        &10_000_000,
        &10_250_000,
        &3600,
        &MaybeBytes::None,
        &MaybeBytes::None,
        &0,
        &MaybeAddress::None,
    )
}

#[test]
fn test_unknown_merchant_returns_zero() {
    let (env, _admin, client) = setup();
    let merchant = Address::generate(&env);
    assert_eq!(client.get_merchant_invoice_count(&merchant), 0);
}

#[test]
fn test_single_invoice_count_is_one() {
    let (env, _admin, client) = setup();
    let merchant = Address::generate(&env);

    create_invoice(&env, &client, &merchant);

    assert_eq!(client.get_merchant_invoice_count(&merchant), 1);
}

#[test]
fn test_multiple_invoices_counted_correctly() {
    let (env, _admin, client) = setup();
    let merchant = Address::generate(&env);

    for _ in 0..5 {
        create_invoice(&env, &client, &merchant);
    }

    assert_eq!(client.get_merchant_invoice_count(&merchant), 5);
}

#[test]
fn test_counts_are_independent_per_merchant() {
    let (env, _admin, client) = setup();
    let merchant_a = Address::generate(&env);
    let merchant_b = Address::generate(&env);

    create_invoice(&env, &client, &merchant_a);
    create_invoice(&env, &client, &merchant_a);
    create_invoice(&env, &client, &merchant_b);

    assert_eq!(client.get_merchant_invoice_count(&merchant_a), 2);
    assert_eq!(client.get_merchant_invoice_count(&merchant_b), 1);
}
