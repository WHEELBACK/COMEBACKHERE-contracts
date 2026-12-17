use soroban_sdk::{testutils::{Address as _, Ledger as _}, Address, Env, Vec};
use treasury::{DataKey, TreasuryContract, TreasuryContractClient, TreasuryError};
fn setup(env: &Env) -> (TreasuryContractClient<'_>, Address, Address, Address) {
    env.mock_all_auths(); env.ledger().set_timestamp(1000);
    let admin = Address::generate(env); let depositor = Address::generate(env);
    let id = env.register_contract(None, TreasuryContract);
    let client = TreasuryContractClient::new(env, &id);
    client.initialize(&admin, &1, &Vec::new(env));
    let token = env.register_stellar_asset_contract(admin.clone());
    soroban_sdk::token::StellarAssetClient::new(env, &token).mint(&depositor, &1000);
    client.deposit(&depositor, &token, &1000, &None);
    (client, admin, depositor, token)
}
#[test]
fn cumulative_limit_and_exact_window_reset() {
    let env = Env::default(); let (client, admin, user, token) = setup(&env);
    client.set_withdrawal_limit(&admin, &100, &60);
    client.withdraw(&user, &token, &40); client.withdraw(&user, &token, &60);
    assert_eq!(client.try_withdraw(&user, &token, &1), Err(Ok(TreasuryError::WithdrawalLimitExceeded)));
    env.ledger().set_timestamp(1059);
    assert_eq!(client.try_withdraw(&user, &token, &1), Err(Ok(TreasuryError::WithdrawalLimitExceeded)));
    env.ledger().set_timestamp(1060);
    client.withdraw(&user, &token, &100);
    env.ledger().set_timestamp(1121);
    client.withdraw(&user, &token, &100);
    assert_eq!(client.get_balance(&user, &token), 700);
}
#[test]
fn zero_limit_is_uncapped() {
    let env = Env::default(); let (client, admin, user, token) = setup(&env);
    client.set_withdrawal_limit(&admin, &0, &0);
    client.withdraw(&user, &token, &600); client.withdraw(&user, &token, &400);
    assert_eq!(client.get_balance(&user, &token), 0);
}
#[test]
fn invalid_window_and_accumulator_overflow_are_typed() {
    let env = Env::default(); let (client, admin, user, token) = setup(&env);
    assert_eq!(client.try_set_withdrawal_limit(&admin, &1, &0), Err(Ok(TreasuryError::InvalidAmount)));
    client.set_withdrawal_limit(&admin, &i128::MAX, &60);
    env.as_contract(&client.address, || {
        env.storage().instance().set(&DataKey::WithdrawalWindowStart(user.clone()), &1000u64);
        env.storage().instance().set(&DataKey::WithdrawnInWindow(user.clone()), &i128::MAX);
    });
    assert_eq!(client.try_withdraw(&user, &token, &1), Err(Ok(TreasuryError::ArithmeticOverflow)));
    assert_eq!(client.get_balance(&user, &token), 1000);
}
