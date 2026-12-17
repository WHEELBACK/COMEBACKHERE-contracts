use soroban_sdk::{testutils::Address as _, Address, Env, Vec};
use treasury::{TreasuryContract, TreasuryContractClient, TreasuryError};
fn setup(env: &Env) -> (TreasuryContractClient<'_>, Address) {
    env.mock_all_auths(); env.budget().reset_unlimited();
    let admin = Address::generate(env);
    let id = env.register_contract(None, TreasuryContract);
    let client = TreasuryContractClient::new(env, &id);
    client.initialize(&admin, &1, &Vec::new(env));
    (client, admin)
}

#[test]
fn pending_page_zero_past_end_cap_and_stable_order() {
    let env = Env::default(); let (client, admin) = setup(&env);
    for _ in 0..55 { client.propose_settlement(&admin, &Address::generate(&env), &10, &0); }
    assert!(client.get_pending_settlements_page(&0, &0).is_empty());
    assert!(client.get_pending_settlements_page(&u64::MAX, &10).is_empty());
    let first = client.get_pending_settlements_page(&0, &u64::MAX);
    let last = client.get_pending_settlements_page(&50, &50);
    assert_eq!(first.len(), 50); assert_eq!(last.len(), 5);
    let ids: std::vec::Vec<u64> = first.iter().chain(last.iter()).map(|s| s.id).collect();
    assert!(ids.windows(2).all(|pair| pair[0] < pair[1]));
}
#[test]
fn removing_pending_item_compacts_offset_pages() {
    let env = Env::default(); let (client, admin) = setup(&env);
    for _ in 0..4 { client.propose_settlement(&admin, &Address::generate(&env), &10, &0); }
    client.force_cancel_settlement(&admin, &1);
    let remaining = client.get_pending_settlements_page(&0, &50);
    assert_eq!(remaining.iter().map(|s| s.id).collect::<std::vec::Vec<_>>(), [2, 3, 4]);
    assert_eq!(client.get_pending_settlements_page(&2, &50).get(0).unwrap().id, 4);
    // Offset pagination is not a snapshot: restart at zero after concurrent removals.
}
