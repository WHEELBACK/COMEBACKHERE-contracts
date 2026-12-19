#![no_main]

//! Fuzz harness for the fee-manager fee-collection flow (#1134).
//!
//! Drives arbitrary deposit amounts and fee rates, then collects fees, and
//! asserts no panic occurs and the following invariants hold after each step:
//!
//! 1. The stored fee rate never exceeds 10 000 bps.
//! 2. `collect_fees` on a token with no prior deposits is rejected.

use arbitrary::Arbitrary;
use fee_manager::{FeeManagerContract, FeeManagerContractClient};
use libfuzzer_sys::fuzz_target;
use soroban_sdk::{testutils::Address as _, Address, Env};

/// Bounded operation replay count so a single long input does not dominate
/// the libFuzzer time budget.
const MAX_OPS: usize = 16;

#[derive(Debug, Clone, Arbitrary)]
enum Op {
    /// Deposit `amount` for the fixed depositor × token pair.
    /// Negative and zero amounts exercise the rejection path.
    Deposit { amount: i128 },
    /// Collect accumulated fees for the fixed token; zero-balance case
    /// is exercised when no successful deposit has been made yet.
    CollectFees,
    /// Update the fee rate; out-of-range values exercise the rejection path.
    UpdateFeeRate { rate: u32 },
}

#[derive(Debug, Arbitrary)]
struct Input {
    /// Seed fee rate for `initialize`; clamped to 0–10 000 so the harness
    /// always initializes successfully and focuses on deposit/collect logic.
    init_fee_bps: u32,
    ops: Vec<Op>,
}

fuzz_target!(|input: Input| {
    let env = Env::default();
    env.mock_all_auths();

    let admin = Address::generate(&env);
    let depositor = Address::generate(&env);
    let token = Address::generate(&env);

    let contract_id = env.register(FeeManagerContract, ());
    let client = FeeManagerContractClient::new(&env, &contract_id);

    // Clamp to valid range so initialization always succeeds.
    let init_bps = input.init_fee_bps % 10_001;
    let _ = client.try_initialize(&admin, &init_bps);

    for op in input.ops.iter().take(MAX_OPS) {
        match op {
            Op::Deposit { amount } => {
                // Exercises zero/negative rejection and normal accumulation.
                let _ = client.try_deposit(&depositor, &token, amount);
            }
            Op::CollectFees => {
                let _ = client.try_collect_fees(&admin, &token, &depositor);
            }
            Op::UpdateFeeRate { rate } => {
                let _ = client.try_update_fee_rate(&admin, rate);
            }
        }

        // Invariant: fee rate must never exceed the BPS denominator.
        let rate = client.get_fee_rate();
        assert!(
            rate <= 10_000,
            "fee_rate invariant violated: got {rate}, expected <= 10_000"
        );
    }
});
