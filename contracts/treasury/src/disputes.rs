use crate::{
    require_admin, require_not_paused, write_settlement, DataKey, Dispute, DisputeStatus,
    Settlement, SettlementHoldReason, SettlementStatus, TreasuryContract, TreasuryContractArgs,
    TreasuryContractClient, TreasuryError,
};
use multisig::{meets_threshold, record_approval, require_authorized_signer};
use protocol_math::{apply_bps_i128, is_valid_bps};
use soroban_sdk::{contractimpl, token, Address, BytesN, Env, Symbol, Vec};

/// Returns `true` when `status` is a terminal (resolved/expired) dispute state.
///
/// `DisputeStatus` transitions are strictly monotonic: a dispute starts `Raised`
/// and may move exactly once into one of the terminal states. Any transition out
/// of a terminal state (or back into `Raised`) is an invariant violation (#918).
fn is_terminal_dispute_status(status: &DisputeStatus) -> bool {
    matches!(
        status,
        DisputeStatus::ResolvedClaimant
            | DisputeStatus::ResolvedCounterparty
            | DisputeStatus::ResolvedSplit
            | DisputeStatus::Expired
    )
}

/// Enforces the monotonic `DisputeStatus` transition invariant (#918).
///
/// Only `Raised -> <terminal>` is permitted. Returns
/// [`TreasuryError::DisputeAlreadyResolved`] for any other pair so callers can
/// fail closed instead of persisting a corrupted dispute.
fn assert_dispute_transition(
    from: &DisputeStatus,
    to: &DisputeStatus,
) -> Result<(), TreasuryError> {
    if *from != DisputeStatus::Raised || !is_terminal_dispute_status(to) {
        return Err(TreasuryError::DisputeAlreadyResolved);
    }
    Ok(())
}

/// Verifies the internal consistency of a deserialized [`Dispute`] (#918).
///
/// Checks that the vote-weight bookkeeping cannot have been corrupted:
/// * a zero `resolution_weight` implies no recorded approvals and the default
///   (claimant) direction, while a non-zero weight requires at least one approval;
/// * a split resolution carries a valid basis-point share and a non-split
///   resolution never does;
/// * the disputed `amount` is strictly positive.
fn verify_dispute_invariants(dispute: &Dispute) -> Result<(), TreasuryError> {
    if dispute.amount <= 0 {
        return Err(TreasuryError::InvalidAmount);
    }
    let approvals = dispute.resolution_approvals.len();
    if dispute.resolution_weight == 0 {
        if approvals != 0 || dispute.resolution_for_claimant {
            return Err(TreasuryError::InvalidAmount);
        }
    } else if approvals == 0 {
        return Err(TreasuryError::InvalidAmount);
    }
    match dispute.status {
        DisputeStatus::ResolvedSplit => {
            if !is_valid_bps(dispute.claimant_share_bps) {
                return Err(TreasuryError::InvalidAmount);
            }
        }
        _ => {
            if dispute.claimant_share_bps != 0 {
                return Err(TreasuryError::InvalidAmount);
            }
        }
    }
    Ok(())
}

/// Loads the per-settlement dispute index, defaulting to an empty `Vec` (#916).
fn read_settlement_disputes(env: &Env, settlement_id: u64) -> Vec<u64> {
    env.storage()
        .persistent()
        .get(&DataKey::SettlementDisputes(settlement_id))
        .unwrap_or_else(|| Vec::new(env))
}

// The basis-point denominator (`BPS_DENOMINATOR`, 10 000 = 100.00%) used by
// `resolve_dispute_split` comes from `crates/protocol-math`, the single
// protocol-wide definition (#707), and is re-exported at the crate root.

/// Maximum length (in bytes) of the optional resolution `memo` accepted by
/// `resolve_dispute` and `resolve_dispute_split` (#744).
pub const MAX_RESOLUTION_MEMO_LEN: u32 = 256;

/// Persistent TTL threshold (in ledgers) below which a dispute entry is
/// considered close to archiving and gets extended by `bump_dispute_ttl` (#1174).
pub const DISPUTE_TTL_THRESHOLD: u32 = 100_000;

/// Persistent TTL (in ledgers) that `bump_dispute_ttl` extends a dispute entry to (#1174).
pub const DISPUTE_TTL_EXTEND_TO: u32 = 500_000;

/// Validates an optional resolution memo against [`MAX_RESOLUTION_MEMO_LEN`].
fn validate_resolution_memo(memo: &Option<soroban_sdk::String>) -> Result<(), TreasuryError> {
    if let Some(m) = memo {
        if m.len() > MAX_RESOLUTION_MEMO_LEN {
            return Err(TreasuryError::LabelTooLong);
        }
    }
    Ok(())
}

#[contractimpl]
impl TreasuryContract {
    /// Raises a dispute against `settlement_id`, placing it on hold while the dispute is open.
    /// `expires_at` is a ledger UNIX timestamp (seconds) after which `expire_dispute` may be called.
    /// `evidence_hash` is an optional 32-byte hash of an off-chain evidence bundle
    /// (screenshots, messages, delivery proof) (#574): a verifiable pointer every signer
    /// can check against the same material, and a tamper-evident record for later audits.
    /// It is purely informational — never itself verified on-chain — and is returned
    /// unchanged by `get_dispute`. Pass `None` when there is no evidence to attach.
    /// Preconditions: contract not paused; `amount` must be positive.
    /// Errors: `ContractPaused`, `InvalidAmount`, `ArithmeticOverflow`.
    /// Emits: `dispute_raised`.
    pub fn raise_dispute(
        env: Env,
        claimant: Address,
        settlement_id: u64,
        counterparty: Address,
        amount: i128,
        expires_at: u64,
        evidence_hash: Option<BytesN<32>>,
    ) -> Result<u64, TreasuryError> {
        require_not_paused(&env);
        claimant.require_auth();
        if amount <= 0 {
            return Err(TreasuryError::InvalidAmount);
        }
        // #921: reject a zero/negative amount up front.
        if amount.checked_add(0).is_none() {
            return Err(TreasuryError::ArithmeticOverflow);
        }
        // Read the settlement once and cache it in a local (#916).
        if let Some(mut settlement) = env
            .storage()
            .persistent()
            .get::<DataKey, Settlement>(&DataKey::Settlement(settlement_id))
        {
            if settlement.status == SettlementStatus::Pending {
                settlement.status = SettlementStatus::OnHold;
                write_settlement(&env, settlement_id, &settlement);
            }
        }
        let count: u64 = env
            .storage()
            .instance()
            .get(&DataKey::DisputeCount)
            .unwrap_or(0);
        let id = count
            .checked_add(1)
            .ok_or(TreasuryError::ArithmeticOverflow)?;
        let dispute = Dispute {
            id,
            settlement_id,
            claimant,
            counterparty,
            amount,
            status: DisputeStatus::Raised,
            resolution_approvals: Vec::new(&env),
            resolution_weight: 0,
            resolution_for_claimant: false,
            dispute_expires_at: expires_at,
            claimant_share_bps: 0,
            evidence_hash,
            resolution_memo: None,
        };
        env.storage()
            .persistent()
            .set(&DataKey::Dispute(id), &dispute);
        env.storage().instance().set(&DataKey::DisputeCount, &id);
        let mut by_settlement = read_settlement_disputes(&env, settlement_id);
        by_settlement.push_back(id);
        env.storage()
            .persistent()
            .set(&DataKey::SettlementDisputes(settlement_id), &by_settlement);
        env.events()
            .publish((Symbol::new(&env, "dispute_raised"), id), dispute);
        Ok(id)
    }

    /// Transitions a `Raised` dispute to `Expired` after its deadline and releases the
    /// associated settlement from `OnHold` back to `Pending` once no other open disputes
    /// remain against it (mirrors the behaviour of `resolve_dispute`).
    /// Errors: `DisputeNotFound`, `DisputeAlreadyResolved`, `DisputeNotExpired`.
    /// Panics: `Unauthorized`.
    /// Emits: `dispute_expired`.
    pub fn expire_dispute(env: Env, admin: Address, dispute_id: u64) -> Result<(), TreasuryError> {
        require_admin(&env, &admin);
        let mut dispute: Dispute = env
            .storage()
            .persistent()
            .get(&DataKey::Dispute(dispute_id))
            .ok_or(TreasuryError::DisputeNotFound)?;
        if dispute.status != DisputeStatus::Raised {
            return Err(TreasuryError::DisputeAlreadyResolved);
        }
        if env.ledger().timestamp() < dispute.dispute_expires_at {
            return Err(TreasuryError::DisputeNotExpired);
        }
        verify_dispute_invariants(&dispute)?;
        assert_dispute_transition(&dispute.status, &DisputeStatus::Expired)?;
        dispute.status = DisputeStatus::Expired;
        let settlement_id = dispute.settlement_id;
        env.storage()
            .persistent()
            .set(&DataKey::Dispute(dispute_id), &dispute);
        env.events()
            .publish((Symbol::new(&env, "dispute_expired"), dispute_id), dispute);
        // Use the shared helper so the hold is only released once all open
        // disputes referencing this settlement have been resolved or expired.
        release_settlement_hold_if_no_open_disputes(&env, settlement_id);
        Ok(())
    }

    /// Refreshes the persistent storage TTL of an idle dispute so that a `Raised`
    /// dispute receiving no votes or status changes over long periods does not
    /// archive (#1174). Admin-only.
    /// Errors: `DisputeNotFound`.
    /// Panics: `Unauthorized`.
    /// Emits: `dispute_ttl_bumped`.
    pub fn bump_dispute_ttl(
        env: Env,
        admin: Address,
        dispute_id: u64,
    ) -> Result<(), TreasuryError> {
        require_admin(&env, &admin);
        let dispute: Dispute = env
            .storage()
            .persistent()
            .get(&DataKey::Dispute(dispute_id))
            .ok_or(TreasuryError::DisputeNotFound)?;
        // Re-write the entry and extend its persistent TTL so the dispute cannot
        // archive while it is still idle.
        env.storage()
            .persistent()
            .set(&DataKey::Dispute(dispute_id), &dispute);
        env.storage()
            .persistent()
            .extend_ttl(&DataKey::Dispute(dispute_id), DISPUTE_TTL_THRESHOLD, DISPUTE_TTL_EXTEND_TO);
        env.events()
            .publish((Symbol::new(&env, "dispute_ttl_bumped"), dispute_id), dispute);
        Ok(())
    }

    /// Returns the dispute with the given `dispute_id`.
    /// Errors: `DisputeNotFound`.
    pub fn get_dispute(env: Env, dispute_id: u64) -> Result<Dispute, TreasuryError> {
        env.storage()
            .persistent()
            .get(&DataKey::Dispute(dispute_id))
            .ok_or(TreasuryError::DisputeNotFound)
    }

    /// Returns every dispute raised against `settlement_id`, in the order they were
    /// raised. Bounded by the (small) number of disputes a single settlement can
    /// accumulate; returns an empty `Vec` when none have been raised.
    /// Bounded insertion-order page. `start` is an offset; `limit` is capped at 50.
    pub fn get_disputes_by_settlement_page(env: Env, settlement_id: u64, start: u32, limit: u32) -> Vec<Dispute> {
        let ids = read_settlement_disputes(&env, settlement_id);
        let mut page = Vec::new(&env);
        let end = start.saturating_add(limit.min(50)).min(ids.len());
        for index in start..end {
            if let Some(id) = ids.get(index) {
                if let Some(dispute) = env.storage().persistent().get::<DataKey, Dispute>(&DataKey::Dispute(id)) {
                    page.push_back(dispute);
                }
            }
        }
        page
    }

    /// Legacy full-vector reader; prefer get_disputes_by_settlement_page.
    pub fn get_disputes_by_settlement(env: Env, settlement_id: u64) -> Vec<Dispute> {
        let ids = read_settlement_disputes(&env, settlement_id);
        let mut disputes = Vec::new(&env);
        for id in ids.iter() {
            if let Some(dispute) = env
                .storage()
                .persistent()
                .get::<DataKey, Dispute>(&DataKey::Dispute(id))
            {
                disputes.push_back(dispute);
            }
        }
        disputes
    }

    /// Resolves an open dispute in favour of claimant or counterparty (admin-only).
    /// When the last open dispute for a settlement is resolved, the settlement hold is released.
    /// `memo` is an optional bounded rationale (max [`MAX_RESOLUTION_MEMO_LEN`] bytes) recorded
    /// on the dispute and included in the `dispute_resolved` event (#744).
    /// Errors: `DisputeNotFound`, `DisputeAlreadyResolved`, `ContractPaused`, `InvalidResolutionMemo`.
    /// Panics: `Unauthorized`.
    /// Emits: `dispute_resolved`.
    pub fn resolve_dispute(
        env: Env,
        admin: Address,
        dispute_id: u64,
        in_favor_of_claimant: bool,
        memo: Option<soroban_sdk::String>,
    ) -> Result<(), TreasuryError> {
        require_admin(&env, &admin);
        require_not_paused(&env);
        validate_resolution_memo(&memo)?;
        let mut dispute: Dispute = env
            .storage()
            .persistent()
            .get(&DataKey::Dispute(dispute_id))
            .ok_or(TreasuryError::DisputeNotFound)?;
        if dispute.status != DisputeStatus::Raised {
            return Err(TreasuryError::DisputeAlreadyResolved);
        }
        verify_dispute_invariants(&dispute)?;
        let new_status = if in_favor_of_claimant {
            DisputeStatus::ResolvedClaimant
        } else {
            DisputeStatus::ResolvedCounterparty
        };
        assert_dispute_transition(&dispute.status, &new_status)?;
        dispute.status = new_status;
        dispute.resolution_memo = memo;
        let settlement_id = dispute.settlement_id;
        env.storage()
            .persistent()
            .set(&DataKey::Dispute(dispute_id), &dispute);
        env.events()
            .publish((Symbol::new(&env, "dispute_resolved"), dispute_id), dispute);
        release_settlement_hold_if_no_open_disputes(&env, settlement_id);
        Ok(())
    }

    /// Resolves an open dispute by splitting `dispute.amount` between claimant and
    /// counterparty according to `claimant_bps` (out of the protocol-wide
    /// `BPS_DENOMINATOR` = 10 000 bps, see `crates/protocol-math`) instead of the
    /// binary claimant/counterparty outcome `resolve_dispute` supports (admin-only).
    ///
    /// Design note: like `resolve_dispute`, this only ever pays out `dispute.amount` (the
    /// amount raised with the dispute, not necessarily equal to the associated settlement's
    /// own `amount`) directly from the treasury's token balance to the two parties; it does
    /// not itself execute the settlement. Releasing the settlement hold below only means the
    /// settlement becomes eligible for its own `execute_settlement`/`partially_execute_settlement`
    /// payout again — callers must ensure the disputed amount and the settlement's payout are
    /// not double-counted when both eventually execute, exactly as with a binary resolution.
    /// `memo` is an optional bounded rationale (max [`MAX_RESOLUTION_MEMO_LEN`] bytes) recorded
    /// on the dispute and included in the `dispute_resolved_split` event (#744).
    /// Panics: `DisputeNotFound`, `DisputeAlreadyResolved`, `ContractPaused`, `InvalidSplitRatio`,
    /// `InvalidResolutionMemo`.
    /// Emits: `dispute_resolved_split`.
    pub fn resolve_dispute_split(
        env: Env,
        admin: Address,
        dispute_id: u64,
        claimant_bps: u32,
        token_contract: Address,
        memo: Option<soroban_sdk::String>,
    ) {
        require_admin(&env, &admin);
        require_not_paused(&env);
        if !is_valid_bps(claimant_bps) {
            soroban_sdk::panic_with_error!(env, TreasuryError::InvalidSplitRatio);
        }
        if let Err(e) = validate_resolution_memo(&memo) {
            soroban_sdk::panic_with_error!(env, e);
        }
        let mut dispute: Dispute = env
            .storage()
            .persistent()
            .get(&DataKey::Dispute(dispute_id))
            .ok_or(TreasuryError::DisputeNotFound)
            .unwrap_or_else(|e| soroban_sdk::panic_with_error!(env, e));
        if dispute.status != DisputeStatus::Raised {
            soroban_sdk::panic_with_error!(env, TreasuryError::DisputeAlreadyResolved);
        }
        if let Err(e) = verify_dispute_invariants(&dispute) {
            soroban_sdk::panic_with_error!(env, e);
        }
        if let Err(e) = assert_dispute_transition(&dispute.status, &DisputeStatus::ResolvedSplit) {
            soroban_sdk::panic_with_error!(env, e);
        }
        let claimant_amount = apply_bps_i128(dispute.amount, claimant_bps).unwrap_or_else(|| {
            soroban_sdk::panic_with_error!(env, TreasuryError::ArithmeticOverflow)
        });
        // #921: use checked subtraction so an out-of-range share can never underflow.
        let counterparty_amount =
            dispute
                .amount
                .checked_sub(claimant_amount)
                .unwrap_or_else(|| {
                    soroban_sdk::panic_with_error!(env, TreasuryError::ArithmeticOverflow)
                });
        if claimant_amount < 0 || counterparty_amount < 0 {
            soroban_sdk::panic_with_error!(env, TreasuryError::ArithmeticOverflow);
        }
        // The split must conserve the disputed amount exactly (#918).
        if claimant_amount
            .checked_add(counterparty_amount)
            .map(|sum| sum != dispute.amount)
            .unwrap_or(true)
        {
            soroban_sdk::panic_with_error!(env, TreasuryError::InvalidAmount);
        }
        let treasury = env.current_contract_address();
        let token_client = token::Client::new(&env, &token_contract);
        if claimant_amount > 0 {
            token_client.transfer(&treasury, &dispute.claimant, &claimant_amount);
        }
        if counterparty_amount > 0 {
            token_client.transfer(&treasury, &dispute.counterparty, &counterparty_amount);
        }
        dispute.status = DisputeStatus::ResolvedSplit;
        dispute.claimant_share_bps = claimant_bps;
        dispute.resolution_memo = memo;
        let settlement_id = dispute.settlement_id;
        env.storage()
            .persistent()
            .set(&DataKey::Dispute(dispute_id), &dispute);
        env.events().publish(
            (Symbol::new(&env, "dispute_resolved_split"), dispute_id),
            dispute,
        );
        release_settlement_hold_if_no_open_disputes(&env, settlement_id);
    }

    /// Casts a weighted signer vote on a dispute; auto-resolves when cumulative weight meets threshold.
    /// Errors: `ContractPaused`, `UnauthorizedSigner`, `DisputeNotFound`, `DisputeAlreadyResolved`,
    ///         `ResolutionDirectionMismatch`, `ThresholdNotConfigured`, `DuplicateVote`.
    /// Emits: `dispute_resolution_voted`.
    pub fn vote_dispute_resolution(
        env: Env,
        signer: Address,
        dispute_id: u64,
        in_favor_of_claimant: bool,
    ) -> Result<(), TreasuryError> {
        require_not_paused(&env);
        require_authorized_signer(&env, &signer);
        let mut dispute: Dispute = env
            .storage()
            .persistent()
            .get(&DataKey::Dispute(dispute_id))
            .ok_or(TreasuryError::DisputeNotFound)?;
        if dispute.status != DisputeStatus::Raised {
            return Err(TreasuryError::DisputeAlreadyResolved);
        }
        verify_dispute_invariants(&dispute)?;
        // #573: a signer voting twice on the same dispute must not be able to push a
        // resolution through alone. `resolution_approvals` is the same approval-tracking
        // list `record_approval` (multisig crate) already maintains for this purpose.
        if dispute.resolution_approvals.contains(&signer) {
            return Err(TreasuryError::DuplicateVote);
        }
        if dispute.resolution_weight == 0 {
            dispute.resolution_for_claimant = in_favor_of_claimant;
        } else if dispute.resolution_for_claimant != in_favor_of_claimant {
            return Err(TreasuryError::ResolutionDirectionMismatch);
        }
        let weight_before = dispute.resolution_weight;
        let approvals_before = dispute.resolution_approvals.len();
        record_approval(
            &env,
            &mut dispute.resolution_approvals,
            &mut dispute.resolution_weight,
            &signer,
        );
        // Vote-weight sum invariant: exactly one approval was appended and the
        // cumulative weight strictly increased (#918).
        if dispute.resolution_approvals.len() != approvals_before + 1
            || dispute.resolution_weight <= weight_before
        {
            return Err(TreasuryError::InvalidAmount);
        }
        let threshold: u32 = env
            .storage()
            .instance()
            .get(&DataKey::Threshold)
            .ok_or(TreasuryError::ThresholdNotConfigured)?;
        // #921: require strictly positive accumulated weight before resolving.
        if dispute.resolution_weight > 0 && meets_threshold(dispute.resolution_weight, threshold) {
            let new_status = if dispute.resolution_for_claimant {
                DisputeStatus::ResolvedClaimant
            } else {
                DisputeStatus::ResolvedCounterparty
            };
            assert_dispute_transition(&dispute.status, &new_status)?;
            dispute.status = new_status;
        }
        verify_dispute_invariants(&dispute)?;
        env.storage()
            .persistent()
            .set(&DataKey::Dispute(dispute_id), &dispute);
        env.events().publish(
            (Symbol::new(&env, "dispute_resolution_voted"), dispute_id),
            dispute,
        );
        Ok(())
    }
}

/// Shared by `resolve_dispute` and `resolve_dispute_split`: releases `settlement_id` from
/// `OnHold` back to `Pending` once no `Raised` dispute references it anymore.
///
/// Uses the per-settlement `SettlementDisputes` index instead of scanning every
/// dispute id up to `DisputeCount`, so the cost is proportional to the number of
/// disputes actually raised against this settlement (#916).
fn release_settlement_hold_if_no_open_disputes(env: &Env, settlement_id: u64) {
    let mut settlement: Settlement = match env
        .storage()
        .persistent()
        .get::<DataKey, Settlement>(&DataKey::Settlement(settlement_id))
    {
        Some(settlement) => settlement,
        None => return,
    };
    if settlement.status != SettlementStatus::OnHold {
        return;
    }
    let ids = read_settlement_disputes(env, settlement_id);
    let mut has_open = false;
    for id in ids.iter() {
        if let Some(d) = env
            .storage()
            .persistent()
            .get::<DataKey, Dispute>(&DataKey::Dispute(id))
        {
            if d.status == DisputeStatus::Raised {
                has_open = true;
                break;
            }
        }
    }
    if !has_open {
        settlement.status = SettlementStatus::Pending;
        settlement.hold_reason = SettlementHoldReason::None;
        write_settlement(env, settlement_id, &settlement);
    }
}
