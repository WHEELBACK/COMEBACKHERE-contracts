# Invoice Contract

The Invoice contract manages the lifecycle of merchant invoices, from creation to payment and escrow release. It supports merchant-supplied nonces for idempotency, configurable grace windows for payment validity, and admin-controlled escrow releases.

## Entrypoints

| Function             | Auth Required | Parameters                                                                                                                                                       | Returns                               | Errors                                                                                                    |
| -------------------- | ------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------- | --------------------------------------------------------------------------------------------------------- |
| `initialize`         | `admin`       | `admin: Address`                                                                                                                                                 | `Result<(), InvoiceError>`            | `AlreadyInitialized`                                                                                      |
| `set_grace_window`   | `admin`       | `admin: Address, seconds: u64`                                                                                                                                   | `Result<(), InvoiceError>`            | `Unauthorized`, `ContractPaused`                                                                          |
| `get_grace_window`   | None          | None                                                                                                                                                             | `u64`                                 | None                                                                                                      |
| `get_invoice_count`  | None          | None                                                                                                                                                             | `u64`                                 | None                                                                                                      |
| `create_invoice`     | `merchant`    | `merchant: Address, amount_usdc: i128, gross_usdc: i128, expires_in_seconds: u64, metadata_hash: MaybeBytes, payment_link_hash: MaybeBytes, merchant_nonce: u64` | `Result<u64, InvoiceError>`           | `ContractPaused`, `InvalidAmount`, `InvalidPrecision`, `ZeroDuration`, `DuplicateNonce`, `ExpiryOverflow`, `CooldownActive` (when a creation cooldown is configured) |
| `mark_paid`          | `admin`       | `admin: Address, id: u64, payer: Address`                                                                                                                        | `Result<(), InvoiceError>`            | `Unauthorized`, `ContractPaused`, `NotFound`, `NotPending`, `Expired`                                     |
| `batch_mark_paid`    | `admin`       | `admin: Address, ids: Vec<u64>, payer: Option<Address>, provided_metadata_hash: MaybeBytes, payment_token: MaybeAddress`                                         | `Result<u32, InvoiceError>`            | `Unauthorized`, `ContractPaused`, `BatchTooLarge`, `SelfPayNotAllowed`, `MetadataMismatch`, `TokenMismatch`, `Expired`; missing and non-pending IDs are skipped; no payer returns zero |
| `release_escrow`     | `admin`       | `admin: Address, id: u64`                                                                                                                                        | `Result<(), InvoiceError>`            | `Unauthorized`, `ContractPaused`, `NotFound`, `NotPaid`                                                   |
| `get_invoice`        | None          | `id: u64`                                                                                                                                                        | `Result<Invoice, InvoiceError>`       | `NotFound`                                                                                                |
| `get_invoice_status` | None          | `id: u64`                                                                                                                                                        | `Result<InvoiceStatus, InvoiceError>` | `NotFound`                                                                                                |
| `get_invoice_summary` | None         | `id: u64`                                                                                                                                                        | `Result<InvoiceSummary, InvoiceError>`  | `NotFound`                                                                                                |
| `get_invoice_age_seconds` | None      | `id: u64`                                                                                                                                                        | `Result<u64, InvoiceError>`             | `NotFound`                                                                                                |
| `get_invoices_by_merchant` | None     | `merchant: Address, start: u32, limit: u32`                                                                                                                     | `Vec<u64>`                              | None                                                                                                     |
| `get_merchant_pending_count` | None   | `merchant: Address`                                                                                                                                              | `u32`                                   | None (scans the merchant index; O(n) in the merchant's indexed invoices)                                  |
| `get_invoices_by_payer` | None        | `payer: Address, start: u32, limit: u32`                                                                                                                        | `Vec<u64>`                              | None                                                                                                     |
| `get_total_refunded` | None          | None                                                                                                                                                             | `i128`                                  | None                                                                                                      |
| `batch_get_invoice_status` | None    | `ids: Vec<u64>`                                                                                                                                                  | `Vec<Result<InvoiceStatus, InvoiceError>>` | Per-ID `NotFound`                                                                                     |
| `cancel_invoice`     | `caller`      | `caller: Address, id: u64`                                                                                                                                       | `Result<(), InvoiceError>`            | `Unauthorized`, `ContractPaused`, `NotFound`, `NotPending`                                                |
| `batch_expire`       | `admin`       | `admin: Address, ids: Vec<u64>`                                                                                                                                  | `Result<u32, InvoiceError>`           | `Unauthorized`                                                                                            |
| `request_refund`     | `payer`       | `payer: Address, id: u64`                                                                                                                                        | `Result<(), InvoiceError>`            | `Unauthorized`, `ContractPaused`, `NotFound`, `NotPaid`                                                   |
| `reject_refund`      | `admin`       | `admin: Address, id: u64`                                                                                                                                        | `Result<(), InvoiceError>`            | `Unauthorized`, `ContractPaused`, `NotFound`, `NotRefundRequested`                                        |
| `batch_approve_refunds` | `admin`    | `admin: Address, ids: Vec<u64>`                                                                                                                                  | `Result<u32, InvoiceError>`           | `Unauthorized`, `ContractPaused`, `BatchTooLarge` (more than `MAX_BATCH_SIZE` IDs); non-`RefundRequested` IDs are skipped |
| `pause`              | `admin`       | `admin: Address`                                                                                                                                                 | `Result<(), InvoiceError>`            | `Unauthorized`                                                                                            |
| `unpause`            | `admin`       | `admin: Address`                                                                                                                                                 | `Result<(), InvoiceError>`            | `Unauthorized`                                                                                            |
| `extend_expiry`      | `merchant`    | `merchant: Address, id: u64, additional_seconds: u64`                                                                                                            | `Result<u64, InvoiceError>`           | `Unauthorized`, `ContractPaused`, `NotFound`, `NotPending`, `ZeroDuration`, `ExpiryOverflow`              |
| `get_invoice_history` | None          | `id: u64`                                                                                                                                                        | `Result<Vec<StatusTransition>, InvoiceError>` | `NotFound`                                                                                     |
| `get_invoice_template_page` | None   | `merchant: Address, start: u32, limit: u32`                                                                                                                      | `Vec<InvoiceTemplate>`                | None                                                                                                      |
| `get_pending_ids` | None          | None                                                                                                                                                             | `Vec<u64>`                              | None (potentially large: returns the whole pending index; prefer `get_pending_ids_page`)                   |
| `get_pending_ids_page` | None      | `start: u64, limit: u64`                                                                                                                                         | `Vec<u64>`                              | None (`limit` is clamped to `MAX_PAGE_LIMIT` = 100; `start` past the end returns an empty page)              |
| `get_schema_version` | None        | None                                                                                                                                                             | `u32`                                   | None (returns `CURRENT_SCHEMA_VERSION` = 2 for a fresh deployment)                                          |
| `upgrade`            | `admin`     | `admin: Address, new_wasm_hash: BytesN<32>`                                                                                                                     | `Result<(), InvoiceError>`             | `Unauthorized` (in-place WASM swap; emits `contract_upgraded`)                                              |
| `set_creation_cooldown` | `admin`  | `admin: Address, seconds: u64`                                                                                                                                   | `Result<(), InvoiceError>`             | `Unauthorized`, `CooldownTooLong` (seconds above `MAX_CREATION_COOLDOWN_SECONDS` = 30 days; emits `creation_cooldown_updated`) |
| `get_creation_cooldown` | None     | None                                                                                                                                                             | `u64`                                   | None (0 = cooldown disabled)                                                                              |

## Invoice summaries and outstanding balances

`get_invoice_summary` returns an `InvoiceSummary`: the list-view projection of an
invoice. It is derived from the same storage record `get_invoice` reads, so it
can never disagree with the full record, and it is the cheap way for a wallet to
show "still owed" without replaying events. It takes a single `id: u64`
parameter, requires no authorization, and returns `NotFound` for an unknown
invoice ID.

### `InvoiceSummary` fields

| Field | Type | Description |
| --- | --- | --- |
| `id` | `u64` | The invoice ID returned by `create_invoice`. |
| `status` | `InvoiceStatus` | Current lifecycle status: `Pending`, `Paid`, `RefundRequested`, `Released`, `Refunded`, `Expired`, or `Cancelled`. |
| `amount_usdc` | `i128` | The merchant's net amount in USDC base units (7 decimals). |
| `gross_usdc` | `i128` | The gross amount the payer owes, including any fees. |
| `paid_usdc` | `i128` | Amount collected so far: `0` until `mark_paid`, then `gross_usdc`. |
| `remaining_usdc` | `i128` | Amount the payer still owes: `gross_usdc` while `Pending`, otherwise `0`. |
| `expires_at` | `u64` | Ledger timestamp (seconds) after which a `Pending` invoice can no longer be paid. |
| `payer` | `Option<Address>` | The address that paid the invoice, set by `mark_paid`; `None` while `Pending`, `Expired`, or `Cancelled`. |
| `refund_requested_at` | `Option<u64>` | Ledger timestamp of the payer's `request_refund` call; `Some` only while `RefundRequested` (and preserved through `Refunded`). |
| `refunded_at` | `Option<u64>` | Ledger timestamp of the admin's `approve_refund` call; `Some` only once `Refunded`. |
| `released_at` | `Option<u64>` | Ledger timestamp of the admin's `release_escrow` call; `Some` only once `Released`. |

`remaining_usdc` is the gross amount the payer still owes:

| Status | `paid_usdc` | `remaining_usdc` |
| --- | --- | --- |
| `Pending` | `0` | `gross_usdc` (amendments are reflected) |
| `Paid`, `RefundRequested`, `Released`, `Refunded` | `gross_usdc` | `0` |
| `Expired`, `Cancelled` | `0` | `0` (no longer collectible) |

Partial payments are not recorded on-chain yet (`mark_paid` is all-or-nothing), so
there is no intermediate partially-paid state: the figure drops from the full
`gross_usdc` to `0` when `mark_paid` fires. Once per-invoice collected-amount
accounting lands, this field reports the shortfall with no change to the rest of
the summary.

### Example summaries

All examples use an invoice with `amount_usdc = 10_000_000` (10 USDC) and
`gross_usdc = 10_500_000` (10.5 USDC).

**Pending** — created, not yet paid:

```json
{
  "id": 0,
  "status": "Pending",
  "amount_usdc": 10000000,
  "gross_usdc": 10500000,
  "paid_usdc": 0,
  "remaining_usdc": 10500000,
  "expires_at": 1735689600,
  "payer": null,
  "refund_requested_at": null,
  "refunded_at": null,
  "released_at": null
}
```

**Paid** — `mark_paid` has fired; funds are held in escrow:

```json
{
  "id": 0,
  "status": "Paid",
  "amount_usdc": 10000000,
  "gross_usdc": 10500000,
  "paid_usdc": 10500000,
  "remaining_usdc": 0,
  "expires_at": 1735689600,
  "payer": "GPAYER...",
  "refund_requested_at": null,
  "refunded_at": null,
  "released_at": null
}
```

**RefundRequested** — the payer called `request_refund`; the admin has not yet
approved or rejected it:

```json
{
  "id": 0,
  "status": "RefundRequested",
  "amount_usdc": 10000000,
  "gross_usdc": 10500000,
  "paid_usdc": 10500000,
  "remaining_usdc": 0,
  "expires_at": 1735689600,
  "payer": "GPAYER...",
  "refund_requested_at": 1735690000,
  "refunded_at": null,
  "released_at": null
}
```

**Released** — the admin called `release_escrow`; funds went to the merchant:

```json
{
  "id": 0,
  "status": "Released",
  "amount_usdc": 10000000,
  "gross_usdc": 10500000,
  "paid_usdc": 10500000,
  "remaining_usdc": 0,
  "expires_at": 1735689600,
  "payer": "GPAYER...",
  "refund_requested_at": null,
  "refunded_at": null,
  "released_at": 1735695000
}
```

**Refunded** — the admin approved the refund; funds went back to the payer:

```json
{
  "id": 0,
  "status": "Refunded",
  "amount_usdc": 10000000,
  "gross_usdc": 10500000,
  "paid_usdc": 10500000,
  "remaining_usdc": 0,
  "expires_at": 1735689600,
  "payer": "GPAYER...",
  "refund_requested_at": 1735690000,
  "refunded_at": 1735692000,
  "released_at": null
}
```

### get_invoice_summary

```sh
stellar contract invoke \
  --id $INVOICE_CONTRACT \
  --network $NETWORK \
  -- get_invoice_summary \
  --id 0
```

Returns the `InvoiceSummary` for invoice `0`, or `NotFound` if no such invoice
exists.

## Payer index

`mark_paid` records the paying address in a per-payer index, so a wallet can list
the invoices addressed to a payer with `get_invoices_by_payer(payer, start, limit)`
instead of scanning every invoice. Entries are appended in `mark_paid` order and
never reordered or removed; `start` is a zero-based offset and `limit` is clamped
to `MAX_PAGE_LIMIT` (100) rather than rejected, so paging is the only way to walk
a large index.

The payer is set once, in `mark_paid`, and no entrypoint reassigns it, so the
index never needs migrating: `reject_refund` returns an invoice to `Paid` with the
same payer, leaving its entry valid.

The index is a read model, so it is **bounded per payer at
`MAX_PAYER_INDEX_ENTRIES` (500) entries**. Once a payer has that many indexed
invoices, further payments still succeed and the invoice behaves normally — it is
simply not added to the index. A payment is never blocked because a convenience
index is full. For a payer's complete history, page `get_invoices_page` or index
the `invoice_paid` event stream.

Invoices that have not been paid yet have no designated payer and belong to no
payer index; `get_invoices_by_payer` returns an empty page for them.

## Merchant pending count

`get_merchant_pending_count(merchant)` returns the number of the merchant's
invoices that are currently `Pending`, so integrators can display or enforce the
per-merchant open-invoice cap (`MaxOpenInvoices` / `MerchantMaxOpenInvoices`)
without loading the full invoice list. It walks the merchant's index and counts
entries whose status is `Pending`, so the cost is O(n) in the number of indexed
invoices for that merchant; for merchants with very large indexes, prefer
paging `get_invoices_by_merchant` or indexing the event stream.

## Batch refund approval

`batch_approve_refunds(admin, ids)` approves multiple refund requests in one
transaction, mirroring the other batch entrypoints. The admin must authorize the
call and the contract must not be paused. Inputs larger than `MAX_BATCH_SIZE`
are rejected with `BatchTooLarge`. IDs that are not in `RefundRequested` status
(unknown, already approved, rejected, or otherwise) are skipped rather than
failing the batch, and `refund_approved` is emitted for each invoice actually
approved. The return value is the number of invoices approved.

## Cumulative refunds

`get_total_refunded()` returns the cumulative gross amount refunded by the
contract across all invoices, incremented with checked arithmetic inside
`process_refund`. It is a single read for dashboards and audits instead of
summing `refund_approved` events.

## Merchant nonce lifecycle

`merchant_nonce` is an idempotency key scoped to the merchant address. A value of
`0` disables nonce enforcement. Every non-zero nonce is permanently consumed by
a successful invoice creation: cancelling or expiring the invoice does not delete
the `MerchantNonce` storage entry, so a later creation by the same merchant with
that nonce returns `DuplicateNonce`. Different merchants may use the same nonce.

## Recurring invoice templates

A merchant creates a template with `create_template`, which stores the invoice
amounts, recurrence interval, expiry window, and optional metadata and payment
link hashes. The merchant must authorize creation; the contract must not be
paused. The first scheduled run is one full interval after creation, not
immediate. Intervals are `Daily` (24 hours), `Weekly` (7 days), and `Monthly`
(a fixed 30 days, without calendar-month arithmetic).

The merchant or contract admin can disable or re-enable a template with
`set_template_active`. Each call emits a `template_activated` event whose data
is the new `active` flag (`true` on reactivation, `false` on deactivation).
Disabling preserves `next_run_at`; inactive templates are skipped by scheduled
generation. A merchant can also call `generate_from_template` to create an
invoice immediately from an active template. This on-demand call does not
advance its recurrence schedule.

Scheduled generation is permissionless: a keeper calls `generate_due_invoices`
with template IDs. It creates one invoice for each active, due template and
advances that template's next run past the current ledger time, so a late keeper
does not create one invoice for every missed period. Unknown, inactive, and
not-yet-due IDs are skipped. One call accepts at most 20 IDs, and generation is
blocked while the invoice contract is paused. Use `get_invoice_template` or
`list_templates_by_merchant` to inspect templates and their `next_run_at`.

Merchants with many templates can page through them with
`get_invoice_template_page(merchant, start, limit)`. `start` is a zero-based
offset and `limit` is clamped to `TEMPLATE_PAGE_LIMIT` (100) rather than
rejected. A `start` past the end of the merchant's templates returns an empty
vector. `list_templates_by_merchant` is kept for compatibility and returns the
full vector.

## Extending invoice expiry

`extend_expiry(merchant, id, additional_seconds)` extends a pending invoice's
`expires_at` by `additional_seconds`. The merchant must authorize the call, the
contract must not be paused, and the invoice must exist and still be `Pending`.
`additional_seconds` must be non-zero (`ZeroDuration`) and the resulting
`expires_at` must not exceed `MAX_EXPIRY_SECONDS` (five years) from the current
ledger time; durations that would exceed the cap or overflow `u64` are rejected
with `ExpiryOverflow`. Terminal-status invoices (`Paid`, `Released`, `Expired`,
`Cancelled`, `Refunded`) cannot be extended and return `NotPending`.

## Reconstructing status history

Off-chain indexers should reconstruct invoice status history from contract events,
ordered by ledger sequence and event position. Use the invoice ID in the second
event topic as the stream key:

| Event | Status represented | Data |
| --- | --- | --- |
| `invoice_created` | `Pending` | `InvoiceCreatedEvent { id, merchant, amount_usdc, gross_usdc, expires_at, merchant_nonce, token_address }` (schema v2; see `docs/event-schema.md`) |
| `invoice_paid` | `Paid` | Full `Invoice` |
| `invoice_expired` | `Expired` | Full `Invoice` |
| `invoice_cancelled` | `Cancelled` | Full `Invoice` |
| `invoice_refund_requested` | `RefundRequested` | Full `Invoice` |
| `refund_approved` | `Refunded` | Full `Invoice` |
| `refund_rejected` | `Paid` (reverted from `RefundRequested`) | Full `Invoice` |
| `escrow_released` | `Released` | `EscrowReleasedEvent { id, merchant, amount_usdc, released_at }` |

Indexers should checkpoint the last processed ledger/event position, replay from
that checkpoint after interruptions, and deduplicate by transaction and event
position. The current invoice remains queryable on-chain; the event stream is the
source for a complete chronological audit trail.

## CLI usage examples

Replace `$INVOICE_CONTRACT`, `$ADMIN`, `$MERCHANT`, `$PAYER`, `$KEEPER`, `$TEMPLATE_ID`, and `$NETWORK` with your deployed values.

### initialize

```sh
stellar contract invoke \
  --id $INVOICE_CONTRACT \
  --source $ADMIN \
  --network $NETWORK \
  -- initialize \
  --admin $ADMIN
```

### create_invoice

```sh
stellar contract invoke \
  --id $INVOICE_CONTRACT \
  --source $MERCHANT \
  --network $NETWORK \
  -- create_invoice \
  --merchant $MERCHANT \
  --amount_usdc 10000000 \
  --gross_usdc 10500000 \
  --expires_in_seconds 86400 \
  --metadata_hash null \
  --payment_link_hash null \
  --merchant_nonce 1
```

Returns the new invoice ID (`u64`).

### mark_paid

```sh
stellar contract invoke \
  --id $INVOICE_CONTRACT \
  --source $ADMIN \
  --network $NETWORK \
  -- mark_paid \
  --admin $ADMIN \
  --id 0 \
  --payer $PAYER
```

### release_escrow

```sh
stellar contract invoke \
  --id $INVOICE_CONTRACT \
  --source $ADMIN \
  --network $NETWORK \
  -- release_escrow \
  --admin $ADMIN \
  --id 0
```

### Create a recurring template

The interval is a contract enum; this example uses the `Weekly` variant.

```sh
stellar contract invoke \
  --id $INVOICE_CONTRACT \
  --source $MERCHANT \
  --network $NETWORK \
  -- create_template \
  --merchant $MERCHANT \
  --amount_usdc 10000000 \
  --gross_usdc 10500000 \
  --interval '{"Weekly":null}' \
  --expires_in_seconds 604800 \
  --metadata_hash null \
  --payment_link_hash null
```

### Disable a template

The merchant or contract admin can disable a template. Use the same address as
`--source` and `--caller` so it authorizes the call.

```sh
stellar contract invoke \
  --id $INVOICE_CONTRACT \
  --source $MERCHANT \
  --network $NETWORK \
  -- set_template_active \
  --caller $MERCHANT \
  --id $TEMPLATE_ID \
  --active false
```

### Generate invoices from a template

The merchant can create one invoice immediately from an active template:

```sh
stellar contract invoke \
  --id $INVOICE_CONTRACT \
  --source $MERCHANT \
  --network $NETWORK \
  -- generate_from_template \
  --merchant $MERCHANT \
  --template_id $TEMPLATE_ID
```

A permissionless keeper can instead process due templates by ID (up to 20 IDs
per call):

```sh
stellar contract invoke \
  --id $INVOICE_CONTRACT \
  --source $KEEPER \
  --network $NETWORK \
  -- generate_due_invoices \
  --template_ids '[1,2]'
```

---

## Amount validation fuzzing

The `fuzz/amount_precision` cargo-fuzz target exercises arbitrary invoice amounts,
precision values, expiry durations, and nonces. Run a bounded CI-friendly check
with `cargo +nightly fuzz run amount_precision --fuzz-dir contracts/invoice/fuzz -- -runs=10000`.

## Template generation fuzzing

The `fuzz/template_generation` cargo-fuzz target drives `create_template` and
`generate_due_invoices` with arbitrary intervals, timestamps, and template ID
lists (including zero and huge intervals and duplicate IDs) and asserts that no
input panics and that generated output stays bounded. A seed corpus lives under
`contracts/invoice/fuzz/corpus/template_generation/`. Run a bounded check with:

```sh
cargo +nightly fuzz run template_generation --fuzz-dir contracts/invoice/fuzz -- -runs=10000
```
