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
fn force_cancel_error_matrix_and_admin_payload() {
    let env = Env::default(); let (client, admin) = setup(&env);
    let id = client.propose_settlement(&admin, &Address::generate(&env), &10, &0);
    assert_eq!(client.try_force_cancel_settlement(&Address::generate(&env), &id), Err(Ok(TreasuryError::Unauthorized)));
    assert_eq!(client.try_force_cancel_settlement(&admin, &999), Err(Ok(TreasuryError::SettlementNotFound)));
    for status in [SettlementStatus::Executed, SettlementStatus::Cancelled, SettlementStatus::PartiallyExecuted, SettlementStatus::PartiallySettled, SettlementStatus::Expired] {
        let mut settlement = client.get_settlement(&id); settlement.status = status;
        env.as_contract(&client.address, || env.storage().persistent().set(&DataKey::Settlement(id), &settlement));
        assert_eq!(client.try_force_cancel_settlement(&admin, &id), Err(Ok(TreasuryError::ForceCancelNotAllowed)));
    }
    let mut settlement = client.get_settlement(&id); settlement.status = SettlementStatus::Pending;
    env.as_contract(&client.address, || env.storage().persistent().set(&DataKey::Settlement(id), &settlement));
    client.force_cancel_settlement(&admin, &id);
    let snapshot = env.events().all();
    let event = snapshot.events().last().unwrap();
    let soroban_sdk::xdr::ContractEventBody::V0(v0) = &event.body;
    assert_eq!(Symbol::try_from_val(&env, &v0.topics[0]).unwrap(), Symbol::new(&env, "settlement_force_cancelled"));
    let mut expected = settlement; expected.status = SettlementStatus::Cancelled;
    assert_eq!(Val::try_from_val(&env, &v0.data).unwrap(), (admin, expected).into_val(&env));
    assert!(client.get_pending_settlements().is_empty());
    let count: u64 = env.as_contract(&client.address, || env.storage().instance().get(&DataKey::SettlementCount).unwrap());
    assert_eq!(count, 1);
}
