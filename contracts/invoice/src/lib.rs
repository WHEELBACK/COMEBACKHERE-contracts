#![no_std]
#![allow(deprecated)]
// The soroban-sdk #[contractimpl] macro expands each contract method into
// additional generated items (e.g. the argument-spec helper) whose span
// clippy attributes to the macro invocation rather than the annotated
// function, so a function-level #[allow] doesn't suppress it — see
// create_invoice's 8-argument signature.
#![allow(clippy::too_many_arguments)]

mod entrypoints;
mod events;
mod invariants;
mod invoice;
mod refund;
mod template;
mod validation;

pub use events::{
    ContractUpgradedEvent, CreationCooldownUpdatedEvent, EscrowReleasedEvent,
    GraceWindowUpdatedEvent, InvoiceAmountUpdatedEvent, InvoiceCreatedEvent,
    InvoiceExpiryExtendedEvent, InvoiceTransferredEvent, MaxOpenInvoicesUpdatedEvent,
    MerchantMaxOpenInvoicesUpdatedEvent, RefundNetworkFeeUpdatedEvent, RefundProcessedEvent,
    RefundWindowUpdatedEvent,
};
pub use invariants::verify_invoice_invariants;
pub use invoice::StatusTransition;
pub use invoice::{
    BatchInvoiceParams, DataKey, Invoice, InvoiceError, InvoiceErrorCategory, InvoiceRole,
    InvoiceStatus, InvoiceSummary, MaybeAddress, MaybeBytes, MaybeU64, RefundStatus,
    CURRENT_SCHEMA_VERSION, INVOICE_TTL_EXTEND_TO, INVOICE_TTL_THRESHOLD, MAX_BATCH_EXPIRE,
    MAX_BATCH_SIZE, MAX_CREATION_COOLDOWN_SECONDS, MAX_LATE_FEE_BPS, MAX_PAGE_LIMIT,
    MAX_PAYER_INDEX_ENTRIES,
};
pub use refund::{
    calculate_net_refund, calculate_net_refund_with_network_fee, refund_recipient,
    transfer_net_refund, verify_payment_state, NetRefund, BPS_DENOMINATOR, MAX_REFUND_FEE_BPS,
    MAX_REFUND_NETWORK_FEE, REFUND_NETWORK_FEE,
};
pub use template::{
    InvoiceTemplate, RecurrenceInterval, TEMPLATE_KEEPER_BATCH_SIZE, TEMPLATE_PAGE_LIMIT,
};
pub use validation::require_valid_discount;
pub use validation::{require_memo_not_too_long, MAX_MEMO_BYTES};

use soroban_sdk::{contract, Address, Env, IntoVal, Val, Vec};

/// Extends the TTL of the persistent entry stored under `key` (#884).
///
/// Every persistent write in this contract goes through this helper so that no
/// invoice record, index or audit-log entry can silently age out of the ledger
/// and be evicted: once an entry's remaining TTL falls below
/// [`INVOICE_TTL_THRESHOLD`] ledgers it is bumped back to
/// [`INVOICE_TTL_EXTEND_TO`]. A key with no stored entry is skipped rather
/// than trapping, since `extend_ttl` on a missing key aborts the invocation.
pub(crate) fn bump_persistent<K>(env: &Env, key: &K)
where
    K: IntoVal<Env, Val>,
{
    let storage = env.storage().persistent();
    if storage.has(key) {
        storage.extend_ttl(key, INVOICE_TTL_THRESHOLD, INVOICE_TTL_EXTEND_TO);
    }
}

/// Bumps the TTL of an invoice record and its per-invoice satellite entries
/// (#884), so an invoice is never evicted while its history, refund timestamp
/// or refund breakdown survive, or vice versa.
pub(crate) fn bump_invoice_ttl(env: &Env, id: u64) {
    bump_persistent(env, &DataKey::Invoice(id));
    bump_persistent(env, &DataKey::InvoiceHistory(id));
    bump_persistent(env, &DataKey::RefundRequestedAt(id));
    bump_persistent(env, &DataKey::RefundBreakdown(id));
}

/// Persists `invoice` under `DataKey::Invoice(invoice.id)` after checking the
/// state invariants every stored invoice must satisfy (#882).
///
/// Every invoice write goes through here, so no entrypoint can leave an
/// internally inconsistent record behind; a violation aborts the invocation
/// with `InvoiceError::InvariantViolation` and all of its writes are rolled
/// back.
pub(crate) fn store_invoice(env: &Env, invoice: &Invoice) -> Result<(), InvoiceError> {
    verify_invoice_invariants(invoice)?;
    env.storage()
        .persistent()
        .set(&DataKey::Invoice(invoice.id), invoice);
    bump_invoice_ttl(env, invoice.id);
    Ok(())
}

pub(crate) fn pending_index_add(env: &Env, id: u64) {
    let mut ids: Vec<u64> = env
        .storage()
        .persistent()
        .get(&DataKey::PendingIndex)
        .unwrap_or_else(|| Vec::new(env));
    ids.push_back(id);
    env.storage().persistent().set(&DataKey::PendingIndex, &ids);
    bump_persistent(env, &DataKey::PendingIndex);
}

/// Appends several ids to the pending index with a single read and a single
/// write (#880), instead of one read-modify-write of the whole index per id.
pub(crate) fn pending_index_add_many(env: &Env, new_ids: &Vec<u64>) {
    if new_ids.is_empty() {
        return;
    }
    let mut ids: Vec<u64> = env
        .storage()
        .persistent()
        .get(&DataKey::PendingIndex)
        .unwrap_or_else(|| Vec::new(env));
    ids.append(new_ids);
    env.storage().persistent().set(&DataKey::PendingIndex, &ids);
    bump_persistent(env, &DataKey::PendingIndex);
}

pub(crate) fn pending_index_remove(env: &Env, id: u64) {
    let mut ids: Vec<u64> = match env.storage().persistent().get(&DataKey::PendingIndex) {
        Some(v) => v,
        None => return,
    };
    // #880: remove in place rather than rebuilding a fresh host vector element
    // by element, and skip the write entirely when `id` is not indexed.
    if let Some(index) = ids.first_index_of(id) {
        ids.remove(index);
        env.storage().persistent().set(&DataKey::PendingIndex, &ids);
        bump_persistent(env, &DataKey::PendingIndex);
    }
}

/// Removes several ids from the pending index with a single read and at most
/// a single write (#880).
pub(crate) fn pending_index_remove_many(env: &Env, removed: &Vec<u64>) {
    if removed.is_empty() {
        return;
    }
    let mut ids: Vec<u64> = match env.storage().persistent().get(&DataKey::PendingIndex) {
        Some(v) => v,
        None => return,
    };
    let mut changed = false;
    for id in removed.iter() {
        if let Some(index) = ids.first_index_of(id) {
            ids.remove(index);
            changed = true;
        }
    }
    if changed {
        env.storage().persistent().set(&DataKey::PendingIndex, &ids);
        bump_persistent(env, &DataKey::PendingIndex);
    }
}

/// Appends `id` to the refund-request index (#1162) if it is not already
/// present, mirroring the `PendingIndex` maintenance helpers.
pub(crate) fn refund_request_index_add(env: &Env, id: u64) {
    let mut ids: Vec<u64> = env
        .storage()
        .persistent()
        .get(&DataKey::RefundRequestIndex)
        .unwrap_or_else(|| Vec::new(env));
    if ids.first_index_of(id).is_some() {
        return;
    }
    ids.push_back(id);
    env.storage()
        .persistent()
        .set(&DataKey::RefundRequestIndex, &ids);
    bump_persistent(env, &DataKey::RefundRequestIndex);
}

/// Removes `id` from the refund-request index (#1162) if present, skipping the
/// write entirely when it is not indexed.
pub(crate) fn refund_request_index_remove(env: &Env, id: u64) {
    let mut ids: Vec<u64> = match env.storage().persistent().get(&DataKey::RefundRequestIndex) {
        Some(v) => v,
        None => return,
    };
    if let Some(index) = ids.first_index_of(id) {
        ids.remove(index);
        env.storage()
            .persistent()
            .set(&DataKey::RefundRequestIndex, &ids);
        bump_persistent(env, &DataKey::RefundRequestIndex);
    }
}

/// Removes several ids from the refund-request index (#1162) with a single read
/// and at most a single write.
pub(crate) fn refund_request_index_remove_many(env: &Env, removed: &Vec<u64>) {
    if removed.is_empty() {
        return;
    }
    let mut ids: Vec<u64> = match env.storage().persistent().get(&DataKey::RefundRequestIndex) {
        Some(v) => v,
        None => return,
    };
    let mut changed = false;
    for id in removed.iter() {
        if let Some(index) = ids.first_index_of(id) {
            ids.remove(index);
            changed = true;
        }
    }
    if changed {
        env.storage()
            .persistent()
            .set(&DataKey::RefundRequestIndex, &ids);
        bump_persistent(env, &DataKey::RefundRequestIndex);
    }
}

/// Returns a page of ids from the refund-request index (#1162).
///
/// `limit` is clamped to [`MAX_PAGE_LIMIT`] and a `start` past the end of the
/// index yields an empty page, consistent with `get_pending_ids` and
/// `get_invoices_by_payer`.
pub(crate) fn refund_request_index_page(env: &Env, start: u32, limit: u32) -> Vec<u64> {
    let ids: Vec<u64> = env
        .storage()
        .persistent()
        .get(&DataKey::RefundRequestIndex)
        .unwrap_or_else(|| Vec::new(env));
    let len = ids.len();
    if start >= len {
        return Vec::new(env);
    }
    let capped = if limit > MAX_PAGE_LIMIT {
        MAX_PAGE_LIMIT
    } else {
        limit
    };
    let end = core::cmp::min(start.saturating_add(capped), len);
    let mut page = Vec::new(env);
    for i in start..end {
        if let Some(id) = ids.get(i) {
            page.push_back(id);
        }
    }
    page
}

/// Rejects a creation call that lands inside the merchant's cooldown window
/// (#1140). A `CreationCooldown` of zero (the default) disables the check, so
/// behavior is unchanged until an admin sets a value via
/// `set_creation_cooldown`.
pub(crate) fn require_creation_cooldown_elapsed(
    env: &Env,
    merchant: &Address,
) -> Result<(), InvoiceError> {
    let cooldown: u64 = env
        .storage()
        .instance()
        .get(&DataKey::CreationCooldown)
        .unwrap_or(0u64);
    if cooldown == 0 {
        return Ok(());
    }
    let last: u64 = env
        .storage()
        .persistent()
        .get(&DataKey::LastCreatedAt(merchant.clone()))
        .unwrap_or(0u64);
    if env.ledger().timestamp() < last.saturating_add(cooldown) {
        return Err(InvoiceError::CooldownActive);
    }
    Ok(())
}

/// Records `now` as the merchant's latest creation timestamp (#1140), the
/// anchor the cooldown check measures from.
pub(crate) fn record_creation_timestamp(env: &Env, merchant: &Address) {
    let key = DataKey::LastCreatedAt(merchant.clone());
    env.storage()
        .persistent()
        .set(&key, &env.ledger().timestamp());
    bump_persistent(env, &key);
}

/// Records `id` in `payer`'s index (#711).
///
/// Append-only by position, mirroring the merchant index: the count doubles as
/// the next free position, so a payment costs two writes regardless of how many
/// invoices the payer already has.
///
/// The index is bounded per payer by [`MAX_PAYER_INDEX_ENTRIES`]: once full, the
/// payment still succeeds and the invoice stays fully functional, it simply is
/// not added to this read model. Payment must never depend on a convenience
/// index having room, so hitting the cap is not an error.
pub(crate) fn payer_index_add(env: &Env, payer: &Address, id: u64) {
    let count_key = DataKey::PayerIndexCount(payer.clone());
    let count: u64 = env.storage().persistent().get(&count_key).unwrap_or(0);
    if count >= MAX_PAYER_INDEX_ENTRIES {
        return;
    }
    let entry_key = DataKey::PayerIndexEntry(payer.clone(), count);
    env.storage().persistent().set(&entry_key, &id);
    env.storage().persistent().set(&count_key, &(count + 1));
    bump_persistent(env, &entry_key);
    bump_persistent(env, &count_key);
}

pub(crate) fn append_history(env: &Env, id: u64, from: InvoiceStatus, to: InvoiceStatus) {
    let key = DataKey::InvoiceHistory(id);
    let mut history: Vec<StatusTransition> = env
        .storage()
        .persistent()
        .get(&key)
        .unwrap_or_else(|| Vec::new(env));
    history.push_back(StatusTransition {
        from,
        to,
        timestamp: env.ledger().timestamp(),
    });
    env.storage().persistent().set(&key, &history);
    bump_persistent(env, &key);
}

#[contract]
pub struct InvoiceContract;

#[cfg(test)]
extern crate std;
