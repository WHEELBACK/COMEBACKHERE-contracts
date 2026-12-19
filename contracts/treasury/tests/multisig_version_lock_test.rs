//! Guards against silent ABI drift between `crates/multisig` and `contracts/treasury`.
//!
//! `treasury`'s public interface re-exports multisig's contract types directly
//! (see `pub use multisig::{...}` in `contracts/treasury/src/lib.rs`), and several
//! contract functions (`get_settlement`, `hold_settlement`, `get_dispute`,
//! `cancel_rotation`, ...) return or accept those types as-is. A multisig crate
//! bump that adds, removes, renames, or reorders a field/variant is a semver-
//! compatible Rust change but can silently change the treasury ABI without any
//! compile error - exactly the risk in issue #68.
//!
//! This file pins the expected multisig version and exhaustively matches every
//! field/variant of the multisig types exposed through treasury's ABI. If any of
//! those shapes change, this file fails to *compile* (not just fails a test),
//! forcing a deliberate review here and a regenerated treasury ABI snapshot
//! (see README's "ABI Snapshots" section) before `EXPECTED_MULTISIG_VERSION` is
//! bumped to match.

use soroban_sdk::{testutils::Address as _, Address, Env, Vec};
use treasury::{
    Dispute, DisputeStatus, RotationStatus, Settlement, SettlementHoldReason, SettlementStatus,
    SignerChangeKind, SignerChangeProposal, SignerChangeStatus, SignerRotationProposal,
    TreasuryContract, TreasuryContractClient, TreasuryError,
};

/// Expected version of `crates/multisig` (see its `Cargo.toml`). Bump this only
/// alongside a review of every exhaustive match below - if they still compile,
/// the ABI-relevant shape of multisig's types is unchanged.
const EXPECTED_MULTISIG_VERSION: &str = "0.6.0";

const MULTISIG_CARGO_TOML: &str = include_str!("../../../crates/multisig/Cargo.toml");

fn parse_version(manifest: &str) -> &str {
    manifest
        .lines()
        .find_map(|line| {
            let rest = line.trim().strip_prefix("version")?;
            let rest = rest.trim_start().strip_prefix('=')?;
            let rest = rest.trim_start().strip_prefix('"')?;
            rest.split('"').next()
        })
        .expect("crates/multisig/Cargo.toml must declare a [package] version")
}

fn setup(env: &Env) -> (TreasuryContractClient, Address) {
    env.mock_all_auths();
    let admin = Address::generate(env);
    let id = env.register_contract(None, TreasuryContract);
    let client = TreasuryContractClient::new(env, &id);
    client.initialize(&admin, &1, &Vec::new(env));
    (client, admin)
}

#[test]
fn multisig_crate_version_is_pinned() {
    let actual = parse_version(MULTISIG_CARGO_TOML);
    assert_eq!(
        actual, EXPECTED_MULTISIG_VERSION,
        "crates/multisig version changed from {EXPECTED_MULTISIG_VERSION} to {actual}, but \
         treasury re-exports multisig's contract types directly through its public ABI. \
         Regenerate the treasury ABI snapshot (README's \"ABI Snapshots\" section), confirm \
         every exhaustive match in multisig_version_lock_test.rs still compiles unchanged, \
         then bump EXPECTED_MULTISIG_VERSION here to match."
    );
}

/// `TreasuryError` discriminants are part of the on-chain ABI (clients match on the
/// numeric code), so both the value and the variant set are pinned.
#[test]
fn treasury_error_shape_is_unchanged() {
    assert_eq!(TreasuryError::AlreadyInitialized as u32, 1);
    assert_eq!(TreasuryError::ZeroThreshold as u32, 2);
    assert_eq!(TreasuryError::SettlementNotFound as u32, 3);
    assert_eq!(TreasuryError::AlreadyExecuted as u32, 4);
    assert_eq!(TreasuryError::ThresholdNotMet as u32, 5);
    assert_eq!(TreasuryError::ThresholdNotConfigured as u32, 6);
    assert_eq!(TreasuryError::InvalidAmount as u32, 7);
    assert_eq!(TreasuryError::ContractPaused as u32, 8);
    assert_eq!(TreasuryError::Unauthorized as u32, 9);
    assert_eq!(TreasuryError::UnauthorizedSigner as u32, 10);
    assert_eq!(TreasuryError::InvalidTokenContract as u32, 11);
    assert_eq!(TreasuryError::TokenNotAllowed as u32, 12);
    assert_eq!(TreasuryError::RotationNotFound as u32, 13);
    assert_eq!(TreasuryError::RotationAlreadyExecuted as u32, 14);
    assert_eq!(TreasuryError::SettlementOnHold as u32, 15);
    assert_eq!(TreasuryError::DisputeNotExpired as u32, 16);
    assert_eq!(TreasuryError::AlreadyOnHold as u32, 17);
    assert_eq!(TreasuryError::ComplianceCheckFailed as u32, 19);
    assert_eq!(TreasuryError::ArithmeticOverflow as u32, 20);
    assert_eq!(TreasuryError::DisputeNotFound as u32, 21);
    assert_eq!(TreasuryError::DisputeAlreadyResolved as u32, 22);
    assert_eq!(TreasuryError::ResolutionDirectionMismatch as u32, 23);
    assert_eq!(TreasuryError::BatchTooLarge as u32, 24);
    assert_eq!(TreasuryError::WeightOverflow as u32, 25);
    assert_eq!(TreasuryError::SettlementNotCancellable as u32, 26);
    assert_eq!(TreasuryError::TtlNotElapsed as u32, 27);
    assert_eq!(TreasuryError::AllowlistFull as u32, 28);
    assert_eq!(TreasuryError::NotOnHold as u32, 29);
    assert_eq!(TreasuryError::DestinationNotAllowed as u32, 30);
    assert_eq!(TreasuryError::InsufficientBalance as u32, 31);
    assert_eq!(TreasuryError::NotPaused as u32, 32);
    assert_eq!(TreasuryError::RotationProposalCooldown as u32, 33);
    assert_eq!(TreasuryError::WorkflowNotRegisteredSigner as u32, 34);
    assert_eq!(TreasuryError::WithdrawalLimitExceeded as u32, 35);
    assert_eq!(TreasuryError::InvalidSplitRatio as u32, 36);
    assert_eq!(TreasuryError::ForceCancelNotAllowed as u32, 37);
    // Appended for #447: timelocked signer/threshold-change errors.
    assert_eq!(TreasuryError::SignerChangeTooEarly as u32, 38);
    assert_eq!(TreasuryError::SignerChangeNotFound as u32, 39);
    assert_eq!(TreasuryError::SignerChangeAlreadyFinalised as u32, 40);
    // Appended for #590: execution deadline exceeded.
    assert_eq!(TreasuryError::ExecutionDeadlineExceeded as u32, 41);
    // Appended in multisig 0.6.0: variants whose original PRs collided on 38/41.
    assert_eq!(TreasuryError::QuorumBreak as u32, 42);
    assert_eq!(TreasuryError::TokenHasPendingSettlements as u32, 43);
    assert_eq!(TreasuryError::ApprovalNotFound as u32, 44);
    assert_eq!(TreasuryError::DuplicateVote as u32, 45);
    assert_eq!(TreasuryError::NoPendingAdmin as u32, 46);
    assert_eq!(TreasuryError::LabelTooLong as u32, 47);
    assert_eq!(TreasuryError::InvalidTimelockDelay as u32, 48);
    assert_eq!(TreasuryError::DuplicateReferenceId as u32, 49);
    assert_eq!(TreasuryError::TokenHasBalance as u32, 50);

    // No wildcard arm: adding, removing, or renaming a variant fails this compile.
    fn assert_exhaustive(err: TreasuryError) {
        match err {
            TreasuryError::AlreadyInitialized
            | TreasuryError::ZeroThreshold
            | TreasuryError::SettlementNotFound
            | TreasuryError::AlreadyExecuted
            | TreasuryError::ThresholdNotMet
            | TreasuryError::ThresholdNotConfigured
            | TreasuryError::InvalidAmount
            | TreasuryError::ContractPaused
            | TreasuryError::Unauthorized
            | TreasuryError::UnauthorizedSigner
            | TreasuryError::InvalidTokenContract
            | TreasuryError::TokenNotAllowed
            | TreasuryError::RotationNotFound
            | TreasuryError::RotationAlreadyExecuted
            | TreasuryError::SettlementOnHold
            | TreasuryError::DisputeNotExpired
            | TreasuryError::AlreadyOnHold
            | TreasuryError::ComplianceCheckFailed
            | TreasuryError::ThresholdUnreachable
            | TreasuryError::ArithmeticOverflow
            | TreasuryError::DisputeNotFound
            | TreasuryError::DisputeAlreadyResolved
            | TreasuryError::ResolutionDirectionMismatch
            | TreasuryError::BatchTooLarge
            | TreasuryError::WeightOverflow
            | TreasuryError::SettlementNotCancellable
            | TreasuryError::TtlNotElapsed
            | TreasuryError::AllowlistFull
            | TreasuryError::NotOnHold
            | TreasuryError::DestinationNotAllowed
            | TreasuryError::InsufficientBalance
            | TreasuryError::NotPaused
            | TreasuryError::RotationProposalCooldown
            | TreasuryError::WorkflowNotRegisteredSigner
            | TreasuryError::WithdrawalLimitExceeded
            | TreasuryError::InvalidSplitRatio
            | TreasuryError::ForceCancelNotAllowed
            | TreasuryError::SignerChangeTooEarly
            | TreasuryError::SignerChangeNotFound
            | TreasuryError::SignerChangeAlreadyFinalised
            | TreasuryError::ExecutionDeadlineExceeded
            | TreasuryError::QuorumBreak
            | TreasuryError::TokenHasPendingSettlements
            | TreasuryError::ApprovalNotFound
            | TreasuryError::DuplicateVote
            | TreasuryError::NoPendingAdmin
            | TreasuryError::LabelTooLong
            | TreasuryError::InvalidTimelockDelay
            | TreasuryError::DuplicateReferenceId
            | TreasuryError::TokenHasBalance => {}
        }
    }
    assert_exhaustive(TreasuryError::AlreadyOnHold);
}

fn assert_settlement_status_exhaustive(status: SettlementStatus) {
    match status {
        SettlementStatus::Pending => {}
        SettlementStatus::Executed => {}
        SettlementStatus::PartiallySettled => {}
        SettlementStatus::PartiallyExecuted => {}
        SettlementStatus::OnHold => {}
        SettlementStatus::Cancelled => {}
        SettlementStatus::Expired => {}
    }
}

fn assert_hold_reason_exhaustive(reason: SettlementHoldReason) {
    match reason {
        SettlementHoldReason::None => {}
        SettlementHoldReason::ComplianceReview => {}
        SettlementHoldReason::FraudCheck => {}
        SettlementHoldReason::KycPending => {}
        SettlementHoldReason::AdminHold => {}
    }
}

fn assert_dispute_status_exhaustive(status: DisputeStatus) {
    match status {
        DisputeStatus::Raised => {}
        DisputeStatus::ResolvedClaimant => {}
        DisputeStatus::ResolvedCounterparty => {}
        DisputeStatus::Expired => {}
        DisputeStatus::ResolvedSplit => {}
    }
}

fn assert_rotation_status_exhaustive(status: RotationStatus) {
    match status {
        RotationStatus::Pending => {}
        RotationStatus::Executed => {}
        RotationStatus::Cancelled => {}
    }
}

/// Exhaustively covers every `SettlementHoldReason` and `SettlementStatus` variant,
/// independent of which ones a single settlement lifecycle happens to reach.
#[test]
fn settlement_enum_variants_are_unchanged() {
    for status in [
        SettlementStatus::Pending,
        SettlementStatus::Executed,
        SettlementStatus::PartiallySettled,
        SettlementStatus::PartiallyExecuted,
        SettlementStatus::OnHold,
        SettlementStatus::Cancelled,
        SettlementStatus::Expired,
    ] {
        assert_settlement_status_exhaustive(status);
    }
    for reason in [
        SettlementHoldReason::None,
        SettlementHoldReason::ComplianceReview,
        SettlementHoldReason::FraudCheck,
        SettlementHoldReason::KycPending,
        SettlementHoldReason::AdminHold,
    ] {
        assert_hold_reason_exhaustive(reason);
    }
}

#[test]
fn dispute_enum_variants_are_unchanged() {
    for status in [
        DisputeStatus::Raised,
        DisputeStatus::ResolvedClaimant,
        DisputeStatus::ResolvedCounterparty,
        DisputeStatus::Expired,
        DisputeStatus::ResolvedSplit,
    ] {
        assert_dispute_status_exhaustive(status);
    }
}

#[test]
fn rotation_enum_variants_are_unchanged() {
    for status in [
        RotationStatus::Pending,
        RotationStatus::Executed,
        RotationStatus::Cancelled,
    ] {
        assert_rotation_status_exhaustive(status);
    }
}

/// Builds a real `Settlement` through the deployed contract and destructures it with
/// no `..` - a field added, removed, or renamed in multisig's `Settlement` struct
/// fails this compile.
#[test]
fn settlement_struct_shape_is_unchanged() {
    let env = Env::default();
    let (client, admin) = setup(&env);
    let merchant = Address::generate(&env);

    let sid = client.propose_settlement(&admin, &merchant, &10_000_000, &0_u64);
    let settlement: Settlement = client.approve_settlement(&admin, &sid);

    let Settlement {
        id,
        merchant_address,
        amount,
        approvals,
        approval_weight,
        status,
        hold_reason,
        proposed_at,
        execution_deadline,
        token,
    } = settlement;

    assert_eq!(id, sid);
    assert_eq!(merchant_address, merchant);
    assert_eq!(amount, 10_000_000);
    assert!(approvals.contains(&admin));
    assert!(approval_weight > 0);
    assert_settlement_status_exhaustive(status);
    assert_hold_reason_exhaustive(hold_reason);
    assert_eq!(proposed_at, env.ledger().timestamp());
    assert_eq!(execution_deadline, 0);
    assert_eq!(token, treasury::MaybeAddress::None);
}

/// Builds a real `Dispute` through the deployed contract and destructures it with no
/// `..` - a field added, removed, or renamed in multisig's `Dispute` struct fails
/// this compile.
#[test]
fn dispute_struct_shape_is_unchanged() {
    let env = Env::default();
    let (client, admin) = setup(&env);
    let merchant = Address::generate(&env);
    let counterparty = Address::generate(&env);

    let sid = client.propose_settlement(&admin, &merchant, &10_000_000, &0_u64);
    let did = client.raise_dispute(&admin, &sid, &counterparty, &5_000_000, &1_000, &None);
    let dispute: Dispute = client.get_dispute(&did);

    let Dispute {
        id,
        settlement_id,
        claimant,
        counterparty: dispute_counterparty,
        amount,
        status,
        resolution_approvals,
        resolution_weight,
        resolution_for_claimant,
        dispute_expires_at,
        claimant_share_bps,
        evidence_hash,
        resolution_memo,
    } = dispute;

    assert_eq!(id, did);
    assert_eq!(settlement_id, sid);
    assert_eq!(claimant, admin);
    assert_eq!(dispute_counterparty, counterparty);
    assert_eq!(amount, 5_000_000);
    assert_dispute_status_exhaustive(status);
    assert_eq!(resolution_approvals.len(), 0);
    assert_eq!(resolution_weight, 0);
    assert!(!resolution_for_claimant);
    assert_eq!(dispute_expires_at, 1_000);
    assert_eq!(claimant_share_bps, 0);
    assert!(evidence_hash.is_none());
    assert!(resolution_memo.is_none());
}

/// Builds a real `SignerRotationProposal` through the deployed contract and
/// destructures it with no `..` - a field added, removed, or renamed in multisig's
/// `SignerRotationProposal` struct fails this compile.
#[test]
fn signer_rotation_proposal_struct_shape_is_unchanged() {
    let env = Env::default();
    let (client, admin) = setup(&env);
    let new_signer = Address::generate(&env);

    let rid = client.propose_signer_rotation(&admin, &admin, &new_signer);
    let proposal: SignerRotationProposal = client.cancel_rotation(&admin, &rid);

    let SignerRotationProposal {
        id,
        old_signer,
        new_signer: proposal_new_signer,
        approvals,
        approval_weight,
        status,
        captured_old_weight,
    } = proposal;

    assert_eq!(id, rid);
    assert_eq!(old_signer, admin);
    assert_eq!(proposal_new_signer, new_signer);
    assert!(approvals.contains(&admin));
    assert!(approval_weight > 0);
    assert_rotation_status_exhaustive(status);
    assert!(captured_old_weight > 0);
}

fn assert_signer_change_status_exhaustive(status: SignerChangeStatus) {
    match status {
        SignerChangeStatus::Pending => {}
        SignerChangeStatus::Executed => {}
        SignerChangeStatus::Cancelled => {}
    }
}

fn assert_signer_change_kind_exhaustive(kind: SignerChangeKind) {
    match kind {
        SignerChangeKind::SetSigner(_, _) => {}
        SignerChangeKind::RemoveSigner(_) => {}
        SignerChangeKind::UpdateThreshold(_) => {}
        SignerChangeKind::UpdateTimelockDelay(_) => {}
    }
}

/// Builds a real `SignerChangeProposal` through the deployed contract and
/// destructures it with no `..` — any field or variant change in multisig's
/// timelock types causes a compile failure here, forcing deliberate review.
#[test]
fn signer_change_proposal_struct_shape_is_unchanged() {
    let env = Env::default();
    let (client, admin) = setup(&env);
    let target = Address::generate(&env);

    let cid = client.propose_signer_change(&admin, &SignerChangeKind::SetSigner(target, 2));
    let proposal: SignerChangeProposal =
        client.get_signer_change(&cid).expect("proposal must exist");

    let SignerChangeProposal {
        id,
        kind,
        proposed_at,
        executable_at,
        status,
    } = proposal;

    assert_eq!(id, cid);
    assert_signer_change_kind_exhaustive(kind);
    assert!(executable_at > proposed_at);
    assert_signer_change_status_exhaustive(status);
}

// Storage keys are part of the review lock: no wildcard permits silent additions.
#[allow(dead_code)]
fn assert_data_key_shape(key: multisig::DataKey) {
    match key {
        multisig::DataKey::Admin => (),
        multisig::DataKey::Threshold => (),
        multisig::DataKey::SettlementCount => (),
        multisig::DataKey::Settlement(_) => (),
        multisig::DataKey::Signer(_) => (),
        multisig::DataKey::Paused => (),
        multisig::DataKey::DisputeCount => (),
        multisig::DataKey::Dispute(_) => (),
        multisig::DataKey::Balance(_, _) => (),
        multisig::DataKey::TokenAllowlist => (),
        multisig::DataKey::RotationCount => (),
        multisig::DataKey::SignerRotation(_) => (),
        multisig::DataKey::MerchantPayoutAddress(_) => (),
        multisig::DataKey::SignerList => (),
        multisig::DataKey::WithdrawalAllowlist => (),
        multisig::DataKey::LastRotationProposal(_) => (),
        multisig::DataKey::PartialApprovedTotal(_) => (),
        multisig::DataKey::MerchantSettlements(_) => (),
        multisig::DataKey::WithdrawalLimitPerWindow => (),
        multisig::DataKey::WithdrawalWindowSecs => (),
        multisig::DataKey::WithdrawalWindowStart(_) => (),
        multisig::DataKey::WithdrawnInWindow(_) => (),
        multisig::DataKey::SignerChangeCount => (),
        multisig::DataKey::SignerChange(_) => (),
        multisig::DataKey::PartialExecutedTotal(_) => (),
        multisig::DataKey::PayoutAddressHistory(_) => (),
        multisig::DataKey::HoldExpiry(_) => (),
        multisig::DataKey::PendingAdmin => (),
        multisig::DataKey::TokenTotal(_) => (),
        multisig::DataKey::DepositRef(_) => (),
        multisig::DataKey::SignerLastActive(_) => (),
        multisig::DataKey::PendingSettlementIndex => (),
        multisig::DataKey::ComplianceId => (),
        multisig::DataKey::SettlementExpirySecs => (),
        multisig::DataKey::SignerLabel(_) => (),
        multisig::DataKey::SettlementDisputes(_) => (),
        multisig::DataKey::TimelockDelaySecs => (),
        multisig::DataKey::Role(_) => (),
    }
}
#[test]
fn data_key_declaration_order_is_reviewed() {
    let source = include_str!("../../../crates/multisig/src/lib.rs");
    let body = source.split("pub enum DataKey {").nth(1).unwrap().split("\n}").next().unwrap();
    let names: std::vec::Vec<&str> = body.lines().map(str::trim)
        .filter(|line| !line.starts_with("//") && line.ends_with(','))
        .map(|line| line.split(|c: char| c == '(' || c == ',').next().unwrap()).collect();
    assert_eq!(names, [
        "Admin",
        "Threshold",
        "SettlementCount",
        "Settlement",
        "Signer",
        "Paused",
        "DisputeCount",
        "Dispute",
        "Balance",
        "TokenAllowlist",
        "RotationCount",
        "SignerRotation",
        "MerchantPayoutAddress",
        "SignerList",
        "WithdrawalAllowlist",
        "LastRotationProposal",
        "PartialApprovedTotal",
        "MerchantSettlements",
        "WithdrawalLimitPerWindow",
        "WithdrawalWindowSecs",
        "WithdrawalWindowStart",
        "WithdrawnInWindow",
        "SignerChangeCount",
        "SignerChange",
        "PartialExecutedTotal",
        "PayoutAddressHistory",
        "HoldExpiry",
        "PendingAdmin",
        "TokenTotal",
        "DepositRef",
        "SignerLastActive",
        "PendingSettlementIndex",
        "ComplianceId",
        "SettlementExpirySecs",
        "SignerLabel",
        "SettlementDisputes",
        "TimelockDelaySecs",
        "Role",
    ]);
}
