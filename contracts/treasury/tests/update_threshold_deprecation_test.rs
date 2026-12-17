use soroban_sdk::{testutils::{Address as _, Events as _}, Address, Env, Vec, Symbol, TryFromVal, Val, IntoVal};
use treasury::{TreasuryContract, TreasuryContractClient, TreasuryError, DataKey, SettlementStatus};
fn setup(env: &Env) -> (TreasuryContractClient<'_>, Address) {
    env.mock_all_auths();
    let admin = Address::generate(env);
    let id = env.register_contract(None, TreasuryContract);
    let client = TreasuryContractClient::new(env, &id);
    client.initialize(&admin, &1, &Vec::new(env));
    (client, admin)
}

#[test]
fn deprecated_threshold_update_still_emits_both_events() {
    let env = Env::default(); let (client, admin) = setup(&env);
    client.update_threshold(&admin, &1);
    let snapshot = env.events().all();
    let mut topics = std::vec::Vec::new();
    for event in snapshot.events() {
        let soroban_sdk::xdr::ContractEventBody::V0(v0) = &event.body;
        let topic = Symbol::try_from_val(&env, &v0.topics[0]).unwrap();
        if topic == Symbol::new(&env, "threshold_updated") || topic == Symbol::new(&env, "update_threshold_deprecated") {
            assert_eq!(u32::try_from_val(&env, &Val::try_from_val(&env, &v0.data).unwrap()).unwrap(), 1);
            topics.push(topic);
        }
    }
    assert_eq!(topics, [Symbol::new(&env, "threshold_updated"), Symbol::new(&env, "update_threshold_deprecated")]);
}
