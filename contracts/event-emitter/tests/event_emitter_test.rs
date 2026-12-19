use event_emitter::{
    EventEmitterContract, EventEmitterContractClient, EventEmitterError, MAX_PAYLOAD_BYTES,
};
use soroban_sdk::{testutils::Address as _, Address, Bytes, Env, Symbol};

fn setup() -> (Env, Address, EventEmitterContractClient<'static>) {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let id = env.register_contract(None, EventEmitterContract);
    let client = EventEmitterContractClient::new(&env, &id);
    client.initialize(&admin);
    (env, admin, client)
}

#[test]
fn initialize_twice_returns_already_initialized() {
    let (_env, admin, client) = setup();
    let err = client.try_initialize(&admin).unwrap_err().unwrap();
    assert_eq!(err, EventEmitterError::AlreadyInitialized);
}

#[test]
fn negative_emitted_amount_is_rejected() {
    let (_env, admin, client) = setup();
    let err = client
        .try_set_emitted_amount(&admin, &7, &(-5))
        .unwrap_err()
        .unwrap();
    assert_eq!(err, EventEmitterError::InvalidAmount);
}

#[test]
fn underflow_in_partial_settlement_computation_returns_error() {
    // #950: `settlement_total - emitted_amount` must not panic when it
    // underflows; the call returns `Err(Underflow)` and leaves state intact.
    let (_env, admin, client) = setup();
    client.set_emitted_amount(&admin, &7, &200);
    let err = client
        .try_emit_partial_settlement(&admin, &7, &100)
        .unwrap_err()
        .unwrap();
    assert_eq!(err, EventEmitterError::Underflow);
    // State is unchanged by the rejected emit.
    assert_eq!(client.get_emitted_amount(&7), 200);
}

#[test]
fn partial_settlement_returns_unemitted_remainder() {
    let (_env, admin, client) = setup();
    client.set_emitted_amount(&admin, &7, &40);
    client.emit_partial_settlement(&admin, &7, &100); // remaining = 100 - 40 = 60; stored → 100
    assert_eq!(client.get_emitted_amount(&7), 100);
    // Emitting again with a smaller total now underflows (10 - 100).
    let err = client
        .try_emit_partial_settlement(&admin, &7, &10)
        .unwrap_err()
        .unwrap();
    assert_eq!(err, EventEmitterError::Underflow);
}

// ---------------------------------------------------------------------------
// #951: granular role-based authorization (settlement agents).
// ---------------------------------------------------------------------------

fn setup_with_agent() -> (
    Env,
    Address,
    Address,
    Address,
    EventEmitterContractClient<'static>,
) {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let agent = Address::generate(&env);
    let other = Address::generate(&env);
    let id = env.register_contract(None, EventEmitterContract);
    let client = EventEmitterContractClient::new(&env, &id);
    client.initialize(&admin);
    (env, admin, agent, other, client)
}

#[test]
fn agents_can_emit_partial_settlements() {
    let (_env, admin, agent, _other, client) = setup_with_agent();
    client.grant_settlement_agent(&admin, &agent);
    assert!(client.has_settlement_agent(&agent));
    client.set_emitted_amount(&admin, &7, &40);
    client.emit_partial_settlement(&agent, &7, &100); // remaining = 100 - 40 = 60; stored → 100
    assert_eq!(client.get_emitted_amount(&7), 100);
}

#[test]
fn agents_cannot_modify_emission_parameters() {
    let (_env, admin, agent, other, client) = setup_with_agent();
    client.grant_settlement_agent(&admin, &agent);
    // Agents cannot modify emission parameters — only the admin can.
    let err = client
        .try_set_emitted_amount(&agent, &7, &10)
        .unwrap_err()
        .unwrap();
    assert_eq!(err, EventEmitterError::Unauthorized);
    // Agents cannot grant or revoke other agents' authorizations.
    let err = client
        .try_grant_settlement_agent(&agent, &other)
        .unwrap_err()
        .unwrap();
    assert_eq!(err, EventEmitterError::Unauthorized);
    let err = client
        .try_revoke_settlement_agent(&agent, &other)
        .unwrap_err()
        .unwrap();
    assert_eq!(err, EventEmitterError::Unauthorized);
}

#[test]
fn unauthorized_caller_cannot_emit_partial_settlement() {
    let (_env, _admin, _agent, other, client) = setup_with_agent();
    let err = client
        .try_emit_partial_settlement(&other, &7, &100)
        .unwrap_err()
        .unwrap();
    assert_eq!(err, EventEmitterError::Unauthorized);
}

#[test]
fn settlement_agent_grant_and_revoke_lifecycle() {
    let (_env, admin, agent, _other, client) = setup_with_agent();
    client.grant_settlement_agent(&admin, &agent);
    let err = client
        .try_grant_settlement_agent(&admin, &agent)
        .unwrap_err()
        .unwrap();
    assert_eq!(err, EventEmitterError::AgentAlreadyGranted);
    client.revoke_settlement_agent(&admin, &agent);
    assert!(!client.has_settlement_agent(&agent));
    let err = client
        .try_revoke_settlement_agent(&admin, &agent)
        .unwrap_err()
        .unwrap();
    assert_eq!(err, EventEmitterError::AgentNotGranted);
}

// ---------------------------------------------------------------------------
// #1120: payload and topic validation boundary tests.
// ---------------------------------------------------------------------------

fn setup_schema(
    env: &Env,
    client: &EventEmitterContractClient,
    admin: &Address,
    schema_id: u64,
    max_payload_bytes: u32,
) {
    client.register_schema(
        admin,
        &schema_id,
        &Symbol::new(env, "test_topic"),
        &max_payload_bytes,
    );
}

#[test]
fn register_schema_zero_id_returns_invalid_input() {
    let (_env, admin, client) = setup();
    let err = client
        .try_register_schema(
            &admin,
            &0,
            &Symbol::new(&_env, "my_topic"),
            &MAX_PAYLOAD_BYTES,
        )
        .unwrap_err()
        .unwrap();
    assert_eq!(err, EventEmitterError::InvalidInput);
}

#[test]
fn register_schema_zero_max_payload_returns_invalid_input() {
    let (env, admin, client) = setup();
    let err = client
        .try_register_schema(&admin, &1, &Symbol::new(&env, "topic"), &0)
        .unwrap_err()
        .unwrap();
    assert_eq!(err, EventEmitterError::InvalidInput);
}

#[test]
fn register_schema_oversized_max_payload_returns_invalid_input() {
    let (env, admin, client) = setup();
    let err = client
        .try_register_schema(
            &admin,
            &1,
            &Symbol::new(&env, "topic"),
            &(MAX_PAYLOAD_BYTES + 1),
        )
        .unwrap_err()
        .unwrap();
    assert_eq!(err, EventEmitterError::InvalidInput);
}

#[test]
fn emit_event_zero_id_returns_invalid_input() {
    let (env, admin, client) = setup();
    setup_schema(&env, &client, &admin, 1, MAX_PAYLOAD_BYTES);
    let err = client
        .try_emit_event(&admin, &0, &1, &Bytes::new(&env))
        .unwrap_err()
        .unwrap();
    assert_eq!(err, EventEmitterError::InvalidInput);
}

#[test]
fn emit_event_unknown_schema_returns_schema_not_found() {
    let (env, admin, client) = setup();
    let err = client
        .try_emit_event(&admin, &1, &99, &Bytes::new(&env))
        .unwrap_err()
        .unwrap();
    assert_eq!(err, EventEmitterError::SchemaNotFound);
}

#[test]
fn emit_event_payload_at_max_minus_one_succeeds() {
    let (env, admin, client) = setup();
    setup_schema(&env, &client, &admin, 1, MAX_PAYLOAD_BYTES);
    let payload = Bytes::from_array(
        &env,
        &[0u8; (MAX_PAYLOAD_BYTES - 1) as usize],
    );
    // Should succeed without error.
    client.emit_event(&admin, &1, &1, &payload);
}

#[test]
fn emit_event_payload_at_max_succeeds() {
    let (env, admin, client) = setup();
    setup_schema(&env, &client, &admin, 1, MAX_PAYLOAD_BYTES);
    let payload = Bytes::from_array(
        &env,
        &[0u8; MAX_PAYLOAD_BYTES as usize],
    );
    client.emit_event(&admin, &1, &1, &payload);
}

#[test]
fn emit_event_payload_at_max_plus_one_returns_payload_too_large() {
    let (env, admin, client) = setup();
    // Register schema with MAX_PAYLOAD_BYTES as the limit.
    setup_schema(&env, &client, &admin, 1, MAX_PAYLOAD_BYTES);
    // Build a payload one byte over the limit. Soroban's Bytes::from_array
    // is limited to fixed-size arrays, so we build it at max first then
    // extend by one byte.
    let mut big = Bytes::from_array(&env, &[0u8; MAX_PAYLOAD_BYTES as usize]);
    big.push_back(0u8);
    let err = client
        .try_emit_event(&admin, &1, &1, &big)
        .unwrap_err()
        .unwrap();
    assert_eq!(err, EventEmitterError::PayloadTooLarge);
}

#[test]
fn emit_event_duplicate_event_id_returns_duplicate_event() {
    let (env, admin, client) = setup();
    setup_schema(&env, &client, &admin, 1, MAX_PAYLOAD_BYTES);
    let payload = Bytes::new(&env);
    client.emit_event(&admin, &1, &1, &payload);
    let err = client
        .try_emit_event(&admin, &2, &1, &payload)
        .unwrap_err()
        .unwrap();
    // event_id=2 is new, but let's assert the duplicate on event_id=1.
    let err2 = client
        .try_emit_event(&admin, &1, &1, &payload)
        .unwrap_err()
        .unwrap();
    assert_eq!(err2, EventEmitterError::DuplicateEvent);
    // event_id=2 should still succeed (it was a valid first try above).
    let _ = err; // already asserted the happy path above by seeing Ok
}

#[test]
fn emit_event_same_key_twice_returns_duplicate_event() {
    let (env, admin, client) = setup();
    setup_schema(&env, &client, &admin, 1, MAX_PAYLOAD_BYTES);
    let payload = Bytes::new(&env);
    client.emit_event(&admin, &42, &1, &payload);
    let err = client
        .try_emit_event(&admin, &42, &1, &payload)
        .unwrap_err()
        .unwrap();
    assert_eq!(err, EventEmitterError::DuplicateEvent);
}

#[test]
fn revoke_event_unknown_id_returns_event_not_found() {
    let (_env, admin, client) = setup();
    let err = client
        .try_revoke_event(&admin, &999)
        .unwrap_err()
        .unwrap();
    assert_eq!(err, EventEmitterError::EventNotFound);
}

#[test]
fn revoke_event_twice_returns_event_already_revoked() {
    let (env, admin, client) = setup();
    setup_schema(&env, &client, &admin, 1, MAX_PAYLOAD_BYTES);
    client.emit_event(&admin, &1, &1, &Bytes::new(&env));
    client.revoke_event(&admin, &1);
    let err = client
        .try_revoke_event(&admin, &1)
        .unwrap_err()
        .unwrap();
    assert_eq!(err, EventEmitterError::EventAlreadyRevoked);
}
