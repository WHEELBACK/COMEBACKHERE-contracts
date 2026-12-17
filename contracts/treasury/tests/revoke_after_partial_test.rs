use soroban_sdk::{testutils::{Address as _, Events as _}, Address, Env, Vec, Symbol, IntoVal, TryFromVal, Val};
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
fn revoking_full_approval_after_partial_preserves_totals_and_blocks_execution() {
    let env = Env::default(); let (client, admin) = setup(&env);
    let id = client.propose_settlement(&admin, &Address::generate(&env), &100, &0);
    client.approve_partial_settlement(&admin, &id, &40);
    client.approve_settlement(&admin, &id);
    let revoked = client.revoke_approval(&admin, &id);
    let snapshot = env.events().all();
    assert_eq!(revoked.approval_weight, 0);
    assert!(revoked.approvals.is_empty());
    assert_eq!(client.get_partial_progress(&id), (40, 0, 40));
    let event = snapshot.events().last().unwrap();
    let soroban_sdk::xdr::ContractEventBody::V0(v0) = &event.body;
    assert_eq!(Symbol::try_from_val(&env, &v0.topics[0]).unwrap(), Symbol::new(&env, "settlement_approval_revoked"));
    assert_eq!(u64::try_from_val(&env, &Val::try_from_val(&env, &v0.topics[1]).unwrap()).unwrap(), id);
    assert_eq!(Val::try_from_val(&env, &v0.data).unwrap(), (admin.clone(), revoked).into_val(&env));
    assert_eq!(client.try_revoke_approval(&admin, &id), Err(Ok(TreasuryError::ApprovalNotFound)));
    let token = Address::generate(&env);
    assert_eq!(client.try_execute_settlement(&admin, &id, &token), Err(Ok(TreasuryError::ThresholdNotMet)));
    assert_eq!(client.try_partially_execute_settlement(&admin, &id, &1, &token), Err(Ok(TreasuryError::ThresholdNotMet)));
}
