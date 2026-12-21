/// Maximum number of sibling hashes accepted by `is_blocked_with_proof`.
/// 32 levels cover a tree of 2^32 leaves, far beyond any realistic blocklist.
pub const MAX_MERKLE_PROOF_LEN: u32 = 32;

/// Validate a Merkle proof's shape before verification. Empty proofs are valid
/// only for a single-leaf tree; oversized proofs are rejected with a typed error.
pub fn validate_merkle_proof_len(len: u32) -> Result<(), ComplianceError> {
    if len > MAX_MERKLE_PROOF_LEN {
        return Err(ComplianceError::MalformedProof);
    }
    Ok(())
}
//! Compliance contract — admin-managed allowlist and blocklist for the COMEBACKHERE protocol.
//!
//! # Module layout
//!
//! All types, storage keys, error codes, and entrypoint logic live in this single file.
//! A refactor to split the data types and `DataKey` variants into a dedicated `allowlist.rs`
//! submodule was drafted (see issue #43 / branch `docs/protocol-glossary-and-compliance-stub-intent`)
//! but has been deferred pending owner sign-off. Until that split lands, `allowlist.rs` does
//! **not** exist in this crate — this file is the sole source of truth. Do not create a
//! stub `allowlist.rs` without completing the migration described in #43.
//!

//! All types, storage keys, error codes, and entrypoint logic live in this single file.
//! A refactor to split the data types and `DataKey` variants into a dedicated `allowlist.rs`
//! submodule was drafted (see issue #43 / branch `docs/protocol-glossary-and-compliance-stub-intent`)
//! but has been deferred pending owner sign-off. Until that split lands, `allowlist.rs` does
//! **not** exist in this crate — this file is the sole source of truth. Do not create a
//! stub `allowlist.rs` without completing the migration described in #43.
//!
//! # Contract responsibilities
//!
//! - Maintain a per-address allow/block state under [`DataKey::Allowed`] / [`DataKey::Blocked`].
//! - Support time-bound allowances via [`DataKey::AllowedUntil`].
//! - Expose [`ComplianceContract::is_allowed`] as the compliance gate read by `SettlementWorkflow`.
//! - Admin operations (allow, block, clear, pause) are gated on [`DataKey::Admin`] auth.
//!
//! See `contracts/compliance/README.md` for the full entrypoint reference and `is_allowed`
//! precedence rules, and `docs/GLOSSARY.md` for term definitions.

#![no_std]
#![allow(deprecated)]

pub use compliance_errors::ComplianceError;
/// Alias kept for entrypoints and tests that historically referenced `ContractError`
/// (e.g. `bulk_get_address_status`). The workspace has a single compliance
/// error enum, so this is the same type under a second name.
pub use compliance_errors::ComplianceError as ContractError;
use soroban_sdk::{
    contract, contractimpl, contracttype, xdr::ToXdr, Address, Bytes, BytesN, Env, Symbol, Vec,
};

/// Storage keys for the compliance contract.
///
/// These variants were intended to move to a dedicated `allowlist.rs` submodule
/// (see issue #43). Until that refactor lands they remain here. New variants must
/// be appended at the end only — reordering breaks stored data keyed by ordinal
/// position.
#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    /// The active administrator address (instance storage).
    Admin,
    /// Staged address for the two-step admin transfer (`transfer_admin` / `accept_admin`).
    PendingAdmin,
    /// Expiry timestamp (unix seconds) of the pending admin transfer (#1089).
    PendingAdminExpiry,
    /// Reserved for a future operator role; not yet used by any entrypoint.
    Operator,
    /// Persistent flag: address is on the protocol allowlist.
    Allowed(Address),
    /// Persistent flag: address is blocked; overrides `Allowed` in `is_allowed`.
    Blocked(Address),
    /// Optional UNIX timestamp after which a temporary allow expires.
    AllowedUntil(Address),
    /// Optional UNIX timestamp after which an auto-expiring block is lifted.
    BlockedUntil(Address),
    /// Optional human-readable reason stored when an address is blocked.
    BlockReason(Address),
    /// Monotonically incrementing schema version; used for future migrations.
    SchemaVersion,
    /// Circuit-breaker flag — when `true`, administrative mutations are rejected.
    Paused,
    /// Legacy monolithic address index. Superseded by the paged index
    /// (`AddrIndexPage` / `AddrIndexCount` / `AddrTracked`); retained only so the
    /// enum stays append-only. No longer read or written.
    AddressIndex,
    /// Running count of addresses that have ever been allowed.
    AllowCount,
    /// Running count of addresses that have ever been blocked.
    BlockCount,
    /// Compliance tier recorded via `allow_address_with_tier`; `0` (basic KYC) if unset.
    /// See `get_address_tier`.
    Tier(Address),
    /// Optional jurisdiction code (e.g. ISO 3166 alpha-2, such as `US` or `EU`) under
    /// which an address's allow/block determination applies. Set via `set_jurisdiction`;
    /// unset (`None`) for addresses tracked before this field existed. Purely metadata —
    /// does not affect `is_allowed`.
    Jurisdiction(Address),
    /// Timestamp of the caller's last `bulk_allow_addresses` call, keyed per admin.
    /// See [`BULK_OP_COOLDOWN_SECS`] and `check_bulk_op_cooldown` (#454).
    LastBulkAllow(Address),
    /// Timestamp of the caller's last `bulk_block_addresses` call, keyed per admin.
    /// See [`BULK_OP_COOLDOWN_SECS`] and `check_bulk_op_cooldown` (#454).
    LastBulkBlock(Address),
    /// O(1) membership marker for the paged address index (persistent). Presence
    /// means `address` already occupies a slot in the index; `track_address`
    /// checks this instead of scanning the whole index.
    AddrTracked(Address),
    /// Page `n` of the ordered address index (persistent): the insertion-ordered
    /// addresses at slots `[n * ADDR_INDEX_PAGE_SIZE, (n + 1) * ADDR_INDEX_PAGE_SIZE)`.
    AddrIndexPage(u32),
    /// Number of addresses in the paged index (instance). Bounded by
    /// `MAX_TRACKED_ADDRESSES`.
    AddrIndexCount,
    /// Maximum settlement amount (in stroops) allowed for a given tier.
    /// Keyed by tier number; settable only by admin. Maps tiers to their
    /// transaction limits for KYC-level enforcement.
    TierLimit(u32),
    /// Bounded status change history for an address (#603).
    StatusHistory(Address),
    /// Short reason code recorded by the active `pause` (instance). Removed on `unpause`.
    PauseReason,
    /// Merkle root of a bulk-imported blocklist (instance). See `set_blocklist_root`.
    BlocklistRoot,
    /// Address (admin or operator) that placed the active block on `address` (persistent).
    BlockedBy(Address),
    /// Set of operator addresses, bounded by `MAX_OPERATORS` (instance).
    Operators,
}

/// Coarse classification of an address's compliance state.
///
/// Returned by internal helpers; external callers should prefer [`AddressStatus`] or
/// the `is_allowed` / `is_blocked` entrypoints for authoritative state.
#[contracttype]
#[derive(Clone, PartialEq, Debug)]
pub enum AddressState {
    Allowed,
    Blocked,
    /// A time-bound allow or block whose expiry timestamp has passed.
    Expired,
}

/// Rich compliance status for a single address, returned by `address_status`.
///
/// Aggregates the raw storage flags into a single queryable struct so callers
/// do not need to call `is_allowed` and `is_blocked` separately.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct AddressStatus {
    /// Whether the address has an active `Allowed` entry.
    pub allowed: bool,
    /// Whether the address has an active `Blocked` entry.
    pub blocked: bool,
    /// The `AllowedUntil` expiry timestamp, if a temporary allow was set.
    pub expires_at: Option<u64>,
    /// The compliance tier recorded for the address (0 if none has been set).
    pub tier: u32,
    /// Computed result equivalent to calling `is_allowed` — factors in block,
    /// expiry, and precedence rules.
    pub is_currently_allowed: bool,
}

/// Bounded status change history record for an address (#603).
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct StatusHistoryEntry {
    /// The compliance status of the address after the change.
    pub status: AddressState,
    /// Ledger timestamp (seconds since epoch) when the status changed.
    pub timestamp: u64,
    /// The caller/actor that performed the status change.
    pub actor: Address,
}

/// Human-readable description of a [`ComplianceError`], useful for client debugging.
///
/// Soroban `#[contracterror]` variants are transmitted as numeric codes, so
/// clients rely on this mapping (or the README) to surface a friendly message.
pub fn compliance_error_message(err: ComplianceError) -> &'static str {
    match err {
        ComplianceError::AlreadyInitialized => "contract has already been initialised",
        ComplianceError::Unauthorized => "caller is not authorised for this operation",
        ComplianceError::ContractPaused => "contract is paused",
        ComplianceError::BatchTooLarge => "batch exceeds the maximum allowed size",
        ComplianceError::AddressIndexFull => "address index is full",
        ComplianceError::BulkOperationCooldown => "bulk operation cooldown has not elapsed",
        ComplianceError::UnexpectedSchemaVersion => "unexpected schema version",
        ComplianceError::OperatorCannotClearAdminBlock => {
            "operator cannot clear an admin-placed block"
        }
        ComplianceError::OperatorSetFull => "operator set is full",
        ComplianceError::InvalidJurisdictionCode => "invalid jurisdiction code",
        ComplianceError::NoPendingAdmin => "no pending admin transfer",
        ComplianceError::InvalidTierLimit => "invalid tier limit",
    }
}

/// Standardised reason codes recorded when an address is blocked (#594).
///
/// Replaces the previous free-form `Bytes` reason so that downstream systems
/// (compliance dashboards, support tooling, reporting pipelines) can filter
/// and route block events reliably without parsing arbitrary byte strings.
///
/// Variants are **append-only** and must never be renumbered; the enum-ordering
/// CI check (`scripts/check-enum-ordering.sh`) enforces this. New variants must
/// be added at the end.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BlockReason {
    /// Address matched a recognised sanctions list (e.g. OFAC SDN).
    Sanctions,
    /// Address is under active fraud investigation.
    Fraud,
    /// Address requires manual compliance review before further activity.
    ManualReview,
    /// Block ordered by court order or equivalent regulatory instrument.
    CourtOrder,
    /// Block reason is known but does not fit another variant; prefer a
    /// specific variant where possible.
    Other,
}

/// Upper bound on the number of distinct addresses tracked in the paged address
/// index. Once reached, operations that would track a *new* address are rejected
/// with [`ComplianceError::AddressIndexFull`] instead of growing the index further
/// — this caps unbounded storage-rent growth. Existing tracked addresses are
/// unaffected. See `track_address`.
///
/// `pub` so the boundary/pagination tests assert against the real value rather
/// than a hand-mirrored copy that silently drifts.
pub const MAX_TRACKED_ADDRESSES: u32 = 2_000;

/// Number of addresses stored per `DataKey::AddrIndexPage` entry. The ordered
/// address index is split into fixed-size pages so `track_address` only ever
/// reads and rewrites the single small tail page instead of a monolithic `Vec`
/// that grows past the ledger-entry size limit and costs O(n) to re-serialise
/// on every insert. Kept small: each insert re-serialises the tail page, so the
/// page size is the per-insert cost, and reads concatenate pages.
const ADDR_INDEX_PAGE_SIZE: u32 = 25;

/// Maximum number of addresses accepted per batch admin call, consistent with
/// the batch caps used elsewhere in the workspace (see #8/#21/#29).
pub const MAX_BATCH_SIZE: u32 = 50;

/// Storage schema version written by `initialize` and targeted by `migrate` (#610).
pub const CURRENT_SCHEMA_VERSION: u32 = 2;

/// Minimum time (seconds) a caller must wait between successive calls to the *same* bulk
/// entrypoint (`bulk_allow_addresses` or `bulk_block_addresses`). `MAX_BATCH_SIZE` bounds how
/// many addresses a single call can affect, but without a time dimension a compromised admin
/// key could still call one bulk entrypoint repeatedly in quick succession and affect an
/// unbounded number of addresses in aggregate (see #454). Tracked separately per entrypoint
/// (rather than shared) so that legitimate admin flows — e.g. allowing a batch and then
/// immediately blocking a different batch — are not penalized for using both in succession.
pub const BULK_OP_COOLDOWN_SECS: u64 = 60;

/// Maximum number of operators in the bounded operator set (#595).
/// Compliance teams rarely exceed this size; keeping the set small avoids
/// unbounded storage-rent growth and keeps auth-check iteration cheap.
pub const MAX_OPERATORS: u32 = 10;

/// Maximum number of status change records retained per address (#603).
///
/// Keeps history bounded so frequently changing addresses cannot grow storage
/// without limit. Once full, the oldest entry is dropped when a new one is appended.
pub const MAX_STATUS_HISTORY: u32 = 10;

/// Ledger-count TTL threshold below which a persistent storage entry is
/// considered "expiring" and gets bumped. Bumping only when the remaining TTL
/// is below this threshold keeps the cost of reads/writes predictable while
/// guaranteeing entries are never evicted mid-flight.
pub const PERSISTENT_TTL_THRESHOLD: u32 = 1_000;
/// Ledger count a persistent storage entry is extended to when it is about to
/// expire. Chosen to comfortably outlive a typical contract interaction
/// window without holding storage for the full ledger retention period.
pub const PERSISTENT_TTL_EXTEND_TO: u32 = 10_000;

#[contract]
pub struct ComplianceContract;

#[contractimpl]
impl ComplianceContract {
    /// Initialize the compliance contract with an admin address.
    ///
    /// # Parameters
    /// - `admin`: The initial administrator. Must authorize this call.
    ///
    /// # Errors
    /// - [`ComplianceError::AlreadyInitialized`] if the contract has already been initialized.
    ///
    /// # Events
    /// None emitted on initialization.
    /// Refresh existing address records without changing status or expiry timestamps.
    /// Uses PERSISTENT_TTL_THRESHOLD (1,000) / PERSISTENT_TTL_EXTEND_TO (10,000).
    pub fn refresh_ttl(env: Env, admin: Address, address: Address) -> Result<(), ComplianceError> {
        Self::require_admin(&env, &admin)?;
        for key in [DataKey::Allowed(address.clone()), DataKey::Blocked(address.clone()),
            DataKey::AllowedUntil(address.clone()), DataKey::BlockedUntil(address.clone()),
            DataKey::BlockReason(address)] {
            if env.storage().persistent().has(&key) { Self::bump_persistent_ttl(&env, &key); }
        }
        Ok(())
    }

    pub fn initialize(env: Env, admin: Address) -> Result<(), ComplianceError> {
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(ComplianceError::AlreadyInitialized);
        }
        admin.require_auth();
        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage().instance().set(&DataKey::Paused, &false);
        env.storage()
            .instance()
            .set(&DataKey::SchemaVersion, &CURRENT_SCHEMA_VERSION);
        Ok(())
    }

    pub fn bulk_allow_addresses(
        env: Env,
        admin: Address,
        addresses: Vec<Address>,
    ) -> Result<(), ComplianceError> {
        Self::require_admin(&env, &admin)?;
        Self::require_not_paused(&env)?;
        Self::check_bulk_op_cooldown(&env, DataKey::LastBulkAllow(admin.clone()))?;
        if addresses.len() > MAX_BATCH_SIZE {
            return Err(ComplianceError::BatchTooLarge);
        }
        for address in addresses.iter() {
            let was_allowed: bool = env
                .storage()
                .persistent()
                .get(&DataKey::Allowed(address.clone()))
                .unwrap_or(false);
            env.storage()
                .persistent()
                .set(&DataKey::Allowed(address.clone()), &true);
            Self::bump_persistent_ttl(&env, &DataKey::Allowed(address.clone()));
            env.storage()
                .persistent()
                .remove(&DataKey::AllowedUntil(address.clone()));
            if !was_allowed {
                let count: u64 = env
                    .storage()
                    .instance()
                    .get(&DataKey::AllowCount)
                    .unwrap_or(0u64);
                env.storage()
                    .instance()
                    .set(&DataKey::AllowCount, &count.saturating_add(1));
            }
            Self::append_status_history(&env, &address, AddressState::Allowed, &admin);
            Self::track_address(&env, &address)?;
            env.events()
                .publish((Symbol::new(&env, "address_allowed"),), address);
        }
        Ok(())
    }

    /// Screens many addresses in one call, returning one `bool` per input in
    /// input order. See [`is_allowed_at`](Self::is_allowed_at) for the
    /// per-address decision and why the ledger timestamp is read once here
    /// rather than per address.
    ///
    /// Errors: `BatchTooLarge` when more than [`MAX_BATCH_SIZE`] addresses are passed.
    pub fn bulk_check_addresses(
        env: Env,
        addresses: Vec<Address>,
    ) -> Result<Vec<bool>, ComplianceError> {
        if addresses.len() > MAX_BATCH_SIZE {
            return Err(ComplianceError::BatchTooLarge);
        }
        // The ledger timestamp is constant for the duration of one invocation,
        // so it is read once for the whole batch instead of once (or twice) per
        // address inside `is_allowed`. For a 50-address batch that is up to 100
        // fewer ledger reads.
        let now = env.ledger().timestamp();
        let mut results = Vec::new(&env);
        for address in addresses.iter() {
            results.push_back(Self::is_allowed_at(&env, &address, now));
        }
        Ok(results)
    }

    /// Returns the full [`AddressStatus`] for each address in `addresses`, in
    /// input order, capped at [`MAX_BATCH_SIZE`].
    ///
    /// Unlike [`bulk_check_addresses`](Self::bulk_check_addresses), which returns
    /// one boolean per address, this returns the full status — including tier and
    /// expiry — so dashboards can render compliance state without one call per
    /// address. Read-only: no auth required.
    ///
    /// # Errors
    /// - [`ContractError::BatchTooLarge`] when more than [`MAX_BATCH_SIZE`]
    ///   addresses are passed.
    pub fn bulk_get_address_status(
        env: Env,
        addresses: Vec<Address>,
    ) -> Result<Vec<AddressStatus>, ContractError> {
        if addresses.len() > MAX_BATCH_SIZE {
            return Err(ContractError::BatchTooLarge);
        }
        let now = env.ledger().timestamp();
        let mut results = Vec::new(&env);
        for address in addresses.iter() {
            results.push_back(Self::address_status_at(&env, &address, now));
        }
        Ok(results)
    }

    pub fn is_allowed(env: Env, address: Address) -> bool {
        Self::is_allowed_at(&env, &address, env.ledger().timestamp())
    }

    /// Bump the TTL of a persistent storage entry so it is not evicted by the
    /// ledger. No-op when the key is absent. Centralising the bump keeps the
    /// threshold/extend-to values consistent across every read and write path.
    fn bump_persistent_ttl(env: &Env, key: &DataKey) {
        let storage = env.storage().persistent();
        if storage.has(key) {
            storage.extend_ttl(key, PERSISTENT_TTL_THRESHOLD, PERSISTENT_TTL_EXTEND_TO);
        }
    }

    /// The shared `is_allowed` decision, with the ledger timestamp passed in.
    ///
    /// Split out so [`is_allowed`](Self::is_allowed) and
    /// [`bulk_check_addresses`](Self::bulk_check_addresses) cannot drift apart,
    /// and so a batch can evaluate every address against a single
    /// `env.ledger().timestamp()` read: the timestamp cannot change mid-call, so
    /// re-reading it per address is redundant work in both cases.
    ///
    /// # Read order
    ///
    /// The documented precedence (`contracts/compliance/README.md#is_allowed-precedence`)
    /// is: not allowed ⇒ `false`, regardless of block status; blocked and still
    /// blocked ⇒ `false`, overriding an allow. Crucially, *both* of those are
    /// `false`, so an address that is not on the allowlist has the same answer
    /// whether or not the block flag is ever read. That makes `Allowed` the
    /// cheaper flag to read first: when it is unset the call returns immediately
    /// and the `Blocked` entry is never touched at all.
    ///
    /// So the implementation reads `Allowed` first and only consults `Blocked`
    /// for addresses that are actually on the allowlist. For a batch of
    /// addresses that are not allowed — a screening endpoint checking strangers
    /// being the common case — this halves the storage reads, from two per
    /// address to one. The `Blocked`-first order it replaces also had to read
    /// `BlockedUntil` for blocked addresses, which this order avoids for
    /// addresses that are blocked *and* not allowed.
    ///
    /// The two orders are equivalent, and that equivalence is what
    /// `tests/is_allowed_differential_test.rs` asserts: it re-derives the
    /// precedence independently and sweeps the full
    /// (blocked, blocked_until, allowed, allowed_until, now) product, so a
    /// reordering that changed any answer would fail there.
    ///
    /// Note the block/allow flags are read as *values*, never probed with
    /// `has()` — `clear_address` writes `Blocked = false` rather than removing
    /// the key, so key presence and block status are not the same thing.
    fn is_allowed_at(env: &Env, address: &Address, now: u64) -> bool {
        let storage = env.storage().persistent();

        // `Allowed` first: an address that is not allowed is `false` under the
        // precedence no matter what its block flag says, so `Blocked` and
        // `BlockedUntil` do not need to be read at all.
        let allowed: bool = storage
            .get(&DataKey::Allowed(address.clone()))
            .unwrap_or(false);
        if !allowed {
            return false;
        }

        // On the allowlist, so block status is now the deciding question. If
        // there is a `BlockedUntil` timestamp, the block auto-expires once
        // now >= unblock_at and stops overriding the allow.
        let blocked: bool = storage
            .get(&DataKey::Blocked(address.clone()))
            .unwrap_or(false);
        if blocked
            && !matches!(
                storage.get::<_, u64>(&DataKey::BlockedUntil(address.clone())),
                Some(unblock_at) if now >= unblock_at
            )
        {
            return false;
        }

        // Check optional expiry on the allow
        match storage.get::<_, u64>(&DataKey::AllowedUntil(address.clone())) {
            Some(expires_at) => now < expires_at,
            None => true,
        }
    }

    /// Computes the full [`AddressStatus`] for a single address at `now` without
    /// auth. Reuses [`is_allowed_at`](Self::is_allowed_at) so the batch and
    /// single-address paths can never disagree on the effective decision.
    fn address_status_at(env: &Env, address: &Address, now: u64) -> AddressStatus {
        let storage = env.storage().persistent();
        let allowed: bool = storage
            .get(&DataKey::Allowed(address.clone()))
            .unwrap_or(false);
        let blocked: bool = storage
            .get(&DataKey::Blocked(address.clone()))
            .unwrap_or(false);
        let expires_at: Option<u64> =
            storage.get::<_, u64>(&DataKey::AllowedUntil(address.clone()));
        let tier: u32 = storage.get(&DataKey::Tier(address.clone())).unwrap_or(0u32);
        AddressStatus {
            allowed,
            blocked,
            expires_at,
            tier,
            is_currently_allowed: Self::is_allowed_at(env, address, now),
        }
    }

    /// Returns whether `address` is explicitly blocked. No auth required.
    pub fn is_blocked(env: Env, address: Address) -> bool {
        env.storage()
            .persistent()
            .get(&DataKey::Blocked(address))
            .unwrap_or(false)
    }

    /// Permanently allow an address. Removes any existing expiry.
    ///
    /// # Parameters
    /// - `admin`: Current administrator. Must authorize this call.
    /// - `address`: The address to allow.
    ///
    /// # Errors
    /// - [`ComplianceError::Unauthorized`] if `admin` is not the stored administrator.
    /// - [`ComplianceError::ContractPaused`] if the contract is paused.
    ///
    /// # Events
    /// Publishes `("address_allowed",) → address`.
    pub fn allow_address(
        env: Env,
        admin: Address,
        address: Address,
    ) -> Result<(), ComplianceError> {
        Self::require_admin(&env, &admin)?;
        Self::require_not_paused(&env)?;
        let was_allowed: bool = env
            .storage()
            .persistent()
            .get(&DataKey::Allowed(address.clone()))
            .unwrap_or(false);
        env.storage()
            .persistent()
            .set(&DataKey::Allowed(address.clone()), &true);
        Self::bump_persistent_ttl(&env, &DataKey::Allowed(address.clone()));
        // Remove any expiry so this becomes a permanent allow.
        env.storage()
            .persistent()
            .remove(&DataKey::AllowedUntil(address.clone()));
        if !was_allowed {
            let count: u64 = env
                .storage()
                .instance()
                .get(&DataKey::AllowCount)
                .unwrap_or(0u64);
            env.storage()
                .instance()
                .set(&DataKey::AllowCount, &count.saturating_add(1));
        }
        Self::append_status_history(&env, &address, AddressState::Allowed, &admin);
        Self::track_address(&env, &address)?;
        env.events()
            .publish((Symbol::new(&env, "address_allowed"),), address);
        Ok(())
    }

    /// Allow an address and record its compliance tier.
    ///
    /// Tier 0 = basic KYC, higher values = enhanced / institutional.
    /// The tier is stored independently and does not affect `is_allowed` logic;
    /// callers (e.g. the treasury contract) read it via `get_address_tier`.
    ///
    /// # Errors
    /// - [`ComplianceError::Unauthorized`] if `admin` is not the stored administrator.
    /// - [`ComplianceError::ContractPaused`] if the contract is paused.
    pub fn allow_address_with_tier(
        env: Env,
        admin: Address,
        address: Address,
        tier: u32,
    ) -> Result<(), ComplianceError> {
        Self::require_admin(&env, &admin)?;
        Self::require_not_paused(&env)?;
        env.storage()
            .persistent()
            .set(&DataKey::Allowed(address.clone()), &true);
        Self::bump_persistent_ttl(&env, &DataKey::Allowed(address.clone()));
        env.storage()
            .persistent()
            .remove(&DataKey::AllowedUntil(address.clone()));
        env.storage()
            .persistent()
            .set(&DataKey::Tier(address.clone()), &tier);
        Self::bump_persistent_ttl(&env, &DataKey::Tier(address.clone()));
        Self::append_status_history(&env, &address, AddressState::Allowed, &admin);
        Self::track_address(&env, &address)?;
        env.events()
            .publish((Symbol::new(&env, "address_allowed"),), address);
        Ok(())
    }

    /// Returns the stored compliance tier for `address`, or `0` if none has been set.
    pub fn get_address_tier(env: Env, address: Address) -> u32 {
        env.storage()
            .persistent()
            .get(&DataKey::Tier(address))
            .unwrap_or(0u32)
    }

    /// Set the maximum settlement limit for a given tier.
    ///
    /// Only the admin may call this. Tiers are integer identifiers (0, 1, 2, etc.);
    /// tier 0 is the basic KYC tier. Each tier can have its own limit to enforce
    /// transaction caps based on compliance level.
    ///
    /// # Parameters
    /// - `admin`: Current administrator. Must authorize this call.
    /// - `tier`: The tier number to set a limit for.
    /// - `limit`: The maximum settlement amount (in stroops) for this tier.
    ///
    /// # Errors
    /// - [`ComplianceError::Unauthorized`] if `admin` is not the stored administrator.
    /// - [`ComplianceError::InvalidTierLimit`] if `limit` is negative (#887).
    ///
    /// # Events
    /// Publishes `("tier_limit_set",) → (tier, limit)`.
    pub fn set_tier_limit(
        env: Env,
        admin: Address,
        tier: u32,
        limit: i128,
    ) -> Result<(), ComplianceError> {
        Self::require_admin(&env, &admin)?;
        // #887: a negative limit has no meaning as a settlement cap and would
        // make any remaining-headroom computation (`limit - amount`) underflow.
        if limit < 0 {
            return Err(ComplianceError::InvalidTierLimit);
        }
        env.storage()
            .instance()
            .set(&DataKey::TierLimit(tier), &limit);
        env.events()
            .publish((Symbol::new(&env, "tier_limit_set"),), (tier, limit));
        Ok(())
    }

    /// Returns the maximum settlement limit for a given tier, or `None` if unset.
    pub fn get_tier_limit(env: Env, tier: u32) -> Option<i128> {
        env.storage().instance().get(&DataKey::TierLimit(tier))
    }

    /// Returns `true` when `address` is allowed (see [`Self::is_allowed`]) **and**
    /// `amount` is within the transaction limit of its tier (#756). A tier with no
    /// configured limit is unlimited.
    ///
    /// #887: partial settlements pass the remaining or partial amount here. A
    /// non-positive amount is the signature of an underflowed partial-settlement
    /// computation (e.g. `remaining - executed` going below zero) and would
    /// otherwise satisfy `amount <= limit` trivially, so it fails closed. The
    /// limit comparison is done as a checked subtraction so that no
    /// combination of stored limit and amount can underflow `i128`.
    pub fn is_allowed_for_amount(env: Env, address: Address, amount: i128) -> bool {
        if amount <= 0 {
            return false;
        }
        if !Self::is_allowed_at(&env, &address, env.ledger().timestamp()) {
            return false;
        }
        let tier = Self::get_address_tier(env.clone(), address);
        match Self::get_tier_limit(env, tier) {
            // A negative stored limit (only possible from data written before
            // #887) allows nothing rather than underflowing the headroom.
            Some(limit) => match limit.checked_sub(amount) {
                Some(headroom) => headroom >= 0,
                None => false,
            },
            None => true,
        }
    }

    /// Set the jurisdiction code for an address.
    ///
    /// Stores a jurisdiction code (e.g., `US`, `EU`, `840`) per address for
    /// jurisdiction-based compliance rules. This is purely metadata storage;
    /// rule logic using jurisdiction data is handled separately.
    ///
    /// The accepted format is 2 or 3 bytes, each an ASCII uppercase letter
    /// (`A`-`Z`) or digit (`0`-`9`). Validation is case-sensitive: lowercase
    /// letters are rejected. The code is checked for shape only, not against
    /// an ISO registry.
    ///
    /// # Parameters
    /// - `admin`: Current administrator. Must authorize this call.
    /// - `address`: The address to tag with a jurisdiction.
    /// - `code`: Jurisdiction code (e.g., `Bytes::from_slice(&env, b"US")`).
    ///
    /// # Errors
    /// - [`ComplianceError::Unauthorized`] if `admin` is not the stored administrator.
    /// - [`ComplianceError::InvalidJurisdictionCode`] if `code` is not 2-3 bytes of
    ///   ASCII uppercase letters or digits.
    ///
    /// # Events
    /// Publishes `("jurisdiction_set",) → (address, code)`.
    pub fn set_jurisdiction(
        env: Env,
        admin: Address,
        address: Address,
        code: Bytes,
    ) -> Result<(), ComplianceError> {
        Self::require_admin(&env, &admin)?;

        // Validate jurisdiction code: must be 2-3 uppercase ASCII letters
        let code_len = code.len();
        if !(2..=3).contains(&code_len) {
            return Err(ComplianceError::InvalidJurisdictionCode);
        }
        for byte in code.iter() {
            if !(byte.is_ascii_uppercase() || byte.is_ascii_digit()) {
                return Err(ComplianceError::InvalidJurisdictionCode);
            }
        }

        env.storage()
            .persistent()
            .set(&DataKey::Jurisdiction(address.clone()), &code.clone());
        Self::bump_persistent_ttl(&env, &DataKey::Jurisdiction(address.clone()));
        env.events()
            .publish((Symbol::new(&env, "jurisdiction_set"),), (address, code));
        Ok(())
    }

    /// Returns the jurisdiction code for an address, if one has been set.
    pub fn get_jurisdiction(env: Env, address: Address) -> Option<Bytes> {
        env.storage()
            .persistent()
            .get(&DataKey::Jurisdiction(address))
    }

    /// Block a batch of addresses (admin-only).
    ///
    /// Like [`block_address`](Self::block_address), this is **not** gated behind
    /// [`require_not_paused`](Self::require_not_paused) — it is permitted while
    /// paused as part of the same emergency-remediation policy, so an admin can
    /// sanction an entire batch of compromised addresses without unpausing first.
    ///
    /// Unlike [`block_address`](Self::block_address), this entrypoint is
    /// admin-only: operators cannot call it, so an operator attempting a bulk
    /// block while paused receives [`ComplianceError::Unauthorized`] rather than
    /// [`ComplianceError::ContractPaused`]. This matches the documented pause
    /// policy in `docs/audit-scope.md` and `docs/compliance-gating-design.md`.
    pub fn bulk_block_addresses(
        env: Env,
        admin: Address,
        addresses: Vec<Address>,
    ) -> Result<(), ComplianceError> {
        Self::require_admin(&env, &admin)?;
        Self::check_bulk_op_cooldown(&env, DataKey::LastBulkBlock(admin.clone()))?;
        if addresses.len() > MAX_BATCH_SIZE {
            return Err(ComplianceError::BatchTooLarge);
        }
        for address in addresses.iter() {
            env.storage()
                .persistent()
                .set(&DataKey::Blocked(address.clone()), &true);
            Self::bump_persistent_ttl(&env, &DataKey::Blocked(address.clone()));
            // Admin-placed by construction: `bulk_block_addresses` is admin-only, so
            // no operator may clear these afterwards (#604).
            Self::record_block_placer(&env, &address, &admin);
            Self::append_status_history(&env, &address, AddressState::Blocked, &admin);
            Self::track_address(&env, &address)?;
            env.events()
                .publish((Symbol::new(&env, "address_blocked"),), address);
        }
        Ok(())
    }

    // Emergency policy: block_address and clear_address are permitted while paused
    // so the admin can remediate compromised addresses without unpausing first.
    //
    // Callable by the admin or the operator: the operator places day-to-day
    // blocks, and `clear_address` uses the recorded placer to keep those reversible
    // by the operator that placed them while leaving admin-placed blocks
    // admin-only (#604).
    ///
    /// # Parameters
    /// - `caller`: The admin, or the operator for a day-to-day block. Must authorize.
    /// - `address`: The address to block.
    /// - `reason`: Optional human-readable reason stored alongside the block.
    ///
    /// # Errors
    /// - [`ComplianceError::Unauthorized`] if `caller` is neither admin nor operator.
    /// - [`ComplianceError::AddressIndexFull`] if tracking a new address would exceed
    ///   [`MAX_TRACKED_ADDRESSES`].
    ///
    /// # Events
    /// Publishes `("address_blocked",) → address`.
    pub fn block_address(
        env: Env,
        caller: Address,
        address: Address,
        reason: Option<BlockReason>,
    ) -> Result<(), ComplianceError> {
        Self::require_admin_or_operator(&env, &caller)?;
        env.storage()
            .persistent()
            .set(&DataKey::Blocked(address.clone()), &true);
        Self::bump_persistent_ttl(&env, &DataKey::Blocked(address.clone()));
        Self::record_block_placer(&env, &address, &caller);
        if let Some(r) = reason {
            env.storage()
                .persistent()
                .set(&DataKey::BlockReason(address.clone()), &r);
            Self::bump_persistent_ttl(&env, &DataKey::BlockReason(address.clone()));
        }
        Self::append_status_history(&env, &address, AddressState::Blocked, &caller);
        Self::track_address(&env, &address)?;
        env.events()
            .publish((Symbol::new(&env, "address_blocked"),), address);
        Ok(())
    }

    /// Block an address until a specific ledger timestamp. Permitted while paused (emergency policy).
    ///
    /// Callable by the admin or the operator, and records `caller` as the block's
    /// placer under the same rules as [`block_address`](Self::block_address) (#604).
    pub fn block_address_until(
        env: Env,
        caller: Address,
        address: Address,
        unblock_at: u64,
        reason: Option<BlockReason>,
    ) -> Result<(), ComplianceError> {
        Self::require_admin_or_operator(&env, &caller)?;
        env.storage()
            .persistent()
            .set(&DataKey::Blocked(address.clone()), &true);
        Self::bump_persistent_ttl(&env, &DataKey::Blocked(address.clone()));
        env.storage()
            .persistent()
            .set(&DataKey::BlockedUntil(address.clone()), &unblock_at);
        Self::bump_persistent_ttl(&env, &DataKey::BlockedUntil(address.clone()));
        Self::record_block_placer(&env, &address, &caller);
        if let Some(r) = reason {
            env.storage()
                .persistent()
                .set(&DataKey::BlockReason(address.clone()), &r);
            Self::bump_persistent_ttl(&env, &DataKey::BlockReason(address.clone()));
        }
        Self::append_status_history(&env, &address, AddressState::Blocked, &caller);
        Self::track_address(&env, &address)?;
        env.events().publish(
            (Symbol::new(&env, "address_blocked_until"),),
            (address, unblock_at),
        );
        Ok(())
    }

    /// Returns the address that placed the current block on `address`, or `None` if
    /// the address is not blocked or the block predates provenance tracking (#604).
    ///
    /// Exposed so indexers, auditors, and operator tooling can tell an
    /// operator-placed block apart from an admin-placed (e.g. sanctions) block
    /// without having to infer it from transaction history.
    pub fn get_block_placer(env: Env, address: Address) -> Option<Address> {
        env.storage().persistent().get(&DataKey::BlockedBy(address))
    }

    /// Returns the stored block reason for an address, if any.
    pub fn get_block_reason(env: Env, address: Address) -> Option<BlockReason> {
        env.storage()
            .persistent()
            .get(&DataKey::BlockReason(address))
    }

    /// Returns the schema version set at initialization.
    pub fn get_schema_version(env: Env) -> u32 {
        env.storage()
            .instance()
            .get(&DataKey::SchemaVersion)
            .unwrap_or(1)
    }

    /// Replace this contract's WASM after authenticating the stored administrator.
    /// Storage is preserved; schema migration remains an explicit `migrate` call.
    pub fn upgrade(env: Env, new_wasm_hash: BytesN<32>) -> Result<(), ComplianceError> {
        let admin = Self::get_admin(env.clone()).ok_or(ComplianceError::Unauthorized)?;
        Self::require_admin(&env, &admin)?;
        env.deployer().update_current_contract_wasm(new_wasm_hash);
        env.events()
            .publish((Symbol::new(&env, "compliance_upgraded"),), admin);
        Ok(())
    }

    /// Admin-only storage migration to [`CURRENT_SCHEMA_VERSION`] (#610).
    ///
    /// Idempotent: calling it when storage is already at the current version is a
    /// no-op. Rejects any stored version it has no migration path from, so an
    /// operator mistake during an upgrade cannot corrupt data.
    ///
    /// # Errors
    /// - [`ComplianceError::Unauthorized`] if `admin` is not the stored administrator.
    /// - [`ComplianceError::UnexpectedSchemaVersion`] if the stored version is neither
    ///   the previous nor the current schema version.
    ///
    /// # Events
    /// Publishes `("schema_migrated",) → (from, to)` when a migration runs.
    pub fn migrate(env: Env, admin: Address) -> Result<u32, ComplianceError> {
        Self::require_admin(&env, &admin)?;
        let from = Self::get_schema_version(env.clone());
        if from == CURRENT_SCHEMA_VERSION {
            return Ok(from);
        }
        if from != CURRENT_SCHEMA_VERSION - 1 {
            return Err(ComplianceError::UnexpectedSchemaVersion);
        }
        // v1 -> v2: no stored data layout changes; only the version marker is bumped.
        env.storage()
            .instance()
            .set(&DataKey::SchemaVersion, &CURRENT_SCHEMA_VERSION);
        env.events().publish(
            (Symbol::new(&env, "schema_migrated"),),
            (from, CURRENT_SCHEMA_VERSION),
        );
        Ok(CURRENT_SCHEMA_VERSION)
    }

    /// Allow an address until a specific ledger timestamp (seconds since epoch).
    ///
    /// After `expires_at`, [`is_allowed`](Self::is_allowed) returns `false` even if
    /// the `Allowed` flag is set.
    ///
    /// A `expires_at` that is already in the past (or equal to the current ledger
    /// timestamp) is accepted rather than rejected: the address is recorded as
    /// allowed, but [`is_allowed`](Self::is_allowed) evaluates the expiry lazily on
    /// every read, so it immediately reports `false`. This is a deliberate silent
    /// no-op-allow rather than an error, keeping the entrypoint idempotent for
    /// callers that pass a computed/stale timestamp.
    ///
    /// # Parameters
    /// - `admin`: Current administrator. Must authorize this call.
    /// - `address`: The address to allow temporarily.
    /// - `expires_at`: Unix timestamp (seconds) after which the allowance expires.
    ///
    /// # Errors
    /// - [`ComplianceError::Unauthorized`] if `admin` is not the stored administrator.
    /// - [`ComplianceError::ContractPaused`] if the contract is paused.
    ///
    /// # Events
    /// Publishes `("address_allowed_until",) → (address, expires_at)`.
    pub fn allow_address_until(
        env: Env,
        admin: Address,
        address: Address,
        expires_at: u64,
    ) -> Result<(), ComplianceError> {
        Self::require_admin(&env, &admin)?;
        Self::require_not_paused(&env)?;
        env.storage()
            .persistent()
            .set(&DataKey::Allowed(address.clone()), &true);
        Self::bump_persistent_ttl(&env, &DataKey::Allowed(address.clone()));
        env.storage()
            .persistent()
            .set(&DataKey::AllowedUntil(address.clone()), &expires_at);
        Self::bump_persistent_ttl(&env, &DataKey::AllowedUntil(address.clone()));
        Self::append_status_history(&env, &address, AddressState::Allowed, &admin);
        Self::track_address(&env, &address)?;
        env.events().publish(
            (Symbol::new(&env, "address_allowed_until"),),
            (address, expires_at),
        );
        Ok(())
    }

    /// Initiate a two-step admin transfer. The pending admin must call
    /// [`accept_admin`](Self::accept_admin) to complete the handover.
    ///
    /// Calling this again before the pending admin accepts fully **supersedes** the
    /// previous nomination — `PendingAdmin` is a plain overwrite, not a queue. So a
    /// lost or compromised pending-admin key does not leave the contract stuck: the
    /// current admin can simply call `transfer_admin` again with a fresh address to
    /// replace it, with no separate expiry/timeout mechanism required.
    ///
    /// # Parameters
    /// - `admin`: Current administrator. Must authorize this call.
    /// - `new_admin`: The address being nominated as the next administrator.
    ///
    /// Not gated behind [`require_not_paused`](Self::require_not_paused): admin-role
    /// management is orthogonal to the allow/block mutations that pause is meant to
    /// stop, and must remain available even while paused (e.g. to hand control to a
    /// recovery admin during an incident).
    ///
    /// # Errors
    /// - [`ComplianceError::Unauthorized`] if `admin` is not the stored administrator.
    ///
    /// # Events
    /// Publishes `("admin_transfer_initiated",) → new_admin`.
    pub fn transfer_admin(
        env: Env,
        admin: Address,
        new_admin: Address,
    ) -> Result<(), ComplianceError> {
        Self::require_admin(&env, &admin)?;
        env.storage()
            .instance()
            .set(&DataKey::PendingAdmin, &new_admin);
        env.storage().instance().set(&DataKey::PendingAdminExpiry, &(env.ledger().timestamp() + PENDING_ADMIN_EXPIRY_SECS));
        env.events()
            .publish((Symbol::new(&env, "admin_transfer_initiated"),), new_admin);
        Ok(())
    }

    /// Cancel a pending admin transfer before it is accepted (#611).
    ///
    /// Clears `PendingAdmin` so the nominated address can no longer call
    /// [`accept_admin`](Self::accept_admin). Not gated behind pause.
    ///
    /// # Errors
    /// - [`ComplianceError::Unauthorized`] if `admin` is not the stored administrator.
    ///
    /// # Panics
    /// Returns [`ComplianceError::NoPendingAdmin`] if there is no pending transfer.
    ///
    /// # Events
    /// Publishes `("admin_transfer_cancelled",) → pending_admin`.
    pub fn cancel_admin_transfer(env: Env, admin: Address) -> Result<(), ComplianceError> {
        Self::require_admin(&env, &admin)?;
        let pending: Address = env
            .storage()
            .instance()
            .get(&DataKey::PendingAdmin)
            .ok_or(ComplianceError::NoPendingAdmin)?;
        env.storage().instance().remove(&DataKey::PendingAdmin);
        env.storage().instance().remove(&DataKey::PendingAdminExpiry);
        env.events()
            .publish((Symbol::new(&env, "admin_transfer_cancelled"),), pending);
        Ok(())
    }

    /// Complete the admin transfer initiated by [`transfer_admin`](Self::transfer_admin).
    ///
    /// Must be called by the pending admin to activate the new admin role.
    /// Like `transfer_admin`, this is not gated behind `require_not_paused` and
    /// works while the contract is paused.
    ///
    /// # Parameters
    /// - `new_admin`: The pending administrator. Must authorize this call.
    ///
    /// # Errors
    /// - [`ComplianceError::Unauthorized`] if `new_admin` does not match the stored pending admin.
    ///
    /// - [`ComplianceError::NoPendingAdmin`] if [`transfer_admin`](Self::transfer_admin) was never called.
    ///
    /// # Events
    /// Publishes `("admin_transferred",) → new_admin`.
    pub fn accept_admin(env: Env, new_admin: Address) -> Result<(), ComplianceError> {
        new_admin.require_auth();
        let pending: Address = env
            .storage()
            .instance()
            .get(&DataKey::PendingAdmin)
            .ok_or(ComplianceError::NoPendingAdmin)?;
        if pending != new_admin {
            return Err(ComplianceError::Unauthorized);
        }
        env.storage().instance().set(&DataKey::Admin, &new_admin);
        env.storage().instance().remove(&DataKey::PendingAdmin);
        env.events()
            .publish((Symbol::new(&env, "admin_transferred"),), new_admin);
        Ok(())
    }

    /// Remove the block flag and explicitly allow an address, clearing all related records.
    ///
    /// Clears the address to a clean state by removing the `Blocked` flag and its
    /// `BlockedUntil` expiry, `BlockReason` and `BlockedBy` provenance, plus any
    /// `Tier` and `AllowedUntil` expiry, then sets `Allowed` to `true`. Permitted
    /// even while paused (emergency policy).
    ///
    /// The admin may clear any block, including operator-placed ones. An operator may
    /// only clear a block it placed itself: a block placed by the admin — the
    /// sanctions case — is reversed by the admin only (#604). A block with no recorded
    /// placer predates provenance tracking and is treated as admin-placed, so the
    /// check fails closed.
    ///
    /// # Parameters
    /// - `caller`: The admin, or the operator clearing a block it placed. Must authorize.
    /// - `address`: The address to clear.
    ///
    /// # Errors
    /// - [`ComplianceError::Unauthorized`] if `caller` is neither admin nor operator.
    /// - [`ComplianceError::OperatorCannotClearAdminBlock`] if an operator tries to clear
    ///   an admin-placed block.
    ///
    /// # Events
    /// Publishes `("address_cleared",) → address`.
    pub fn clear_address(
        env: Env,
        caller: Address,
        address: Address,
    ) -> Result<(), ComplianceError> {
        Self::require_admin_or_operator(&env, &caller)?;
        if !Self::is_admin(&env, &caller) {
            Self::require_operator_placed_block(&env, &caller, &address)?;
        }
        let was_blocked: bool = env
            .storage()
            .persistent()
            .get(&DataKey::Blocked(address.clone()))
            .unwrap_or(false);
        let was_allowed: bool = env
            .storage()
            .persistent()
            .get(&DataKey::Allowed(address.clone()))
            .unwrap_or(false);
        env.storage()
            .persistent()
            .set(&DataKey::Blocked(address.clone()), &false);
        Self::bump_persistent_ttl(&env, &DataKey::Blocked(address.clone()));
        env.storage()
            .persistent()
            .remove(&DataKey::BlockedUntil(address.clone()));
        // Clear block reason and provenance: a later block records its own
        // placer, and a stale one would misattribute it.
        env.storage()
            .persistent()
            .remove(&DataKey::BlockReason(address.clone()));
        env.storage()
            .persistent()
            .remove(&DataKey::BlockedBy(address.clone()));
        env.storage()
            .persistent()
            .set(&DataKey::Allowed(address.clone()), &true);
        Self::bump_persistent_ttl(&env, &DataKey::Allowed(address.clone()));
        // Clear allow expiry
        env.storage()
            .persistent()
            .remove(&DataKey::AllowedUntil(address.clone()));
        // Clear tier
        env.storage()
            .persistent()
            .remove(&DataKey::Tier(address.clone()));
        if was_blocked {
            let count: u64 = env
                .storage()
                .instance()
                .get(&DataKey::BlockCount)
                .unwrap_or(0u64);
            env.storage()
                .instance()
                .set(&DataKey::BlockCount, &count.saturating_sub(1));
        }
        if !was_allowed {
            let count: u64 = env
                .storage()
                .instance()
                .get(&DataKey::AllowCount)
                .unwrap_or(0u64);
            env.storage()
                .instance()
                .set(&DataKey::AllowCount, &count.saturating_add(1));
        }
        Self::append_status_history(&env, &address, AddressState::Allowed, &caller);
        Self::track_address(&env, &address)?;
        env.events()
            .publish((Symbol::new(&env, "address_cleared"),), address);
        Ok(())
    }

    /// Remove the allowed status for an address without blocking it.
    /// This is a soft de-listing: the address is removed from the allowlist
    /// but not placed on the blocklist, so it can be re-allowed later.
    pub fn revoke_allow(env: Env, admin: Address, address: Address) -> Result<(), ComplianceError> {
        Self::require_admin(&env, &admin)?;
        Self::require_not_paused(&env)?;
        env.storage()
            .persistent()
            .remove(&DataKey::Allowed(address.clone()));
        env.storage()
            .persistent()
            .remove(&DataKey::AllowedUntil(address.clone()));
        Self::append_status_history(&env, &address, AddressState::Blocked, &admin);
        Self::track_address(&env, &address)?;
        env.events()
            .publish((Symbol::new(&env, "address_revoked"),), address);
        Ok(())
    }

    /// Pause the contract without a specific reason; `get_pause_reason` then
    /// reports `none`.
    ///
    /// Keeps the one-argument `pause(admin)` shape every pausable contract in
    /// the protocol shares, which `settlement-workflow`'s `emergency_pause_all`
    /// relies on to pause all targets uniformly. Use
    /// [`pause_with_reason`](Self::pause_with_reason) to record why.
    ///
    /// # Events
    /// Publishes `("compliance_paused",) → (admin, reason)`.
    pub fn pause(env: Env, admin: Address) -> Result<(), ComplianceError> {
        let reason = soroban_sdk::symbol_short!("none");
        Self::pause_with_reason(env, admin, reason)
    }

    /// Pause the contract, recording a short reason code (e.g. `maintenance`,
    /// `incident`, `investigation`) readable via `get_pause_reason`.
    ///
    /// # Events
    /// Publishes `("compliance_paused",) → (admin, reason)`.
    pub fn pause_with_reason(
        env: Env,
        admin: Address,
        reason: Symbol,
    ) -> Result<(), ComplianceError> {
        Self::require_admin(&env, &admin)?;
        env.storage().instance().set(&DataKey::Paused, &true);
        env.storage().instance().set(&DataKey::PauseReason, &reason);
        env.events()
            .publish((Symbol::new(&env, "compliance_paused"),), (admin, reason));
        Ok(())
    }

    /// Returns the reason code of the active pause, or `None` if not paused.
    pub fn get_pause_reason(env: Env) -> Option<Symbol> {
        env.storage().instance().get(&DataKey::PauseReason)
    }

    /// Commit (or rotate) the Merkle root of a bulk-imported blocklist. Replaces any
    /// previous root; passing a new root is how a list update is rotated in.
    /// Permitted while paused (emergency policy, same as `block_address`).
    ///
    /// Leaves are `sha256(address.to_xdr())`; internal nodes hash the sorted pair
    /// `sha256(min(a, b) || max(a, b))`. See `docs/compliance-sanctions-design.md`.
    ///
    /// # Events
    /// Publishes `("blocklist_root_set",) → root`.
    pub fn set_blocklist_root(
        env: Env,
        admin: Address,
        root: BytesN<32>,
    ) -> Result<(), ComplianceError> {
        Self::require_admin(&env, &admin)?;
        env.storage().instance().set(&DataKey::BlocklistRoot, &root);
        env.events()
            .publish((Symbol::new(&env, "blocklist_root_set"),), root);
        Ok(())
    }

    /// Returns the committed blocklist Merkle root, if any.
    pub fn get_blocklist_root(env: Env) -> Option<BytesN<32>> {
        env.storage().instance().get(&DataKey::BlocklistRoot)
    }

    /// Returns `true` if `address` is individually blocked (`is_blocked`) or `proof`
    /// proves its membership in the committed blocklist Merkle root.
    pub fn is_blocked_with_proof(env: Env, address: Address, proof: Vec<BytesN<32>>) -> bool {
        if Self::is_blocked(env.clone(), address.clone()) {
            return true;
        }
        if proof.len() > 32 {
            return false;
        }
        let root: BytesN<32> = match env.storage().instance().get(&DataKey::BlocklistRoot) {
            Some(r) => r,
            None => return false,
        };
        let mut node: BytesN<32> = env.crypto().sha256(&address.to_xdr(&env)).into();
        for sibling in proof.iter() {
            let (a, b) = if node.to_array() <= sibling.to_array() {
                (node, sibling)
            } else {
                (sibling, node)
            };
            let mut buf = Bytes::from_array(&env, &a.to_array());
            buf.extend_from_array(&b.to_array());
            node = env.crypto().sha256(&buf).into();
        }
        node == root
    }

    /// Resume normal operation after a pause.
    ///
    /// # Parameters
    /// - `admin`: Current administrator. Must authorize this call.
    ///
    /// # Errors
    /// - [`ComplianceError::Unauthorized`] if `admin` is not the stored administrator.
    ///
    /// # Events
    /// Publishes `("compliance_unpaused",) → admin`.
    pub fn unpause(env: Env, admin: Address) -> Result<(), ComplianceError> {
        Self::require_admin(&env, &admin)?;
        env.storage().instance().set(&DataKey::Paused, &false);
        env.storage().instance().remove(&DataKey::PauseReason);
        env.events()
            .publish((Symbol::new(&env, "compliance_unpaused"),), admin);
        Ok(())
    }

    /// Returns `true` while the contract is paused. Read-only, no auth required.
    pub fn is_paused(env: Env) -> bool {
        env.storage()
            .instance()
            .get(&DataKey::Paused)
            .unwrap_or(false)
    }

    /// Assign an operator address. Only admin may call this.
    /// Not gated behind `require_not_paused` — role assignment, like admin
    /// transfer, is permitted while paused.
    pub fn set_operator(
        env: Env,
        admin: Address,
        operator: Address,
    ) -> Result<(), ComplianceError> {
        Self::require_admin(&env, &admin)?;
        env.storage().instance().set(&DataKey::Operator, &operator);
        env.events()
            .publish((Symbol::new(&env, "operator_set"),), operator);
        Ok(())
    }

    /// Returns the current operator address, if one has been set.
    ///
    /// This provides off-chain tooling with a way to query the operator's identity
    /// for authorization-aware UI or monitoring, matching the protocol's pattern of
    /// exposing all admin-configured state via corresponding read entrypoints.
    pub fn get_operator(env: Env) -> Option<Address> {
        env.storage().instance().get(&DataKey::Operator)
    }

    /// Returns the current administrator, or `None` if the contract has not been
    /// initialized yet. No auth required (read-only).
    pub fn get_admin(env: Env) -> Option<Address> {
        env.storage().instance().get(&DataKey::Admin)
    }

    /// Returns the staged pending administrator for an in-progress two-step
    /// transfer (`transfer_admin` / `accept_admin`), or `None` when no nomination
    /// is outstanding — including after a completed handover or a cancellation.
    /// No auth required (read-only).
    pub fn get_pending_admin(env: Env) -> Option<Address> {
        env.storage().instance().get(&DataKey::PendingAdmin)
    }

    /// Add an operator to the bounded operator set. Only admin may call this.
    ///
    /// The operator set is stored under [`DataKey::Operators`] and is bounded by
    /// [`MAX_OPERATORS`]. Adding an address that is already in the set is a no-op
    /// (idempotent). Not gated behind `require_not_paused` — role management is
    /// permitted while paused (same policy as `transfer_admin`).
    ///
    /// # Parameters
    /// - `admin`: Current administrator. Must authorize this call.
    /// - `operator`: The address to add to the operator set.
    ///
    /// # Errors
    /// - [`ComplianceError::Unauthorized`] if `admin` is not the stored administrator.
    /// - [`ComplianceError::OperatorSetFull`] if the set already contains [`MAX_OPERATORS`]
    ///   distinct operators.
    ///
    /// # Events
    /// Publishes `("operator_added",) → operator`.
    pub fn add_operator(
        env: Env,
        admin: Address,
        operator: Address,
    ) -> Result<(), ComplianceError> {
        Self::require_admin(&env, &admin)?;
        let mut operators: Vec<Address> = env
            .storage()
            .instance()
            .get(&DataKey::Operators)
            .unwrap_or(Vec::new(&env));
        // Idempotent: if already present, do nothing.
        for op in operators.iter() {
            if op == operator {
                return Ok(());
            }
        }
        if operators.len() >= MAX_OPERATORS {
            return Err(ComplianceError::OperatorSetFull);
        }
        operators.push_back(operator.clone());
        env.storage()
            .instance()
            .set(&DataKey::Operators, &operators);
        env.events()
            .publish((Symbol::new(&env, "operator_added"),), operator);
        Ok(())
    }

    /// Remove an operator from the bounded operator set. Only admin may call this.
    ///
    /// Removing an address that is not in the set is a no-op (idempotent). Not
    /// gated behind `require_not_paused` — role management is permitted while paused.
    ///
    /// # Parameters
    /// - `admin`: Current administrator. Must authorize this call.
    /// - `operator`: The address to remove from the operator set.
    ///
    /// # Errors
    /// - [`ComplianceError::Unauthorized`] if `admin` is not the stored administrator.
    ///
    /// # Events
    /// Publishes `("operator_removed",) → operator` if the address was present.
    pub fn remove_operator(
        env: Env,
        admin: Address,
        operator: Address,
    ) -> Result<(), ComplianceError> {
        Self::require_admin(&env, &admin)?;
        let operators: Vec<Address> = env
            .storage()
            .instance()
            .get(&DataKey::Operators)
            .unwrap_or(Vec::new(&env));
        let mut new_operators = Vec::new(&env);
        let mut found = false;
        for op in operators.iter() {
            if op == operator {
                found = true;
            } else {
                new_operators.push_back(op);
            }
        }
        if found {
            env.storage()
                .instance()
                .set(&DataKey::Operators, &new_operators);
            env.events()
                .publish((Symbol::new(&env, "operator_removed"),), operator);
        }
        Ok(())
    }

    /// Returns the full bounded operator set. No auth required (read-only).
    pub fn get_operators(env: Env) -> Vec<Address> {
        env.storage()
            .instance()
            .get(&DataKey::Operators)
            .unwrap_or(Vec::new(&env))
    }

    /// Public read in operator insertion order, retaining order after removals.
    /// Returns at most MAX_OPERATORS entries; zero limit or a past-end start is empty.
    pub fn get_operators_page(env: Env, start: u32, limit: u32) -> Vec<Address> {
        let operators = Self::get_operators(env.clone());
        let mut page = Vec::new(&env);
        let end = start.saturating_add(limit).min(operators.len());
        for index in start..end {
            page.push_back(operators.get_unchecked(index));
        }
        page
    }

    /// Returns the raw expiry timestamp (seconds since epoch) for `address`, or
    /// `None` if the address has no time-limited allow entry (permanent allow or no allow).
    pub fn get_allow_expiry(env: Env, address: Address) -> Option<u64> {
        env.storage()
            .persistent()
            .get::<_, u64>(&DataKey::AllowedUntil(address))
    }

    /// Returns the bounded history of status changes for `address` (#603).
    ///
    /// Entries are returned in chronological order (oldest to newest), capped at
    /// [`MAX_STATUS_HISTORY`]. If no status changes have been recorded for the
    /// address, an empty vector is returned.
    pub fn get_address_history(env: Env, address: Address) -> Vec<StatusHistoryEntry> {
        env.storage()
            .persistent()
            .get(&DataKey::StatusHistory(address))
            .unwrap_or_else(|| Vec::new(&env))
    }

    /// Sweep tracked addresses for lapsed time-bound allow entries.
    ///
    /// `is_allowed` checks `AllowedUntil` lazily on every read, so there is
    /// otherwise no discrete moment at which an expiry "happens" and no event is
    /// emitted when a time-bound allow naturally lapses. This entrypoint gives
    /// callers/indexers an explicit point to trigger and observe that transition:
    /// for every tracked address whose `AllowedUntil` has passed, it clears the
    /// `Allowed` flag, removes the expiry, and publishes `("address_allow_expired",) → address`.
    ///
    /// The `limit` parameter caps how many *expired* entries are processed in a
    /// single invocation so that callers can stay within the Soroban CPU and
    /// memory budget on large address sets (#596). Pass `0` to sweep all expired
    /// entries in one call (suitable only for small sets where the full scan fits
    /// within budget). When `limit > 0`, the caller should invoke `sweep_expired`
    /// in a loop until it returns `0` to ensure all expired entries are cleared.
    ///
    /// Returns the number of addresses swept (i.e. expired entries cleared).
    ///
    /// Not gated behind `require_not_paused`: sweeping only clears already-lapsed
    /// time-bound allows, so it is treated as bookkeeping rather than a new grant
    /// of access, and admins and operators may run it even while paused.
    pub fn sweep_expired(env: Env, admin: Address, limit: u32) -> Result<u32, ComplianceError> {
        Self::require_admin_or_operator(&env, &admin)?;
        let index = Self::address_index(&env);
        let now = env.ledger().timestamp();
        let mut swept = 0u32;
        for addr in index.iter() {
            // Stop once the caller's requested limit has been reached.
            if limit > 0 && swept >= limit {
                break;
            }
            let allowed: bool = env
                .storage()
                .persistent()
                .get(&DataKey::Allowed(addr.clone()))
                .unwrap_or(false);
            if !allowed {
                continue;
            }
            let expires_at: Option<u64> = env
                .storage()
                .persistent()
                .get(&DataKey::AllowedUntil(addr.clone()));
            if let Some(expires_at) = expires_at {
                if now >= expires_at {
                    env.storage()
                        .persistent()
                        .set(&DataKey::Allowed(addr.clone()), &false);
                    Self::bump_persistent_ttl(&env, &DataKey::Allowed(addr.clone()));
                    env.storage()
                        .persistent()
                        .remove(&DataKey::AllowedUntil(addr.clone()));
                    let count: u64 = env
                        .storage()
                        .instance()
                        .get(&DataKey::AllowCount)
                        .unwrap_or(0u64);
                    env.storage()
                        .instance()
                        .set(&DataKey::AllowCount, &count.saturating_sub(1));
                    Self::append_status_history(&env, &addr, AddressState::Expired, &admin);
                    env.events()
                        .publish((Symbol::new(&env, "address_allow_expired"),), addr.clone());
                    swept += 1;
                }
            }
        }
        Ok(swept)
    }

    /// Returns a paginated snapshot of all tracked addresses and their current state.
    /// Pass `offset=0, limit=0` to return all entries.
    pub fn export_snapshot(
        env: Env,
        admin: Address,
        offset: u32,
        limit: u32,
    ) -> Vec<(Address, AddressState)> {
        if let Err(e) = Self::require_admin(&env, &admin) {
            soroban_sdk::panic_with_error!(&env, e);
        }
        let index = Self::address_index(&env);
        let mut result = Vec::new(&env);
        let total = index.len() as u64;
        let start = offset as u64;
        if start >= total {
            return result;
        }
        // Saturating add: `start + limit` must never overflow for near-max
        // `limit` values (e.g. `u32::MAX`), and a zero limit means "all
        // remaining entries" per the documented convention.
        let end = if limit == 0 {
            total
        } else {
            start.saturating_add(limit as u64).min(total)
        };
        let mut i = start;
        while i < end {
            let addr = index.get_unchecked(i as u32);
            let state = Self::address_state(&env, &addr);
            result.push_back((addr, state));
            i += 1;
        }
        result
    }

    /// Returns a page of tracked addresses and their current state: skips the first
    /// `start` entries and returns up to `limit`, following the same pagination
    /// convention as treasury's `get_pending_settlements_page`.
    ///
    /// If `state` is `Some`, only addresses whose current compliance state matches
    /// are returned (e.g. `Some(AddressState::Blocked)` returns blocked-only pages,
    /// useful for auditors who only need the blocked set).
    pub fn export_snapshot_page(
        env: Env,
        admin: Address,
        start: u64,
        limit: u64,
        state: Option<AddressState>,
    ) -> Vec<(Address, AddressState)> {
        if let Err(e) = Self::require_admin(&env, &admin) {
            soroban_sdk::panic_with_error!(&env, e);
        }
        let total: u64 = env
            .storage()
            .instance()
            .get::<_, u32>(&DataKey::AddrIndexCount)
            .unwrap_or(0) as u64;
        let mut result = Vec::new(&env);
        if limit == 0 || start >= total {
            return result;
        }
        // Saturating add: `start + limit` must never overflow for near-max
        // `start`/`limit` values; the window is clamped to `total` so a huge
        // limit simply returns all remaining entries.
        let end = start.saturating_add(limit).min(total);
        let page_size = ADDR_INDEX_PAGE_SIZE as u64;
        if page_size == 0 {
            return Vec::new(&env);
        }
        let mut i = start;
        // Only touch the pages the requested window actually spans — cost is
        // O(window), not O(total index size).
        while i < end {
            let page_index = i / page_size;
            let page: Vec<Address> = env
                .storage()
                .persistent()
                .get(&DataKey::AddrIndexPage(page_index as u32))
                .unwrap_or(Vec::new(&env));
            // Saturating arithmetic here too: `(page_index + 1) * page_size`
            // cannot overflow for any reachable `i < total`, but saturating
            // keeps the invariant explicit and panic-free.
            let page_end = page_index
                .saturating_add(1)
                .saturating_mul(page_size)
                .min(end);
            while i < page_end {
                let addr = page.get_unchecked((i % page_size) as u32);
                let addr_state = Self::address_state(&env, &addr);
                if state.as_ref().is_none_or(|s| *s == addr_state) {
                    result.push_back((addr, addr_state));
                }
                i += 1;
            }
        }
        result
    }

    /// Admin-authenticated, insertion-ordered read of tracked addresses only.
    /// Reuses snapshot pagination, including zero-limit and saturating-end behavior.
    pub fn get_tracked_addresses_page(
        env: Env,
        admin: Address,
        start: u64,
        limit: u64,
    ) -> Vec<Address> {
        let mut addresses = Vec::new(&env);
        for (address, _) in Self::export_snapshot_page(env.clone(), admin, start, limit, None) {
            addresses.push_back(address);
        }
        addresses
    }

    /// Returns the compliance state for `address` (Allowed, Blocked, or Expired).
    /// Requires admin or operator authentication.
    pub fn address_status(
        env: Env,
        caller: Address,
        address: Address,
    ) -> Result<AddressState, ComplianceError> {
        Self::require_admin_or_operator(&env, &caller)?;
        let blocked: bool = env
            .storage()
            .persistent()
            .get(&DataKey::Blocked(address.clone()))
            .unwrap_or(false);
        if blocked {
            return Ok(AddressState::Blocked);
        }
        let allowed: bool = env
            .storage()
            .persistent()
            .get(&DataKey::Allowed(address.clone()))
            .unwrap_or(false);
        if !allowed {
            return Ok(AddressState::Blocked);
        }
        if let Some(expires_at) = env
            .storage()
            .persistent()
            .get::<_, u64>(&DataKey::AllowedUntil(address))
        {
            if env.ledger().timestamp() < expires_at {
                Ok(AddressState::Allowed)
            } else {
                Ok(AddressState::Expired)
            }
        } else {
            Ok(AddressState::Allowed)
        }
    }

    fn require_admin(env: &Env, admin: &Address) -> Result<(), ComplianceError> {
        admin.require_auth();
        // An uninitialized contract has no admin, so it fails closed as Unauthorized.
        let stored: Option<Address> = env.storage().instance().get(&DataKey::Admin);
        if stored.as_ref() != Some(admin) {
            return Err(ComplianceError::Unauthorized);
        }
        Ok(())
    }

    /// Returns `true` if `caller` is the stored admin. Does not require auth; callers
    /// use it to branch on privilege *after* an auth check has already run.
    ///
    /// Compares against `Some(admin)` rather than unwrapping: a missing admin entry
    /// means nothing is privileged, which fails closed.
    fn is_admin(env: &Env, caller: &Address) -> bool {
        env.storage().instance().get::<_, Address>(&DataKey::Admin) == Some(caller.clone())
    }

    /// Records `placer` as the address that placed the block on `address` (#604).
    fn record_block_placer(env: &Env, address: &Address, placer: &Address) {
        env.storage()
            .persistent()
            .set(&DataKey::BlockedBy(address.clone()), placer);
        Self::bump_persistent_ttl(env, &DataKey::BlockedBy(address.clone()));
    }

    /// Enforces that `caller` may reverse the block on `address` (#604).
    ///
    /// An operator may only clear a block it placed itself. Anything else is refused:
    /// a block placed by the admin returns the dedicated
    /// [`ComplianceError::OperatorCannotClearAdminBlock`], and a block with no recorded
    /// placer (placed before provenance tracking existed) is treated as admin-placed,
    /// so this check fails closed rather than granting an operator a blanket unblock.
    fn require_operator_placed_block(
        env: &Env,
        caller: &Address,
        address: &Address,
    ) -> Result<(), ComplianceError> {
        match Self::block_placer(env, address) {
            // The operator placed this block itself: it may undo its own action.
            Some(placer) if &placer == caller => Ok(()),
            // Attributed to some other caller — the admin, in the case this guards.
            Some(_) => Err(ComplianceError::OperatorCannotClearAdminBlock),
            // No provenance: either the address is not blocked at all, or the block
            // predates provenance tracking. Both are refused.
            None => Err(ComplianceError::Unauthorized),
        }
    }

    /// Returns the recorded block placer, or `None` when there is no active block.
    /// Falls back to the stored admin for blocks placed before provenance tracking,
    /// so a legacy block is attributed to the role that could always clear it.
    fn block_placer(env: &Env, address: &Address) -> Option<Address> {
        let blocked: bool = env
            .storage()
            .persistent()
            .get(&DataKey::Blocked(address.clone()))
            .unwrap_or(false);
        if !blocked {
            return None;
        }
        match env
            .storage()
            .persistent()
            .get::<_, Address>(&DataKey::BlockedBy(address.clone()))
        {
            Some(placer) => Some(placer),
            None => env.storage().instance().get(&DataKey::Admin),
        }
    }

    fn require_admin_or_operator(env: &Env, caller: &Address) -> Result<(), ComplianceError> {
        caller.require_auth();
        let stored_admin: Option<Address> = env.storage().instance().get(&DataKey::Admin);
        if stored_admin.as_ref() == Some(caller) {
            return Ok(());
        }
        // Check the bounded operator set (multi-operator support, #595).
        let operators: Vec<Address> = env
            .storage()
            .instance()
            .get(&DataKey::Operators)
            .unwrap_or(Vec::new(env));
        for op in operators.iter() {
            if op == *caller {
                return Ok(());
            }
        }
        // Fallback: also accept the legacy single-operator key for backward compatibility.
        if let Some(operator) = env
            .storage()
            .instance()
            .get::<_, Address>(&DataKey::Operator)
        {
            if operator == *caller {
                return Ok(());
            }
        }
        Err(ComplianceError::Unauthorized)
    }

    /// Enforces [`BULK_OP_COOLDOWN_SECS`] between successive calls keyed by `key`
    /// (a `LastBulkAllow`/`LastBulkBlock` variant), and records `now` as the new
    /// last-call timestamp on success.
    fn check_bulk_op_cooldown(env: &Env, key: DataKey) -> Result<(), ComplianceError> {
        let now = env.ledger().timestamp();
        if let Some(last) = env.storage().instance().get::<_, u64>(&key) {
            if now < last.saturating_add(BULK_OP_COOLDOWN_SECS) {
                return Err(ComplianceError::BulkOperationCooldown);
            }
        }
        env.storage().instance().set(&key, &now);
        Ok(())
    }

    fn require_not_paused(env: &Env) -> Result<(), ComplianceError> {
        let paused: bool = env
            .storage()
            .instance()
            .get(&DataKey::Paused)
            .unwrap_or(false);
        if paused {
            return Err(ComplianceError::ContractPaused);
        }
        Ok(())
    }

    /// Compute the current [`AddressState`] for a single address without auth.
    #[allow(dead_code)]
    fn address_state(env: &Env, addr: &Address) -> AddressState {
        let blocked: bool = env
            .storage()
            .persistent()
            .get(&DataKey::Blocked(addr.clone()))
            .unwrap_or(false);
        if blocked {
            return AddressState::Blocked;
        }
        let allowed: bool = env
            .storage()
            .persistent()
            .get(&DataKey::Allowed(addr.clone()))
            .unwrap_or(false);
        if !allowed {
            return AddressState::Blocked;
        }
        if let Some(expires_at) = env
            .storage()
            .persistent()
            .get::<_, u64>(&DataKey::AllowedUntil(addr.clone()))
        {
            if env.ledger().timestamp() < expires_at {
                AddressState::Allowed
            } else {
                AddressState::Expired
            }
        } else {
            AddressState::Allowed
        }
    }

    /// Appends `address` to the paged address index if not already present.
    ///
    /// O(1) amortised: membership is a single `AddrTracked` lookup and only the
    /// tail page is rewritten, so this stays cheap even as the index approaches
    /// [`MAX_TRACKED_ADDRESSES`].
    ///
    /// # Errors
    /// - [`ComplianceError::AddressIndexFull`] if `address` is new and the index has
    ///   already reached [`MAX_TRACKED_ADDRESSES`].
    fn track_address(env: &Env, address: &Address) -> Result<(), ComplianceError> {
        if env
            .storage()
            .persistent()
            .has(&DataKey::AddrTracked(address.clone()))
        {
            return Ok(());
        }
        let count: u32 = env
            .storage()
            .instance()
            .get(&DataKey::AddrIndexCount)
            .unwrap_or(0);
        if count >= MAX_TRACKED_ADDRESSES {
            return Err(ComplianceError::AddressIndexFull);
        }
        let page_key = DataKey::AddrIndexPage(count / ADDR_INDEX_PAGE_SIZE);
        let mut page: Vec<Address> = env
            .storage()
            .persistent()
            .get(&page_key)
            .unwrap_or(Vec::new(env));
        page.push_back(address.clone());
        env.storage().persistent().set(&page_key, &page);
        Self::bump_persistent_ttl(env, &page_key);
        env.storage()
            .persistent()
            .set(&DataKey::AddrTracked(address.clone()), &());
        Self::bump_persistent_ttl(env, &DataKey::AddrTracked(address.clone()));
        env.storage()
            .instance()
            .set(&DataKey::AddrIndexCount, &(count + 1));
        Ok(())
    }

    /// Rebuilds the full ordered address index by concatenating its pages, in
    /// insertion order. Used by the snapshot/export and sweep paths, which need
    /// to walk every tracked address; `track_address` never calls this.
    fn address_index(env: &Env) -> Vec<Address> {
        let count: u32 = env
            .storage()
            .instance()
            .get(&DataKey::AddrIndexCount)
            .unwrap_or(0);
        let mut all = Vec::new(env);
        let pages = count.div_ceil(ADDR_INDEX_PAGE_SIZE);
        for p in 0..pages {
            let page: Vec<Address> = env
                .storage()
                .persistent()
                .get(&DataKey::AddrIndexPage(p))
                .unwrap_or(Vec::new(env));
            for addr in page.iter() {
                all.push_back(addr);
            }
        }
        all
    }

    /// Appends a new status change entry to `address`'s bounded history log (#603).
    ///
    /// If the log has reached [`MAX_STATUS_HISTORY`], the oldest entry is dropped
    /// so that storage growth per address remains strictly bounded.
    fn append_status_history(env: &Env, address: &Address, status: AddressState, actor: &Address) {
        let key = DataKey::StatusHistory(address.clone());
        let mut history: Vec<StatusHistoryEntry> = env
            .storage()
            .persistent()
            .get(&key)
            .unwrap_or_else(|| Vec::new(env));

        while history.len() >= MAX_STATUS_HISTORY {
            history.pop_front();
        }

        history.push_back(StatusHistoryEntry {
            status,
            timestamp: env.ledger().timestamp(),
            actor: actor.clone(),
        });

        env.storage().persistent().set(&key, &history);
    }
}

#[cfg(test)]
extern crate std;
