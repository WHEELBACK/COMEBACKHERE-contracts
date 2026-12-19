//! End-to-end refund and treasury settlement integration test (#1132).
//!
//! Covers:
//! - paying an invoice,
//! - requesting and processing a refund (including fee breakdown assertions),
//! - proposing and executing a treasury settlement on the same invoice,
//! - verifying that invoice and treasury state remain consistent after both
//!   paths are exercised,
//! - asserting emitted events from both contracts.
//!
//! All ledger timestamps are fixed via `env.ledger().set_timestamp(...)` to
//! keep the test deterministic.

use invoice::{
    InvoiceContract, InvoiceContractClient, InvoiceStatus, MaybeAddress, MaybeBytes,
};
use soroban_sdk::{
    testutils::{Address as _, Events, Ledger as _},
    Address, Env, Symbol, TryFromVal,
};
use treasury::{TreasuryContract, TreasuryContractClient};

// ── Minimal test-token contract ───────────────────────────────────────────────

mod test_token {
    use soroban_sdk::{contract, contractimpl, Address, Env};

    #[contract]
    pub struct TestToken;

    #[contractimpl]
    impl TestToken {
        pub fn mint(env: Env, to: Address, amount: i128) {
            let key = ("bal", to.clone());
            let bal: i128 = env.storage().persistent().get(&key).unwrap_or(0);
            env.storage().persistent().set(&key, &(bal + amount));
        }

        pub fn balance(env: Env, of: Address) -> i128 {
            let key = ("bal", of);
            env.storage().persistent().get(&key).unwrap_or(0)
        }

        pub fn transfer(env: Env, from: Address, to: Address, amount: i128) {
            from.require_auth();
            let from_key = ("bal", from.clone());
            let to_key = ("bal", to.clone());
            let from_bal: i128 = env.storage().persistent().get(&from_key).unwrap_or(0);
            let to_bal: i128 = env.storage().persistent().get(&to_key).unwrap_or(0);
            env.storage()
                .persistent()
                .set(&from_key, &(from_bal - amount));
            env.storage().persistent().set(&to_key, &(to_bal + amount));
        }
    }
}

use test_token::{TestToken, TestTokenClient};

// ── Helper to check whether a named event was emitted ────────────────────────

fn event_emitted(env: &Env, topic: &str) -> bool {
    env.events().all().events().iter().any(|ev| {
        let soroban_sdk::xdr::ContractEventBody::V0(v0) = &ev.body;
        v0.topics
            .first()
            .and_then(|t| Symbol::try_from_val(env, t).ok())
            .map(|sym| sym == Symbol::new(env, topic))
            .unwrap_or(false)
    })
}

// ── Shared fixture ────────────────────────────────────────────────────────────

struct Fixture {
    env: Env,
    admin: Address,
    merchant: Address,
    payer: Address,
    invoice: InvoiceContractClient<'static>,
    treasury: TreasuryContractClient<'static>,
    treasury_id: Address,
    token_id: Address,
}

fn setup() -> Fixture {
    let env = Env::default();
    env.mock_all_auths();
    // Fix the ledger timestamp so TTL and window checks are deterministic.
    env.ledger().set_timestamp(1_700_000_000);

    let admin = Address::generate(&env);
    let merchant = Address::generate(&env);
    let payer = Address::generate(&env);

    let invoice_id = env.register_contract(None, InvoiceContract);
    let invoice = InvoiceContractClient::new(&env, &invoice_id);
    invoice.initialize(&admin);

    let treasury_id = env.register_contract(None, TreasuryContract);
    let treasury = TreasuryContractClient::new(&env, &treasury_id);
    treasury.initialize(&admin, &1, &soroban_sdk::Vec::new(&env));

    let token_id = env.register_contract(None, TestToken);

    Fixture {
        env,
        admin,
        merchant,
        payer,
        invoice,
        treasury,
        treasury_id,
        token_id,
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

/// Full refund lifecycle: create → pay → request refund → process refund.
/// Asserts the fee breakdown and final invoice status.
#[test]
fn refund_lifecycle_end_to_end() {
    let f = setup();
    let token = TestTokenClient::new(&f.env, &f.token_id);
    token.mint(&f.payer, &10_000_000);

    // Create and pay an invoice that records the token and payer addresses.
    let inv_id = f.invoice.create_invoice(
        &f.merchant,
        &10_000_000,
        &10_000_000,
        &3_600,
        &MaybeBytes::None,
        &MaybeBytes::None,
        &0,
        &MaybeAddress::None,
    );
    f.invoice.mark_paid(
        &f.admin,
        &inv_id,
        &f.payer,
        &MaybeBytes::None,
        &MaybeAddress::Some(f.token_id.clone()),
    );
    assert_eq!(
        f.invoice.get_invoice_status(&inv_id),
        InvoiceStatus::Paid,
        "invoice must be Paid before requesting a refund"
    );

    // Request the refund.
    f.invoice.request_refund(&f.payer, &inv_id);
    assert_eq!(
        f.invoice.get_invoice_status(&inv_id),
        InvoiceStatus::RefundRequested,
    );

    // Process the refund with zero fee bps.
    let net_refund = f.invoice.process_refund(&f.admin, &inv_id, &0);

    // The net amount must equal the gross minus the flat network fee (100 stroops default).
    assert_eq!(net_refund.gross_amount, 10_000_000);
    assert_eq!(net_refund.fee_amount, 0);
    assert_eq!(net_refund.network_fee, 100);
    assert_eq!(net_refund.net_amount, 10_000_000 - 100);

    assert_eq!(
        f.invoice.get_invoice_status(&inv_id),
        InvoiceStatus::Refunded,
        "invoice must be Refunded after process_refund succeeds"
    );

    // Both `refund_approved` and `refund_processed` must have been emitted by
    // the most recent top-level call.
    assert!(
        event_emitted(&f.env, "refund_approved"),
        "process_refund must emit refund_approved"
    );
    assert!(
        event_emitted(&f.env, "refund_processed"),
        "process_refund must emit refund_processed"
    );
}

/// Treasury settlement path: create → pay → release escrow → propose
/// settlement → execute settlement.  Verifies final balances and
/// `settlement_proposed` / `settlement_executed` events.
#[test]
fn treasury_settlement_after_invoice_payment() {
    let f = setup();
    let token = TestTokenClient::new(&f.env, &f.token_id);
    token.mint(&f.treasury_id, &10_000_000);

    let inv_id = f.invoice.create_invoice(
        &f.merchant,
        &10_000_000,
        &10_000_000,
        &3_600,
        &MaybeBytes::None,
        &MaybeBytes::None,
        &0,
        &MaybeAddress::None,
    );
    f.invoice.mark_paid(
        &f.admin,
        &inv_id,
        &f.payer,
        &MaybeBytes::None,
        &MaybeAddress::None,
    );
    f.invoice.release_escrow(&f.admin, &inv_id);
    assert_eq!(f.invoice.get_invoice_status(&inv_id), InvoiceStatus::Released);

    let settlement_id =
        f.treasury
            .propose_settlement(&f.admin, &f.merchant, &10_000_000, &0_u64);

    assert!(
        event_emitted(&f.env, "settlement_proposed"),
        "propose_settlement must emit settlement_proposed"
    );

    f.treasury
        .execute_settlement(&f.admin, &settlement_id, &f.token_id);

    assert!(
        event_emitted(&f.env, "settlement_executed"),
        "execute_settlement must emit settlement_executed"
    );

    // Final balances: treasury drained, merchant paid.
    assert_eq!(token.balance(&f.treasury_id), 0);
    assert_eq!(token.balance(&f.merchant), 10_000_000);

    // Settlement record reflects executed status.
    let settlement = f.treasury.get_settlement(&settlement_id);
    assert_eq!(settlement.status, treasury::SettlementStatus::Executed);
}

/// State consistency: once a refund has been approved and the invoice is
/// `Refunded`, the treasury settlement path (`release_escrow`) is blocked and
/// the invoice stays `Refunded`.
#[test]
fn refund_blocks_treasury_release_state_stays_consistent() {
    let f = setup();

    let inv_id = f.invoice.create_invoice(
        &f.merchant,
        &10_000_000,
        &10_000_000,
        &3_600,
        &MaybeBytes::None,
        &MaybeBytes::None,
        &0,
        &MaybeAddress::None,
    );
    f.invoice.mark_paid(
        &f.admin,
        &inv_id,
        &f.payer,
        &MaybeBytes::None,
        &MaybeAddress::None,
    );
    f.invoice.request_refund(&f.payer, &inv_id);
    f.invoice.approve_refund(&f.admin, &inv_id);

    // With the invoice Refunded, `release_escrow` must be rejected.
    let err = f
        .invoice
        .try_release_escrow(&f.admin, &inv_id)
        .unwrap_err();
    assert_eq!(
        err.unwrap(),
        invoice::InvoiceError::NotPaid,
        "release_escrow must fail with NotPaid on a Refunded invoice"
    );

    // Invoice state must not have moved.
    assert_eq!(
        f.invoice.get_invoice_status(&inv_id),
        InvoiceStatus::Refunded,
        "invoice must remain Refunded after the failed release_escrow"
    );
}

/// Refund fee breakdown: `process_refund` with a non-zero `fee_bps` deducts
/// both the percentage fee and the flat network fee from the payout.
#[test]
fn process_refund_fee_breakdown_matches_calculation() {
    let f = setup();

    // invoice amount: 10 USDC = 10_000_000 stroops.
    let inv_id = f.invoice.create_invoice(
        &f.merchant,
        &10_000_000,
        &10_000_000,
        &3_600,
        &MaybeBytes::None,
        &MaybeBytes::None,
        &0,
        &MaybeAddress::None,
    );
    f.invoice.mark_paid(
        &f.admin,
        &inv_id,
        &f.payer,
        &MaybeBytes::None,
        &MaybeAddress::Some(f.token_id.clone()),
    );
    f.invoice.request_refund(&f.payer, &inv_id);

    // 250 bps = 2.5 %; expected fee = 10_000_000 * 250 / 10_000 = 250_000.
    // Network fee default = 100 stroops.
    // Expected net = 10_000_000 − 250_000 − 100 = 9_749_900.
    let net = f.invoice.process_refund(&f.admin, &inv_id, &250);

    assert_eq!(net.gross_amount, 10_000_000);
    assert_eq!(net.fee_amount, 250_000);
    assert_eq!(net.network_fee, 100);
    assert_eq!(net.net_amount, 9_749_900);
}
