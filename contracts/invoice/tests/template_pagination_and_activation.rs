//! Integration tests for paginated template reads and template activation events.

use comebackhere_invoice::{
    InvoiceContract, InvoiceContractClient, TemplateError, TEMPLATE_PAGE_LIMIT,
};
use soroban_sdk::{
    testutils::{Address as _, Events},
    Address, Env, IntoVal, Symbol, Vec,
};

fn setup() -> (Env, InvoiceContractClient<'static>, Address) {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register_contract(None, InvoiceContract);
    let client = InvoiceContractClient::new(&env, &contract_id);
    let merchant = Address::generate(&env);
    (env, client, merchant)
}

fn create_template(
    env: &Env,
    client: &InvoiceContractClient,
    merchant: &Address,
    name: &str,
) -> u64 {
    client.create_template(
        merchant,
        &Symbol::new(env, name),
        &1_000i128,
        &30u32,
        &true,
    )
}

#[test]
fn test_get_invoice_template_page_empty_merchant_list() {
    let (env, client, merchant) = setup();
    let page = client.get_invoice_template_page(&merchant, &0u32, &10u32);
    assert_eq!(page.len(), 0);
    let _ = env;
}

#[test]
fn test_get_invoice_template_page_start_zero() {
    let (env, client, merchant) = setup();
    for i in 0..5u32 {
        create_template(&env, &client, &merchant, &format!("t{}", i));
    }

    let page = client.get_invoice_template_page(&merchant, &0u32, &3u32);
    assert_eq!(page.len(), 3);
}

#[test]
fn test_get_invoice_template_page_mid_range() {
    let (env, client, merchant) = setup();
    for i in 0..10u32 {
        create_template(&env, &client, &merchant, &format!("t{}", i));
    }

    let page = client.get_invoice_template_page(&merchant, &4u32, &3u32);
    assert_eq!(page.len(), 3);
}

#[test]
fn test_get_invoice_template_page_start_equals_len() {
    let (env, client, merchant) = setup();
    for i in 0..4u32 {
        create_template(&env, &client, &merchant, &format!("t{}", i));
    }

    let page = client.get_invoice_template_page(&merchant, &4u32, &10u32);
    assert_eq!(page.len(), 0);
}

#[test]
fn test_get_invoice_template_page_start_past_end() {
    let (env, client, merchant) = setup();
    for i in 0..4u32 {
        create_template(&env, &client, &merchant, &format!("t{}", i));
    }

    let page = client.get_invoice_template_page(&merchant, &100u32, &10u32);
    assert_eq!(page.len(), 0);
}

#[test]
fn test_get_invoice_template_page_limit_zero() {
    let (env, client, merchant) = setup();
    for i in 0..4u32 {
        create_template(&env, &client, &merchant, &format!("t{}", i));
    }

    let page = client.get_invoice_template_page(&merchant, &0u32, &0u32);
    assert_eq!(page.len(), 0);
}

#[test]
fn test_get_invoice_template_page_limit_clamped() {
    let (env, client, merchant) = setup();
    let total = TEMPLATE_PAGE_LIMIT + 5;
    for i in 0..total {
        create_template(&env, &client, &merchant, &format!("t{}", i));
    }

    let page = client.get_invoice_template_page(&merchant, &0u32, &(TEMPLATE_PAGE_LIMIT + 100));
    assert_eq!(page.len(), TEMPLATE_PAGE_LIMIT);
}

#[test]
fn test_set_template_active_emits_event_on_activation() {
    let (env, client, merchant) = setup();
    let template_id = create_template(&env, &client, &merchant, "activate");

    // Deactivate first so we can test the activation path.
    client.set_template_active(&merchant, &template_id, &false);
    env.events().all();

    client.set_template_active(&merchant, &template_id, &true);

    let events = env.events().all();
    let expected_topics: Vec<soroban_sdk::Val> =
        (Symbol::new(&env, "template_activated"),).into_val(&env);
    let found = events.iter().any(|(_, topics, data)| {
        topics == expected_topics && bool::from_val(&env, &data) == true
    });
    assert!(found, "template_activated event with active=true not emitted");
}

#[test]
fn test_set_template_active_emits_event_on_deactivation() {
    let (env, client, merchant) = setup();
    let template_id = create_template(&env, &client, &merchant, "deactivate");
    env.events().all();

    client.set_template_active(&merchant, &template_id, &false);

    let events = env.events().all();
    let expected_topics: Vec<soroban_sdk::Val> =
        (Symbol::new(&env, "template_activated"),).into_val(&env);
    let found = events.iter().any(|(_, topics, data)| {
        topics == expected_topics && bool::from_val(&env, &data) == false
    });
    assert!(found, "template_activated event with active=false not emitted");
}

#[test]
fn test_set_template_active_unauthorized() {
    let (env, client, merchant) = setup();
    let template_id = create_template(&env, &client, &merchant, "auth");
    let other = Address::generate(&env);

    let result = client.try_set_template_active(&other, &template_id, &false);
    assert_eq!(result, Err(Ok(TemplateError::Unauthorized)));
}

#[test]
fn test_set_template_active_missing_template() {
    let (env, client, merchant) = setup();
    let result = client.try_set_template_active(&merchant, &999u64, &false);
    assert_eq!(result, Err(Ok(TemplateError::NotFound)));
}

#[test]
fn test_generate_due_invoices_skips_inactive_templates() {
    let (env, client, merchant) = setup();
    let active_id = create_template(&env, &client, &merchant, "active");
    let inactive_id = create_template(&env, &client, &merchant, "inactive");

    client.set_template_active(&merchant, &inactive_id, &false);

    let generated = client.generate_due_invoices(&merchant);

    // Only the active template should produce invoices.
    assert_eq!(generated, 1);
    let _ = active_id;
}