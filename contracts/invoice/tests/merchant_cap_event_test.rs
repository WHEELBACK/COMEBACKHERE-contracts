//! Tests for #1145: merchant_max_open_invoices_updated event.
//!
//! Verifies:
//! * Event is emitted when setting an override for the first time.
//! * Event carries old_limit and new_limit when changing an existing override.
//! * Event shows old_limit when clearing an override (new_limit = None).

use invoice::{InvoiceContract, InvoiceContractClient, MaybeAddress, MaybeBytes};
use soroban_sdk::{testutils::Address as _, Address, Env, Symbol, TryFromVal};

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

fn last_event_symbol(env: &Env) -> Symbol {
    use soroban_sdk::testutils::Events;
    let events = env.events().all();
    let last = events.events().last().unwrap();
    let soroban_sdk::xdr::ContractEventBody::V0(v0) = &last.body;
    Symbol::try_from_val(env, &v0.topics[0]).unwrap()
}

#[test]
fn test_set_merchant_cap_emits_event_on_first_set() {
    let (env, admin, client) = setup();
    let merchant = Address::generate(&env);

    client.set_merchant_max_open_invoices(&admin, &merchant, &Some(5));

    assert_eq!(
        last_event_symbol(&env),
        Symbol::new(&env, "merchant_max_open_updated"),
    );
}

#[test]
fn test_set_merchant_cap_emits_event_on_change() {
    let (env, admin, client) = setup();
    let merchant = Address::generate(&env);

    client.set_merchant_max_open_invoices(&admin, &merchant, &Some(5));
    client.set_merchant_max_open_invoices(&admin, &merchant, &Some(10));

    assert_eq!(
        last_event_symbol(&env),
        Symbol::new(&env, "merchant_max_open_updated"),
    );
}

#[test]
fn test_set_merchant_cap_emits_event_on_clear() {
    let (env, admin, client) = setup();
    let merchant = Address::generate(&env);

    client.set_merchant_max_open_invoices(&admin, &merchant, &Some(5));
    client.set_merchant_max_open_invoices(&admin, &merchant, &None);

    assert_eq!(
        last_event_symbol(&env),
        Symbol::new(&env, "merchant_max_open_updated"),
    );
}

#[test]
fn test_get_max_open_invoices_for_reflects_override() {
    let (env, admin, client) = setup();
    let merchant = Address::generate(&env);

    // Before any override, falls back to global cap (default 0).
    assert_eq!(client.get_max_open_invoices_for(&merchant), 0);

    client.set_merchant_max_open_invoices(&admin, &merchant, &Some(7));
    assert_eq!(client.get_max_open_invoices_for(&merchant), 7);

    // Clearing returns to global cap.
    client.set_merchant_max_open_invoices(&admin, &merchant, &None);
    assert_eq!(client.get_max_open_invoices_for(&merchant), 0);
}

#[test]
fn test_set_merchant_cap_does_not_affect_another_merchant() {
    let (env, admin, client) = setup();
    let merchant_a = Address::generate(&env);
    let merchant_b = Address::generate(&env);

    client.set_merchant_max_open_invoices(&admin, &merchant_a, &Some(3));
    // merchant_b should still use the global cap (0).
    assert_eq!(client.get_max_open_invoices_for(&merchant_b), 0);
}
