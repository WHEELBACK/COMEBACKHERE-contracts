#![no_std]
#![allow(deprecated)]

use compliance_client::ComplianceClient;
use multisig::{Settlement, SettlementStatus};
use soroban_sdk::{
    contract, contractclient, contractimpl, contracttype, token::TokenClient, Address, BytesN, Env,
    String, Symbol, Vec,
};

pub mod errors;
pub mod invariants;
pub mod ttl;

pub use errors::{TreasuryError, WorkflowError};

/// Cross-contract call surface this crate needs from the treasury contract.
/// `#[contractclient]` on a bare trait generates only an invocation client, not
/// a dependency on the `comebackhere-treasury` implementation crate, so this
/// contract doesn't statically link treasury's wasm exports (`pause`,
/// `unpause`, ...) alongside its own. See the `compliance_client` crate for
/// the same pattern, and Cargo.toml for why `treasury` is dev-only here.
#[contractclient(name = "TreasuryOnlyClient")]
pub trait TreasuryInterface {
    fn execute_settlement(env: Env, signer: Address, settlement_id: u64, token_contract: Address);
    fn get_signer_weight(env: Env, signer: Address) -> u32;
    /// Read-only: used to attach the settled amount to the workflow's own summary
    /// event, so indexers don't have to correlate against `settlement_executed` to
    /// learn how much moved (#614).
    fn get_settlement(env: Env, settlement_id: u64) -> Settlement;
}

/// The pause surface shared by every protocol contract this workflow can
/// coordinate: the invoice, treasury and compliance contracts all expose
/// `pause(admin)` / `unpause(admin)` with the same shape, so one thin client
/// covers all three.
///
/// `#[contractclient]` is used for the same reason as [`TreasuryInterface`]:
/// depending on an implementation crate would statically link its wasm exports
/// and collide with this contract's own `pause` symbol. Only the two pause
/// entrypoints are declared, so the orchestrator's authority over the rest of the
/// protocol is exactly "stop it", and nothing more.
///
/// Both methods are declared as returning `()`, which is what the generated
/// client expects for `invoice::pause -> Result<(), InvoiceError>`,
/// `treasury::pause -> ()` and `compliance::pause -> Result<(), ContractError>`:
/// the host unwraps a `Result` return and traps on `Err`, so a refusal to pause
/// surfaces as a failed invocation rather than being silently ignored.
#[contractclient(name = "PausableContractClient")]
pub trait PausableInterface {
    fn pause(env: Env, admin: Address);
    fn unpause(env: Env, admin: Address);
}

/// Largest number of contracts a single `emergency_pause_all` may fan out to.
///
/// Bounded because the fan-out is a sequence of cross-contract invocations: an
/// unbounded one could exhaust the instruction budget part-way through, abandoning
/// the protocol mid-incident with an unknown pause state. Eight comfortably
/// covers this repository's contracts with room to grow.
pub const MAX_PAUSE_TARGETS: u32 = 8;

/// Storage keys for the workflow contract.
///
/// `ComplianceId` / `TreasuryId` pin the compliance and treasury instances this
/// workflow trusts; they are set once at initialization (#364) so the contract
/// enforces which instances it uses rather than trusting whatever a caller
/// supplies per-call. `ExecutedSettlements` is the ordered list of settlement
/// IDs executed through this (compliance-gated) workflow, as opposed to executed
/// directly against treasury — see `get_executed_settlement_ids_page` (#373).
///
/// `EmergencyPauseAdmin` / `EmergencyPauseTargets` / `EmergencyPausedAt` back the
/// emergency pause coordination added in #73 and follow the same one-shot trust
/// model as `ComplianceId`/`TreasuryId`: the target set and the address allowed
/// to trigger it are pinned once and cannot then be redirected per-call.
#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    ExecutedSettlements,
    ComplianceId,
    TreasuryId,
    /// Address allowed to call `emergency_pause_all` and `resume_all`.
    EmergencyPauseAdmin,
    /// Ordered list of contract addresses `emergency_pause_all` fans out to.
    EmergencyPauseTargets,
    /// Ledger timestamp of the last successful `emergency_pause_all`, or absent
    /// while no emergency pause is active. Doubles as the flag that blocks
    /// reconfiguration and `resume_all` while an incident is open.
    EmergencyPausedAt,
    /// Targets that were already paused before `emergency_pause_all` ran.
    /// `resume_all` skips these so it only reverses its own sweep.
    AlreadyPaused,
    /// The active administrator. Set once at initialization and thereafter only
    /// changed through `accept_admin`. See #621.
    Admin,
    /// Staged address for the two-step admin transfer (`transfer_admin` /
    /// `accept_admin`). See #621.
    PendingAdmin,
    /// Circuit-breaker flag — when `true`, both `execute_with_compliance*`
    /// entrypoints are rejected (#616).
    Paused,
    /// Short reason code recorded by `pause_with_reason`, or absent when the
    /// workflow is not paused with a reason. Cleared by `pause` and `unpause`.
    PauseReason,
    /// Storage/ABI schema version (`SCHEMA_VERSION`). Written once by the
    /// constructor and read by `get_schema_version`. See `docs/STORAGE_VERSIONING.md`.
    SchemaVersion,
}

/// Storage/ABI schema generation written at construction and reported by
/// `get_schema_version`. Bump on backwards-incompatible `DataKey` layout or
/// entrypoint ABI changes.
pub(crate) const SCHEMA_VERSION: u32 = 1;

/// Reference on-chain implementation of the `SettlementWorkflow` role described in
/// `ARCHITECTURE.md`: gates `Treasury::execute_settlement` behind
/// `Compliance::is_allowed`. Treasury does not consult compliance itself, so this
/// contract is the enforcement point for the compliance gate in the payment lifecycle.
#[contract]
pub struct SettlementWorkflowContract;

#[contractimpl]
impl SettlementWorkflowContract {
    /// Pins the compliance and treasury contract instances this workflow trusts,
    /// and records `admin` as the initial administrator.
    ///
    /// Runs exactly once as the deployment constructor (via `register_contract`
    /// with constructor args), so there is no window after deployment in which a
    /// third party could front-run `initialize` and seize control of the workflow.
    /// Because it is a constructor, it cannot be called again — there is no
    /// `AlreadyInitialized` path to hit; the constructor arguments are the
    /// pinned values for the lifetime of the contract.
    /// Emits: `workflow_initialized`.
    pub fn __constructor(env: Env, admin: Address, compliance_id: Address, treasury_id: Address) {
        admin.require_auth();
        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage()
            .instance()
            .set(&DataKey::ComplianceId, &compliance_id);
        env.storage()
            .instance()
            .set(&DataKey::TreasuryId, &treasury_id);
        env.storage()
            .instance()
            .set(&DataKey::SchemaVersion, &SCHEMA_VERSION);
        ttl::extend_instance(&env);
        env.events().publish(
            (Symbol::new(&env, "workflow_initialized"),),
            (admin, compliance_id, treasury_id),
        );
    }

    /// Nominates `new_admin` as the next administrator of this workflow (#621).
    ///
    /// Two-step, mirroring invoice's and compliance's `transfer_admin`: the
    /// handover does not take effect until `new_admin` calls
    /// [`accept_admin`](Self::accept_admin), so a typo in `new_admin` cannot
    /// permanently strand the contract with nobody able to administer it. That is
    /// the specific failure this avoids — the admin is fixed at initialization
    /// otherwise, so losing or leaking that key means redeploying.
    ///
    /// Calling this again before the nominee accepts **supersedes** the previous
    /// nomination (`PendingAdmin` is a plain overwrite, not a queue), so a lost or
    /// compromised nominee key does not leave the contract stuck.
    ///
    /// # Errors
    /// - Traps with `TreasuryError::Unauthorized` if `admin` is not the stored
    ///   administrator.
    ///
    /// Emits: `admin_transfer_initiated` so indexers can see a nomination is
    /// outstanding.
    pub fn transfer_admin(
        env: Env,
        admin: Address,
        new_admin: Address,
    ) -> Result<(), TreasuryError> {
        Self::require_admin(&env, &admin)?;
        env.storage()
            .instance()
            .set(&DataKey::PendingAdmin, &new_admin);
        invariants::enforce(&env);
        ttl::extend_instance(&env);
        env.events()
            .publish((Symbol::new(&env, "admin_transfer_initiated"),), new_admin);
        Ok(())
    }

    /// Completes the handover started by
    /// [`transfer_admin`](Self::transfer_admin) (#621).
    ///
    /// Must be called by the nominee, who must authorize it, and the stored
    /// nomination must match. Only then does the admin role move.
    ///
    /// # Errors
    /// - Traps with `TreasuryError::NoPendingAdmin` if no nomination is
    ///   outstanding — including after a completed handover, since
    ///   `PendingAdmin` is cleared on success and a transfer is not repeatable
    ///   until the admin initiates a new one.
    /// - Traps with `TreasuryError::Unauthorized` if `new_admin` is not the
    ///   nominee.
    ///
    /// Emits: `admin_transferred`.
    pub fn accept_admin(env: Env, new_admin: Address) -> Result<(), TreasuryError> {
        new_admin.require_auth();
        let pending: Address = env
            .storage()
            .instance()
            .get(&DataKey::PendingAdmin)
            .ok_or(TreasuryError::NoPendingAdmin)?;
        if pending != new_admin {
            return Err(TreasuryError::Unauthorized);
        }
        env.storage().instance().set(&DataKey::Admin, &new_admin);
        env.storage().instance().remove(&DataKey::PendingAdmin);
        invariants::enforce(&env);
        ttl::extend_instance(&env);
        env.events()
            .publish((Symbol::new(&env, "admin_transferred"),), new_admin);
        Ok(())
    }

    /// Returns the pinned `(compliance, treasury)` instances, trapping with
    /// `NotConfigured` if either is missing or `InvariantViolation` if they are
    /// the same contract or the workflow itself (#873).
    fn pinned_contracts(env: &Env) -> (Address, Address) {
        invariants::checked_pinned_contracts(env)
            .unwrap_or_else(|e| soroban_sdk::panic_with_error!(env, e))
    }

    /// Post-condition of a successful treasury execution (#873): the settlement
    /// must now be `Executed`. Anything else means treasury and workflow
    /// disagree about what happened, so the invocation is reverted instead of
    /// emitting a `settlement_workflow_executed` event for it.
    fn require_executed(env: &Env, settlement: &Settlement) {
        if settlement.status != SettlementStatus::Executed {
            soroban_sdk::panic_with_error!(env, WorkflowError::SettlementNotExecuted);
        }
    }

    /// Returns the pinned compliance contract instance so ops can confirm
    /// on-chain which compliance contract the workflow calls (#775).
    ///
    /// Errors: `NotConfigured` if the workflow has not been initialized.
    pub fn get_compliance_id(env: Env) -> Result<Address, WorkflowError> {
        env.storage()
            .instance()
            .get(&DataKey::ComplianceId)
            .ok_or(WorkflowError::NotConfigured)
    }

    /// Returns the pinned treasury contract instance so ops can confirm
    /// on-chain which treasury contract the workflow calls (#775).
    ///
    /// Errors: `NotConfigured` if the workflow has not been initialized.
    pub fn get_treasury_id(env: Env) -> Result<Address, WorkflowError> {
        env.storage()
            .instance()
            .get(&DataKey::TreasuryId)
            .ok_or(WorkflowError::NotConfigured)
    }

    /// Returns the storage/ABI schema version written at construction, so
    /// upgrade verification can match it against the expected generation.
    /// Returns `0` only if the constructor never ran (no version recorded).
    pub fn get_schema_version(env: Env) -> u32 {
        env.storage()
            .instance()
            .get(&DataKey::SchemaVersion)
            .unwrap_or(0)
    }

    /// Pauses the workflow (admin-only, #616): both `execute_with_compliance*`
    /// entrypoints trap with `ContractPaused` until `unpause` is called.
    /// Clears any reason recorded by a previous `pause_with_reason`.
    /// Emits: `settlement_workflow_paused`.
    pub fn pause(env: Env, admin: Address) -> Result<(), TreasuryError> {
        Self::require_admin(&env, &admin)?;
        env.storage().instance().set(&DataKey::Paused, &true);
        env.storage().instance().remove(&DataKey::PauseReason);
        ttl::extend_instance(&env);
        env.events()
            .publish((Symbol::new(&env, "settlement_workflow_paused"),), admin);
        Ok(())
    }

    /// Pauses the workflow and records a short reason code (admin-only), so an
    /// emergency pause is auditable with context. Behaves exactly like `pause`
    /// otherwise.
    /// Emits: `settlement_workflow_paused` (as `pause`) and `workflow_pause_reason`
    /// with `(admin, reason)`.
    pub fn pause_with_reason(
        env: Env,
        admin: Address,
        reason: Symbol,
    ) -> Result<(), TreasuryError> {
        Self::require_admin(&env, &admin)?;
        env.storage().instance().set(&DataKey::Paused, &true);
        env.storage().instance().set(&DataKey::PauseReason, &reason);
        ttl::extend_instance(&env);
        env.events()
            .publish((Symbol::new(&env, "settlement_workflow_paused"),), admin.clone());
        env.events()
            .publish((Symbol::new(&env, "workflow_pause_reason"),), (admin, reason));
        Ok(())
    }

    /// Resumes normal operation after a pause (admin-only, #616).
    /// Clears any stored pause reason.
    /// Emits: `settlement_workflow_unpaused`.
    pub fn unpause(env: Env, admin: Address) -> Result<(), TreasuryError> {
        Self::require_admin(&env, &admin)?;
        env.storage().instance().set(&DataKey::Paused, &false);
        env.storage().instance().remove(&DataKey::PauseReason);
        ttl::extend_instance(&env);
        env.events()
            .publish((Symbol::new(&env, "settlement_workflow_unpaused"),), admin);
        Ok(())
    }

    /// Returns `true` while the workflow is paused (#616).
    pub fn is_paused(env: Env) -> bool {
        Self::is_paused_flag(&env)
    }

    /// Returns the reason recorded by the active `pause_with_reason`, or `None`
    /// when the workflow is not paused with a reason.
    pub fn get_pause_reason(env: Env) -> Option<Symbol> {
        env.storage().instance().get(&DataKey::PauseReason)
    }

    /// Returns the current workflow admin.
    pub fn get_admin(env: Env) -> Result<Address, TreasuryError> {
        env.storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(TreasuryError::Unauthorized)
    }

    /// Returns `true` while the workflow is paused. Single function used by
    /// both `is_paused` and `require_not_paused` to eliminate duplicate
    /// instance storage reads (#871).
    fn is_paused_flag(env: &Env) -> bool {
        env.storage()
            .instance()
            .get::<_, bool>(&DataKey::Paused)
            .unwrap_or(false)
    }

    /// Checks every stored-state invariant (#873) and returns the first
    /// violation as `InvariantViolation`. Read-only, so operators and monitors
    /// can audit a live deployment.
    pub fn verify_invariants(env: Env) -> Result<(), WorkflowError> {
        invariants::check(&env)
    }

    /// Human-readable explanation of a `WorkflowError` code (#874), so a client
    /// holding only the raw `Error(Contract, #n)` can show what went wrong and
    /// how to recover. Returns `None` for codes this contract never returns.
    pub fn get_error_message(env: Env, code: u32) -> Option<String> {
        errors::message_for(code).map(|msg| String::from_str(&env, msg))
    }

    /// Extends the contract instance TTL (#875). Permissionless, so a keeper
    /// can keep an idle workflow from being archived; state-changing
    /// entrypoints already do this automatically.
    pub fn extend_ttl(env: Env) {
        ttl::extend_instance(&env);
    }

    /// Replaces this contract's WASM after authenticating the stored administrator.
    /// Storage is preserved; schema migration, if a new version needs one, remains
    /// an explicit follow-up call.
    /// Emits: `workflow_upgraded` with the administrator address.
    ///
    /// Errors: `Unauthorized` if the workflow has not been initialized or the stored
    /// administrator does not authorize the call.
    pub fn upgrade(env: Env, new_wasm_hash: BytesN<32>) -> Result<(), TreasuryError> {
        let admin = Self::get_admin(env.clone())?;
        Self::require_admin(&env, &admin)?;
        env.deployer().update_current_contract_wasm(new_wasm_hash);
        env.events()
            .publish((Symbol::new(&env, "workflow_upgraded"),), admin);
        Ok(())
    }

    /// Traps with [`TreasuryError::ContractPaused`] while the workflow is paused (#616).
    fn require_not_paused(env: &Env) {
        if Self::is_paused_flag(env) {
            soroban_sdk::panic_with_error!(env, TreasuryError::ContractPaused);
        }
    }

    /// Requires `admin` to authorize and to be the stored administrator.
    ///
    /// Fails closed when no admin has been stored at all — that only happens on a
    /// contract that was never initialized, and treating it as "nobody is
    /// authorized" is safer and less surprising than panicking, since a missing
    /// admin can never be the caller's own address anyway.
    fn require_admin(env: &Env, admin: &Address) -> Result<(), TreasuryError> {
        admin.require_auth();
        let stored: Option<Address> = env.storage().instance().get(&DataKey::Admin);
        if stored.as_ref() != Some(admin) {
            return Err(TreasuryError::Unauthorized);
        }
        Ok(())
    }

    /// Checks `Compliance::is_allowed(merchant)` and, only if it passes, calls
    /// `Treasury::execute_settlement(..., settlement_id, token_contract)` using this
    /// contract's own address as the authorizing signer (it must be registered as a
    /// Treasury signer via `Treasury::set_signer` beforehand).
    /// Returns `Err(SettlementWorkflowError::ComplianceCheckFailed)` without touching Treasury
    /// if the compliance check fails, instead of panicking or reusing a generic
    /// `Unauthorized` (see #74). Traps with `ContractPaused` while the workflow is
    /// paused (#616).
    ///
    /// Emits `settlement_workflow_executed` with `(merchant, token_contract, amount)`
    /// so this gated path is distinguishable from a direct `Treasury::execute_settlement`
    /// call and carries the amount in one place (#366, #614).
    ///
    /// Returns `Err(InsufficientBalance)` (with no funds moved) when execution
    /// fails because the treasury's `token_contract` balance is zero or below
    /// the settlement amount, instead of trapping inside the token transfer
    /// (#876).
    ///
    /// Note on failures: a rejected call reverts the whole invocation, so no event is
    /// published for a compliance-blocked merchant — indexers must alert on the failed
    /// transaction itself (which carries `ComplianceCheckFailed`) rather than on a
    /// missing event. See `docs/event-schema.md`.
    pub fn execute_with_compliance(
        env: Env,
        settlement_id: u64,
        token_contract: Address,
        merchant: Address,
    ) -> Result<(), TreasuryError> {
        Self::require_not_paused(&env);
        let (compliance_id, treasury_id) = Self::pinned_contracts(&env);
        ttl::extend_instance(&env);
        let compliance = ComplianceClient::new(&env, &compliance_id);
        compliance.require_allowed_for_treasury(&merchant)?;
        let treasury = TreasuryOnlyClient::new(&env, &treasury_id);
        let signer = env.current_contract_address();
        if treasury
            .try_execute_settlement(&signer, &settlement_id, &token_contract)
            .is_err()
        {
            // #876: a zero/short treasury balance traps inside the token
            // transfer with an opaque host error; report it as a typed error.
            if Self::is_underfunded(
                &env,
                &treasury,
                &treasury_id,
                settlement_id,
                &token_contract,
            ) {
                return Err(TreasuryError::InsufficientBalance);
            }
            // Any other failure: re-invoke (the failed attempt was rolled
            // back) so treasury's original error surfaces unchanged.
            treasury.execute_settlement(&signer, &settlement_id, &token_contract);
        }
        // Read the amount *after* execution, so a non-existent / already-executed
        // settlement still fails inside `execute_settlement` exactly as before this
        // event existed instead of trapping in this read first.
        let settlement = treasury.get_settlement(&settlement_id);
        Self::require_executed(&env, &settlement);
        let amount = settlement.amount;
        env.events().publish(
            (
                Symbol::new(&env, "settlement_workflow_executed"),
                settlement_id,
            ),
            (merchant.clone(), token_contract.clone(), amount),
        );
        Ok(())
    }

    /// Batch variant of `execute_with_compliance` (#367). Runs the shared compliance
    /// gate for `merchant` once, then executes each settlement ID through the pinned
    /// treasury. Settlement IDs that don't exist, are already executed, or otherwise
    /// fail treasury execution are silently skipped (per treasury's batch precedent,
    /// #38) rather than aborting the whole batch; only successfully executed IDs are
    /// returned and emitted. If the shared compliance gate fails, the whole batch is
    /// rejected with `ComplianceCheckFailed`. Traps with `ContractPaused` while the
    /// workflow is paused (#616).
    ///
    /// Emits `settlement_workflow_executed` for each settlement actually executed,
    /// each carrying `(merchant, token_contract, amount)`, followed by exactly one
    /// `workflow_batch_completed` summarising the outcome as `(requested, executed)`
    /// (#614). The summary is emitted even when every item was skipped, so a partial
    /// batch is one query away from being detected instead of having to be inferred by
    /// diffing per-item events.
    pub fn execute_with_compliance_batch(
        env: Env,
        settlement_ids: Vec<u64>,
        token_contract: Address,
        merchant: Address,
    ) -> Result<Vec<u64>, TreasuryError> {
        Self::require_not_paused(&env);
        let (compliance_id, treasury_id) = Self::pinned_contracts(&env);
        ttl::extend_instance(&env);
        // Pre-check: a single compliance call for the (single) merchant, made
        // before the settlement loop. The loop below must never call compliance.
        let compliance = ComplianceClient::new(&env, &compliance_id);
        compliance.require_allowed_for_treasury(&merchant)?;
        let treasury = TreasuryOnlyClient::new(&env, &treasury_id);
        let requested = settlement_ids.len();
        let mut executed = Vec::new(&env);
        for id in settlement_ids.iter() {
            let result = treasury.try_execute_settlement(
                &env.current_contract_address(),
                &id,
                &token_contract,
            );
            if result.is_ok() {
                // Read after execution: a skipped (non-existent) ID is never read,
                // so `get_settlement`'s `SettlementNotFound` panic can't turn a
                // skippable ID into a batch-wide abort.
                let settlement = treasury.get_settlement(&id);
                Self::require_executed(&env, &settlement);
                let amount = settlement.amount;
                executed.push_back(id);
                env.events().publish(
                    (Symbol::new(&env, "settlement_workflow_executed"), id),
                    (merchant.clone(), token_contract.clone(), amount),
                );
            }
            // Invalid / already-executed / threshold-failed IDs are silently skipped.
        }
        // `workflow_batch_completed` (not `settlement_workflow_batch_completed`):
        // Soroban symbols are capped at 32 characters and the longer name is
        // rejected by the host at runtime with `InvalidInput`.
        env.events().publish(
            (Symbol::new(&env, "workflow_batch_completed"),),
            (requested, executed.len()),
        );
        Ok(executed)
    }

    /// Zero/insufficient-balance diagnosis for the single-settlement path (#876),
    /// consulted only after `execute_settlement` has already failed.
    ///
    /// Treasury moves funds with a plain `token.transfer`, so a treasury whose
    /// balance of `token_contract` is zero (or below the settlement amount)
    /// traps inside the token contract. Returns `true` when that is the cause:
    /// the settlement is still `Pending`, has a positive amount, and
    /// the treasury's balance is below it. Every lookup is non-trapping
    /// (`try_*`), so a missing settlement or a non-token `token_contract`
    /// yields `false` and the caller re-surfaces treasury's own error.
    fn is_underfunded(
        env: &Env,
        treasury: &TreasuryOnlyClient,
        treasury_id: &Address,
        settlement_id: u64,
        token_contract: &Address,
    ) -> bool {
        let settlement = match treasury.try_get_settlement(&settlement_id) {
            Ok(Ok(s)) => s,
            _ => return false,
        };
        // Only `Pending`: a held settlement keeps reporting `SettlementOnHold`.
        if settlement.status != SettlementStatus::Pending || settlement.amount <= 0 {
            return false;
        }
        match TokenClient::new(env, token_contract).try_balance(treasury_id) {
            Ok(Ok(balance)) => balance < settlement.amount,
            _ => false,
        }
    }

    // ── emergency pause coordination (#73) ───────────────────────────────────

    /// Pins the address allowed to trigger an emergency pause and the ordered set
    /// of contracts that pause fans out to.
    ///
    /// # Trust model
    ///
    /// The first caller wins, exactly as for `ComplianceId`/`TreasuryId` in
    /// `initialize` (#364): `EmergencyPauseAdmin` can be replaced but never
    /// silently redirected per-call, and there is no path by which a caller
    /// supplies a different target set to the one the protocol was deployed
    /// with. The first `initialize_emergency_pause` therefore has to be
    /// submitted by the deployer alongside `initialize` — a third party who
    /// front-ran it would own the emergency pause. That is the same bootstrap
    /// exposure `initialize` already has; reusing it keeps the contract to a
    /// single trust assumption instead of inventing a second one.
    ///
    /// Reconfiguration is allowed so a compromised or upgraded-away target can
    /// be replaced without redeploying, but only while no emergency pause is
    /// active: otherwise the new set would not match the contracts that are
    /// actually paused, and `resume_all` would strand them.
    ///
    /// The set is validated up front — non-empty, at most
    /// [`MAX_PAUSE_TARGETS`], no duplicates, never this contract itself — so a
    /// misconfiguration is rejected here rather than half-applied during an
    /// incident.
    ///
    /// The caller must be the current emergency-pause admin, or — for the
    /// first configuration — the workflow admin (#872).
    ///
    /// Errors: `Unauthorized`, `NoPauseTargets`, `TooManyPauseTargets`,
    /// `DuplicatePauseTarget`, `SelfPauseTarget`, `EmergencyPauseActive`,
    /// `InvariantViolation`.
    /// Emits: `emergency_pause_configured`.
    pub fn initialize_emergency_pause(
        env: Env,
        admin: Address,
        targets: Vec<Address>,
    ) -> Result<(), WorkflowError> {
        admin.require_auth();

        if Self::emergency_paused_at(&env).is_some() {
            // Re-pointing the fan-out mid-incident would strand the contracts
            // that are already paused: `resume_all` would no longer know about
            // them, so they could never be resumed.
            return Err(WorkflowError::EmergencyPauseActive);
        }
        // Only the current pause admin may reconfigure, and only the workflow
        // admin may configure it the first time. Without this any caller could
        // overwrite `EmergencyPauseAdmin` and take over the emergency pause (#872).
        let owner: Option<Address> = env
            .storage()
            .instance()
            .get(&DataKey::EmergencyPauseAdmin)
            .or_else(|| env.storage().instance().get(&DataKey::Admin));
        if owner.as_ref() != Some(&admin) {
            return Err(WorkflowError::Unauthorized);
        }
        Self::validate_pause_targets(&env, &targets)?;

        env.storage()
            .instance()
            .set(&DataKey::EmergencyPauseAdmin, &admin);
        env.storage()
            .instance()
            .set(&DataKey::EmergencyPauseTargets, &targets);
        invariants::check(&env)?;
        ttl::extend_instance(&env);
        env.events().publish(
            (Symbol::new(&env, "emergency_pause_configured"),),
            (admin, targets),
        );
        Ok(())
    }

    /// Pauses every configured target, or none of them (#73).
    ///
    /// This is the failure the issue is about. A naive fan-out calls `pause` on
    /// each contract in sequence and, when one refuses, either carries on or
    /// swallows the error — leaving the protocol split: invoices stopped while
    /// the treasury still moves money, or the reverse. During an incident that
    /// is worse than not pausing at all, because the operator can no longer tell
    /// which half of the protocol is live.
    ///
    /// The sweep is therefore **all-or-nothing**, and the guarantee is structural
    /// rather than best-effort:
    ///
    /// 1. **Failures are never collected.** Each `try_pause` is inspected and the
    ///    first that did not return `Ok` aborts the whole call with
    ///    `PauseTargetFailed`. This is deliberately not the
    ///    `try_pause(...); if result.is_ok() { ... }` shape used by
    ///    `execute_with_compliance_batch` — that shape is correct for skipping
    ///    individual settlements and is exactly what produces split state here.
    /// 2. **Aborting reverts the earlier pauses.** Returning `Err` fails this
    ///    contract's invocation, and the host unwinds the whole top-level
    ///    transaction — including the `pause` calls that already succeeded. The
    ///    targets reached before the failure are rolled back with them, so the
    ///    protocol is left exactly as it was: fully live, or, on a later retry,
    ///    fully paused.
    /// 3. **The timestamp is written last.** `EmergencyPausedAt` is set only after
    ///    the last target has confirmed, so its presence means "the sweep
    ///    completed", not "the sweep started". `resume_all` and
    ///    reconfiguration both key off it, and neither can be misled by a partial
    ///    sweep into treating the protocol as safe to touch.
    ///
    /// The observable consequence is the point of the whole design: an operator
    /// who sees `get_emergency_paused_at()` set knows *every* target is paused, and
    /// one who sees it unset knows *no* target was paused by this call. There is
    /// no in-between state to reason about.
    ///
    /// This contract must be registered as the `admin` on each target, because it
    /// passes its own address to their `pause(admin)`. That is the whole point of
    /// an emergency orchestrator: one key stops the protocol, and it holds no
    /// other authority over it.
    ///
    /// Returns the ordered list of contracts that are now paused, so the caller
    /// need not reconstruct it from the configuration it submitted.
    ///
    /// Errors: `Unauthorized`, `NotConfigured`, `PauseTargetFailed`.
    /// Emits: `emergency_pause_completed`.
    pub fn emergency_pause_all(env: Env, admin: Address) -> Result<Vec<Address>, WorkflowError> {
        admin.require_auth();
        Self::require_pause_admin(&env, &admin)?;
        if Self::emergency_paused_at(&env).is_some() {
            // A second sweep would overwrite `EmergencyPausedAt` and restart the
            // `resume_all` cooling-off window mid-incident (#873).
            return Err(WorkflowError::EmergencyPauseActive);
        }

        let targets = Self::pause_targets(&env)?;
        let self_address = env.current_contract_address();
        let mut paused: Vec<Address> = Vec::new(&env);

        for target in targets.iter() {
            let client = PausableContractClient::new(&env, &target);
            // Anything other than `Ok(Ok(()))` means this target did not pause.
            // Bailing out here reverts the targets already paused above, which is
            // the atomicity guarantee.
            if !matches!(client.try_pause(&self_address), Ok(Ok(()))) {
                return Err(WorkflowError::PauseTargetFailed);
            }
            paused.push_back(target.clone());
        }

        env.storage()
            .instance()
            .set(&DataKey::EmergencyPausedAt, &env.ledger().timestamp());
        invariants::check(&env)?;
        ttl::extend_instance(&env);
        env.events().publish(
            (Symbol::new(&env, "emergency_pause_completed"),),
            (admin, paused.clone()),
        );
        Ok(paused)
    }

    /// Resumes every configured target, in reverse order, or none of them (#73).
    ///
    /// The mirror image of [`Self::emergency_pause_all`], with the same
    /// all-or-nothing discipline: a target that refuses to unpause aborts the
    /// sweep with `UnpauseTargetFailed` and the host unwinds the targets already
    /// resumed. There is no state in which this contract believes it resumed the
    /// protocol while part of the protocol is still paused.
    ///
    /// Reverse order — last paused, first resumed — is deliberate. The sweep
    /// stops the protocol from the front of the pipeline outwards, so recovery
    /// runs from the outside in: a downstream contract becomes reachable before
    /// the one feeding it, so a call landing mid-sweep is refused by the contract
    /// still paused rather than being accepted against a half-open pipeline.
    ///
    /// Refused when no emergency pause is active, so `resume_all` cannot be used
    /// to unpause a protocol somebody else paused through their own admin key:
    /// the orchestrator only ever reverses its own sweep.
    ///
    /// `min_delay_secs` enforces a minimum cooling-off period between the
    /// emergency pause and this resume call (#780). When non-zero, `resume_all`
    /// returns [`WorkflowError::ResumeTooEarly`] if fewer than `min_delay_secs`
    /// seconds have elapsed since `EmergencyPausedAt`. A value of `0` means no
    /// delay is required and the call proceeds immediately — preserving full
    /// backward compatibility with callers that pass `0`.
    ///
    /// Errors: `Unauthorized`, `NotConfigured`, `NotEmergencyPaused`,
    /// `ResumeTooEarly`, `UnpauseTargetFailed`.
    /// Emits: `emergency_pause_resumed`.
    pub fn resume_all(
        env: Env,
        admin: Address,
        min_delay_secs: u64,
    ) -> Result<Vec<Address>, WorkflowError> {
        admin.require_auth();
        Self::require_pause_admin(&env, &admin)?;

        let paused_at = Self::emergency_paused_at(&env).ok_or(WorkflowError::NotEmergencyPaused)?;

        if min_delay_secs > 0 {
            let now = env.ledger().timestamp();
            let earliest_resume = paused_at.saturating_add(min_delay_secs);
            if now < earliest_resume {
                return Err(WorkflowError::ResumeTooEarly);
            }
        }

        let targets = Self::pause_targets(&env)?;
        let self_address = env.current_contract_address();
        let mut resumed: Vec<Address> = Vec::new(&env);

        for target in targets.iter().rev() {
            let client = PausableContractClient::new(&env, &target);
            if !matches!(client.try_unpause(&self_address), Ok(Ok(()))) {
                return Err(WorkflowError::UnpauseTargetFailed);
            }
            resumed.push_back(target);
        }

        env.storage().instance().remove(&DataKey::EmergencyPausedAt);
        invariants::check(&env)?;
        ttl::extend_instance(&env);
        env.events().publish(
            (Symbol::new(&env, "emergency_pause_resumed"),),
            resumed.clone(),
        );
        Ok(resumed)
    }

    /// The contracts the emergency sweep covers, in the order they are paused.
    ///
    /// Errors: `NotConfigured`.
    pub fn get_emergency_pause_targets(env: Env) -> Result<Vec<Address>, WorkflowError> {
        Self::pause_targets(&env)
    }

    /// The address allowed to trigger an emergency pause or a resume.
    ///
    /// Errors: `NotConfigured`.
    pub fn get_emergency_pause_admin(env: Env) -> Result<Address, WorkflowError> {
        env.storage()
            .instance()
            .get(&DataKey::EmergencyPauseAdmin)
            .ok_or(WorkflowError::NotConfigured)
    }

    /// The ledger timestamp of the last completed emergency sweep, or `None` when
    /// no emergency pause is active.
    ///
    /// This is the flag an operator — or an off-chain monitor — should read to
    /// decide whether the protocol is mid-incident. It is set only after every
    /// target has confirmed the pause, so its presence means the whole protocol
    /// is stopped, and its absence means this contract did not stop any of it.
    pub fn get_emergency_paused_at(env: Env) -> Option<u64> {
        Self::emergency_paused_at(&env)
    }

    /// Rejects a caller that is not the pinned emergency-pause admin.
    fn require_pause_admin(env: &Env, admin: &Address) -> Result<(), WorkflowError> {
        let configured: Address = env
            .storage()
            .instance()
            .get(&DataKey::EmergencyPauseAdmin)
            .ok_or(WorkflowError::NotConfigured)?;
        if configured != *admin {
            return Err(WorkflowError::Unauthorized);
        }
        Ok(())
    }

    /// The configured emergency-pause target set, or `NotConfigured`.
    fn pause_targets(env: &Env) -> Result<Vec<Address>, WorkflowError> {
        env.storage()
            .instance()
            .get(&DataKey::EmergencyPauseTargets)
            .ok_or(WorkflowError::NotConfigured)
    }

    /// The ledger timestamp of the active emergency pause, if any. The single
    /// read behind both the public getter and the "is an incident open" checks.
    fn emergency_paused_at(env: &Env) -> Option<u64> {
        env.storage().instance().get(&DataKey::EmergencyPausedAt)
    }

    /// Rejects a target set that could not be swept safely.
    ///
    /// Runs before anything is written so a bad configuration leaves the contract
    /// exactly as it was, rather than half-applied during an incident.
    fn validate_pause_targets(env: &Env, targets: &Vec<Address>) -> Result<(), WorkflowError> {
        if targets.is_empty() {
            return Err(WorkflowError::NoPauseTargets);
        }
        if targets.len() > MAX_PAUSE_TARGETS {
            return Err(WorkflowError::TooManyPauseTargets);
        }

        let self_address = env.current_contract_address();
        let mut seen: Vec<Address> = Vec::new(env);
        for target in targets.iter() {
            if target == self_address {
                return Err(WorkflowError::SelfPauseTarget);
            }
            if seen.contains(&target) {
                return Err(WorkflowError::DuplicatePauseTarget);
            }
            seen.push_back(target);
        }
        Ok(())
    }
}
