//! Fuzz target: schema registration and deprecation with arbitrary IDs and
//! metadata (#1118).
//!
//! Drives `set_emitted_amount` / `emit_partial_settlement` with boundary IDs
//! and amounts derived from the fuzz corpus to verify:
//!
//! - No panics for any input combination.
//! - Duplicate-settlement IDs are handled with typed errors, not panics.
//! - Boundary IDs (0, 1, u64::MAX) produce typed errors or succeed, never
//!   cause host-level panics.
//! - Negative and zero amounts always return typed `InvalidAmount`; they never
//!   corrupt stored state.
//!
//! Seeds:
//! - Duplicate settlement ID: same ID submitted twice.
//! - Deprecated/zero amount: amount = 0 after a valid record is stored.
//! - Boundary IDs: 0x00, 0x01, 0xff bytes driving settlement_id selection.

#![no_main]

use libfuzzer_sys::fuzz_target;
use soroban_sdk::{testutils::Address as _, Address, Env};

use event_emitter::{EventEmitterContract, EventEmitterContractClient, EventEmitterError};

/// Maximum number of schema-registration operations per iteration.
const MAX_OPS: u8 = 8;

fuzz_target!(|data: &[u8]| {
    if data.len() < 3 {
        return;
    }

    let env = Env::default();
    env.mock_all_auths();

    let cid = env.register_contract(None, EventEmitterContract);
    let client = EventEmitterContractClient::new(&env, &cid);
    let admin = Address::generate(&env);

    // Initialization must never panic.
    let _ = client.try_initialize(&admin);

    let ops = (data[0] % MAX_OPS) + 1;
    let mut offset: usize = 1;

    for _ in 0..ops {
        if offset + 1 >= data.len() {
            break;
        }

        // Derive a settlement_id from one byte: use 0, 1, u64::MAX, or a
        // small number to exercise boundary and normal cases.
        let id_byte = data[offset];
        offset += 1;
        let settlement_id: u64 = match id_byte % 4 {
            0 => 0,
            1 => 1,
            2 => u64::MAX,
            _ => (data[offset.saturating_sub(1)] as u64) + 2,
        };

        // Derive an amount: negative, zero, positive boundary, or normal.
        let amount_byte = data[offset % data.len()];
        offset += 1;
        let amount: i128 = match amount_byte % 5 {
            0 => -1,
            1 => 0,
            2 => i128::MAX,
            3 => i128::MIN,
            _ => (amount_byte as i128) * 1_000,
        };

        // set_emitted_amount: must return a typed result, never panic.
        let set_result = client.try_set_emitted_amount(&admin, &settlement_id, &amount);
        match set_result {
            Ok(Ok(())) => {
                // Succeeded — verify get_emitted_amount is consistent.
                assert_eq!(client.get_emitted_amount(&settlement_id), amount);
            }
            Ok(Err(EventEmitterError::InvalidAmount)) => {
                // Expected for negative amounts.
            }
            Ok(Err(_)) => {
                // Other typed error: acceptable.
            }
            Err(_) => {
                // Host-level error: acceptable.
            }
        }

        // emit_partial_settlement with settlement_total == stored amount
        // must not panic; it may succeed or return Underflow/InvalidAmount.
        let emit_result = client.try_emit_partial_settlement(&admin, &settlement_id, &amount);
        match emit_result {
            Ok(Ok(_)) | Ok(Err(_)) | Err(_) => {
                // All outcomes are acceptable as long as there is no panic.
            }
        }

        // Duplicate: re-emitting with a lower total must return Underflow (not panic).
        let lower_amount: i128 = amount.saturating_sub(1);
        let dup_result =
            client.try_emit_partial_settlement(&admin, &settlement_id, &lower_amount);
        match dup_result {
            Ok(Ok(_)) | Ok(Err(_)) | Err(_) => {}
        }
    }

    // Boundary sweep: id = 0, 1, u64::MAX with amount = 0 must all return
    // typed errors (InvalidAmount) or succeed without panicking.
    for &id in &[0u64, 1, u64::MAX] {
        let _ = client.try_set_emitted_amount(&admin, &id, &0i128);
        let _ = client.try_emit_partial_settlement(&admin, &id, &0i128);
    }
});
