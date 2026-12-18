use crate::types::TimeLock;
use soroban_sdk::{symbol_short, Address, Env, Symbol};

pub fn lock_created(env: &Env, id: u64, lock: &TimeLock) {
    env.events()
        .publish((symbol_short!("LOCKED"), id), lock.clone());
}

pub fn lock_released(env: &Env, id: u64, lock: &TimeLock) {
    env.events()
        .publish((symbol_short!("RELEASED"), id), lock.clone());
}

pub fn lock_cancelled(env: &Env, id: u64, lock: &TimeLock) {
    env.events()
        .publish((symbol_short!("CANCELLED"), id), lock.clone());
}

pub fn contract_paused(env: &Env) {
    env.events().publish((symbol_short!("PAUSED"),), ());
}

pub fn contract_unpaused(env: &Env) {
    env.events().publish((symbol_short!("UNPAUSED"),), ());
}

/// Emitted when the current admin nominates a new admin (#1116).
pub fn admin_transfer_initiated(env: &Env, new_admin: &Address) {
    env.events().publish(
        (Symbol::new(env, "admin_transfer_initiated"),),
        new_admin.clone(),
    );
}

/// Emitted when the nominated admin accepts and the transfer is complete (#1116).
pub fn admin_transferred(env: &Env, new_admin: &Address) {
    env.events().publish(
        (Symbol::new(env, "admin_transferred"),),
        new_admin.clone(),
    );
}
