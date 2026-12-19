//! #1139 / #1138 / #1140: schema version read, admin-gated upgrade auth, and
//! the creation-cooldown admin setter/getter including `CooldownActive`
//! enforcement against `create_invoice`.

use invoice::{
    InvoiceContract, InvoiceContractClient, InvoiceError, MaybeAddress, MaybeBytes,
    CURRENT_SCHEMA_VERSION, MAX_CREATION_COOLDOWN_SECONDS,
};
use soroban_sdk::{
    testutils::{Address as _, Ledger},
    Address, BytesN, Env,
};

extern crate std;

fn setup() -> (Env, Address, InvoiceContractClient<'static>) {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let contract_id = env.register_contract(None, InvoiceContract);
    let client = InvoiceContractClient::new(&env, &contract_id);
    client.initialize(&admin);
    (env, admin, client)
}

fn create_invoice(client: &InvoiceContractClient<'static>, merchant: &Address) -> u64 {
    client.create_invoice(
        merchant,
        &10_000_000,
        &10_250_000,
        &3600,
        &MaybeBytes::None,
        &MaybeBytes::None,
        &0,
        &MaybeAddress::None,
    )
}

// --- #1139: schema version ---

#[test]
fn schema_version_is_non_zero_after_initialization() {
    let (_env, _admin, client) = setup();
    let version = client.get_schema_version();
    assert!(version > 0);
    assert_eq!(version, CURRENT_SCHEMA_VERSION);
}

// --- #1138: upgrade auth ---

#[test]
fn upgrade_rejects_a_non_admin_caller() {
    let (env, _admin, client) = setup();
    let hash = BytesN::from_array(&env, &[0u8; 32]);
    // auth is mocked for everyone, so the rejection must come from the stored
    // admin comparison itself, not from a missing signature.
    let stranger = Address::generate(&env);
    let result = client.try_upgrade(&stranger, &hash);
    assert_eq!(result, Err(Ok(InvoiceError::Unauthorized)));
}

// --- #1140: creation cooldown ---

#[test]
fn creation_cooldown_defaults_to_zero_and_reads_back_updates() {
    let (_env, admin, client) = setup();
    assert_eq!(client.get_creation_cooldown(), 0);

    client.set_creation_cooldown(&admin, &600);
    assert_eq!(client.get_creation_cooldown(), 600);

    client.set_creation_cooldown(&admin, &0);
    assert_eq!(client.get_creation_cooldown(), 0);
}

#[test]
fn set_creation_cooldown_rejects_values_above_the_maximum() {
    let (_env, admin, client) = setup();
    let too_large = MAX_CREATION_COOLDOWN_SECONDS + 1;
    let result = client.try_set_creation_cooldown(&admin, &too_large);
    assert_eq!(result, Err(Ok(InvoiceError::CooldownTooLong)));

    // The boundary value itself is accepted.
    client.set_creation_cooldown(&admin, &MAX_CREATION_COOLDOWN_SECONDS);
    assert_eq!(
        client.get_creation_cooldown(),
        MAX_CREATION_COOLDOWN_SECONDS
    );
}

#[test]
fn set_creation_cooldown_requires_admin_authorization() {
    let (env, _admin, client) = setup();
    // mock_all_auths signs for everyone, so the rejection has to come from the
    // stored admin/role check itself: a random address is neither admin nor
    // ConfigManager.
    let result = client.try_set_creation_cooldown(&Address::generate(&env), &600);
    assert_eq!(result, Err(Ok(InvoiceError::Unauthorized)));
}

#[test]
fn cooldown_is_enforced_and_elapses() {
    let (env, admin, client) = setup();
    let merchant = Address::generate(&env);
    client.set_creation_cooldown(&admin, &3600);

    let first = create_invoice(&client, &merchant);
    assert!(first > 0);

    // Same ledger timestamp: inside the cooldown window.
    let blocked = client.try_create_invoice(
        &merchant,
        &10_000_000,
        &10_250_000,
        &3600,
        &MaybeBytes::None,
        &MaybeBytes::None,
        &0,
        &MaybeAddress::None,
    );
    assert_eq!(blocked, Err(Ok(InvoiceError::CooldownActive)));

    // Past the window: creation succeeds again.
    env.ledger().with_mut(|l| l.timestamp += 3601);
    let second = create_invoice(&client, &merchant);
    assert!(second > first);
}

#[test]
fn cooldown_is_isolated_per_merchant() {
    let (env, admin, client) = setup();
    let merchant_a = Address::generate(&env);
    let merchant_b = Address::generate(&env);
    client.set_creation_cooldown(&admin, &3600);

    create_invoice(&client, &merchant_a);
    // A different merchant is not inside merchant_a's window.
    let id_b = create_invoice(&client, &merchant_b);
    assert!(id_b > 0);
}

#[test]
fn zero_cooldown_leaves_creation_unrestricted() {
    let (env, _admin, client) = setup();
    let merchant = Address::generate(&env);
    create_invoice(&client, &merchant);
    // No admin-configured cooldown: back-to-back creations succeed.
    let second = create_invoice(&client, &merchant);
    assert!(second > 0);
    let _ = env;
}
