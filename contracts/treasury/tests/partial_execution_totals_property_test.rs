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

use proptest::prelude::*;
use treasury::DataKey;
proptest! {
    #![proptest_config(ProptestConfig::with_cases(16))]
    #[test]
    fn partial_totals_never_exceed_proposal(steps in prop::collection::vec((any::<bool>(), 1u16..150), 1..12)) {
        let env = Env::default(); let (client, admin) = setup(&env);
        let token = env.register_stellar_asset_contract(admin.clone());
        soroban_sdk::token::StellarAssetClient::new(&env, &token).mint(&client.address, &1000);
        let id = client.propose_settlement(&admin, &Address::generate(&env), &100, &0);
        for (approve, raw) in steps {
            let amount = i128::from(raw);
            if approve {
                let result = client.try_approve_partial_settlement(&admin, &id, &amount);
                if let Err(error) = result {
                    prop_assert!(matches!(error, Ok(TreasuryError::InvalidAmount) | Ok(TreasuryError::AlreadyExecuted)));
                }
            } else {
                let result = client.try_partially_execute_settlement(&admin, &id, &amount, &token);
                if let Err(error) = result {
                    prop_assert!(matches!(error, Ok(TreasuryError::InvalidAmount) | Ok(TreasuryError::AlreadyExecuted) | Ok(TreasuryError::ThresholdNotMet)));
                }
            }
            let total: i128 = env.as_contract(&client.address, || env.storage().persistent().get(&DataKey::PartialExecutedTotal(id)).unwrap_or(0));
            prop_assert!((0..=100).contains(&total));
            let paid = soroban_sdk::token::Client::new(&env, &token).balance(&client.address);
            prop_assert_eq!(1000 - paid, total);
        }
    }
}
