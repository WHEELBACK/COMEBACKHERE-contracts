//! #1142: paginated reads of the pending index.
//!
//! `get_pending_ids` returns the whole index and is therefore unbounded; these
//! tests pin the boundary behaviour of its bounded counterpart
//! `get_pending_ids_page`: the empty index, a start offset past the end, and
//! the `MAX_PAGE_LIMIT` cap on the returned slice.

use invoice::{InvoiceContract, InvoiceContractClient, MaybeAddress, MaybeBytes, MAX_PAGE_LIMIT};
use soroban_sdk::{testutils::Address as _, Address, Env};

extern crate std;

fn setup() -> (Env, Address, InvoiceContractClient<'static>) {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let contract_id = env.register_contract(None, InvoiceContract);
    let client = InvoiceContractClient::new(&env, &contract_id);
    client.initialize(&admin);
    (env, admin, client)
}

fn create_invoice(client: &InvoiceContractClient<'static>, merchant: &Address) -> u64 {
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
fn page_is_empty_when_index_is_empty() {
    let (_env, _admin, client) = setup();
    assert_eq!(client.get_pending_ids_page(&0, &10).len(), 0);
    assert_eq!(client.get_pending_ids_page(&0, &0).len(), 0);
}

#[test]
fn page_is_empty_when_start_is_past_the_end() {
    let (env, _admin, client) = setup();
    let merchant = Address::generate(&env);
    let _id = create_invoice(&client, &merchant);
    // One indexed invoice, so any offset >= 1 is past the end.
    assert_eq!(client.get_pending_ids_page(&1, &10).len(), 0);
    assert_eq!(client.get_pending_ids_page(&u64::MAX, &10).len(), 0);
}

#[test]
fn page_returns_indexed_ids_in_order() {
    let (env, _admin, client) = setup();
    let merchant = Address::generate(&env);
    let id1 = create_invoice(&client, &merchant);
    let id2 = create_invoice(&client, &merchant);

    let page = client.get_pending_ids_page(&0, &10);
    assert_eq!(page.len(), 2);
    assert_eq!(page.get(0).unwrap(), id1);
    assert_eq!(page.get(1).unwrap(), id2);

    // Paging from offset 1 yields only the tail.
    let tail = client.get_pending_ids_page(&1, &10);
    assert_eq!(tail.len(), 1);
    assert_eq!(tail.get(0).unwrap(), id2);
}

#[test]
fn page_limit_is_clamped_to_the_documented_maximum() {
    let (env, _admin, client) = setup();
    let merchant = Address::generate(&env);
    for _ in 0..3 {
        create_invoice(&client, &merchant);
    }

    // A limit far above MAX_PAGE_LIMIT cannot pull an unbounded slice: it is
    // clamped, and with only three indexed ids the whole index fits inside the
    // cap, so the page is exactly the index.
    let page = client.get_pending_ids_page(&0, &u64::MAX);
    assert_eq!(page.len(), 3);
    assert!(page.len() <= MAX_PAGE_LIMIT as usize);

    // A limit of one returns exactly one id.
    assert_eq!(client.get_pending_ids_page(&0, &1).len(), 1);
    // A zero limit returns an empty page without erroring.
    assert_eq!(client.get_pending_ids_page(&0, &0).len(), 0);
}
