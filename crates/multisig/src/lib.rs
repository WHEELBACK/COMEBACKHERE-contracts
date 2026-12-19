#![no_std]
use soroban_sdk::{contracterror, contracttype, Address, Bytes, BytesN, Env, String, Vec};

/// Error codes for all treasury contract operations.
///
/// # Crate ownership
///
/// `TreasuryError` is intentionally defined here in `crates/multisig` — **not**
/// in `contracts/treasury` — because `crates/multisig` is the canonical shared
/// error authority for all treasury operations. The multisig crate contains the
/// quorum primitives (`record_approval`, `require_authorized_signer`, etc.) that
/// every treasury entrypoint depends on, and centralising the error type here
/// ensures those primitives can raise typed errors without a circular dependency
/// on the full treasury contract crate.
///
/// `contracts/treasury` re-exports `TreasuryError` via `pub use` so external
/// consumers can import it from either path:
/// ```rust,ignore
/// // from the multisig crate (canonical source):
/// use comebackhere_multisig::TreasuryError;
/// // or from the treasury contract crate (re-export):
/// use comebackhere_treasury::TreasuryError;
/// ```
///
/// # Stability
///
/// Variants are append-only and must never be renumbered, as discriminants are
/// stored on-chain and matched by off-chain systems; see
/// `scripts/check-enum-ordering.sh`.
#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum TreasuryError {
    AlreadyInitialized = 1,
    ZeroThreshold = 2,
    SettlementNotFound = 3,
    AlreadyExecuted = 4,
    ThresholdNotMet = 5,
    ThresholdNotConfigured = 6,
    InvalidAmount = 7,
    ContractPaused = 8,
    Unauthorized = 9,
    UnauthorizedSigner = 10,
    InvalidTokenContract = 11,
    TokenNotAllowed = 12,
    RotationNotFound = 13,
    RotationAlreadyExecuted = 14,
    SettlementOnHold = 15,
    DisputeNotExpired = 16,
    AlreadyOnHold = 17,
    ThresholdUnreachable = 18,
    ComplianceCheckFailed = 19,
    // Appended (not renumbered) to keep discriminants stable for existing
    // on-chain state; see scripts/check-enum-ordering.sh (#74).
    ArithmeticOverflow = 20,
    DisputeNotFound = 21,
    DisputeAlreadyResolved = 22,
    ResolutionDirectionMismatch = 23,
    BatchTooLarge = 24,
    WeightOverflow = 25,
    SettlementNotCancellable = 26,
    TtlNotElapsed = 27,
    AllowlistFull = 28,
    NotOnHold = 29,
    DestinationNotAllowed = 30,
    InsufficientBalance = 31,
    NotPaused = 32,
    RotationProposalCooldown = 33,
    // Settlement-workflow precondition: the workflow contract must be registered
    // as a treasury signer (see settlement-workflow #370). Without this the nested
    // `execute_settlement` would fail with the generic `UnauthorizedSigner`, which
    // gives a first-time deployer no hint that the fix is a `set_signer` call for
    // the workflow's own address.
    WorkflowNotRegisteredSigner = 34,
    // Per-window withdrawal limit was exceeded; see `set_withdrawal_limit` and
    // `enforce_withdrawal_limit` in `deposits.rs` (#455).
    WithdrawalLimitExceeded = 35,
    // Appended for `resolve_dispute_split` (#456): the provided claimant basis-points
    // ratio exceeds BPS_DENOMINATOR (10_000), making a valid split impossible.
    InvalidSplitRatio = 36,
    // Appended for `force_cancel_settlement`: the target settlement is already in a
    // terminal state (Executed, Cancelled, Expired) and cannot be force-cancelled.
    ForceCancelNotAllowed = 37,
    // Appended for #447: a timelocked signer/threshold change cannot be executed
    // before its minimum delay has elapsed.
    SignerChangeTooEarly = 38,
    // Appended for #447: no pending signer/threshold change exists with the given id.
    SignerChangeNotFound = 39,
    // Appended for #447: the referenced signer/threshold change has already been
    // executed or cancelled and cannot be acted on again.
    SignerChangeAlreadyFinalised = 40,
    // Appended for #590: execute_settlement was called after the proposer-set
    // execution deadline has passed.
    ExecutionDeadlineExceeded = 41,
    // 42-47 were each merged by parallel PRs that claimed an already-taken
    // discriminant (38 or 41); main never compiled with them in place, so they
    // are appended here in merge order rather than at their original numbers.
    // Appended for `remove_signer` (#563): removing the signer would reduce total
    // weight below the current threshold, breaking quorum.
    QuorumBreak = 42,
    // Appended for #567: `remove_allowed_token` called while a `Pending`
    // settlement still uses the token.
    TokenHasPendingSettlements = 43,
    // Appended for #577: `revoke_approval` by a signer who has not approved.
    ApprovalNotFound = 44,
    // Appended for #572: a signer voted twice on the same dispute resolution.
    DuplicateVote = 45,
    // Appended for #621: `accept_admin` called with no pending nomination.
    NoPendingAdmin = 46,
    // Appended for signer labels: label exceeds the maximum length.
    LabelTooLong = 47,
    // Appended for #732: a proposed timelock delay falls outside the admin-
    // configurable [MIN_TIMELOCK_DELAY_SECS, MAX_TIMELOCK_DELAY_SECS] bounds.
    InvalidTimelockDelay = 48,
    // Appended for #747: a deposit reference id was reused within its TTL window.
    DuplicateReferenceId = 49,
    // Appended for #742: `remove_allowed_token` called while depositors still hold
    // balances in that token.
    //
    // NOTE: Soroban caps a `#[contracterror]` enum at 50 cases, so this is the last
    // free slot. New failure modes must reuse an existing variant (as #739, #741 and
    // #744 do with `InvalidAmount`, `NoPendingAdmin` and `LabelTooLong`) or move to a
    // second error type.
    TokenHasBalance = 50,
}

// Issue #48: reason codes attached to a held settlement; None means not on hold
/// Reason codes attached to a settlement that is currently on hold.
///
/// Attached to a `Settlement` when `hold_settlement` is called. `None` is the
/// default and means the settlement is not on hold. Other variants express the
/// semantic reason for the hold so downstream systems (compliance dashboards,
/// support tooling) can route the case appropriately.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SettlementHoldReason {
    None,
    ComplianceReview,
    FraudCheck,
    KycPending,
    AdminHold,
}

/// Lifecycle state of a treasury settlement proposal.
///
/// Transitions: `Pending` → `Executed` (threshold met), `Pending` →
/// `PartiallySettled` / `PartiallyExecuted` (partial flow), `Pending` →
/// `OnHold` (held by admin), `Pending` → `Cancelled` (admin cancel or force-
/// cancel), `Pending` → `Expired` (TTL elapsed without execution).
/// Terminal states are `Executed`, `Cancelled`, and `Expired`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SettlementStatus {
    Pending,
    Executed,
    PartiallySettled,
    PartiallyExecuted,
    OnHold,
    Cancelled,
    Expired,
}

/// Lifecycle state of a raised dispute on a treasury settlement.
///
/// A dispute starts in `Raised` and transitions to one of the three resolved
/// states (`ResolvedClaimant`, `ResolvedCounterparty`, `ResolvedSplit`) once
/// enough resolution approvals have accumulated, or to `Expired` if the
/// `dispute_expires_at` timestamp has passed without a resolution.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DisputeStatus {
    Raised,
    ResolvedClaimant,
    ResolvedCounterparty,
    Expired,
    /// The disputed amount was split between claimant and counterparty; see
    /// `Dispute::claimant_share_bps` for the ratio and `resolve_dispute_split` (#456).
    ResolvedSplit,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Settlement {
    pub id: u64,
    pub merchant_address: Address,
    pub amount: i128,
    pub approvals: Vec<Address>,
    pub approval_weight: u32,
    pub status: SettlementStatus,
    pub hold_reason: SettlementHoldReason,
    pub proposed_at: u64,
    /// Optional hard business deadline: if non-zero, `execute_settlement` must
    /// reject calls after this timestamp even when approvals are complete.
    /// Set by the proposer at proposal time; `0` means no deadline (default).
    pub execution_deadline: u64,
    /// The intended token for this settlement, captured at proposal time.
    /// `MaybeAddress::None` means no specific token was specified at proposal time.
    pub token: MaybeAddress,
}

impl Settlement {
    /// Returns the remaining (unemitted/unexecuted) amount after partial
    /// execution. (#1128)
    ///
    /// Computes `self.amount - executed_amount` using checked arithmetic so an
    /// `executed_amount` that exceeds `self.amount` returns `None` rather than
    /// panicking or wrapping.
    ///
    /// # Returns
    /// - `Some(remaining)` where `remaining >= 0` when
    ///   `executed_amount <= self.amount`.
    /// - `None` when `executed_amount > self.amount` (would underflow) or when
    ///   the subtraction overflows (not possible with `i128`, but guarded for
    ///   correctness).
    pub fn remaining_amount(&self, executed_amount: i128) -> Option<i128> {
        self.amount.checked_sub(executed_amount).filter(|&r| r >= 0)
    }
}


    pub id: u64,
    pub settlement_id: u64,
    pub claimant: Address,
    pub counterparty: Address,
    pub amount: i128,
    pub status: DisputeStatus,
    pub resolution_approvals: Vec<Address>,
    pub resolution_weight: u32,
    pub resolution_for_claimant: bool,
    pub dispute_expires_at: u64,
    /// Claimant's share of `amount` in basis points (0..=10_000), set when `status` is
    /// `ResolvedSplit`; meaningless (always 0) for every other status. See #456.
    pub claimant_share_bps: u32,
    /// Optional 32-byte hash of an off-chain evidence bundle (screenshots, messages,
    /// delivery proof) supporting the dispute (#574). `None` when the claimant supplied
    /// none. Purely a verifiable pointer for signers/audits — never itself verified
    /// on-chain.
    pub evidence_hash: Option<BytesN<32>>,
    /// Optional bounded rationale recorded when the dispute is resolved (#744).
    pub resolution_memo: Option<String>,
}

/// Lifecycle state of a signer-rotation proposal.
///
/// A rotation starts `Pending` when proposed, transitions to `Executed` when
/// cumulative approval weight meets the threshold, or to `Cancelled` when an
/// admin explicitly cancels it. Both `Executed` and `Cancelled` are terminal.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RotationStatus {
    Pending,
    Executed,
    Cancelled,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SignerRotationProposal {
    pub id: u64,
    pub old_signer: Address,
    pub new_signer: Address,
    pub approvals: Vec<Address>,
    pub approval_weight: u32,
    pub status: RotationStatus,
    /// `old_signer`'s approval weight captured at the moment this rotation was
    /// *proposed*, not re-read at execution time. This is the weight that gets
    /// assigned to `new_signer` when the rotation executes.
    ///
    /// Without this snapshot, a separate `set_signer`/`remove_signer` call that
    /// lands between the proposal and its execution would change what weight
    /// `new_signer` ends up with — a time-of-check-to-time-of-use gap where the
    /// outcome of the rotation depends on unrelated transactions racing it.
    /// Pinning the weight at proposal time makes the rotation's effect fully
    /// determined by its own proposal, independent of what else happens to
    /// `old_signer` in the meantime.
    pub captured_old_weight: u32,
}

/// The kind of admin signer/threshold change captured in a `SignerChangeProposal`.
/// Each variant carries the parameters required to execute that specific change once
/// the timelock delay has elapsed.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SignerChangeKind {
    /// Set (or update) a signer's approval weight.  Weight `0` deactivates the signer.
    SetSigner(Address, u32),
    /// Remove a signer from the active registry.
    RemoveSigner(Address),
    /// Change the multisig approval threshold.
    UpdateThreshold(u32),
    /// Change the signer/threshold-change timelock delay itself (#732), in seconds.
    /// Must fall within [MIN_TIMELOCK_DELAY_SECS, MAX_TIMELOCK_DELAY_SECS]; enforced
    /// again at execution time so the bound cannot be bypassed even if it changes
    /// between proposal and execution.
    UpdateTimelockDelay(u64),
}

/// Lifecycle state of a `SignerChangeProposal`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SignerChangeStatus {
    /// Queued but the delay has not yet elapsed; cannot be executed yet.
    Pending,
    /// The change has been applied; no further state transitions are possible.
    Executed,
    /// An admin cancelled the change before it was executed; permanently terminal.
    Cancelled,
}

/// A timelocked admin signer/threshold-configuration change.
///
/// Proposed via `propose_signer_change` and executed via `execute_signer_change`
/// only after `SIGNER_CHANGE_TIMELOCK_SECS` has elapsed since `proposed_at`.
/// Any admin may cancel it via `cancel_signer_change` while it is still `Pending`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SignerChangeProposal {
    /// Monotonically-increasing unique identifier.
    pub id: u64,
    /// What signer-configuration change will be applied on execution.
    pub kind: SignerChangeKind,
    /// Ledger timestamp at which the proposal was created.
    pub proposed_at: u64,
    /// Earliest ledger timestamp at which `execute_signer_change` may succeed.
    pub executable_at: u64,
    /// Current lifecycle state.
    pub status: SignerChangeStatus,
}

/// Expiry metadata for an approval collected toward a multisig action.
///
/// `expires_at == 0` means the approval does not expire. Otherwise callers should
/// compare the value with `Env::ledger().timestamp()` before counting the signer
/// weight toward quorum.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApprovalExpiry {
    pub signer: Address,
    pub approved_at: u64,
    pub expires_at: u64,
}

/// Nullable `Address` wrapper compatible with `#[contracttype]`.
///
/// `Option<Address>` is not supported by the Soroban contract-type macro, so
/// this enum serves as a manual `Option` for address fields. `None` signals
/// absence; `Some(addr)` wraps a concrete address.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MaybeAddress {
    None,
    Some(Address),
}

/// Storage keys for all treasury contract state.
///
/// Used as keys for Soroban instance and persistent storage. Variants must not
/// be reordered or removed once deployed; new variants should be appended at
/// the end so that existing on-chain data (keyed by XDR-encoded discriminants)
/// continues to decode correctly.
#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Admin,
    Threshold,
    SettlementCount,
    Settlement(u64),
    Signer(Address),
    Paused,
    DisputeCount,
    Dispute(u64),
    /// Deposit balance for (holder, token_contract), segregated per token so
    /// concurrently-allowlisted tokens never share an accounting bucket (#448).
    Balance(Address, Address),
    TokenAllowlist,
    RotationCount,
    SignerRotation(u64),
    MerchantPayoutAddress(Address),
    SignerList,
    WithdrawalAllowlist,
    LastRotationProposal(Address),
    PartialApprovedTotal(u64),
    /// Bounded per-merchant index of settlement IDs, newest last (#727).
    MerchantSettlements(Address),
    /// Admin-configured max amount withdrawable per rolling window; `0` means uncapped (#455).
    WithdrawalLimitPerWindow,
    /// Window length (seconds) paired with `WithdrawalLimitPerWindow`.
    WithdrawalWindowSecs,
    /// Start timestamp of the current withdrawal window for a given tracked address.
    WithdrawalWindowStart(Address),
    /// Amount withdrawn so far within the current window for a given tracked address.
    WithdrawnInWindow(Address),
    /// Monotonically-increasing counter for `SignerChangeProposal` identifiers (#447).
    SignerChangeCount,
    /// Persistent storage for a timelocked signer/threshold-change proposal (#447).
    SignerChange(u64),
    /// Cumulative executed amount across all `partially_execute_settlement` calls for a
    /// given settlement id (#578). Used to guard against overflow when accumulating
    /// partial execution amounts over multiple calls.
    PartialExecutedTotal(u64),
    /// Bounded history of merchant payout address changes for audit purposes (#579).
    /// Stores a `Vec<(Address, u64)>` of `(new_address, timestamp)` pairs, capped at
    /// `MAX_PAYOUT_HISTORY` entries (oldest entries are dropped when the cap is reached).
    PayoutAddressHistory(Address),
    /// Optional UNIX timestamp after which a settlement hold automatically lapses (#592).
    /// Stored separately from `Settlement` to avoid breaking the ABI snapshot.
    /// Absent means the hold has no expiry.
    HoldExpiry(u64),
    /// Pending two-step admin handover: `(new_admin, expires_at)` (#741).
    PendingAdmin,
    /// Aggregate of all depositor balances held in a token (#742).
    TokenTotal(Address),
    /// Marker for a deposit reference id seen within its TTL window (#747).
    DepositRef(Bytes),
    /// Ledger timestamp of a signer's most recent approval (#587).
    SignerLastActive(Address),
    /// Compact index of settlement ids currently in `Pending` status (#572), kept in
    /// sync on every settlement write so `get_pending_settlements` and friends cost
    /// proportional to the pending set rather than total settlement history.
    PendingSettlementIndex,
    /// Optional pinned compliance contract instance (#571), consulted by
    /// `propose_settlement` when set. Unset means proposals are not gated on compliance.
    ComplianceId,
    /// Admin-configurable settlement proposal expiry window in seconds (#562).
    SettlementExpirySecs,
    /// Optional human-readable label for a signer (#568), e.g. "ops-hot-key".
    /// Purely informational — never consulted for authorisation decisions.
    SignerLabel(Address),
    /// Bounded list of dispute ids raised against a given settlement id (#729),
    /// kept in sync by `raise_dispute` so `get_disputes_by_settlement` costs
    /// proportional to the disputes on that settlement rather than total dispute history.
    SettlementDisputes(u64),
    /// Admin-configurable signer/threshold-change timelock delay in seconds (#732).
    /// Absent means the hard-coded default (`SIGNER_CHANGE_TIMELOCK_SECS`) applies.
    TimelockDelaySecs,
    /// Granular role assignment per account (persistent storage, #969).
    Role(Address),
    /// Ledger timestamp at which the contract was paused (#1175).
    PausedAt,
    /// Short reason symbol recorded alongside a `pause_with_reason` call (#1175).
    PauseReason,
    /// Current storage/ABI schema version (#1168). Bumped on backwards-incompatible
    /// `DataKey` layout or entrypoint ABI changes.
    SchemaVersion,
}

/// Returns the approval weight assigned to `signer`, or `0` if not registered.
///
/// # Examples
///
/// ```rust,no_run
/// use soroban_sdk::{Address, Env};
/// use multisig::signer_weight;
///
/// // In a contract or test context where `env` and `signer` are available:
/// # let env: Env = unimplemented!();
/// # let signer: Address = unimplemented!();
/// let weight = signer_weight(&env, &signer);
/// if weight == 0 {
///     // signer is not registered; treat as unauthorized
/// } else {
///     // signer has `weight` votes toward threshold
/// }
/// ```
pub fn signer_weight(env: &Env, signer: &Address) -> u32 {
    env.storage()
        .instance()
        .get(&DataKey::Signer(signer.clone()))
        .unwrap_or(0)
}

/// Requires `signer` to authenticate and have a non-zero weight in the signer registry.
/// Panics: `UnauthorizedSigner`.
///
/// # Examples
///
/// ```rust,no_run
/// use soroban_sdk::{Address, Env, Vec};
/// use multisig::{require_authorized_signer, record_approval, meets_threshold};
///
/// // Typical usage inside a contract approval handler:
/// # let env: Env = unimplemented!();
/// # let signer: Address = unimplemented!();
/// # let mut approvals: Vec<Address> = unimplemented!();
/// # let mut weight: u32 = 0;
/// # let threshold: u32 = 2;
/// // 1. Authenticate and assert the signer is registered.
/// require_authorized_signer(&env, &signer);
///
/// // 2. Record the approval and accumulate weight.
/// record_approval(&env, &mut approvals, &mut weight, &signer);
///
/// // 3. Check whether quorum is now satisfied.
/// if meets_threshold(weight, threshold) {
///     // execute the guarded action
/// }
/// ```
pub fn require_authorized_signer(env: &Env, signer: &Address) {
    signer.require_auth();
    if signer_weight(env, signer) == 0 {
        soroban_sdk::panic_with_error!(env, TreasuryError::UnauthorizedSigner);
    }
}

/// Adds `signer`'s weight to `weight` and appends `signer` to `approvals`, unless `signer` has
/// already approved (in which case this is a no-op). Captures the dedup-then-accumulate pattern
/// used for settlement, dispute, and rotation approvals. Also records the current ledger timestamp
/// as the signer's last-active time under `DataKey::SignerLastActive(signer)` (#587).
///
/// # Examples
///
/// ```rust,no_run
/// use soroban_sdk::{Address, Env, Vec};
/// use multisig::{record_approval, meets_threshold};
///
/// // Accumulate approvals from multiple signers toward a threshold of 3.
/// # let env: Env = unimplemented!();
/// # let signer_a: Address = unimplemented!();
/// # let signer_b: Address = unimplemented!();
/// # let mut approvals: Vec<Address> = unimplemented!();
/// # let mut weight: u32 = 0;
/// # let threshold: u32 = 3;
/// record_approval(&env, &mut approvals, &mut weight, &signer_a);
/// record_approval(&env, &mut approvals, &mut weight, &signer_b);
///
/// // Duplicate call from signer_a is a no-op — weight stays the same.
/// record_approval(&env, &mut approvals, &mut weight, &signer_a);
///
/// if meets_threshold(weight, threshold) {
///     // quorum reached — proceed with execution
/// }
/// ```
pub fn record_approval(
    env: &Env,
    approvals: &mut Vec<Address>,
    weight: &mut u32,
    signer: &Address,
) {
    if !approvals.contains(signer) {
        *weight = weight
            .checked_add(signer_weight(env, signer))
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, TreasuryError::WeightOverflow));
        approvals.push_back(signer.clone());
    }
    // Always update last-active timestamp, even for duplicate calls, so the
    // timestamp reflects the most recent approval attempt by this signer.
    let now = env.ledger().timestamp();
    env.storage()
        .instance()
        .set(&DataKey::SignerLastActive(signer.clone()), &now);
}

/// Withdraws `signer`'s approval: removes `signer` from `approvals` and subtracts their weight
/// from `weight`. The inverse of [`record_approval`]. Returns `false` (leaving both untouched)
/// if `signer` has not approved.
///
/// The weight subtracted is `signer`'s *current* weight, mirroring how [`record_approval`] adds
/// the weight in force at approval time. The subtraction saturates at zero, so if a signer's
/// weight was raised after they approved the total can never underflow; it can only end up
/// lower (execution stays blocked) rather than higher.
///
/// # Examples
///
/// ```rust,no_run
/// use soroban_sdk::{Address, Env, Vec};
/// use multisig::{record_approval, revoke_approval};
///
/// # let env: Env = unimplemented!();
/// # let signer: Address = unimplemented!();
/// # let mut approvals: Vec<Address> = unimplemented!();
/// # let mut weight: u32 = 0;
/// record_approval(&env, &mut approvals, &mut weight, &signer);
/// // Changed their mind before execution: take the approval back.
/// assert!(revoke_approval(&env, &mut approvals, &mut weight, &signer));
/// // Revoking again is a no-op.
/// assert!(!revoke_approval(&env, &mut approvals, &mut weight, &signer));
/// ```
pub fn revoke_approval(
    env: &Env,
    approvals: &mut Vec<Address>,
    weight: &mut u32,
    signer: &Address,
) -> bool {
    match approvals.first_index_of(signer) {
        Some(index) => {
            approvals.remove(index);
            *weight = weight.saturating_sub(signer_weight(env, signer));
            true
        }
        None => false,
    }
}

/// Builds expiry metadata for a newly collected approval.
pub fn approval_expiry(env: &Env, signer: &Address, ttl_seconds: u64) -> ApprovalExpiry {
    let approved_at = env.ledger().timestamp();
    let expires_at = if ttl_seconds == 0 {
        0
    } else {
        approved_at.checked_add(ttl_seconds).unwrap_or_else(|| {
            soroban_sdk::panic_with_error!(env, TreasuryError::ArithmeticOverflow)
        })
    };
    ApprovalExpiry {
        signer: signer.clone(),
        approved_at,
        expires_at,
    }
}

/// Returns whether approval metadata is still countable at the current ledger time.
pub fn approval_is_active(env: &Env, approval: &ApprovalExpiry) -> bool {
    approval.expires_at == 0 || env.ledger().timestamp() <= approval.expires_at
}

/// Returns whether `weight` satisfies simple weighted-threshold quorum, i.e. `weight >= threshold`.
///
/// # Examples
///
/// ```rust
/// use multisig::meets_threshold;
///
/// // Exact threshold: quorum reached.
/// assert!(meets_threshold(3, 3));
///
/// // Above threshold: quorum reached.
/// assert!(meets_threshold(5, 3));
///
/// // Below threshold: quorum not reached.
/// assert!(!meets_threshold(2, 3));
///
/// // Zero threshold is trivially satisfied by any weight.
/// assert!(meets_threshold(0, 0));
/// ```
pub fn meets_threshold(weight: u32, threshold: u32) -> bool {
    weight >= threshold
}

// Unit tests for the multisig crate's shared logic (#623).
//
// `signer_weight`, `require_authorized_signer`, `record_approval` and
// `meets_threshold` are the quorum primitives every treasury entrypoint leans
// on. Until now they were only reachable indirectly through the treasury
// contract's integration tests, so a failure pointed at "treasury" rather than at
// the crate that actually broke, and every edge case had to be re-derived as a
// full contract deployment to pin down.
//
// Two things are worth calling out:
//
// * Deliberately gated on `#[cfg(test)]` only — NOT on `feature = "testutils"`.
//   Nothing in the workspace enables `multisig/testutils`, and a crate's own
//   feature cannot be switched on for its own unit tests without a non-default
//   `cargo test --features ...` command, so a feature gate here meant the tests
//   silently did not run at all. `soroban-sdk/testutils` comes in through the
//   dev-dependency in Cargo.toml instead, which affects test builds only and
//   leaves wasm32 release builds untouched.
//
// * The functions under test are instance-storage readers, and
//   `soroban-sdk` refuses instance-storage access outside a contract frame
//   ("this function is not accessible outside of a contract"). They are
//   therefore driven through `MultisigHarness`, a throwaway `#[contract]` defined
//   below that does nothing but forward to the real functions. That also means
//   each call goes through a real contract invocation, so `require_auth` is
//   recorded the same way it is in production and `env.auths()` can be inspected.
#[cfg(test)]
mod tests {
    use super::*;
    use soroban_sdk::testutils::Address as _;
    use soroban_sdk::testutils::Ledger as _;
    use soroban_sdk::{contract, contractimpl, Env};

    /// Test-only pass-through contract. Every entrypoint forwards to the
    /// function under test, so the assertions below exercise the real
    /// implementation rather than a copy of it.
    #[contract]
    struct MultisigHarness;

    #[contractimpl]
    impl MultisigHarness {
        /// Mirrors the write `Treasury::set_signer` performs. The crate under
        /// test exposes no setter — signers are managed by the treasury contract
        /// — so these two entrypoints stand in for it.
        pub fn set_signer_weight(env: Env, signer: Address, weight: u32) {
            env.storage()
                .instance()
                .set(&DataKey::Signer(signer.clone()), &weight);
        }

        /// Mirrors the delete `Treasury::remove_signer` performs: the entry is
        /// removed outright rather than zeroed.
        pub fn remove_signer_weight(env: Env, signer: Address) {
            env.storage()
                .instance()
                .remove(&DataKey::Signer(signer.clone()));
        }

        pub fn signer_weight(env: Env, signer: Address) -> u32 {
            crate::signer_weight(&env, &signer)
        }

        pub fn require_authorized_signer(env: Env, signer: Address) {
            crate::require_authorized_signer(&env, &signer);
        }

        /// `record_approval` takes `&mut` accumulators, which contract
        /// entrypoints cannot express, so they are passed and returned by value.
        pub fn record_approval(
            env: Env,
            approvals: Vec<Address>,
            weight: u32,
            signer: Address,
        ) -> (Vec<Address>, u32) {
            let mut approvals = approvals;
            let mut weight = weight;
            crate::record_approval(&env, &mut approvals, &mut weight, &signer);
            (approvals, weight)
        }

        pub fn meets_threshold(weight: u32, threshold: u32) -> bool {
            crate::meets_threshold(weight, threshold)
        }

        /// Forwards to `crate::approval_expiry`, returning the built metadata so
        /// tests can inspect `approved_at`, `expires_at`, and `signer`.
        pub fn approval_expiry(env: Env, signer: Address, ttl_seconds: u64) -> ApprovalExpiry {
            crate::approval_expiry(&env, &signer, ttl_seconds)
        }

        /// Forwards to `crate::approval_is_active`.
        pub fn approval_is_active(env: Env, approval: ApprovalExpiry) -> bool {
            crate::approval_is_active(&env, &approval)
        }
    }

    /// Sets up an env with the harness registered. Signer weights are written via
    /// the harness so they live in the same contract instance the helpers read.
    fn setup() -> (Env, MultisigHarnessClient<'static>) {
        let env = Env::default();
        env.mock_all_auths();
        let id = env.register(MultisigHarness, ());
        let client = MultisigHarnessClient::new(&env, &id);
        (env, client)
    }

    /// Asserts `approvals` holds exactly `expected`, in order.
    ///
    /// Takes a slice rather than returning a collection because this crate is
    /// `#![no_std]`: there is no `vec!` macro or `std::vec::Vec` in scope, and
    /// the test module deliberately avoids needing an `extern crate std`.
    fn assert_approvals(approvals: &Vec<Address>, expected: &[Address]) {
        assert_eq!(
            approvals.len(),
            expected.len() as u32,
            "unexpected number of recorded approvals"
        );
        for (i, addr) in expected.iter().enumerate() {
            assert_eq!(
                approvals.get(i as u32).unwrap(),
                *addr,
                "approval at position {i} is the wrong address"
            );
        }
    }

    // ---------------------------------------------------------------------
    // Settlement::remaining_amount (#1128)
    // ---------------------------------------------------------------------

    /// Zero executed amount: the full settlement amount remains.
    #[test]
    fn remaining_amount_zero_executed_returns_full_amount() {
        let (env, _client) = setup();
        let settlement = Settlement {
            id: 1,
            merchant_address: Address::generate(&env),
            amount: 1_000,
            approvals: Vec::new(&env),
            approval_weight: 0,
            status: SettlementStatus::Pending,
            hold_reason: SettlementHoldReason::None,
            proposed_at: 0,
            execution_deadline: 0,
            token: MaybeAddress::None,
        };
        assert_eq!(settlement.remaining_amount(0), Some(1_000));
    }

    /// Partial execution: remaining equals `amount - executed_amount`.
    #[test]
    fn remaining_amount_partial_execution_returns_difference() {
        let (env, _client) = setup();
        let settlement = Settlement {
            id: 2,
            merchant_address: Address::generate(&env),
            amount: 1_000,
            approvals: Vec::new(&env),
            approval_weight: 0,
            status: SettlementStatus::PartiallyExecuted,
            hold_reason: SettlementHoldReason::None,
            proposed_at: 0,
            execution_deadline: 0,
            token: MaybeAddress::None,
        };
        assert_eq!(settlement.remaining_amount(400), Some(600));
    }

    /// Full execution: remaining is exactly zero.
    #[test]
    fn remaining_amount_full_execution_returns_zero() {
        let (env, _client) = setup();
        let settlement = Settlement {
            id: 3,
            merchant_address: Address::generate(&env),
            amount: 500,
            approvals: Vec::new(&env),
            approval_weight: 0,
            status: SettlementStatus::Executed,
            hold_reason: SettlementHoldReason::None,
            proposed_at: 0,
            execution_deadline: 0,
            token: MaybeAddress::None,
        };
        assert_eq!(settlement.remaining_amount(500), Some(0));
    }

    /// Executed amount exceeds settlement amount: returns `None` (no underflow).
    #[test]
    fn remaining_amount_over_execution_returns_none() {
        let (env, _client) = setup();
        let settlement = Settlement {
            id: 4,
            merchant_address: Address::generate(&env),
            amount: 100,
            approvals: Vec::new(&env),
            approval_weight: 0,
            status: SettlementStatus::Pending,
            hold_reason: SettlementHoldReason::None,
            proposed_at: 0,
            execution_deadline: 0,
            token: MaybeAddress::None,
        };
        assert_eq!(settlement.remaining_amount(101), None);
        assert_eq!(settlement.remaining_amount(i128::MAX), None);
    }

    /// signer_weight tests follow.
    // ---------------------------------------------------------------------
    // signer_weight
    // ---------------------------------------------------------------------

    /// Tests the `.unwrap_or(0)` contract in `signer_weight`: an address that was
    /// never passed to any `set_signer` call (i.e. has no entry under
    /// `DataKey::Signer(addr)` in instance storage) returns `0` and does not panic.
    #[test]
    fn signer_weight_returns_zero_for_never_registered_address() {
        let (_env, client) = setup();
        let never_registered = Address::generate(&_env);
        let weight = client.signer_weight(&never_registered);
        assert_eq!(weight, 0);
    }

    /// A registered signer's weight is read back verbatim — the value written by
    /// `set_signer` is exactly what quorum accounting sees.
    #[test]
    fn signer_weight_returns_the_registered_weight() {
        let (_env, client) = setup();
        let signer = Address::generate(&_env);
        client.set_signer_weight(&signer, &7);
        assert_eq!(client.signer_weight(&signer), 7);
    }

    /// Weights are per-address, not global: registering one signer must not
    /// change what any other address reads.
    #[test]
    fn signer_weight_is_independent_per_address() {
        let (_env, client) = setup();
        let alice = Address::generate(&_env);
        let bob = Address::generate(&_env);
        client.set_signer_weight(&alice, &3);
        client.set_signer_weight(&bob, &11);

        assert_eq!(client.signer_weight(&alice), 3);
        assert_eq!(client.signer_weight(&bob), 11);
    }

    /// Re-registering a signer with a new weight takes effect immediately. This
    /// is the `set_signer` upsert path, not the rotation path.
    #[test]
    fn signer_weight_reflects_the_latest_registration() {
        let (_env, client) = setup();
        let signer = Address::generate(&_env);
        client.set_signer_weight(&signer, &5);
        assert_eq!(client.signer_weight(&signer), 5);

        client.set_signer_weight(&signer, &9);
        assert_eq!(client.signer_weight(&signer), 9);

        client.set_signer_weight(&signer, &1);
        assert_eq!(client.signer_weight(&signer), 1);
    }

    /// A signer whose entry was deleted (`remove_signer`) reads back as `0`,
    /// which is what makes `require_authorized_signer` reject it. Deletion and an
    /// explicit zero weight are different writes but must be indistinguishable to
    /// callers.
    #[test]
    fn signer_weight_returns_zero_after_removal() {
        let (_env, client) = setup();
        let signer = Address::generate(&_env);
        client.set_signer_weight(&signer, &4);
        assert_eq!(client.signer_weight(&signer), 4);

        client.remove_signer_weight(&signer);
        assert_eq!(client.signer_weight(&signer), 0);
    }

    /// A signer explicitly deactivated by `set_signer(_, 0)` reads back as `0`,
    /// matching the removed-signer case above.
    #[test]
    fn signer_weight_returns_zero_for_zero_weight_signer() {
        let (_env, client) = setup();
        let signer = Address::generate(&_env);
        client.set_signer_weight(&signer, &0);
        assert_eq!(client.signer_weight(&signer), 0);
    }

    /// The largest representable weight round-trips rather than saturating or
    /// wrapping.
    #[test]
    fn signer_weight_supports_u32_max() {
        let (_env, client) = setup();
        let signer = Address::generate(&_env);
        client.set_signer_weight(&signer, &u32::MAX);
        assert_eq!(client.signer_weight(&signer), u32::MAX);
    }

    // ---------------------------------------------------------------------
    // meets_threshold
    // ---------------------------------------------------------------------

    /// Core `>=` semantics: exact match, above, and below.
    #[test]
    fn meets_threshold_compares_weight_against_threshold() {
        let (_env, client) = setup();
        assert!(client.meets_threshold(&3, &3), "exact must be satisfied");
        assert!(client.meets_threshold(&4, &3), "above must be satisfied");
        assert!(
            !client.meets_threshold(&2, &3),
            "below must not be satisfied"
        );
    }

    /// One short of the threshold is not enough — the off-by-one that would let a
    /// settlement execute a vote early.
    #[test]
    fn meets_threshold_is_false_one_below() {
        let (_env, client) = setup();
        assert!(!client.meets_threshold(&2, &3));
        assert!(client.meets_threshold(&3, &3));
    }

    /// A zero threshold is trivially satisfied, including by zero weight. This is
    /// why `Treasury::initialize` rejects a zero threshold with `ZeroThreshold`
    /// rather than relying on quorum logic to catch it.
    #[test]
    fn meets_threshold_with_zero_threshold_is_always_satisfied() {
        let (_env, client) = setup();
        assert!(client.meets_threshold(&0, &0));
        assert!(client.meets_threshold(&1, &0));
        assert!(client.meets_threshold(&u32::MAX, &0));
    }

    /// Zero weight never satisfies a non-zero threshold, so a zero-weight signer
    /// can never be the deciding vote.
    #[test]
    fn meets_threshold_with_zero_weight_and_nonzero_threshold_is_false() {
        let (_env, client) = setup();
        assert!(!client.meets_threshold(&0, &1));
        assert!(!client.meets_threshold(&0, &u32::MAX));
    }

    /// Boundary sweep across the whole `u32` range: the only pair that must
    /// return `false` is `weight < threshold`.
    #[test]
    fn meets_threshold_boundaries() {
        let (_env, client) = setup();
        assert!(client.meets_threshold(&1, &1));
        assert!(client.meets_threshold(&u32::MAX, &u32::MAX));
        assert!(client.meets_threshold(&u32::MAX, &(u32::MAX - 1)));
        assert!(!client.meets_threshold(&(u32::MAX - 1), &u32::MAX));
        assert!(!client.meets_threshold(&0, &u32::MAX));
    }

    /// `meets_threshold` stays consistent when driven by the weight
    /// `record_approval` actually accumulates, not by hand-supplied literals.
    /// Pins the "threshold equal to total weight of all signers" case the issue
    /// calls out: every signer must approve, and only then is it satisfied.
    #[test]
    fn meets_threshold_at_exactly_total_registered_weight() {
        let (env, client) = setup();

        let alice = Address::generate(&env);
        let bob = Address::generate(&env);
        let carol = Address::generate(&env);
        client.set_signer_weight(&alice, &2);
        client.set_signer_weight(&bob, &3);
        client.set_signer_weight(&carol, &5);
        let total: u32 = 2 + 3 + 5;

        let approvals = Vec::new(&env);
        let weight: u32 = 0;

        let (a, w) = client.record_approval(&approvals, &weight, &alice);
        let (a, w) = client.record_approval(&a, &w, &bob);
        assert!(
            !client.meets_threshold(&w, &total),
            "5 of 10 is not a quorum"
        );

        let (_a, w) = client.record_approval(&a, &w, &carol);
        assert_eq!(w, total);
        assert!(
            client.meets_threshold(&w, &total),
            "the full set of signers must satisfy a threshold set to their total weight"
        );
        assert!(!client.meets_threshold(&w, &(total + 1)));
    }

    // ---------------------------------------------------------------------
    // record_approval
    // ---------------------------------------------------------------------

    /// Tests that `record_approval` correctly accumulates weight up to exactly
    /// `u32::MAX` without panicking. This pins the upper boundary of the happy
    /// path: the final `checked_add` that produces `u32::MAX` must succeed.
    #[test]
    fn record_approval_accumulates_to_u32_max() {
        let (env, client) = setup();
        let signer_a = Address::generate(&env);
        let signer_b = Address::generate(&env);

        // Register signer_a with weight u32::MAX - 1 and signer_b with weight 1,
        // so their combined weight exactly equals u32::MAX.
        client.set_signer_weight(&signer_a, &(u32::MAX - 1));
        client.set_signer_weight(&signer_b, &1);

        let approvals = Vec::new(&env);
        let (approvals, weight) = client.record_approval(&approvals, &0, &signer_a);
        assert_eq!(weight, u32::MAX - 1);

        // Adding signer_b's weight of 1 should bring the total to exactly u32::MAX —
        // checked_add must succeed here; u32::MAX is a valid, non-overflowing result.
        let (_approvals, weight) = client.record_approval(&approvals, &weight, &signer_b);
        assert_eq!(weight, u32::MAX);
    }

    /// `record_approval` fails with a typed `WeightOverflow` when accumulating
    /// signer weights would exceed `u32::MAX`.
    ///
    /// Boundary being tested: the `checked_add` in `record_approval` returns `None`
    /// when `u32::MAX + 1` would wrap, and the `.unwrap_or_else` branch fires
    /// `panic_with_error!(env, TreasuryError::WeightOverflow)`.
    #[test]
    fn record_approval_errors_on_weight_overflow() {
        let (env, client) = setup();
        let signer_a = Address::generate(&env);
        let signer_b = Address::generate(&env);
        let signer_c = Address::generate(&env);

        // signer_a holds u32::MAX - 1, signer_b holds 1 (sum = u32::MAX),
        // signer_c holds 1 (adding it would overflow past u32::MAX).
        client.set_signer_weight(&signer_a, &(u32::MAX - 1));
        client.set_signer_weight(&signer_b, &1);
        client.set_signer_weight(&signer_c, &1);

        let approvals = Vec::new(&env);
        // Bring accumulated weight up to u32::MAX (no error expected here).
        let (approvals, weight) = client.record_approval(&approvals, &0, &signer_a);
        let (_approvals, weight) = client.record_approval(&approvals, &weight, &signer_b);
        assert_eq!(weight, u32::MAX);

        // This call attempts u32::MAX + 1, which must fail rather than wrap.
        let err = client
            .try_record_approval(&Vec::new(&env), &weight, &signer_c)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, TreasuryError::WeightOverflow.into());
    }

    /// A first approval records both the weight and the address.
    #[test]
    fn record_approval_records_weight_and_address() {
        let (env, client) = setup();
        let signer = Address::generate(&env);
        client.set_signer_weight(&signer, &6);

        let approvals = Vec::new(&env);
        let (approvals, weight) = client.record_approval(&approvals, &0, &signer);

        assert_eq!(weight, 6);
        assert_approvals(&approvals, &[signer]);
    }

    /// A repeated approval from the same signer is a complete no-op: weight is not
    /// double-counted and the address is not appended twice. Without the
    /// `contains` guard a single signer could approve `n` times to reach any
    /// threshold, so this is the most security-relevant behaviour here.
    #[test]
    fn record_approval_deduplicates_repeat_approvals() {
        let (env, client) = setup();
        let signer = Address::generate(&env);
        client.set_signer_weight(&signer, &2);

        let approvals = Vec::new(&env);
        let mut approvals = approvals;
        let mut weight: u32 = 0;
        for _ in 0..5 {
            let (a, w) = client.record_approval(&approvals, &weight, &signer);
            approvals = a;
            weight = w;
        }

        assert_eq!(weight, 2, "repeat approvals must not accumulate weight");
        assert_eq!(
            approvals.len(),
            1,
            "repeat approvals must not append the address again"
        );
    }

    /// Deduplication is by address and applies regardless of position in the
    /// sequence, not just for consecutive calls.
    #[test]
    fn record_approval_deduplicates_non_adjacent_approvals() {
        let (env, client) = setup();
        let alice = Address::generate(&env);
        let bob = Address::generate(&env);
        client.set_signer_weight(&alice, &1);
        client.set_signer_weight(&bob, &1);

        let approvals = Vec::new(&env);
        let (approvals, weight) = client.record_approval(&approvals, &0, &alice);
        let (approvals, weight) = client.record_approval(&approvals, &weight, &bob);
        let (approvals, weight) = client.record_approval(&approvals, &weight, &alice);
        let (approvals, weight) = client.record_approval(&approvals, &weight, &alice);

        assert_eq!(weight, 2);
        assert_approvals(&approvals, &[alice, bob]);
    }

    /// A zero-weight signer is still appended to `approvals` and contributes `0`
    /// to the weight. It cannot help reach a threshold, but it is still recorded,
    /// and — critically — it can never be counted twice either.
    #[test]
    fn record_approval_handles_zero_weight_signers() {
        let (env, client) = setup();
        let zero_weight = Address::generate(&env);
        let real_signer = Address::generate(&env);
        client.set_signer_weight(&zero_weight, &0);
        client.set_signer_weight(&real_signer, &4);

        let approvals = Vec::new(&env);
        let (approvals, weight) = client.record_approval(&approvals, &0, &zero_weight);
        assert_eq!(weight, 0, "a zero-weight signer must add nothing");
        assert_approvals(&approvals, &[zero_weight.clone()]);

        let (approvals, weight) = client.record_approval(&approvals, &weight, &zero_weight);
        assert_eq!(weight, 0);
        assert_eq!(approvals.len(), 1);

        let (approvals, weight) = client.record_approval(&approvals, &weight, &real_signer);
        assert_eq!(weight, 4);
        assert_approvals(&approvals, &[zero_weight, real_signer]);
    }

    /// A signer that was never registered has weight `0` and is recorded the same
    /// way as an explicit zero-weight signer. `record_approval` is not an
    /// authorization check — `require_authorized_signer` is the gate. This test
    /// documents that the two are independent, so a future refactor does not fold
    /// one into the other by accident.
    #[test]
    fn record_approval_accepts_unregistered_signer_with_zero_weight() {
        let (env, client) = setup();
        let unregistered = Address::generate(&env);

        let approvals = Vec::new(&env);
        let (approvals, weight) = client.record_approval(&approvals, &0, &unregistered);

        assert_eq!(weight, 0);
        assert_approvals(&approvals, &[unregistered]);
    }

    /// A signer removed *after* approving keeps the weight it contributed: the
    /// approval snapshot is not recomputed. This matches treasury's documented
    /// behaviour that removing a signer does not retroactively invalidate in-flight
    /// approvals.
    #[test]
    fn record_approval_keeps_weight_of_a_signer_removed_after_approving() {
        let (env, client) = setup();
        let signer = Address::generate(&env);
        client.set_signer_weight(&signer, &5);

        let approvals = Vec::new(&env);
        let (approvals, weight) = client.record_approval(&approvals, &0, &signer);
        assert_eq!(weight, 5);

        client.remove_signer_weight(&signer);
        assert_eq!(client.signer_weight(&signer), 0);
        assert_eq!(weight, 5, "already-recorded approval weight is unchanged");
        assert_approvals(&approvals, &[signer]);
    }

    /// A signer re-weighted before approving contributes their *new* weight. This
    /// is the direct contrast with the removed-signer case above: removal reads back
    /// as zero, but a re-weight to a live value is read at approval time.
    #[test]
    fn record_approval_uses_current_weight_for_signers_not_yet_approving() {
        let (env, client) = setup();
        let approver = Address::generate(&env);
        let later = Address::generate(&env);
        client.set_signer_weight(&approver, &1);
        client.set_signer_weight(&later, &2);

        let approvals = Vec::new(&env);
        let (approvals, weight) = client.record_approval(&approvals, &0, &approver);
        assert_eq!(weight, 1);

        // Re-weight `later` before it approves; its contribution follows the new
        // value.
        client.set_signer_weight(&later, &8);
        let (_approvals, weight) = client.record_approval(&approvals, &weight, &later);
        assert_eq!(weight, 9);
    }

    /// Distinct signers accumulate in insertion order, and the total is the sum of
    /// their weights.
    #[test]
    fn record_approval_accumulates_distinct_signers_in_order() {
        let (env, client) = setup();
        let a = Address::generate(&env);
        let b = Address::generate(&env);
        let c = Address::generate(&env);
        client.set_signer_weight(&a, &10);
        client.set_signer_weight(&b, &20);
        client.set_signer_weight(&c, &30);

        let approvals = Vec::new(&env);
        let (approvals, weight) = client.record_approval(&approvals, &0, &a);
        let (approvals, weight) = client.record_approval(&approvals, &weight, &b);
        let (approvals, weight) = client.record_approval(&approvals, &weight, &c);

        assert_eq!(weight, 60);
        assert_approvals(&approvals, &[a, b, c]);
    }

    /// A pre-populated `approvals` vector is respected: an address already in it is
    /// not appended again and contributes no weight, so resuming a partially
    /// recorded approval round is safe.
    #[test]
    fn record_approval_respects_preexisting_approvals() {
        let (env, client) = setup();
        let a = Address::generate(&env);
        let b = Address::generate(&env);
        client.set_signer_weight(&a, &3);
        client.set_signer_weight(&b, &4);

        let mut approvals = Vec::new(&env);
        approvals.push_back(a.clone());

        let (approvals, weight) = client.record_approval(&approvals, &0, &a);
        assert_eq!(weight, 0, "an address already present adds no weight");
        assert_eq!(approvals.len(), 1);

        let (approvals, weight) = client.record_approval(&approvals, &weight, &b);
        assert_eq!(weight, 4);
        assert_approvals(&approvals, &[a, b]);
    }

    // ---------------------------------------------------------------------
    // require_authorized_signer
    // ---------------------------------------------------------------------

    /// A registered signer with non-zero weight is authorized and the call returns
    /// normally.
    #[test]
    fn require_authorized_signer_allows_a_registered_signer() {
        let (env, client) = setup();
        let signer = Address::generate(&env);
        client.set_signer_weight(&signer, &1);

        client.require_authorized_signer(&signer);
    }

    /// The signer must authenticate: `require_auth` is invoked, and it is the
    /// signer itself — not the caller or some ambient account — that is recorded as
    /// having authorized. This is what stops a caller from approving on someone
    /// else's behalf.
    #[test]
    fn require_authorized_signer_requests_the_signers_own_auth() {
        let (env, client) = setup();
        let signer = Address::generate(&env);
        client.set_signer_weight(&signer, &1);

        client.require_authorized_signer(&signer);

        let auths = env.auths();
        assert_eq!(auths.len(), 1, "expected exactly one require_auth");
        let (address, _invocation) = auths.first().unwrap();
        assert_eq!(
            *address, signer,
            "the signer must be the authorizing address"
        );
    }

    /// An unregistered address is rejected with `UnauthorizedSigner` rather than
    /// being treated as a weight-0 signer that is merely unhelpful.
    #[test]
    fn require_authorized_signer_rejects_an_unregistered_address() {
        let (env, client) = setup();
        let stranger = Address::generate(&env);

        let err = client
            .try_require_authorized_signer(&stranger)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, TreasuryError::UnauthorizedSigner.into());
    }

    /// A signer removed via `remove_signer` (its storage entry deleted) is rejected
    /// — the issue's "signers that have been removed" case. Authorization is lost
    /// immediately, on the very next call.
    #[test]
    fn require_authorized_signer_rejects_a_removed_signer() {
        let (env, client) = setup();
        let signer = Address::generate(&env);
        client.set_signer_weight(&signer, &9);
        // Authorized while registered...
        client.require_authorized_signer(&signer);

        // ...and rejected immediately after removal.
        client.remove_signer_weight(&signer);
        let err = client
            .try_require_authorized_signer(&signer)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, TreasuryError::UnauthorizedSigner.into());
    }

    /// A signer deactivated by `set_signer(_, 0)` is rejected too:
    /// `signer_weight` cannot distinguish "weight 0" from "absent", and both must
    /// fail the gate.
    #[test]
    fn require_authorized_signer_rejects_a_zero_weight_signer() {
        let (env, client) = setup();
        let signer = Address::generate(&env);
        client.set_signer_weight(&signer, &0);

        let err = client
            .try_require_authorized_signer(&signer)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, TreasuryError::UnauthorizedSigner.into());
    }

    /// A signer downgraded to weight 0 *after* being registered loses authorization
    /// immediately.
    #[test]
    fn require_authorized_signer_rejects_after_weight_is_zeroed() {
        let (env, client) = setup();
        let signer = Address::generate(&env);
        client.set_signer_weight(&signer, &1);
        client.require_authorized_signer(&signer);

        client.set_signer_weight(&signer, &0);
        let err = client
            .try_require_authorized_signer(&signer)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, TreasuryError::UnauthorizedSigner.into());
    }

    /// `u32::MAX` weight is still "non-zero" and therefore authorized — the gate is
    /// `== 0`, not "is some plausible value". Pins that the check does not silently
    /// grow an upper bound.
    #[test]
    fn require_authorized_signer_allows_u32_max_weight() {
        let (env, client) = setup();
        let signer = Address::generate(&env);
        client.set_signer_weight(&signer, &u32::MAX);

        client.require_authorized_signer(&signer);
    }

    // ---------------------------------------------------------------------
    // approval_expiry (#781)
    // ---------------------------------------------------------------------

    /// A TTL of zero means "no expiry": `expires_at` must be `0` regardless of
    /// the current ledger timestamp. This is the sentinel value that
    /// `approval_is_active` treats as "never expires".
    #[test]
    fn approval_expiry_ttl_zero_produces_no_expiry() {
        let (env, client) = setup();
        let signer = Address::generate(&env);

        let expiry = client.approval_expiry(&signer, &0u64);

        assert_eq!(expiry.signer, signer);
        assert_eq!(expiry.expires_at, 0, "TTL=0 must set expires_at to 0");
    }

    /// With a non-zero TTL the `expires_at` field must equal
    /// `ledger_timestamp + ttl_seconds`. This pins the exact formula so a
    /// future refactor cannot silently change it to, e.g., `timestamp * ttl`.
    #[test]
    fn approval_expiry_non_zero_ttl_sets_expires_at_to_timestamp_plus_ttl() {
        let (env, client) = setup();
        let signer = Address::generate(&env);

        // Pin the ledger timestamp to a known value so the assertion is exact.
        env.ledger().set_timestamp(1_000);
        let ttl: u64 = 500;

        let expiry = client.approval_expiry(&signer, &ttl);

        assert_eq!(expiry.approved_at, 1_000);
        assert_eq!(
            expiry.expires_at, 1_500,
            "expires_at must be approved_at + ttl_seconds"
        );
    }

    /// `approved_at` must capture the ledger timestamp at the moment of the call,
    /// not a cached value from earlier. Two calls at different timestamps produce
    /// different `approved_at` values.
    #[test]
    fn approval_expiry_approved_at_reflects_current_ledger_timestamp() {
        let (env, client) = setup();
        let signer = Address::generate(&env);

        env.ledger().set_timestamp(100);
        let first = client.approval_expiry(&signer, &0u64);
        assert_eq!(first.approved_at, 100);

        env.ledger().set_timestamp(200);
        let second = client.approval_expiry(&signer, &0u64);
        assert_eq!(second.approved_at, 200);
    }

    /// The signer address embedded in the returned metadata must be the address
    /// that was passed in, not a default or the contract address.
    #[test]
    fn approval_expiry_embeds_the_correct_signer_address() {
        let (env, client) = setup();
        let alice = Address::generate(&env);
        let bob = Address::generate(&env);

        let for_alice = client.approval_expiry(&alice, &100u64);
        let for_bob = client.approval_expiry(&bob, &100u64);

        assert_eq!(for_alice.signer, alice);
        assert_eq!(for_bob.signer, bob);
        assert_ne!(for_alice.signer, for_bob.signer);
    }

    // ---------------------------------------------------------------------
    // approval_is_active (#781)
    // ---------------------------------------------------------------------

    /// An approval with `expires_at == 0` is always active regardless of how
    /// far the ledger has advanced — `0` is the "no expiry" sentinel.
    #[test]
    fn approval_is_active_with_zero_expires_at_is_always_true() {
        let (env, client) = setup();
        let signer = Address::generate(&env);

        // Build a zero-TTL approval manually so the sentinel is explicit.
        let approval = ApprovalExpiry {
            signer: signer.clone(),
            approved_at: 0,
            expires_at: 0,
        };

        // Active at timestamp 0.
        env.ledger().set_timestamp(0);
        assert!(client.approval_is_active(&approval));

        // Still active far in the future.
        env.ledger().set_timestamp(u64::MAX / 2);
        assert!(client.approval_is_active(&approval));
    }

    /// An approval is active when the current timestamp is exactly equal to
    /// `expires_at` (boundary: inclusive on expiry).
    #[test]
    fn approval_is_active_at_exact_expiry_boundary_is_true() {
        let (env, client) = setup();
        let signer = Address::generate(&env);

        let approval = ApprovalExpiry {
            signer,
            approved_at: 1_000,
            expires_at: 1_500,
        };

        env.ledger().set_timestamp(1_500);
        assert!(
            client.approval_is_active(&approval),
            "approval must still be active at exactly expires_at"
        );
    }

    /// One second after `expires_at` the approval is no longer active.
    #[test]
    fn approval_is_active_one_second_past_expiry_is_false() {
        let (env, client) = setup();
        let signer = Address::generate(&env);

        let approval = ApprovalExpiry {
            signer,
            approved_at: 1_000,
            expires_at: 1_500,
        };

        env.ledger().set_timestamp(1_501);
        assert!(
            !client.approval_is_active(&approval),
            "approval must be inactive one second after expires_at"
        );
    }

    /// Combines `approval_expiry` and `approval_is_active`: an approval built
    /// with a non-zero TTL must be active immediately and inactive after the TTL
    /// has elapsed.
    #[test]
    fn approval_expiry_and_is_active_round_trip() {
        let (env, client) = setup();
        let signer = Address::generate(&env);
        let ttl: u64 = 3_600; // 1 hour

        env.ledger().set_timestamp(10_000);
        let expiry = client.approval_expiry(&signer, &ttl);

        // Active immediately after the approval is recorded.
        assert!(
            client.approval_is_active(&expiry),
            "approval must be active at its own approved_at timestamp"
        );

        // Active at the boundary.
        env.ledger().set_timestamp(13_600); // approved_at + ttl
        assert!(client.approval_is_active(&expiry));

        // Inactive one tick past the boundary.
        env.ledger().set_timestamp(13_601);
        assert!(!client.approval_is_active(&expiry));
    }
}
