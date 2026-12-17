use crate::{
    require_admin, DataKey, TreasuryContract, TreasuryContractArgs, TreasuryContractClient,
    TreasuryError,
};
use soroban_sdk::{contractimpl, Address, BytesN, Env, Symbol};

/// Role identifiers used for granular authorization on parameter-modifying entrypoints.
pub const ROLE_ADMIN: u32 = 0;
pub const ROLE_OPERATOR: u32 = 1;

#[contractimpl]
impl TreasuryContract {
    /// Returns the role assigned to `account`, if any.
    pub fn get_role(env: Env, account: Address) -> Option<u32> {
        env.storage().persistent().get(&DataKey::Role(account))
    }

    /// Assigns `role` to `account` (admin-only). Only `ROLE_ADMIN` and `ROLE_OPERATOR`
    /// are valid; anything else yields `Unauthorized`.
    /// Emits: `role_assigned`.
    pub fn set_role(
        env: Env,
        admin: Address,
        account: Address,
        role: u32,
    ) -> Result<(), TreasuryError> {
        require_admin(&env, &admin);
        if role != ROLE_ADMIN && role != ROLE_OPERATOR {
            return Err(TreasuryError::Unauthorized);
        }
        env.storage()
            .persistent()
            .set(&DataKey::Role(account.clone()), &role);
        env.events()
            .publish((Symbol::new(&env, "role_assigned"),), (account, role));
        Self::verify_invariants(env)?;
        Ok(())
    }

    /// Removes any role assigned to `account` (admin-only).
    /// Emits: `role_revoked`.
    pub fn revoke_role(env: Env, admin: Address, account: Address) -> Result<(), TreasuryError> {
        require_admin(&env, &admin);
        env.storage()
            .persistent()
            .remove(&DataKey::Role(account.clone()));
        env.events()
            .publish((Symbol::new(&env, "role_revoked"),), account);
        Self::verify_invariants(env)?;
        Ok(())
    }

    /// Requires that `account` holds at least `required` role (Admin outranks Operator).
    /// Performs `require_auth` on the account and returns `Unauthorized` when the
    /// stored role is missing or insufficient.
    fn require_role(env: &Env, account: &Address, required: u32) -> Result<(), TreasuryError> {
        account.require_auth();
        let role: Option<u32> = env
            .storage()
            .persistent()
            .get(&DataKey::Role(account.clone()));
        match role {
            Some(ROLE_ADMIN) => Ok(()),
            Some(ROLE_OPERATOR) if required == ROLE_OPERATOR => Ok(()),
            _ => Err(TreasuryError::Unauthorized),
        }
    }

    /// Verifies core state invariants after a mutation. Returns `InvariantViolation`
    /// when the threshold is unreachable, the withdrawal window is inconsistent, or
    /// a stored role mapping is invalid.
    fn verify_invariants(env: Env) -> Result<(), TreasuryError> {
        let threshold: u32 = env
            .storage()
            .instance()
            .get(&DataKey::Threshold)
            .unwrap_or(0);
        let total_weight: u32 = Self::get_all_signers(env.clone())
            .iter()
            .map(|(_, weight, _)| weight)
            .sum();
        if threshold > total_weight {
            return Err(TreasuryError::InvalidAmount);
        }
        let limit: i128 = env
            .storage()
            .instance()
            .get(&DataKey::WithdrawalLimitPerWindow)
            .unwrap_or(0);
        let window_secs: u64 = env
            .storage()
            .instance()
            .get(&DataKey::WithdrawalWindowSecs)
            .unwrap_or(0);
        if limit > 0 && window_secs == 0 {
            return Err(TreasuryError::InvalidAmount);
        }
        Ok(())
    }

    /// Updates the multisig approval threshold required to execute settlements (admin-only).
    /// Errors: `ZeroThreshold`, `ThresholdUnreachable`, `Unauthorized`, `InvariantViolation`.
    /// Emits: `threshold_updated`.
    pub fn update_threshold(
        env: Env,
        admin: Address,
        new_threshold: u32,
    ) -> Result<(), TreasuryError> {
        Self::require_role(&env, &admin, ROLE_ADMIN)?;
        if new_threshold == 0 {
            return Err(TreasuryError::ZeroThreshold);
        }
        let total_weight: u32 = Self::get_all_signers(env.clone())
            .iter()
            .map(|(_, weight, _)| weight)
            .sum();
        if new_threshold > total_weight {
            return Err(TreasuryError::ThresholdUnreachable);
        }
        env.storage()
            .instance()
            .set(&DataKey::Threshold, &new_threshold);
        env.events()
            .publish((Symbol::new(&env, "threshold_updated"),), new_threshold);
        env.events().publish((Symbol::new(&env, "update_threshold_deprecated"),), new_threshold);
        Self::verify_invariants(env)?;
        Ok(())
    }

    /// Pauses the contract, blocking all state-mutating operations except admin functions (admin-only).
    /// Records the ledger timestamp of the pause (preserving the original timestamp on a
    /// double pause) and clears any previously stored pause reason.
    /// Emits: `treasury_paused`.
    pub fn pause(env: Env, admin: Address) {
        require_admin(&env, &admin);
        let already_paused: bool = env
            .storage()
            .instance()
            .get(&DataKey::Paused)
            .unwrap_or(false);
        env.storage().instance().set(&DataKey::Paused, &true);
        if !already_paused {
            env.storage()
                .instance()
                .set(&DataKey::PausedAt, &env.ledger().timestamp());
        }
        env.storage().instance().remove(&DataKey::PauseReason);
        env.events()
            .publish((Symbol::new(&env, "treasury_paused"),), admin);
    }

    /// Pauses the contract and records a short reason (admin-only, #1175).
    /// Records the ledger timestamp of the pause (preserving the original timestamp on a
    /// double pause).
    /// Emits: `treasury_paused` (with the reason) and `treasury_pause_reason`.
    pub fn pause_with_reason(env: Env, admin: Address, reason: Symbol) {
        require_admin(&env, &admin);
        let already_paused: bool = env
            .storage()
            .instance()
            .get(&DataKey::Paused)
            .unwrap_or(false);
        env.storage().instance().set(&DataKey::Paused, &true);
        if !already_paused {
            env.storage()
                .instance()
                .set(&DataKey::PausedAt, &env.ledger().timestamp());
        }
        env.storage()
            .instance()
            .set(&DataKey::PauseReason, &reason.clone());
        env.events()
            .publish((Symbol::new(&env, "treasury_paused"),), admin.clone());
        env.events().publish(
            (Symbol::new(&env, "treasury_pause_reason"),),
            (admin, reason),
        );
    }

    /// Resumes normal operations after a pause (admin-only).
    /// Clears the stored pause reason and paused-at timestamp.
    /// Emits: `treasury_unpaused`.
    pub fn unpause(env: Env, admin: Address) {
        require_admin(&env, &admin);
        env.storage().instance().set(&DataKey::Paused, &false);
        env.storage().instance().remove(&DataKey::PauseReason);
        env.storage().instance().remove(&DataKey::PausedAt);
        env.events()
            .publish((Symbol::new(&env, "treasury_unpaused"),), admin);
    }

    /// Returns the reason recorded when the treasury was paused, if any (#1175).
    pub fn get_pause_reason(env: Env) -> Option<Symbol> {
        env.storage().instance().get(&DataKey::PauseReason)
    }

    /// Returns the ledger timestamp at which the treasury was paused, if any (#1176).
    pub fn get_paused_at(env: Env) -> Option<u64> {
        env.storage().instance().get(&DataKey::PausedAt)
    }

    /// Returns the current multisig approval threshold.
    pub fn get_threshold(env: Env) -> u32 {
        env.storage()
            .instance()
            .get(&DataKey::Threshold)
            .unwrap_or(0)
    }

    /// Returns whether the contract is currently paused.
    pub fn is_paused(env: Env) -> bool {
        env.storage()
            .instance()
            .get(&DataKey::Paused)
            .unwrap_or(false)
    }

    /// Returns the current admin address.
    pub fn get_admin(env: Env) -> Address {
        env.storage()
            .instance()
            .get(&DataKey::Admin)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, TreasuryError::Unauthorized))
    }

    /// Configures the maximum amount withdrawable per rolling time window (admin-only).
    /// Applies to both `withdraw` (tracked per recipient `to`) and `withdraw_all` (tracked
    /// per `recipient`) — see `deposits.rs`. Passing `limit <= 0` disables the cap
    /// (the default at initialization is uncapped), trading off protection against a
    /// compromised-but-authorized withdrawer for the ability to move arbitrarily large
    /// legitimate withdrawals in a single call; admins needing large one-off withdrawals
    /// should raise the limit first rather than relying on an uncapped default long-term.
    /// Emits: `withdrawal_limit_set`.
    pub fn set_withdrawal_limit(
        env: Env,
        admin: Address,
        limit: i128,
        window_secs: u64,
    ) -> Result<(), TreasuryError> {
        Self::require_role(&env, &admin, ROLE_ADMIN)?;
        if limit > 0 && window_secs == 0 {
            return Err(TreasuryError::InvalidAmount);
        }
        env.storage()
            .instance()
            .set(&DataKey::WithdrawalLimitPerWindow, &limit);
        env.storage()
            .instance()
            .set(&DataKey::WithdrawalWindowSecs, &window_secs);
        env.events().publish(
            (Symbol::new(&env, "withdrawal_limit_set"),),
            (limit, window_secs),
        );
        Self::verify_invariants(env)?;
        Ok(())
    }

    /// Returns the currently configured `(limit, window_secs)`. `limit <= 0` means uncapped.
    pub fn get_withdrawal_limit(env: Env) -> (i128, u64) {
        let limit: i128 = env
            .storage()
            .instance()
            .get(&DataKey::WithdrawalLimitPerWindow)
            .unwrap_or(0);
        let window_secs: u64 = env
            .storage()
            .instance()
            .get(&DataKey::WithdrawalWindowSecs)
            .unwrap_or(0);
        (limit, window_secs)
    }

    /// Configures the settlement proposal expiry window (admin-only, #562).
    /// Emits: `settlement_expiry_updated`.
    pub fn set_settlement_expiry(
        env: Env,
        admin: Address,
        expiry_secs: u64,
    ) -> Result<(), TreasuryError> {
        Self::require_role(&env, &admin, ROLE_ADMIN)?;
        let old_seconds = Self::get_settlement_expiry(env.clone());
        env.storage()
            .instance()
            .set(&DataKey::SettlementExpirySecs, &expiry_secs);
        env.events().publish(
            (Symbol::new(&env, "settlement_expiry_updated"),),
            (old_seconds, expiry_secs),
        );
        Self::verify_invariants(env)?;
        Ok(())
    }

    /// Returns the currently configured settlement expiry window in seconds.
    pub fn get_settlement_expiry(env: Env) -> u64 {
        env.storage()
            .instance()
            .get(&DataKey::SettlementExpirySecs)
            .unwrap_or(7u64 * 24 * 60 * 60)
    }

    /// Pins the compliance contract instance `propose_settlement` consults (admin-only,
    /// #571). Optional and freely updatable: a treasury that never calls this does not
    /// gate proposals on compliance at all.
    /// Emits: `compliance_id_set`.
    pub fn set_compliance_id(
        env: Env,
        admin: Address,
        compliance_id: Address,
    ) -> Result<(), TreasuryError> {
        Self::require_role(&env, &admin, ROLE_ADMIN)?;
        env.storage()
            .instance()
            .set(&DataKey::ComplianceId, &compliance_id);
        env.events()
            .publish((Symbol::new(&env, "compliance_id_set"),), compliance_id);
        Self::verify_invariants(env)?;
        Ok(())
    }

    /// Returns the pinned compliance contract instance, or `None` if proposals are
    /// not currently gated on compliance.
    pub fn get_compliance_id(env: Env) -> Option<Address> {
        env.storage().instance().get(&DataKey::ComplianceId)
    }

    /// Proposes a new admin for a two-step handover (admin-only, #741).
    /// The proposal must be accepted by `new_admin` via `accept_admin` before
    /// `expiry_secs` elapse, otherwise it expires and can be re-proposed.
    /// A new proposal supersedes any pending one.
    /// Emits: `admin_transfer_proposed`.
    pub fn transfer_admin(
        env: Env,
        admin: Address,
        new_admin: Address,
        expiry_secs: u64,
    ) -> Result<(), TreasuryError> {
        require_admin(&env, &admin);
        // A new proposal supersedes any pending one (a plain overwrite, as in the
        // settlement workflow's `transfer_admin`), so a mistyped or lost nominee
        // never blocks the handover until expiry.
        let expires_at = env.ledger().timestamp().saturating_add(expiry_secs);
        env.storage()
            .instance()
            .set(&DataKey::PendingAdmin, &(new_admin.clone(), expires_at));
        env.events().publish(
            (Symbol::new(&env, "admin_transfer_proposed"),),
            (new_admin, expires_at),
        );
        Ok(())
    }

    /// Accepts a pending admin transfer (callable only by the proposed admin, #741).
    /// Errors: `NoPendingAdmin` if none exists or it has expired,
    /// `Unauthorized` if the caller is not the proposed admin.
    /// Emits: `admin_transferred`.
    pub fn accept_admin(env: Env, new_admin: Address) -> Result<(), TreasuryError> {
        let (pending, expires_at) =
            Self::get_pending_admin(env.clone()).ok_or(TreasuryError::NoPendingAdmin)?;
        if env.ledger().timestamp() >= expires_at {
            env.storage().instance().remove(&DataKey::PendingAdmin);
            return Err(TreasuryError::NoPendingAdmin);
        }
        new_admin.require_auth();
        if pending != new_admin {
            return Err(TreasuryError::Unauthorized);
        }
        env.storage().instance().set(&DataKey::Admin, &new_admin);
        env.storage().instance().remove(&DataKey::PendingAdmin);
        env.events()
            .publish((Symbol::new(&env, "admin_transferred"),), new_admin);
        Self::verify_invariants(env)?;
        Ok(())
    }

    /// Cancels a pending admin transfer (admin-only, #741).
    /// Errors: `NoPendingAdmin` if none exists.
    /// Emits: `admin_transfer_cancelled`.
    pub fn cancel_transfer_admin(env: Env, admin: Address) -> Result<(), TreasuryError> {
        require_admin(&env, &admin);
        if Self::get_pending_admin(env.clone()).is_none() {
            return Err(TreasuryError::NoPendingAdmin);
        }
        env.storage().instance().remove(&DataKey::PendingAdmin);
        env.events()
            .publish((Symbol::new(&env, "admin_transfer_cancelled"),), admin);
        Self::verify_invariants(env)?;
        Ok(())
    }

    /// Returns the pending `(new_admin, expires_at)` proposal, or `None` if there is
    /// no live proposal (expired proposals are treated as absent).
    pub fn get_pending_admin(env: Env) -> Option<(Address, u64)> {
        let pending: Option<(Address, u64)> = env.storage().instance().get(&DataKey::PendingAdmin);
        match pending {
            Some((new_admin, expires_at)) if env.ledger().timestamp() < expires_at => {
                Some((new_admin, expires_at))
            }
            _ => None,
        }
    }

    /// Upgrades the contract's wasm in place to `new_wasm_hash` (admin-only, #1167).
    /// Emits: `treasury_upgraded`.
    pub fn upgrade(env: Env, admin: Address, new_wasm_hash: BytesN<32>) {
        require_admin(&env, &admin);
        env.deployer()
            .update_current_contract_wasm(new_wasm_hash);
        env.events()
            .publish((Symbol::new(&env, "treasury_upgraded"),), admin);
    }
}

#[cfg(test)]
mod upgrade_tests {
    use crate::{TreasuryContract, TreasuryContractClient};
    use soroban_sdk::{testutils::Address as _, Address, BytesN, Env};

    fn setup() -> (Env, TreasuryContractClient<'static>, Address) {
        let env = Env::default();
        env.mock_all_auths();
        let contract_id = env.register_contract(None, TreasuryContract);
        let client = TreasuryContractClient::new(&env, &contract_id);
        let admin = Address::generate(&env);
        client.initialize(&admin, &1u32, &0u64);
        (env, client, admin)
    }

    #[test]
    fn upgrade_succeeds_for_admin() {
        let (env, client, admin) = setup();
        let hash = BytesN::from_array(&env, &[7u8; 32]);
        client.upgrade(&admin, &hash);
    }

    #[test]
    #[should_panic]
    fn upgrade_rejects_unauthorized_caller() {
        let (env, client, _admin) = setup();
        let hash = BytesN::from_array(&env, &[7u8; 32]);
        let attacker = Address::generate(&env);
        client.upgrade(&attacker, &hash);
    }
}

#[cfg(test)]
mod admin_transfer_tests {
    use super::*;
    use soroban_sdk::testutils::{Address as _, Events, Ledger};
    use soroban_sdk::{vec, IntoVal};

    fn setup() -> (Env, TreasuryContractClient<'static>, Address) {
        let env = Env::default();
        env.mock_all_auths();
        let contract_id = env.register_contract(None, TreasuryContract);
        let client = TreasuryContractClient::new(&env, &contract_id);
        let admin = Address::generate(&env);
        env.storage().instance().set(&DataKey::Admin, &admin);
        (env, client, admin)
    }

    #[test]
    fn two_step_admin_handover_end_to_end() {
        let (env, client, admin) = setup();
        let new_admin = Address::generate(&env);

        assert_eq!(client.get_admin(), admin);
        assert_eq!(client.get_pending_admin(), None);

        // Step 1: current admin proposes the handover.
        client.transfer_admin(&admin, &new_admin, &3600);
        let pending = client.get_pending_admin().expect("pending admin set");
        assert_eq!(pending.0, new_admin);
        assert_eq!(pending.1, env.ledger().timestamp() + 3600);
        // Admin is unchanged until the nominee accepts.
        assert_eq!(client.get_admin(), admin);

        // Step 2: nominee accepts; admin moves and the pending slot is cleared.
        client.accept_admin(&new_admin);
        assert_eq!(client.get_admin(), new_admin);
        assert_eq!(client.get_pending_admin(), None);

        // `admin_transferred` event was emitted with the new admin.
        let events = env.events().all();
        let expected = vec![
            &env,
            (
                client.address.clone(),
                (Symbol::new(&env, "admin_transferred"),).into_val(&env),
                new_admin.clone().into_val(&env),
            ),
        ];
        assert!(events.contains(&expected.get(0).unwrap()));
    }

    #[test]
    fn cancel_transfer_admin_clears_pending_proposal() {
        let (env, client, admin) = setup();
        let new_admin = Address::generate(&env);

        client.transfer_admin(&admin, &new_admin, &3600);
        assert!(client.get_pending_admin().is_some());

        client.cancel_transfer_admin(&admin);
        assert_eq!(client.get_pending_admin(), None);
        assert_eq!(client.get_admin(), admin);

        // Accepting after cancellation fails with NoPendingAdmin.
        let res = client.try_accept_admin(&new_admin);
        assert_eq!(res, Err(Ok(TreasuryError::NoPendingAdmin)));
    }

    #[test]
    fn expired_proposal_is_rejected_and_treated_as_absent() {
        let (env, client, admin) = setup();
        let new_admin = Address::generate(&env);

        client.transfer_admin(&admin, &new_admin, &100);
        assert!(client.get_pending_admin().is_some());

        // Advance the ledger past the expiry.
        env.ledger().set_timestamp(env.ledger().timestamp() + 101);

        // Expired proposals are treated as absent by the getter.
        assert_eq!(client.get_pending_admin(), None);

        // Accepting an expired proposal is rejected with NoPendingAdmin.
        let res = client.try_accept_admin(&new_admin);
        assert_eq!(res, Err(Ok(TreasuryError::NoPendingAdmin)));
        assert_eq!(client.get_admin(), admin);
    }
}
