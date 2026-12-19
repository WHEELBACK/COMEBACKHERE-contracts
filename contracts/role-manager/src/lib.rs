#![no_std]
#![allow(deprecated)]

mod errors;
mod invariants;
mod roles;

pub use errors::{RoleManagementError, RoleManagerError};

use soroban_sdk::{contract, contractimpl, contracttype, Address, Env, Symbol, Vec};

/// Storage keys for the role-manager contract.
///
/// Used as keys for Soroban instance storage. Variants must not be reordered
/// or removed once deployed; new variants should be appended at the end so
/// that existing on-chain data (keyed by XDR-encoded discriminants) continues
/// to decode correctly.
#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    /// The stored administrator (instance storage).
    Admin,
    /// Pause flag: admin grant/revoke mutations are blocked while `true`
    /// (instance storage).
    Paused,
    /// Granted role symbols per account (instance storage).
    RoleGrants(Address),
    /// Staged address for the two-step admin transfer (`transfer_admin` /
    /// `accept_admin`) (instance storage).
    PendingAdmin,
}

/// Role-based access control for COMEBACKHERE contracts.
///
/// Manages on-chain roles (grants, revocations) and provides the
/// cross-contract enforcement point (`require_role`) other contracts use to
/// gate privileged operations behind roles instead of ad-hoc address
/// checks.
#[contract]
pub struct RoleManagerContract;

#[contractimpl]
impl RoleManagerContract {
    /// One-time initialization: stores `admin` and clears the pause flag.
    ///
    /// Errors: `AlreadyInitialized`.
    /// Emits: `role_manager_initialized`.
    pub fn initialize(env: Env, admin: Address) -> Result<(), RoleManagerError> {
        admin.require_auth();
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(RoleManagerError::AlreadyInitialized);
        }
        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage().instance().set(&DataKey::Paused, &false);
        invariants::check(&env)?;
        env.events()
            .publish((Symbol::new(&env, "role_manager_initialized"),), admin);
        Ok(())
    }

    /// Grants `role` to `account` (admin-only, non-paused).
    ///
    /// Strict validation: `role` must be non-empty (`EmptyRole`); the account
    /// must not already hold the role (`RoleAlreadyGranted`); a paused contract
    /// rejects the mutation (`ContractPaused`). Defensive recovery: no
    /// partial state is written when validation fails.
    ///
    /// Emits: `role_granted` (topics `(Symbol, account)`, data
    /// `(admin, account, role)`).
    pub fn grant_role(
        env: Env,
        admin: Address,
        role: Symbol,
        account: Address,
    ) -> Result<(), RoleManagerError> {
        roles::require_admin(&env, &admin)?;
        roles::require_not_paused(&env)?;
        if role == Symbol::new(&env, "") {
            return Err(RoleManagementError::EmptyRole.into());
        }
        // Repair legacy corruption in memory, then enforce the strict
        // invariants before committing the new list (#936).
        let mut granted = roles::sanitized_roles(&env, &account);
        if roles::is_full(&granted) {
            return Err(RoleManagerError::TooManyRoles);
        }
        if granted.contains(&role) {
            return Err(RoleManagementError::RoleAlreadyGranted.into());
        }
        granted.push_back(role.clone());
        invariants::verify_grants(&env, &granted)?;
        roles::set_stored_roles(&env, &account, &granted);
        env.events().publish(
            (Symbol::new(&env, "role_granted"), account.clone()),
            (admin, account, role),
        );
        Ok(())
    }

    /// Revokes `role` from `account` (admin-only, non-paused).
    ///
    /// Strict validation: `role` must be non-empty (`EmptyRole`); the account
    /// must hold the role (`RoleNotGranted`). Defensive recovery: the stored
    /// role list is rewritten without the role, so a revoked role is cleared
    /// even if the storage contained duplicates.
    ///
    /// Emits: `role_revoked` (topics `(Symbol, account)`, data
    /// `(admin, account, role)`).
    pub fn revoke_role(
        env: Env,
        admin: Address,
        role: Symbol,
        account: Address,
    ) -> Result<(), RoleManagerError> {
        roles::require_admin(&env, &admin)?;
        roles::require_not_paused(&env)?;
        if role == Symbol::new(&env, "") {
            return Err(RoleManagementError::EmptyRole.into());
        }
        let granted = roles::sanitized_roles(&env, &account);
        if !granted.contains(&role) {
            return Err(RoleManagementError::RoleNotGranted.into());
        }
        let mut updated = Vec::new(&env);
        for granted_role in granted.iter() {
            if granted_role != role {
                updated.push_back(granted_role.clone());
            }
        }
        invariants::verify_grants(&env, &updated)?;
        roles::set_stored_roles(&env, &account, &updated);
        env.events().publish(
            (Symbol::new(&env, "role_revoked"), account.clone()),
            (admin, account, role),
        );
        Ok(())
    }

    /// Returns `true` if `account` currently holds `role`.
    pub fn has_role(env: Env, role: Symbol, account: Address) -> bool {
        roles::has_granted(&env, &account, &role)
    }

    /// Cross-contract enforcement point: authenticates `account` and fails
    /// with `MissingRole` if it does not hold `role`.
    pub fn require_role(env: Env, role: Symbol, account: Address) -> Result<(), RoleManagerError> {
        if role == Symbol::new(&env, "") {
            return Err(RoleManagementError::EmptyRole.into());
        }
        account.require_auth();
        if !roles::has_granted_checked(&env, &account, &role)? {
            return Err(RoleManagerError::MissingRole);
        }
        Ok(())
    }

    /// Sets the pause flag (admin-only). While paused, `grant_role` and
    /// `revoke_role` are rejected with `ContractPaused`.
    ///
    /// Emits: `paused_changed` (topics `(Symbol,)`, data `(admin, paused)`).
    pub fn set_paused(env: Env, admin: Address, paused: bool) -> Result<(), RoleManagerError> {
        roles::require_admin(&env, &admin)?;
        env.storage().instance().set(&DataKey::Paused, &paused);
        env.events()
            .publish((Symbol::new(&env, "paused_changed"),), (admin, paused));
        Ok(())
    }

    /// Returns the current pause flag.
    pub fn is_paused(env: Env) -> bool {
        roles::is_paused(&env)
    }

    /// Returns the stored admin, if `initialize` has been called.
    pub fn get_admin(env: Env) -> Option<Address> {
        env.storage().instance().get(&DataKey::Admin)
    }

    // -------------------------------------------------------------------------
    // Two-step admin transfer
    // -------------------------------------------------------------------------

    /// Initiate a two-step admin transfer. The nominated address must call
    /// `accept_admin` to complete the handover.
    ///
    /// `PendingAdmin` is a plain overwrite, not a queue: calling this again
    /// before acceptance supersedes the previous nomination, so a lost or
    /// compromised pending key can be replaced by the current admin without a
    /// separate expiry mechanism.
    ///
    /// Not gated behind pause: admin rotation must stay available during an
    /// incident, even while grant/revoke is blocked.
    ///
    /// Errors: `Unauthorized` (caller is not the stored admin).
    /// Emits: `admin_transfer_initiated`.
    pub fn transfer_admin(
        env: Env,
        admin: Address,
        new_admin: Address,
    ) -> Result<(), RoleManagerError> {
        roles::require_admin(&env, &admin)?;
        env.storage()
            .instance()
            .set(&DataKey::PendingAdmin, &new_admin);
        env.events()
            .publish((Symbol::new(&env, "admin_transfer_initiated"),), new_admin);
        Ok(())
    }

    /// Completes the admin transfer started by `transfer_admin`. Must be
    /// authorized by the pending admin, which becomes the stored admin and
    /// clears `PendingAdmin`.
    ///
    /// Not gated behind pause (see `transfer_admin`).
    ///
    /// Errors: `NoPendingAdmin` (no nomination outstanding), `Unauthorized`
    /// (caller is not the pending admin).
    /// Emits: `admin_transferred`.
    pub fn accept_admin(env: Env, new_admin: Address) -> Result<(), RoleManagerError> {
        new_admin.require_auth();
        let pending: Address = env
            .storage()
            .instance()
            .get(&DataKey::PendingAdmin)
            .ok_or(RoleManagerError::NoPendingAdmin)?;
        if pending != new_admin {
            return Err(RoleManagerError::Unauthorized);
        }
        env.storage().instance().set(&DataKey::Admin, &new_admin);
        env.storage().instance().remove(&DataKey::PendingAdmin);
        env.events()
            .publish((Symbol::new(&env, "admin_transferred"),), new_admin);
        Ok(())
    }

    /// Returns the staged pending admin for an in-progress transfer, or `None`
    /// when no nomination is outstanding (including after acceptance).
    pub fn get_pending_admin(env: Env) -> Option<Address> {
        env.storage().instance().get(&DataKey::PendingAdmin)
    }

    // -------------------------------------------------------------------------
    // Invariant audit (#936)
    // -------------------------------------------------------------------------

    /// Read-only audit of the instance-level invariants. Operators and
    /// monitors can detect a half-initialized instance before mutating it.
    pub fn verify_invariants(env: Env) -> Result<(), RoleManagerError> {
        invariants::check(&env)
    }

    /// Read-only audit of one account's grant list. Corrupt lists (empty
    /// symbols, duplicates, or more than the configured maximum) are reported
    /// as `StateInconsistency` / `TooManyRoles` instead of being trusted.
    pub fn verify_account_roles(env: Env, account: Address) -> Result<(), RoleManagerError> {
        invariants::verify_grants(&env, &roles::stored_roles(&env, &account))
    }
}
