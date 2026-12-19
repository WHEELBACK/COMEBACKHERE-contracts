#![no_std]
#![allow(deprecated)]

mod errors;

pub use errors::EventEmitterError;

use soroban_sdk::{contract, contractimpl, contracttype, Address, Bytes, Env, Symbol};

/// Maximum payload size in bytes for a single event. (#1120)
pub const MAX_PAYLOAD_BYTES: u32 = 65_536;

/// The emission record stored per settlement ID.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EmissionRecord {
    /// Settlement ID the record belongs to.
    pub settlement_id: u64,
    /// Amount emitted so far (`settlement_total` of the last successful emit).
    pub emitted_amount: i128,
    /// Ledger timestamp of the last update.
    pub last_updated: u64,
}

/// A registered event schema. (#1120)
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventSchema {
    /// Unique schema identifier.
    pub schema_id: u64,
    /// Human-readable topic name.
    pub topic: Symbol,
    /// Maximum allowed payload size for events under this schema.
    pub max_payload_bytes: u32,
}

/// A stored event record. (#1120)
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventRecord {
    /// Unique event identifier.
    pub event_id: u64,
    /// Schema this event belongs to.
    pub schema_id: u64,
    /// Event payload bytes.
    pub payload: Bytes,
    /// Whether this event has been revoked.
    pub revoked: bool,
    /// Ledger timestamp at creation.
    pub created_at: u64,
}

/// Storage keys for the event-emitter contract.
///
/// Used as keys for Soroban instance storage. Variants must not be reordered
/// or removed once deployed; new variants should be appended at the end so
/// that existing on-chain data (keyed by XDR-encoded discriminants) continues
/// to decode correctly.
#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    /// Stored administrator (instance storage).
    Admin,
    /// Emission record per settlement (instance storage).
    EmissionRecord(u64),
    /// Settlement agents authorized to emit partial-settlement events
    /// (instance storage). (#951)
    SettlementAgent(Address),
    /// Stored event record per event ID. (#1120)
    Event(u64),
    /// Stored schema per schema ID. (#1120)
    Schema(u64),
}

#[contract]
pub struct EventEmitterContract;

fn require_admin(env: &Env, admin: &Address) -> Result<(), EventEmitterError> {
    admin.require_auth();
    match env.storage().instance().get::<_, Address>(&DataKey::Admin) {
        Some(stored) if stored == *admin => Ok(()),
        _ => Err(EventEmitterError::Unauthorized),
    }
}

/// Returns `true` if `admin` is the stored administrator.
fn is_admin(env: &Env, admin: &Address) -> bool {
    env.storage()
        .instance()
        .get::<_, Address>(&DataKey::Admin)
        .is_some_and(|stored| stored == *admin)
}

/// Requires the caller to be the admin or a registered settlement agent.
///
/// Granular role-based authorization for #951: only admins and settlement
/// agents may emit partial-settlement events; other callers get
/// `Unauthorized`.
fn require_authorized_emitter(env: &Env, caller: &Address) -> Result<(), EventEmitterError> {
    caller.require_auth();
    if is_admin(env, caller) {
        return Ok(());
    }
    if env
        .storage()
        .instance()
        .get(&DataKey::SettlementAgent(caller.clone()))
        .unwrap_or(false)
    {
        return Ok(());
    }
    Err(EventEmitterError::Unauthorized)
}

#[contractimpl]
impl EventEmitterContract {
    /// One-time initialization: stores `admin`.
    ///
    /// Errors: `AlreadyInitialized`.
    /// Emits: `event_emitter_initialized`.
    pub fn initialize(env: Env, admin: Address) -> Result<(), EventEmitterError> {
        admin.require_auth();
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(EventEmitterError::AlreadyInitialized);
        }
        env.storage().instance().set(&DataKey::Admin, &admin);
        env.events()
            .publish((Symbol::new(&env, "event_emitter_initialized"),), admin);
        Ok(())
    }

    /// Sets the recorded emitted amount for `settlement_id` (admin-only).
    ///
    /// Strict validation: negative amounts are rejected with `InvalidAmount`.
    /// Emits: `emitted_amount_set`.
    pub fn set_emitted_amount(
        env: Env,
        admin: Address,
        settlement_id: u64,
        amount: i128,
    ) -> Result<(), EventEmitterError> {
        require_admin(&env, &admin)?;
        if amount < 0 {
            return Err(EventEmitterError::InvalidAmount);
        }
        let record = EmissionRecord {
            settlement_id,
            emitted_amount: amount,
            last_updated: env.ledger().timestamp(),
        };
        env.storage()
            .instance()
            .set(&DataKey::EmissionRecord(settlement_id), &record);
        env.events().publish(
            (Symbol::new(&env, "emitted_amount_set"), settlement_id),
            amount,
        );
        Ok(())
    }

    /// Emits a partial-settlement event for `settlement_id` and returns the
    /// still-unemitted remainder.
    ///
    /// #951: the caller must be the admin or a registered settlement agent
    /// (`require_authorized_emitter`); other callers get `Unauthorized`.
    ///
    /// The remainder is computed as `settlement_total - emitted_amount` with
    /// **checked** arithmetic; if `emitted_amount > settlement_total` the call
    /// returns `Err(EventEmitterError::Underflow)` instead of panicking — this
    /// is the #950 defensive fix for partial-settlement computations. The
    /// stored record is updated to `emitted_amount = settlement_total` on
    /// success. Strict validation: negative `settlement_total` →
    /// `InvalidAmount`. Emits: `partial_settlement_emitted`.
    pub fn emit_partial_settlement(
        env: Env,
        caller: Address,
        settlement_id: u64,
        settlement_total: i128,
    ) -> Result<i128, EventEmitterError> {
        require_authorized_emitter(&env, &caller)?;
        if settlement_total < 0 {
            return Err(EventEmitterError::InvalidAmount);
        }
        let mut record = env
            .storage()
            .instance()
            .get(&DataKey::EmissionRecord(settlement_id))
            .unwrap_or(EmissionRecord {
                settlement_id,
                emitted_amount: 0,
                last_updated: 0,
            });
        if record.emitted_amount > settlement_total {
            return Err(EventEmitterError::Underflow);
        }
        let remaining = settlement_total
            .checked_sub(record.emitted_amount)
            .ok_or(EventEmitterError::Underflow)?;
        record.emitted_amount = settlement_total;
        record.last_updated = env.ledger().timestamp();
        env.storage()
            .instance()
            .set(&DataKey::EmissionRecord(settlement_id), &record);
        env.events().publish(
            (
                Symbol::new(&env, "partial_settlement_emitted"),
                settlement_id,
            ),
            remaining,
        );
        Ok(remaining)
    }

    /// Returns the recorded emitted amount for `settlement_id` (0 if none).
    pub fn get_emitted_amount(env: Env, settlement_id: u64) -> i128 {
        env.storage()
            .instance()
            .get::<_, EmissionRecord>(&DataKey::EmissionRecord(settlement_id))
            .map(|record| record.emitted_amount)
            .unwrap_or(0)
    }

    /// Grants settlement-agent authorization to `agent` (admin-only, #951).
    ///
    /// Strict validation: granting an already-authorized agent returns
    /// `AgentAlreadyGranted`.
    /// Emits: `settlement_agent_granted`.
    pub fn grant_settlement_agent(
        env: Env,
        admin: Address,
        agent: Address,
    ) -> Result<(), EventEmitterError> {
        require_admin(&env, &admin)?;
        if env
            .storage()
            .instance()
            .get(&DataKey::SettlementAgent(agent.clone()))
            .unwrap_or(false)
        {
            return Err(EventEmitterError::AgentAlreadyGranted);
        }
        env.storage()
            .instance()
            .set(&DataKey::SettlementAgent(agent.clone()), &true);
        env.events()
            .publish((Symbol::new(&env, "settlement_agent_granted"),), agent);
        Ok(())
    }

    /// Revokes settlement-agent authorization from `agent` (admin-only, #951).
    ///
    /// Strict validation: revoking a non-authorized agent returns
    /// `AgentNotGranted`.
    /// Emits: `settlement_agent_revoked`.
    pub fn revoke_settlement_agent(
        env: Env,
        admin: Address,
        agent: Address,
    ) -> Result<(), EventEmitterError> {
        require_admin(&env, &admin)?;
        if !env
            .storage()
            .instance()
            .get(&DataKey::SettlementAgent(agent.clone()))
            .unwrap_or(false)
        {
            return Err(EventEmitterError::AgentNotGranted);
        }
        env.storage()
            .instance()
            .remove(&DataKey::SettlementAgent(agent.clone()));
        env.events()
            .publish((Symbol::new(&env, "settlement_agent_revoked"),), agent);
        Ok(())
    }

    /// Returns `true` if `agent` is authorized to emit partial-settlement
    /// events (i.e. holds a settlement-agent grant).
    pub fn has_settlement_agent(env: Env, agent: Address) -> bool {
        env.storage()
            .instance()
            .get(&DataKey::SettlementAgent(agent))
            .unwrap_or(false)
    }

    // -----------------------------------------------------------------------
    // #1120: emit_event, register_schema, revoke_event with validation.
    // -----------------------------------------------------------------------

    /// Registers a new event schema (admin-only). (#1120)
    ///
    /// The `topic` symbol must be non-empty. `max_payload_bytes` must be
    /// greater than zero and no greater than [`MAX_PAYLOAD_BYTES`].
    ///
    /// Errors: `Unauthorized`, `InvalidInput`.
    /// Emits: `schema_registered`.
    pub fn register_schema(
        env: Env,
        admin: Address,
        schema_id: u64,
        topic: Symbol,
        max_payload_bytes: u32,
    ) -> Result<(), EventEmitterError> {
        require_admin(&env, &admin)?;
        if schema_id == 0 {
            return Err(EventEmitterError::InvalidInput);
        }
        // A Symbol with zero characters is effectively empty.
        if topic.len() == 0 {
            return Err(EventEmitterError::InvalidInput);
        }
        if max_payload_bytes == 0 || max_payload_bytes > MAX_PAYLOAD_BYTES {
            return Err(EventEmitterError::InvalidInput);
        }
        let schema = EventSchema {
            schema_id,
            topic: topic.clone(),
            max_payload_bytes,
        };
        env.storage()
            .instance()
            .set(&DataKey::Schema(schema_id), &schema);
        env.events().publish(
            (Symbol::new(&env, "schema_registered"), schema_id),
            schema,
        );
        Ok(())
    }

    /// Emits an event record for `event_id` under `schema_id`. (#1120)
    ///
    /// Validation:
    /// - `event_id` must be non-zero.
    /// - `schema_id` must reference a registered schema.
    /// - `payload` length must not exceed the schema's `max_payload_bytes`
    ///   (returns `PayloadTooLarge` when it does).
    /// - An event with `event_id` must not already exist (`DuplicateEvent`).
    ///
    /// Errors: `Unauthorized`, `InvalidInput`, `SchemaNotFound`,
    ///         `PayloadTooLarge`, `DuplicateEvent`.
    /// Emits: `event_emitted`.
    pub fn emit_event(
        env: Env,
        admin: Address,
        event_id: u64,
        schema_id: u64,
        payload: Bytes,
    ) -> Result<(), EventEmitterError> {
        require_admin(&env, &admin)?;
        if event_id == 0 {
            return Err(EventEmitterError::InvalidInput);
        }
        // Look up schema; fail with SchemaNotFound if absent.
        let schema: EventSchema = env
            .storage()
            .instance()
            .get(&DataKey::Schema(schema_id))
            .ok_or(EventEmitterError::SchemaNotFound)?;
        // Payload size check — at max is allowed, above max is PayloadTooLarge.
        if payload.len() > schema.max_payload_bytes {
            return Err(EventEmitterError::PayloadTooLarge);
        }
        // Idempotency guard.
        if env.storage().instance().has(&DataKey::Event(event_id)) {
            return Err(EventEmitterError::DuplicateEvent);
        }
        let record = EventRecord {
            event_id,
            schema_id,
            payload: payload.clone(),
            revoked: false,
            created_at: env.ledger().timestamp(),
        };
        env.storage()
            .instance()
            .set(&DataKey::Event(event_id), &record);
        env.events().publish(
            (Symbol::new(&env, "event_emitted"), event_id),
            record,
        );
        Ok(())
    }

    /// Revokes the event identified by `event_id` (admin-only). (#1120)
    ///
    /// Errors: `Unauthorized`, `EventNotFound`, `EventAlreadyRevoked`.
    /// Emits: `event_revoked`.
    pub fn revoke_event(
        env: Env,
        admin: Address,
        event_id: u64,
    ) -> Result<(), EventEmitterError> {
        require_admin(&env, &admin)?;
        let mut record: EventRecord = env
            .storage()
            .instance()
            .get(&DataKey::Event(event_id))
            .ok_or(EventEmitterError::EventNotFound)?;
        if record.revoked {
            return Err(EventEmitterError::EventAlreadyRevoked);
        }
        record.revoked = true;
        env.storage()
            .instance()
            .set(&DataKey::Event(event_id), &record);
        env.events().publish(
            (Symbol::new(&env, "event_revoked"), event_id),
            admin,
        );
        Ok(())
    }
}
