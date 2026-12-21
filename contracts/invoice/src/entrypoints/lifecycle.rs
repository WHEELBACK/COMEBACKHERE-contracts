use crate::events::{self, InvoiceAmountUpdatedEvent};
use crate::validation::{
    require_admin, require_expiry_not_too_long, require_hash_not_too_long, require_not_paused,
    require_payer_not_merchant, require_positive_amount, require_usdc_precision,
    require_valid_payment_link_hash,
};
use crate::{
    append_history, payer_index_add, pending_index_add, pending_index_remove,
    require_creation_cooldown_elapsed, record_creation_timestamp,
};
use crate::{
    DataKey, Invoice, InvoiceContract, InvoiceContractArgs, InvoiceContractClient, InvoiceError,
    InvoiceStatus, InvoiceSummary, MaybeAddress, MaybeBytes, MAX_PAGE_LIMIT,
};
use crate::invoice::StatusTransition;
use soroban_sdk::{contractimpl, Address, Env, Vec};

/// Upper bound on the number of merchant index entries scanned by
/// `get_merchant_pending_count`, keeping the read bounded for large indexes.
pub const MAX_MERCHANT_PENDING_SCAN: u32 = 500;

pub(super) fn record_payment(
    env: &Env,
    id: u64,
    mut invoice: Invoice,
    payer: &Address,
    provided_metadata_hash: MaybeBytes,
    payment_token: MaybeAddress,
) -> Result<(), InvoiceError> {
    require_payer_not_merchant(payer, &invoice.merchant)?;

    if provided_metadata_hash != MaybeBytes::None
        && provided_metadata_hash != invoice.metadata_hash
    {
        return Err(InvoiceError::MetadataMismatch);
    }

    if let MaybeAddress::Some(expected) = &invoice.token_address {
        if payment_token != MaybeAddress::Some(expected.clone()) {
            return Err(InvoiceError::TokenMismatch);
        }
    }

    let grace: u64 = env
        .storage()
        .instance()
        .get(&DataKey::GraceWindow)
        .unwrap_or(0u64);
    let effective_deadline = invoice
        .expires_at
        .checked_add(grace)
        .unwrap_or(invoice.expires_at);
    if env.ledger().timestamp() >= effective_deadline {
        return Err(InvoiceError::Expired);
    }

    invoice.status = InvoiceStatus::Paid;
    invoice.paid_at = Some(env.ledger().timestamp());
    invoice.payer = MaybeAddress::Some(payer.clone());
    crate::store_invoice(env, &invoice)?;
    payer_index_add(env, payer, id);
    pending_index_remove(env, id);
    append_history(env, id, InvoiceStatus::Pending, InvoiceStatus::Paid);
    events::invoice_paid(env, id, &invoice);
    Ok(())
}

#[contractimpl]
impl InvoiceContract {
    // --- #58: merchant invoice nonce ---

    /// Create an invoice with an optional merchant-supplied nonce for idempotency.
    /// Pass `merchant_nonce = 0` to skip nonce enforcement.
    /// A non-zero nonce that has already been used for this merchant is rejected.
    #[allow(clippy::too_many_arguments)]
    pub fn create_invoice(
        env: Env,
        merchant: Address,
        amount_usdc: i128,
        gross_usdc: i128,
        expires_in_seconds: u64,
        metadata_hash: MaybeBytes,
        payment_link_hash: MaybeBytes,
        merchant_nonce: u64,
        token_address: MaybeAddress,
    ) -> Result<u64, InvoiceError> {
        merchant.require_auth();
        require_not_paused(&env)?;
        require_positive_amount(amount_usdc, gross_usdc)?;
        // #57: USDC decimal precision guardrail
        require_usdc_precision(amount_usdc, gross_usdc)?;
        require_hash_not_too_long(&metadata_hash)?;
        require_hash_not_too_long(&payment_link_hash)?;
        // #16: payment_link_hash must be exactly 32 bytes when provided
        require_valid_payment_link_hash(&payment_link_hash)?;

        if expires_in_seconds == 0 {
            return Err(InvoiceError::ZeroDuration);
        }
        require_expiry_not_too_long(expires_in_seconds)?;

        // #58: reject duplicate merchant nonce
        if merchant_nonce != 0 {
            let nonce_key = DataKey::MerchantNonce(merchant.clone(), merchant_nonce);
            if env.storage().persistent().has(&nonce_key) {
                return Err(InvoiceError::DuplicateNonce);
            }
        }

        // #1140: enforce the admin-configured per-merchant creation cooldown.
        require_creation_cooldown_elapsed(&env, &merchant)?;

        create_invoice_record(
            &env,
            &merchant,
            amount_usdc,
            gross_usdc,
            expires_in_seconds,
            metadata_hash,
            payment_link_hash,
            merchant_nonce,
            token_address,
        )
    }

    pub fn mark_paid(
        env: Env,
        admin: Address,
        id: u64,
        payer: Address,
        provided_metadata_hash: MaybeBytes,
        payment_token: MaybeAddress,
    ) -> Result<(), InvoiceError> {
        require_admin(&env, &admin)?;
        require_not_paused(&env)?;

        let invoice: Invoice = env
            .storage()
            .persistent()
            .get(&DataKey::Invoice(id))
            .ok_or(InvoiceError::NotFound)?;

        if invoice.status != InvoiceStatus::Pending {
            return Err(InvoiceError::NotPending);
        }

        record_payment(
            &env,
            id,
            invoice,
            &payer,
            provided_metadata_hash,
            payment_token,
        )
    }

    // --- #56: escrow release entrypoint ---

    /// Release escrow for a paid invoice. Admin-only. Transitions Paid → Released.
    pub fn release_escrow(env: Env, admin: Address, id: u64) -> Result<(), InvoiceError> {
        require_admin(&env, &admin)?;
        require_not_paused(&env)?;

        let mut invoice: Invoice = env
            .storage()
            .persistent()
            .get(&DataKey::Invoice(id))
            .ok_or(InvoiceError::NotFound)?;

        if invoice.status != InvoiceStatus::Paid {
            return Err(InvoiceError::NotPaid);
        }

        invoice.status = InvoiceStatus::Released;
        crate::store_invoice(&env, &invoice)?;
        append_history(&env, id, InvoiceStatus::Paid, InvoiceStatus::Released);
        events::escrow_released(&env, id, &invoice);
        Ok(())
    }

    pub fn get_invoice(env: Env, id: u64) -> Result<Invoice, InvoiceError> {
        env.storage()
            .persistent()
            .get(&DataKey::Invoice(id))
            .ok_or(InvoiceError::NotFound)
    }

    pub fn get_invoice_status(env: Env, id: u64) -> Result<InvoiceStatus, InvoiceError> {
        let invoice: Invoice = env
            .storage()
            .persistent()
            .get(&DataKey::Invoice(id))
            .ok_or(InvoiceError::NotFound)?;
        Ok(invoice.status)
    }

    /// #712: lightweight invoice view for list screens.
    ///
    /// Returns the row fields a wallet needs - id, status, amount, expiry - plus
    /// `paid_usdc`/`remaining_usdc` so how much a payer still owes is readable
    /// in one call instead of by replaying `invoice_paid` and refund events.
    /// Reads the same `DataKey::Invoice` record as `get_invoice`, so it can never
    /// disagree with the full record.
    pub fn get_invoice_summary(env: Env, id: u64) -> Result<InvoiceSummary, InvoiceError> {
        let invoice: Invoice = env
            .storage()
            .persistent()
            .get(&DataKey::Invoice(id))
            .ok_or(InvoiceError::NotFound)?;
        Ok(InvoiceSummary::from(&invoice))
    }

    /// Return one status result per ID, preserving input order.
    pub fn batch_get_invoice_status(
        env: Env,
        ids: Vec<u64>,
    ) -> Vec<Result<InvoiceStatus, InvoiceError>> {
        let mut statuses = Vec::new(&env);
        for id in ids.iter() {
            statuses.push_back(Self::get_invoice_status(env.clone(), id));
        }
        statuses
    }

    /// Return up to `limit` invoices starting at `start_id` (inclusive).
    /// Gaps (IDs with no stored invoice) are skipped.
    pub fn get_invoices_page(env: Env, start_id: u64, limit: u64) -> Vec<Invoice> {
        let count: u64 = env
            .storage()
            .instance()
            .get(&DataKey::InvoiceCount)
            .unwrap_or(0);
        let end_id = start_id.saturating_add(limit).min(count + 1);
        let mut result = Vec::new(&env);
        let mut current = start_id;
        while current < end_id {
            if let Some(invoice) = env
                .storage()
                .persistent()
                .get::<DataKey, Invoice>(&DataKey::Invoice(current))
            {
                result.push_back(invoice);
            }
            current += 1;
        }
        result
    }

    /// Return the total number of invoices created so clients can page by id.
    pub fn get_invoice_count(env: Env) -> u64 {
        env.storage()
            .instance()
            .get(&DataKey::InvoiceCount)
            .unwrap_or(0u64)
    }

    /// #1161: return elapsed seconds relative to the invoice's `expires_at`.
    ///
    /// Uses the same clock and comparison semantics as `validate_not_expired`:
    /// an invoice is expired once `now >= expires_at`. For expired invoices
    /// (including the exact boundary `now == expires_at`) this returns
    /// `now - expires_at`; for unexpired invoices it returns `expires_at - now`.
    /// Negative results are clamped to zero via saturating subtraction, so the
    /// returned value is always non-negative.
    pub fn get_invoice_age_seconds(env: Env, id: u64) -> Result<u64, InvoiceError> {
        let invoice: Invoice = env
            .storage()
            .persistent()
            .get(&DataKey::Invoice(id))
            .ok_or(InvoiceError::NotFound)?;
        let now = env.ledger().timestamp();
        if now >= invoice.expires_at {
            Ok(now.saturating_sub(invoice.expires_at))
        } else {
            Ok(invoice.expires_at.saturating_sub(now))
        }
    }

    /// #1163: return how many invoices `payer` has paid, as recorded in the
    /// payer index. Returns `0` for unknown payers.
    ///
    /// The count reflects indexed entries only: it is capped by
    /// [`MAX_PAYER_INDEX_ENTRIES`], so payments beyond the cap are accepted but
    /// not counted here.
    pub fn get_payer_invoice_count(env: Env, payer: Address) -> u64 {
        env.storage()
            .persistent()
            .get(&DataKey::PayerIndexCount(payer))
            .unwrap_or(0u64)
    }

    /// #1136: return the append-only status-transition audit log for `id`.
    ///
    /// Each [`StatusTransition`] records the `from` status, the `to` status,
    /// and the ledger timestamp at which the transition occurred, in the order
    /// they were appended by [`append_history`].
    ///
    /// Returns [`InvoiceError::NotFound`] when no invoice exists for `id`.
    pub fn get_invoice_history(
        env: Env,
        id: u64,
    ) -> Result<Vec<StatusTransition>, InvoiceError> {
        // Confirm the invoice exists before returning potentially empty history.
        if !env.storage().persistent().has(&DataKey::Invoice(id)) {
            return Err(InvoiceError::NotFound);
        }
        let history: Vec<StatusTransition> = env
            .storage()
            .persistent()
            .get(&DataKey::InvoiceHistory(id))
            .unwrap_or_else(|| Vec::new(&env));
        Ok(history)
    }

    /// Return all IDs currently in the pending index.
    ///
    /// Potentially large: the pending index grows with every unpaid invoice,
    /// so this read is unbounded and exists for compatibility with existing
    /// callers. Prefer [`Self::get_pending_ids_page`], which returns a bounded
    /// slice of the same index.
    pub fn get_pending_ids(env: Env) -> Vec<u64> {
        env.storage()
            .persistent()
            .get(&DataKey::PendingIndex)
            .unwrap_or_else(|| Vec::new(&env))
    }

    /// #1142: return one bounded page of the pending index.
    ///
    /// `start` is a zero-based offset into the index and `limit` caps the
    /// returned slice at [`MAX_PAGE_LIMIT`] entries — the documented maximum
    /// range. A `limit` above the cap is clamped rather than rejected, and a
    /// `start` past the end of the index returns an empty page, so a large
    /// pending set can never exceed Soroban's return-size or metering limits.
    /// Page through the index by advancing `start` by the previous page's
    /// length; an empty page means the index is exhausted.
    pub fn get_pending_ids_page(env: Env, start: u64, limit: u64) -> Vec<u64> {
        let ids: Vec<u64> = env
            .storage()
            .persistent()
            .get(&DataKey::PendingIndex)
            .unwrap_or_else(|| Vec::new(&env));
        let len = ids.len() as u64;
        if start >= len {
            return Vec::new(&env);
        }
        let capped = limit.min(u64::from(MAX_PAGE_LIMIT));
        let end = start.saturating_add(capped).min(len);
        let mut page = Vec::new(&env);
        for i in start..end {
            if let Some(id) = ids.get(i as u32) {
                page.push_back(id);
            }
        }
        page
    }

    /// #1146: return the total number of invoices created for `merchant`.
    ///
    /// Reads `DataKey::MerchantInvoiceCount(merchant)` written by
    /// `create_invoice` and `batch_create_invoice`. Returns `0` for unknown
    /// merchants (those who have never created an invoice).
    pub fn get_merchant_invoice_count(env: Env, merchant: Address) -> u64 {
        env.storage()
            .persistent()
            .get(&DataKey::MerchantInvoiceCount(merchant))
            .unwrap_or(0u64)
    }

    // Issue #49: merchant or admin may cancel a pending invoice
    pub fn cancel_invoice(env: Env, caller: Address, id: u64) -> Result<(), InvoiceError> {
        caller.require_auth();
        require_not_paused(&env)?;

        let mut invoice: Invoice = env
            .storage()
            .persistent()
            .get(&DataKey::Invoice(id))
            .ok_or(InvoiceError::NotFound)?;

        let admin: Option<Address> = env.storage().instance().get(&DataKey::Admin);
        if caller != invoice.merchant && admin.as_ref() != Some(&caller) {
            return Err(InvoiceError::Unauthorized);
        }
        if invoice.status != InvoiceStatus::Pending {
            return Err(InvoiceError::NotPending);
        }

        invoice.status = InvoiceStatus::Cancelled;
        crate::store_invoice(&env, &invoice)?;
        pending_index_remove(&env, id);
        append_history(&env, id, InvoiceStatus::Pending, InvoiceStatus::Cancelled);
        events::invoice_cancelled(&env, id, &invoice);
        Ok(())
    }

    /// Amend a Pending invoice's amount fields before it has been paid or expired.
    /// Only the merchant who created the invoice may call this.
    pub fn amend_invoice(
        env: Env,
        merchant: Address,
        id: u64,
        new_amount_usdc: i128,
        new_gross_usdc: i128,
        new_expires_in_seconds: u64,
    ) -> Result<(), InvoiceError> {
        merchant.require_auth();
        require_not_paused(&env)?;
        require_positive_amount(new_amount_usdc, new_gross_usdc)?;
        require_usdc_precision(new_amount_usdc, new_gross_usdc)?;
        if new_expires_in_seconds == 0 {
            return Err(InvoiceError::ZeroDuration);
        }
        require_expiry_not_too_long(new_expires_in_seconds)?;

        let mut invoice: Invoice = env
            .storage()
            .persistent()
            .get(&DataKey::Invoice(id))
            .ok_or(InvoiceError::NotFound)?;

        if invoice.merchant != merchant {
            return Err(InvoiceError::Unauthorized);
        }
        if invoice.status != InvoiceStatus::Pending {
            return Err(InvoiceError::NotPending);
        }
        // #1152: a Pending invoice whose deadline has already passed is
        // effectively Expired; reject amendment so expired invoices cannot be
        // revived by extending their expiry.
        if env.ledger().timestamp() >= invoice.expires_at {
            return Err(InvoiceError::Expired);
        }

        let event = InvoiceAmountUpdatedEvent {
            id,
            old_amount_usdc: invoice.amount_usdc,
            new_amount_usdc,
            old_gross_usdc: invoice.gross_usdc,
            new_gross_usdc,
        };

        invoice.amount_usdc = new_amount_usdc;
        invoice.gross_usdc = new_gross_usdc;
        invoice.expires_at = env
            .ledger()
            .timestamp()
            .checked_add(new_expires_in_seconds)
            .ok_or(InvoiceError::ExpiryOverflow)?;

        crate::store_invoice(&env, &invoice)?;
        events::invoice_amended(&env, &event);
        Ok(())
    }

    // --- #9: paginated merchant invoice index read ---

    /// Return a page of invoice IDs for `merchant`.
    /// `start` is a zero-based offset; `limit` caps the returned slice.
    pub fn get_invoices_by_merchant(
        env: Env,
        merchant: Address,
        start: u32,
        limit: u32,
    ) -> Vec<u64> {
        let total: u64 = env
            .storage()
            .persistent()
            .get(&DataKey::MerchantInvoiceCount(merchant.clone()))
            .unwrap_or(0);
        let start = u64::from(start).min(total);
        let end = start.saturating_add(u64::from(limit)).min(total);
        let mut page = Vec::new(&env);
        for i in start..end {
            if let Some(id) = env
                .storage()
                .persistent()
                .get::<DataKey, u64>(&DataKey::MerchantInvoiceIndex(merchant.clone(), i))
            {
                page.push_back(id);
            }
        }
        page
    }

    /// #1153: return the number of currently `Pending` invoices for `merchant`.
    ///
    /// Walks the merchant's invoice index (`MerchantInvoiceCount` +
    /// `MerchantInvoiceIndex`) and counts entries whose stored invoice is still
    /// `Pending`. Invoices that have been paid, cancelled, or expired are not
    /// counted.
    ///
    /// Cost: O(n) in the merchant's total invoice count, with one persistent
    /// storage read per indexed invoice. The scan is bounded to at most
    /// [`MAX_MERCHANT_PENDING_SCAN`] index entries so a merchant with a very
    /// large index cannot make this read unbounded; if the merchant has more
    /// invoices than that cap, the returned count only reflects the first
    /// `MAX_MERCHANT_PENDING_SCAN` entries of the index.
    pub fn get_merchant_pending_count(env: Env, merchant: Address) -> u32 {
        let total: u64 = env
            .storage()
            .persistent()
            .get(&DataKey::MerchantInvoiceCount(merchant.clone()))
            .unwrap_or(0);
        let scan_end = total.min(u64::from(MAX_MERCHANT_PENDING_SCAN));
        let mut pending: u32 = 0;
        for i in 0..scan_end {
            if let Some(id) = env
                .storage()
                .persistent()
                .get::<DataKey, u64>(&DataKey::MerchantInvoiceIndex(merchant.clone(), i))
            {
                if let Some(invoice) = env
                    .storage()
                    .persistent()
                    .get::<DataKey, Invoice>(&DataKey::Invoice(id))
                {
                    if invoice.status == InvoiceStatus::Pending {
                        pending = pending.saturating_add(1);
                    }
                }
            }
        }
        pending
    }

    /// #711: return a page of invoice IDs that `payer` paid.
    ///
    /// The counterpart to `get_invoices_by_merchant`: it lets a wallet answer
    /// "what do I owe / what have I paid?" without scanning every invoice.
    ///
    /// `start` is a zero-based offset into the payer's index and `limit` caps
    /// the returned slice at [`MAX_PAGE_LIMIT`]; a larger `limit` is clamped
    /// rather than rejected, and a `start` past the end returns an empty page.
    /// Invoices with no designated payer (anything not yet `mark_paid`ed)
    /// belong to no index and never appear here.
    ///
    /// The index is bounded per payer by [`MAX_PAYER_INDEX_ENTRIES`]: it holds
    /// that many entries in `mark_paid` order, and payments beyond the cap are
    /// accepted but not indexed. Page `get_invoices_page` or the `invoice_paid`
    /// event stream for a payer's complete history.
    pub fn get_invoices_by_payer(env: Env, payer: Address, start: u32, limit: u32) -> Vec<u64> {
        let total: u64 = env
            .storage()
            .persistent()
            .get(&DataKey::PayerIndexCount(payer.clone()))
            .unwrap_or(0);
        let start = u64::from(start).min(total);
        let limit = limit.min(MAX_PAGE_LIMIT);
        let end = start.saturating_add(u64::from(limit)).min(total);
        let mut page = Vec::new(&env);
        for i in start..end {
            if let Some(id) = env
                .storage()
                .persistent()
                .get::<DataKey, u64>(&DataKey::PayerIndexEntry(payer.clone(), i))
            {
                page.push_back(id);
            }
        }
        page
    }
}

/// Writes a new `Pending` invoice and returns its id: id allocation, nonce
/// recording, merchant index and pending index. Performs no authorization or
/// parameter validation — callers either validate and authenticate the
/// merchant themselves (`create_invoice`) or are the permissionless template
/// keeper acting on an already-authorized, already-validated template (#699).
#[allow(clippy::too_many_arguments)]
pub(crate) fn create_invoice_record(
    env: &Env,
    merchant: &Address,
    amount_usdc: i128,
    gross_usdc: i128,
    expires_in_seconds: u64,
    metadata_hash: MaybeBytes,
    payment_link_hash: MaybeBytes,
    merchant_nonce: u64,
    token_address: MaybeAddress,
) -> Result<u64, InvoiceError> {
    let count: u64 = env
        .storage()
        .instance()
        .get(&DataKey::InvoiceCount)
        .unwrap_or(0);
    let id = count
        .checked_add(1)
        .ok_or(InvoiceError::InvoiceCountOverflow)?;
    let expires_at = env
        .ledger()
        .timestamp()
        .checked_add(expires_in_seconds)
        .ok_or(InvoiceError::ExpiryOverflow)?;
    if merchant_nonce != 0 {
        let nonce_key = DataKey::MerchantNonce(merchant.clone(), merchant_nonce);
        env.storage().persistent().set(&nonce_key, &true);
        // #884: a nonce that ages out would let the same nonce be reused.
        crate::bump_persistent(env, &nonce_key);
    }
    let invoice = Invoice {
        id,
        merchant: merchant.clone(),
        amount_usdc,
        gross_usdc,
        status: InvoiceStatus::Pending,
        expires_at,
        paid_at: None,
        payer: MaybeAddress::None,
        metadata_hash,
        payment_link_hash,
        merchant_nonce,
        token_address,
    };

    crate::store_invoice(env, &invoice)?;
    env.storage().instance().set(&DataKey::InvoiceCount, &id);

    let merchant_count_key = DataKey::MerchantInvoiceCount(merchant.clone());
    let merchant_count: u64 = env
        .storage()
        .persistent()
        .get(&merchant_count_key)
        .unwrap_or(0);
    let merchant_index_key = DataKey::MerchantInvoiceIndex(merchant.clone(), merchant_count);
    env.storage().persistent().set(&merchant_index_key, &id);
    env.storage()
        .persistent()
        .set(&merchant_count_key, &(merchant_count + 1));
    crate::bump_persistent(env, &merchant_index_key);
    crate::bump_persistent(env, &merchant_count_key);

    pending_index_add(env, id);
    // #1140: record this creation as the merchant's latest, so the next
    // create/batch-create within `CreationCooldown` is rejected.
    record_creation_timestamp(env, merchant);
    events::invoice_created(env, id, &invoice);
    Ok(id)
}
