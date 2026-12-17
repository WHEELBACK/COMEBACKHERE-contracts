use soroban_sdk::{testutils::{Address as _, Events as _}, Address, Env, Vec, Symbol, IntoVal};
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
fn split_boundaries_conserve_stroops_and_reject_replay() {
    for amount in [1i128, 3, 10_001, 999_999] {
        for bps in [0u32, 1, 9_999, 10_000] {
            let env = Env::default(); let (client, admin) = setup(&env);
            let claimant = Address::generate(&env); let other = Address::generate(&env);
            let token = env.register_stellar_asset_contract(admin.clone());
            soroban_sdk::token::StellarAssetClient::new(&env, &token).mint(&client.address, &amount);
            let id = client.propose_settlement(&admin, &claimant, &amount, &0);
            let dispute = client.raise_dispute(&claimant, &id, &other, &amount, &500, &None);
            client.resolve_dispute_split(&admin, &dispute, &bps, &token, &None);
            let token_client = soroban_sdk::token::Client::new(&env, &token);
            let left = token_client.balance(&claimant); let right = token_client.balance(&other);
            assert_eq!(left + right, amount);
            assert_eq!(left, amount * i128::from(bps) / 10_000);
            assert_eq!(token_client.balance(&client.address), 0);
            assert_eq!(client.try_resolve_dispute_split(&admin, &dispute, &bps, &token, &None), Err(Ok(TreasuryError::DisputeAlreadyResolved)));
        }
    }
}
#[test]
fn above_one_hundred_percent_is_rejected_before_payout() {
    let env = Env::default(); let (client, admin) = setup(&env);
    assert_eq!(client.try_resolve_dispute_split(&admin, &1, &10_001, &Address::generate(&env), &None), Err(Ok(TreasuryError::InvalidSplitRatio)));
}
