#![no_main]

use libfuzzer_sys::fuzz_target;
use arbitrary::Arbitrary;

use comebackhere_invoice::{InvoiceContract, InvoiceContractClient};

#[derive(Debug, Arbitrary)]
struct TemplateInput {
    id: u64,
    interval: u64,
    next_due: u64,
    amount: i128,
    active: bool,
}

#[derive(Debug, Arbitrary)]
struct FuzzInput {
    templates: Vec<TemplateInput>,
    now: u64,
    iterations: u8,
}

fuzz_target!(|input: FuzzInput| {
    // Bound the input size so the fuzz target stays fast and deterministic.
    let templates: Vec<TemplateInput> = input.templates.into_iter().take(16).collect();

    let env = soroban_sdk::Env::default();
    let contract_id = env.register_contract(None, InvoiceContract);
    let client = InvoiceContractClient::new(&env, &contract_id);

    // Register templates. Duplicate IDs are allowed by the fuzzer and must not panic.
    for t in &templates {
        let _ = client.try_create_template(
            &t.id,
            &t.interval,
            &t.next_due,
            &t.amount,
            &t.active,
        );
    }

    // Drive generation at the provided timestamp. Must not panic.
    let generated = client.try_generate_due_invoices(&input.now);

    // The number of generated invoices must be bounded by the number of
    // templates supplied (each template can generate at most one invoice per call).
    if let Ok(Ok(count)) = generated {
        assert!(
            count <= templates.len() as u32,
            "generated invoice count {} exceeds template count {}",
            count,
            templates.len()
        );
    }

    // Repeated calls at the same timestamp must remain bounded and panic-free.
    for _ in 0..input.iterations.min(4) {
        let _ = client.try_generate_due_invoices(&input.now);
    }
});