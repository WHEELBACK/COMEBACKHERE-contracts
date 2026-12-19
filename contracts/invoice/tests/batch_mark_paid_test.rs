use invoice::{
    InvoiceContract, InvoiceContractClient, InvoiceError, InvoiceStatus, MaybeAddress, MaybeBytes,
    MAX_BATCH_SIZE,
};
use soroban_sdk::{testutils::Address as _, Address, Env, Vec};

const AMOUNT_USDC: i128 = 10_000_000;
const GROSS_USDC: i128 = 10_250_000;

struct Fixture {
    env: Env,
    admin: Address,
    merchant: Address,
    client: InvoiceContractClient<'static>,
}

fn setup() -> Fixture {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let merchant = Address::generate(&env);
    let contract_id = env.register_contract(None, InvoiceContract);
    let client = InvoiceContractClient::new(&env, &contract_id);
    client.initialize(&admin);
    Fixture { env, admin, merchant, client }
}

fn create(f: &Fixture) -> u64 {
    f.client.create_invoice(
        &f.merchant,
        &AMOUNT_USDC,
        &GROSS_USDC,
        &3_600,
        &MaybeBytes::None,
        &MaybeBytes::None,
        &0,
        &MaybeAddress::None,
    )
}

#[test]
fn batch_mark_paid_skips_missing_and_non_pending_ids() {
    let f = setup();
    let payer = Address::generate(&f.env);
    let pending_id = create(&f);
    let paid_id = create(&f);
    f.client.mark_paid(
        &f.admin,
        &paid_id,
        &payer,
        &MaybeBytes::None,
        &MaybeAddress::None,
    );
    let ids = Vec::from_array(&f.env, [pending_id, paid_id, 999]);

    assert_eq!(
        f.client.batch_mark_paid(
            &f.admin,
            &ids,
            &Some(payer.clone()),
            &MaybeBytes::None,
            &MaybeAddress::None,
        ),
        1
    );
    assert_eq!(f.client.get_invoice_status(&pending_id), InvoiceStatus::Paid);
    assert_eq!(f.client.get_invoice_status(&paid_id), InvoiceStatus::Paid);
    assert_eq!(f.client.get_invoices_by_payer(&payer, &0, &10).len(), 2);
}

#[test]
fn batch_mark_paid_rejects_oversized_lists() {
    let f = setup();
    let payer = Address::generate(&f.env);
    let mut ids = Vec::new(&f.env);
    for id in 0..=MAX_BATCH_SIZE {
        ids.push_back(id as u64);
    }

    let err = f
        .client
        .try_batch_mark_paid(
            &f.admin,
            &ids,
            &Some(payer),
            &MaybeBytes::None,
            &MaybeAddress::None,
        )
        .unwrap_err()
        .unwrap();
    assert_eq!(err, InvoiceError::BatchTooLarge);
}

#[test]
fn batch_mark_paid_handles_duplicate_ids_once() {
    let f = setup();
    let payer = Address::generate(&f.env);
    let id = create(&f);
    let ids = Vec::from_array(&f.env, [id, id]);

    assert_eq!(
        f.client.batch_mark_paid(
            &f.admin,
            &ids,
            &Some(payer.clone()),
            &MaybeBytes::None,
            &MaybeAddress::None,
        ),
        1
    );
    assert_eq!(f.client.get_invoices_by_payer(&payer, &0, &10).len(), 1);
}

#[test]
fn batch_mark_paid_without_payer_is_a_no_op() {
    let f = setup();
    let id = create(&f);
    let ids = Vec::from_array(&f.env, [id]);

    assert_eq!(
        f.client.batch_mark_paid(
            &f.admin,
            &ids,
            &None,
            &MaybeBytes::None,
            &MaybeAddress::None,
        ),
        0
    );
    assert_eq!(f.client.get_invoice_status(&id), InvoiceStatus::Pending);
}
