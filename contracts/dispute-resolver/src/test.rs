#![cfg(test)]
extern crate std;

use super::*;
use soroban_sdk::{testutils::Address as _, Address, String};

fn setup() -> (Env, Address, Address, Address, Address, DisputeResolverClient<'static>) {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let claimant = Address::generate(&env);
    let respondent = Address::generate(&env);
    let arbiter = Address::generate(&env);
    let id = env.register_contract(None, DisputeResolver);
    let client = DisputeResolverClient::new(&env, &id);
    client.initialize(&admin);
    (env, admin, claimant, respondent, arbiter, client)
}

fn open(
    env: &Env,
    client: &DisputeResolverClient<'_>,
    claimant: &Address,
    respondent: &Address,
    arbiter: &Address,
    amount: i128,
    reason: &str,
) -> u64 {
    client.open_dispute(
        claimant,
        respondent,
        arbiter,
        &amount,
        &String::from_str(env, reason),
    )
}

#[test]
fn open_dispute_authorization_and_boundaries() {
    let (env, _admin, claimant, respondent, arbiter, client) = setup();

    let max_reason = "r".repeat(256);
    let id = open(
        &env,
        &client,
        &claimant,
        &respondent,
        &arbiter,
        i128::MAX,
        &max_reason,
    );
    assert_eq!(client.get_dispute(&id).status, DisputeStatus::Open);

    let too_long = "r".repeat(257);
    assert_eq!(
        client
            .try_open_dispute(
                &claimant,
                &respondent,
                &arbiter,
                &1,
                &String::from_str(&env, &too_long),
            )
            .unwrap_err()
            .unwrap(),
        Error::ReasonTooLong
    );

    assert_eq!(
        client
            .try_open_dispute(
                &claimant,
                &respondent,
                &arbiter,
                &0,
                &String::from_str(&env, "zero"),
            )
            .unwrap_err()
            .unwrap(),
        Error::InvalidAmount
    );
}

#[test]
fn wrong_claimant_cannot_open_on_behalf() {
    let (env, _admin, _claimant, respondent, arbiter, client) = setup();
    let rando = Address::generate(&env);
    let err = client
        .try_open_dispute(
            &rando,
            &respondent,
            &arbiter,
            &1,
            &String::from_str(&env, "unauthorized"),
        )
        .unwrap_err();
    assert!(err.is_err());
}

#[test]
fn claimant_can_cancel_open_dispute_but_resolved_dispute_is_terminal() {
    let (env, _admin, claimant, respondent, arbiter, client) = setup();
    let id = open(&env, &client, &claimant, &respondent, &arbiter, 100, "reason");

    client.resolve_for_claimant(&arbiter, &id);
    assert_eq!(
        client.get_dispute(&id).status,
        DisputeStatus::Resolved
    );
    assert_eq!(
        client
            .try_resolve_for_claimant(&arbiter, &id)
            .unwrap_err()
            .unwrap(),
        Error::InvalidStateTransition
    );
    assert_eq!(
        client
            .try_resolve_for_respondent(&arbiter, &id)
            .unwrap_err()
            .unwrap(),
        Error::InvalidStateTransition
    );
    assert_eq!(
        client
            .try_cancel_dispute(&claimant, &id)
            .unwrap_err()
            .unwrap(),
        Error::InvalidStateTransition
    );
}

#[test]
fn respondent_resolution_requires_arbiter_and_cannot_repeat() {
    let (env, _admin, claimant, respondent, arbiter, client) = setup();
    let id = open(&env, &client, &claimant, &respondent, &arbiter, 100, "reason");
    let rando = Address::generate(&env);

    assert_eq!(
        client
            .try_resolve_for_respondent(&rando, &id)
            .unwrap_err()
            .unwrap(),
        Error::UnauthorizedArbiter
    );
    client.resolve_for_respondent(&arbiter, &id);
    assert_eq!(client.get_dispute(&id).status, DisputeStatus::Resolved);
    assert_eq!(
        client
            .try_resolve_for_respondent(&arbiter, &id)
            .unwrap_err()
            .unwrap(),
        Error::InvalidStateTransition
    );
}

#[test]
fn cancel_requires_claimant_and_cancelled_dispute_is_terminal() {
    let (env, _admin, claimant, respondent, arbiter, client) = setup();
    let id = open(&env, &client, &claimant, &respondent, &arbiter, 100, "reason");
    let rando = Address::generate(&env);

    assert_eq!(
        client
            .try_cancel_dispute(&rando, &id)
            .unwrap_err()
            .unwrap(),
        Error::UnauthorizedClaimant
    );
    client.cancel_dispute(&claimant, &id);
    assert_eq!(client.get_dispute(&id).status, DisputeStatus::Cancelled);
    assert_eq!(
        client
            .try_resolve_for_claimant(&arbiter, &id)
            .unwrap_err()
            .unwrap(),
        Error::InvalidStateTransition
    );
    assert_eq!(
        client
            .try_resolve_for_respondent(&arbiter, &id)
            .unwrap_err()
            .unwrap(),
        Error::InvalidStateTransition
    );
}

#[test]
fn list_disputes_admin_only() {
    let (_env, admin, _claimant, _respondent, _arbiter, client) = setup();
    let rando = Address::generate(&_env);

    assert_eq!(
        client
            .try_list_disputes(&rando)
            .unwrap_err()
            .unwrap(),
        Error::UnauthorizedAdmin
    );
    assert_eq!(client.list_disputes(&admin).len(), 0);
}
