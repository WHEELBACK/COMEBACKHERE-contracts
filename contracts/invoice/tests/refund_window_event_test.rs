//! Tests for #1144: refund_window_updated event on set_refund_window.
//!
//! Verifies:
//! * Event is emitted when the refund window is set.
//! * Event is emitted when the refund window is changed.
//! * Zero is accepted (means no limit) and the event is still emitted.

use invoice::{InvoiceContract, InvoiceContractClient};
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
fn test_set_refund_window_emits_event() {
    let (env, admin, client) = setup();

    client.set_refund_window(&admin, &3600);

    assert_eq!(
        last_event_symbol(&env),
        Symbol::new(&env, "refund_window_updated"),
    );
}

#[test]
fn test_set_refund_window_emits_event_on_change() {
    let (env, admin, client) = setup();

    client.set_refund_window(&admin, &3600);
    client.set_refund_window(&admin, &7200);

    assert_eq!(
        last_event_symbol(&env),
        Symbol::new(&env, "refund_window_updated"),
    );
}

#[test]
fn test_set_refund_window_zero_emits_event() {
    let (env, admin, client) = setup();

    // Set a non-zero window first so old_seconds is non-zero.
    client.set_refund_window(&admin, &3600);
    // Now clear it (zero = no limit).
    client.set_refund_window(&admin, &0);

    assert_eq!(
        last_event_symbol(&env),
        Symbol::new(&env, "refund_window_updated"),
    );
    // The getter should reflect the new value.
    assert_eq!(client.get_refund_window(), 0);
}

#[test]
fn test_get_refund_window_reflects_set_value() {
    let (env, admin, client) = setup();

    assert_eq!(client.get_refund_window(), 0);

    client.set_refund_window(&admin, &86400);
    assert_eq!(client.get_refund_window(), 86400);
}
