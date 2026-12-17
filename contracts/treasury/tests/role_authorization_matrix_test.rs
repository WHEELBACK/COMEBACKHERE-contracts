use soroban_sdk::{testutils::{Address as _, Ledger as _, Events as _}, Address, Env, Vec, Symbol, IntoVal};
use treasury::{TreasuryContract, TreasuryContractClient, TreasuryError, SignerChangeKind, SignerChangeStatus};
fn setup(env: &Env) -> (TreasuryContractClient<'_>, Address) {
    env.mock_all_auths();
    let admin = Address::generate(env);
    let id = env.register_contract(None, TreasuryContract);
    let client = TreasuryContractClient::new(env, &id);
    client.initialize(&admin, &1, &Vec::new(env));
    (client, admin)
}

// Authorization matrix: stored admin -> configuration/signer changes;
// registered signer -> settlement proposal/approval/execution;
// public -> read entrypoints. Identity checks remain active with mocked signatures.
#[test]
fn unauthorized_mutation_matrix() {
    let env = Env::default();
    let (client, admin) = setup(&env);
    let caller = Address::generate(&env);
    let target = Address::generate(&env);
    let id = client.propose_settlement(&admin, &target, &10, &0);
    assert_eq!(client.try_set_role(&caller, &target, &1), Err(Ok(TreasuryError::Unauthorized)));
    assert_eq!(client.try_revoke_role(&caller, &target), Err(Ok(TreasuryError::Unauthorized)));
    assert_eq!(client.try_set_signer(&caller, &target, &1), Err(Ok(TreasuryError::Unauthorized)));
    assert_eq!(client.try_remove_signer(&caller, &target), Err(Ok(TreasuryError::Unauthorized)));
    assert_eq!(client.try_set_withdrawal_limit(&caller, &10, &60), Err(Ok(TreasuryError::Unauthorized)));
    assert_eq!(client.try_set_settlement_expiry(&caller, &60), Err(Ok(TreasuryError::Unauthorized)));
    assert_eq!(client.try_force_cancel_settlement(&caller, &id), Err(Ok(TreasuryError::Unauthorized)));
    assert_eq!(client.try_propose_signer_change(&caller, &SignerChangeKind::UpdateThreshold(1)), Err(Ok(TreasuryError::Unauthorized)));
    assert_eq!(client.try_pause(&caller), Err(Ok(TreasuryError::Unauthorized)));
    assert_eq!(client.try_propose_settlement(&caller, &target, &10, &0), Err(Ok(TreasuryError::UnauthorizedSigner)));
    assert_eq!(client.try_approve_settlement(&caller, &id), Err(Ok(TreasuryError::UnauthorizedSigner)));
    assert_eq!(client.try_approve_partial_settlement(&caller, &id, &1), Err(Ok(TreasuryError::UnauthorizedSigner)));
    assert_eq!(client.try_execute_settlement(&caller, &id, &target), Err(Ok(TreasuryError::UnauthorizedSigner)));
    assert_eq!(client.try_partially_execute_settlement(&caller, &id, &1, &target), Err(Ok(TreasuryError::UnauthorizedSigner)));
    assert_eq!(client.get_role(&caller), None);
    assert_eq!(client.get_signer_weight(&caller), 0);
    assert_eq!(client.get_settlement(&id).amount, 10);
}
