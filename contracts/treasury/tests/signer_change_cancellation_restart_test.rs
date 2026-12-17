use soroban_sdk::{testutils::{Address as _, Ledger as _, Events as _}, Address, Env, Vec, Symbol, IntoVal, TryFromVal, Val};
use treasury::{TreasuryContract, TreasuryContractClient, TreasuryError, SignerChangeKind, SignerChangeStatus};
fn setup(env: &Env) -> (TreasuryContractClient<'_>, Address) {
    env.mock_all_auths();
    let admin = Address::generate(env);
    let id = env.register_contract(None, TreasuryContract);
    let client = TreasuryContractClient::new(env, &id);
    client.initialize(&admin, &1, &Vec::new(env));
    (client, admin)
}

#[test]
fn cancellation_payload_and_restart() {
    let env = Env::default();
    let (client, admin) = setup(&env);
    let kind = SignerChangeKind::UpdateThreshold(1);
    let id = client.propose_signer_change(&admin, &kind);
    let cancelled = client.cancel_signer_change(&admin, &id);
    assert_eq!(cancelled.status, SignerChangeStatus::Cancelled);
    let snapshot = env.events().all();
    let event = snapshot.events().last().unwrap();
    let soroban_sdk::xdr::ContractEventBody::V0(v0) = &event.body;
    assert_eq!(Symbol::try_from_val(&env, &v0.topics[0]).unwrap(), Symbol::new(&env, "signer_change_cancelled"));
    assert_eq!(u64::try_from_val(&env, &Val::try_from_val(&env, &v0.topics[1]).unwrap()).unwrap(), id);
    assert_eq!(Val::try_from_val(&env, &v0.data).unwrap(), cancelled.into_val(&env));
    assert_eq!(client.try_cancel_signer_change(&admin, &id), Err(Ok(TreasuryError::SignerChangeAlreadyFinalised)));
    assert_eq!(client.try_cancel_signer_change(&admin, &999), Err(Ok(TreasuryError::SignerChangeNotFound)));
    let next = client.propose_signer_change(&admin, &kind);
    assert!(next > id);
    let proposal = client.get_signer_change(&next).unwrap();
    env.ledger().set_timestamp(proposal.executable_at);
    assert_eq!(client.execute_signer_change(&admin, &next).status, SignerChangeStatus::Executed);
    assert_eq!(client.try_cancel_signer_change(&admin, &next), Err(Ok(TreasuryError::SignerChangeAlreadyFinalised)));
}
#[test]
fn unauthorized_cancellation_is_rejected() {
    let env = Env::default();
    let (client, admin) = setup(&env);
    let id = client.propose_signer_change(&admin, &SignerChangeKind::UpdateThreshold(1));
    assert_eq!(client.try_cancel_signer_change(&Address::generate(&env), &id), Err(Ok(TreasuryError::Unauthorized)));
    assert_eq!(client.get_signer_change(&id).unwrap().status, SignerChangeStatus::Pending);
}
#[test]
fn executable_time_boundary_matrix() {
    for delta in [0u64, 1, 2] {
        let env = Env::default();
        let (client, admin) = setup(&env);
        let id = client.propose_signer_change(&admin, &SignerChangeKind::UpdateThreshold(1));
        let at = client.get_signer_change(&id).unwrap().executable_at;
        env.ledger().set_timestamp(at - 1 + delta);
        if delta == 0 {
            assert_eq!(client.try_execute_signer_change(&admin, &id), Err(Ok(TreasuryError::SignerChangeTooEarly)));
        } else {
            assert_eq!(client.execute_signer_change(&admin, &id).status, SignerChangeStatus::Executed);
        }
    }
}
