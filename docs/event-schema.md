# Event Schema Reference

(#460) A single, formally-structured reference for every event emitted across all four
contracts in this workspace, for off-chain indexers to build a reliable parser against
without cross-referencing four READMEs or reading source. Every row below was derived
directly from the `env.events().publish(...)` call sites in source (not copied from
README prose), cross-checked against each contract's own README, with any discrepancy
found fixed as part of the same change (see `contracts/invoice/README.md`: `reject_refund`
and its `refund_rejected` event were implemented in source but missing from the README
entirely).

## How to read this document

Every Soroban event has two parts:

- **Topics** — a fixed-shape tuple. The first topic is always a `Symbol` naming the
  event; some events append a second topic (typically the entity ID) for cheap
  server-side filtering without decoding the data payload.
- **Data** — the event body, given as a Rust type. `Address`, `u32`, `u64`, `i128`,
  `bool`, and `Option<T>` are native Soroban SDK/XDR types. A named struct/enum links to
  its field list below the table it appears in the first time.

Topic tuples and data payloads are listed exactly as constructed in source
(`Symbol::new(&env, "...")`, the field/argument passed to `.publish(...)`), not
paraphrased.

This document should be kept in sync with source the same way `abis/*.json` is: any PR
that adds, removes, or reshapes an `env.events().publish(...)` call should update the
matching row here in the same PR. See `CONTRIBUTING.md`'s **Deprecating an entrypoint**
section for how this interacts with a planned removal.

---

## Invoice contract

Source: `contracts/invoice/src/events.rs` (the sole place invoice events are published;
all entrypoints in `contracts/invoice/src/entrypoints/` call through these helpers).

| Event | Topics | Data type | Emitted by |
|---|---|---|---|
| `invoice_created` | `(Symbol, id: u64)` | `InvoiceCreatedEvent` (v2: `id, merchant, amount_usdc, gross_usdc, expires_at, merchant_nonce, token_address`; v1 was the full `Invoice`) | `create_invoice`, `batch_create_invoice` |
| `invoice_paid` | `(Symbol, id: u64)` | `Invoice` | `mark_paid`, `batch_mark_paid` |
| `refund_network_fee_updated` | `(Symbol,)` | `(old_fee: i128, new_fee: i128)` | `set_refund_network_fee` |
| `invoice_expired` | `(Symbol, id: u64)` | `Invoice` | `batch_expire` |
| `invoice_cancelled` | `(Symbol, id: u64)` | `Invoice` | `cancel_invoice` |
| `invoice_refund_requested` | `(Symbol, id: u64)` | `Invoice` | `request_refund` |
| `refund_approved` | `(Symbol, id: u64)` | `Invoice` | `approve_refund` |
| `refund_rejected` | `(Symbol, id: u64)` | `Invoice` | `reject_refund` |
| `template_created` | `(Symbol, template_id: u64)` | `InvoiceTemplate` | `create_template` |
| `template_activated` | `(Symbol, template_id: u64)` | `bool` (new `active` flag) | `set_template_active` |
| `template_generated` | `(Symbol, template_id: u64, invoice_id: u64)` | `()` | `generate_due_invoices` |
| `late_fee_updated` | `(Symbol,)` | `(old_bps: u32, new_bps: u32)` | `set_late_fee_bps` |
| `escrow_released` | `(Symbol, id: u64)` | `EscrowReleasedEvent` | `release_escrow` |
| `contract_paused` | `(Symbol,)` | `Address` (admin) | `pause` |
| `contract_unpaused` | `(Symbol,)` | `Address` (admin) | `unpause` |
| `invoice_amended` | `(Symbol, id: u64)` | `InvoiceAmountUpdatedEvent` | `amend_invoice` |
| `invoice_expiry_extended` | `(Symbol, id: u64)` | `InvoiceExpiryExtendedEvent` | `extend_expiry` |
| `refund_processed` | `(Symbol, id: u64)` | `RefundProcessedEvent` | `process_refund` |
| `grace_window_updated` | `(Symbol,)` | `GraceWindowUpdatedEvent` | `set_grace_window` |
| `max_open_invoices_updated` | `(Symbol,)` | `MaxOpenInvoicesUpdatedEvent` | `set_max_open_invoices` |
| `merchant_max_open_updated` | `(Symbol,)` | `MerchantMaxOpenInvoicesUpdatedEvent` | `set_merchant_max_open_invoices` |
| `refund_window_updated` | `(Symbol,)` | `RefundWindowUpdatedEvent` | `set_refund_window` |
| `invoice_transferred` | `(Symbol, id: u64)` | `InvoiceTransferredEvent` | `transfer_invoice` |
| `contract_upgraded` | `(Symbol,)` | `Address` (admin) | `upgrade` |
| `creation_cooldown_updated` | `(Symbol,)` | `CreationCooldownUpdatedEvent` (`old_seconds: u64, new_seconds: u64`) | `set_creation_cooldown` |

**`Invoice`** (`contracts/invoice/src/invoice.rs`):
`id: u64`, `merchant: Address`, `amount_usdc: i128`, `gross_usdc: i128`,
`status: InvoiceStatus`, `expires_at: u64`, `paid_at: Option<u64>`,
`payer: MaybeAddress`, `metadata_hash: MaybeBytes`, `payment_link_hash: MaybeBytes`,
`merchant_nonce: u64`, `token_address: MaybeAddress`.

`InvoiceStatus`: `Pending | Paid | Expired | Cancelled | RefundRequested | Released | Refunded`.
`MaybeAddress`: `None | Some(Address)`. `MaybeBytes`: `None | Some(Bytes)` (`contracttype`
wrappers used in place of `Option<Address>`/`Option<Bytes>`, which soroban-sdk v20's
`contracttype` macro does not support directly).

**`EscrowReleasedEvent`**: `id: u64`, `merchant: Address`, `amount_usdc: i128`, `released_at: u64`.

**`InvoiceAmountUpdatedEvent`**: `id: u64`, `old_amount_usdc: i128`, `new_amount_usdc: i128`,
`old_gross_usdc: i128`, `new_gross_usdc: i128`.

**`InvoiceExpiryExtendedEvent`**: `id: u64`, `old_expires_at: u64`, `new_expires_at: u64`.

**`RefundProcessedEvent`** (#71): `id: u64`, `payer: Address`, `gross_amount: i128`,
`processing_fee: i128`, `network_fee: i128`, `net_amount: i128`, `processed_at: u64`.

Published alongside `refund_approved` by `process_refund`, and carrying the same
`NetRefund` record that is stored under `DataKey::RefundBreakdown(id)`. It exists
so an indexer can show a customer exactly what was deducted from their refund
without re-deriving the fee arithmetic: `gross_amount` is what was paid,
`processing_fee` is the merchant gateway's `fee_bps` share, `network_fee` is the
flat payout cost, and `net_amount` is the amount actually transferred.

**`GraceWindowUpdatedEvent`**: `old_seconds: u64`, `new_seconds: u64`.

Emitted by `set_grace_window` each time the admin changes the grace window config.
Carries both old and new values so off-chain indexers can reconstruct the full
history of the parameter without reading on-chain state at every past ledger.

**`MaxOpenInvoicesUpdatedEvent`**: `old_limit: u32`, `new_limit: u32`.

Emitted by `set_max_open_invoices` each time the admin changes the per-merchant
open-invoice cap. A `new_limit` of `0` means the limit is disabled (default). Like
`GraceWindowUpdatedEvent`, both old and new values are included so indexers can
track parameter history without a separate state read.

**`MerchantMaxOpenInvoicesUpdatedEvent`** (#1145): `merchant: Address`, `old_limit: Option<u32>`, `new_limit: Option<u32>`.

Emitted by `set_merchant_max_open_invoices` each time the admin sets, changes, or
clears a per-merchant open-invoice cap override. `old_limit` is `None` when no
override existed before the call; `new_limit` is `None` when the override was
cleared (falling back to the global cap). Both old and new values are included so
indexers can reconstruct the full override history without an additional state read.

**`RefundWindowUpdatedEvent`** (#1144): `old_seconds: u64`, `new_seconds: u64`.

Emitted by `set_refund_window` on every successful call. A `new_seconds` of `0`
means the refund window is disabled (refunds accepted at any time after payment).
Both old and new values are included for audit-trail completeness.

**`InvoiceTransferredEvent`** (#1147): `id: u64`, `from: Address`, `to: Address`.

Emitted by `transfer_invoice` after the payer field is updated. `from` is the
previous payer; `to` is the new payer. The invoice `id` also appears as the second
topic for server-side filtering.

### Reconstructing invoice status history

Indexers should treat the invoice ID (second topic) as the stream key and order by
ledger sequence + event position. `refund_rejected` reverts status from
`RefundRequested` back to `Paid`, the only event in this contract that moves status
"backwards"; `contract_paused`/`contract_unpaused` and `invoice_amended`/
`invoice_expiry_extended` do not represent an invoice status transition and carry no
invoice ID stream key beyond what's in their own data payload (the latter two still key
by ID in the second topic; the pause events have none, being contract-wide).

---

## Compliance contract

Upgrade event: `compliance_upgraded` has topics `(Symbol::new(&env, "compliance_upgraded"),)`
and data `admin: Address`; emitted by the admin-authenticated `upgrade` entrypoint.

Source: `contracts/compliance/src/lib.rs` (single-file contract; no submodules).

| Event | Topics | Data type | Emitted by |
|---|---|---|---|
| `address_allowed` | `(Symbol,)` | `Address` | `bulk_allow_addresses` (per address), `allow_address`, `allow_address_with_tier` |
| `address_blocked` | `(Symbol,)` | `Address` | `bulk_block_addresses` (per address), `block_address` |
| `address_blocked_until` | `(Symbol,)` | `(Address, u64)` — `(address, unblock_at)` | `block_address_until` |
| `address_allowed_until` | `(Symbol,)` | `(Address, u64)` — `(address, expires_at)` | `allow_address_until` |
| `address_allow_expired` | `(Symbol,)` | `Address` | `sweep_expired` (per swept address) |
| `address_cleared` | `(Symbol,)` | `Address` | `clear_address` |
| `address_revoked` | `(Symbol,)` | `Address` | `revoke_allow` |
| `admin_transfer_initiated` | `(Symbol,)` | `Address` (new_admin) | `transfer_admin` |
| `admin_transferred` | `(Symbol,)` | `Address` (new_admin) | `accept_admin` |
| `compliance_paused` | `(Symbol,)` | `Address` (admin) | `pause` |
| `compliance_unpaused` | `(Symbol,)` | `Address` (admin) | `unpause` |
| `operator_set` | `(Symbol,)` | `Address` (operator) | `set_operator` |
| `tier_limit_set` | `(Symbol,)` | `(u32, i128)` — `(tier, limit)` | `set_tier_limit` |
| `jurisdiction_set` | `(Symbol,)` | `(Address, Bytes)` — `(address, code)` | `set_jurisdiction` |

None of these events carry the address in a second topic — indexers must decode the
data payload (or, for the tuple-payload events, its first element) to key by address.

### Tier and jurisdiction audit trail (#750)

`set_tier_limit` and `set_jurisdiction` mutate compliance-relevant configuration, so
each emits an event on every successful call to keep the audit trail complete:

- `tier_limit_set` — data `(tier: u32, limit: i128)`. Emitted whenever an admin sets
  or overwrites the per-tier transfer limit for `tier`. Indexers tracking limit
  history should order by ledger sequence + event position and treat the latest
  `tier_limit_set` for a given `tier` as the effective limit.
- `jurisdiction_set` — data `(address: Address, code: Bytes)`. Emitted whenever an
  admin assigns or overwrites the jurisdiction code for `address`. The `code` is the
  raw jurisdiction bytes as stored; the latest `jurisdiction_set` for a given
  `address` is the effective jurisdiction. Codes are 2 or 3 bytes of ASCII
  uppercase letters or digits (`A`-`Z`, `0`-`9`); lowercase codes are rejected with
  `InvalidJurisdictionCode`, so every emitted `code` matches that format.

Both events are contract-wide (no second topic), so indexers must decode the data
payload to key by `tier` or `address` respectively.

`AddressState` (returned by `export_snapshot`/`export_snapshot_page`, not itself
published as an event): `Allowed | Blocked | Expired`.

---

## Settlement Workflow contract

Source: `contracts/settlement-workflow/src/lib.rs`.

| Event | Topics | Data type | Emitted by |
|---|---|---|---|
| `workflow_initialized` | `(Symbol,)` | `(Address, Address, Address)` — `(admin, compliance_id, treasury_id)` | `initialize` |
| `settlement_workflow_executed` | `(Symbol, settlement_id: u64)` | `(Address, Address)` — `(merchant, token_contract)` | `execute_with_compliance`, `execute_with_compliance_batch` (per settlement actually executed) |
| `settlement_workflow_paused` | `(Symbol,)` | `Address` (admin) | `pause`, `pause_with_reason` |
| `settlement_workflow_unpaused` | `(Symbol,)` | `Address` (admin) | `unpause` |
| `workflow_pause_reason` | `(Symbol,)` | `(Address, Symbol)` — `(admin, reason)` | `pause_with_reason` (immediately after `settlement_workflow_paused`) |
| `workflow_batch_completed` | `(Symbol,)` | `(requested: u32, executed: u32)` — `(settlement IDs submitted, settlements actually executed)` | `execute_with_compliance_batch` (exactly once per successful call, including when `executed == 0`) |
| `emergency_pause_configured` | `(Symbol,)` | `(Address, Vec<Address>)` — `(admin, targets)` | `initialize_emergency_pause` |
| `emergency_pause_completed` | `(Symbol,)` | `(Address, Vec<Address>)` — `(admin, paused)` | `emergency_pause_all` |
| `emergency_pause_resumed` | `(Symbol,)` | `Vec<Address>` — `(resumed)` | `resume_all` |
| `workflow_upgraded` | `(Symbol,)` | `Address` (admin) | `upgrade` |

### Emergency pause coordination (#73)

`emergency_pause_completed` is emitted **only after every target has confirmed
the pause**, and `emergency_pause_resumed` only after every target has confirmed
the unpause. Neither event is ever emitted for a partial sweep: a target that
refuses fails the whole call, which reverts the sweep, so the absence of
`emergency_pause_completed` is itself the signal that nothing was paused. An
off-chain monitor should treat `get_emergency_paused_at()` returning a timestamp
as authoritative for the same reason — it is written last, after the fan-out.

`settlement_workflow_executed` exists specifically so indexers can distinguish
compliance-gated execution from a direct `Treasury::execute_settlement` call, which
emits its own `settlement_executed` event (below) with no knowledge of the gate.
The `amount` element is the settlement amount that moved, so the outcome, the
recipient, and the amount are readable from this one event without correlating
against `settlement_executed`.

`workflow_batch_completed` carries the batch outcome: `requested` is the number of
settlement IDs submitted and `executed` is how many were actually executed. A batch
where `requested != executed` means some IDs were skipped (non-existent,
already-executed, or threshold-failed), which is otherwise only discoverable by
diffing the per-item events. It is published even when nothing executed, so a
fully-skipped batch is still observable.

**Failures emit no event.** A compliance-blocked merchant fails the whole
invocation, and Soroban discards events from a failed invocation, so there is
deliberately no "compliance blocked" event to subscribe to — an alert on
`settlement_workflow_executed` not arriving is not a signal by itself. Alert on the
failed transaction itself, which carries `ComplianceCheckFailed` (or `ContractPaused`
while the workflow is halted).

`admin_transfer_initiated` and `admin_transferred` mirror the compliance
contract's pair above and carry the same two-step meaning: an indexer must read
`admin_transfer_initiated` as "a nomination is outstanding" and must **not**
conclude the admin role has moved until `admin_transferred` arrives. A nomination
that is never accepted, or that is superseded by a later `transfer_admin`, emits
no `admin_transferred` at all.

---

## Event Emitter contract

Source: `contracts/event-emitter/src/lib.rs`.

| Event | Topics | Data type | Emitted by |
|---|---|---|---|
| `initialized` | `(Symbol,)` | `Address` (admin) | `initialize` |
| `emitter_paused` | `(Symbol,)` | `Address` (admin) | `pause` |
| `emitter_unpaused` | `(Symbol,)` | `Address` (admin) | `unpause` |
| `admin_transfer_initiated` | `(Symbol,)` | `Address` (new_admin) | `transfer_admin` |
| `admin_transferred` | `(Symbol,)` | `Address` (new_admin) | `accept_admin` |
| `event_emitted` | `(Symbol, event_id: u64)` | `EventRecord` | `emit_event` |
| `event_revoked` | `(Symbol, event_id: u64)` | `Address` (revoker) | `revoke_event` |
| `schema_registered` | `(Symbol, schema_id: u64)` | `EventSchema` | `register_schema` |
| `schema_deprecated` | `(Symbol, schema_id: u64)` | `EventSchema` | `deprecate_schema` |

**`EventRecord`** (`contracts/event-emitter/src/lib.rs`): `event_id: u64`,
`schema_id: u64`, `payload: Bytes`, `revoked: bool`, `created_at: u64`.

**`EventSchema`** (`contracts/event-emitter/src/lib.rs`): `schema_id: u64`,
`topic: Symbol`, `max_payload_bytes: u32`.

### Error codes (#955)

Every failing entrypoint returns an `EventEmitterError` variant. The variants are
declared in `contracts/event-emitter/src/errors.rs` and re-exported from the crate
root; the numeric discriminants below are the on-chain ABI that clients decode from
a failed invocation's `ScError::Contract(u32)`, so they are **append-only**: a new
variant must take the next free discriminant, and an existing variant must never be
renumbered, reordered, or removed. Off-chain tooling should map the raw `u32` to a
message using this table rather than matching on variant names.

| Code | Variant | Meaning |
|---|---|---|
| `1` | `NotInitialized` | The contract has not been initialized yet; call `initialize` first. |
| `2` | `AlreadyInitialized` | `initialize` was called on an already-initialized contract. |
| `3` | `Unauthorized` | The caller is not the admin/owner required for this entrypoint. |
| `4` | `Paused` | The contract is paused; the operation is rejected until `unpause`. |
| `5` | `NotPaused` | `unpause` was called while the contract is not paused. |
| `6` | `EventNotFound` | No event exists for the supplied `event_id`. |
| `7` | `EventAlreadyRevoked` | The event was already revoked and cannot be revoked again. |
| `8` | `SchemaNotFound` | No schema exists for the supplied `schema_id`. |
| `9` | `SchemaAlreadyDeprecated` | The schema was already deprecated. |
| `10` | `InvalidInput` | An argument failed validation (empty payload, zero ID, out-of-range value). |
| `11` | `PayloadTooLarge` | The event payload exceeds the configured maximum size. |
| `12` | `DuplicateEvent` | An event with the same idempotency key already exists. |
| `13` | `AdminTransferPending` | An admin transfer is already outstanding; accept or cancel it first. |
| `14` | `NoPendingAdminTransfer` | `accept_admin` was called with no outstanding nomination. |

---

## Role Manager contract

Source: `contracts/role-manager/src/lib.rs`.

| Event | Topics | Data type | Emitted by |
|---|---|---|---|
| `role_manager_initialized` | `(Symbol,)` | `Address` (admin) | `initialize` |
| `role_granted` | `(Symbol, account: Address)` | `(admin: Address, account: Address, role: Symbol)` | `grant_role` |
| `role_revoked` | `(Symbol, account: Address)` | `(admin: Address, account: Address, role: Symbol)` | `revoke_role` |
| `paused_changed` | `(Symbol,)` | `(admin: Address, paused: bool)` | `set_paused` |

Each event is emitted only after the write it describes has succeeded; a failed
`grant_role`, `revoke_role`, or `set_paused` call (unauthorized caller, paused contract,
invalid role, duplicate grant, missing role) emits nothing.

`role_granted` and `role_revoked` carry the caller (`admin`) and the `account` and `role`
they act on in the data payload, so an indexer can attribute each change without reading
transaction metadata. `account` is also the second topic for server-side filtering by
holder. `paused_changed` is emitted on every successful `set_paused` call, including a call
that sets the flag to its current value.

`sanitize_grants` is an internal helper in `src/invariants.rs` and is not an entrypoint, so
it does not emit an event.
## Fee Manager contract

Source: `contracts/fee-manager/src/lib.rs` (single-file contract; no submodules).

| Event | Topics | Data type | Emitted by |
|---|---|---|---|
| `deposited` | `(Symbol,)` | `(from: Address, token: Address, amount: i128)` | `deposit` |
| `fee_rate_updated` | `(Symbol,)` | `(old_rate: u32, new_rate: u32)` — basis points | `update_fee_rate` |
| `fee_manager_paused` | `(Symbol,)` | `Address` (admin) | `pause` |
| `fee_manager_unpaused` | `(Symbol,)` | `Address` (admin) | `unpause` |
| `fees_collected` | `(Symbol,)` | `(token: Address, recipient: Address, amount: i128)` — `amount` is the accumulated fees for `token` that were transferred; the stored balance is reset to 0 | `collect_fees` |

None of these events carry an address or token in a second topic — indexers must
decode the data payload to key by `token` or `recipient`.

### Fee rate history (old/new payload)

`fee_rate_updated` previously carried only `new_rate`. It now carries
`(old_rate, new_rate)`, so indexers can reconstruct the rate history without reading
on-chain state at past ledgers. An unset rate reads as `0`, so the first update reports
`old_rate = 0`. Update indexer decoding when deploying this version.

`fee_manager_paused` and `fee_manager_unpaused` carry only the admin: the event name
already encodes the new pause state, and the pause flag is a single boolean.

### Accumulated fees

`fees_collected` is the only event that reduces accumulated fees. Its `amount` is the
pre-collection balance, so the post-collection balance is always `0`. Collection of a
zero balance fails with `ZeroBalance` and emits no event.

---

## Treasury contract

Source: `contracts/treasury/src/{lib,settlements,disputes,deposits,holds,signers}.rs`.

| Event | Topics | Data type | Emitted by |
|---|---|---|---|
| `treasury_initialized` | `(Symbol,)` | `Address` (admin) | `initialize` |
| `threshold_updated` | `(Symbol,)` | `u32` (new_threshold) | `update_threshold` |
| `update_threshold_deprecated` | `(Symbol,)` | `Address` (admin) | `update_threshold` (#570; deprecation-signal event emitted on every call so off-chain indexers can detect remaining callers of the deprecated direct path — see CONTRIBUTING.md "Deprecating an entrypoint") |
| `treasury_paused` | `(Symbol,)` | `Address` (admin) | `pause`, `pause_with_reason` |
| `treasury_pause_reason_set` | `(Symbol,)` | `(Address, Symbol)` — `(admin, reason)` | `pause_with_reason` (#1175; companion event carrying the short pause reason; `treasury_paused` keeps its `Address` payload unchanged for backward compatibility) |
| `treasury_unpaused` | `(Symbol,)` | `Address` (admin) | `unpause` |
| `treasury_upgraded` | `(Symbol,)` | `Address` (admin) | `upgrade` |
| `withdrawal_limit_set` | `(Symbol,)` | `(i128, u64)` — `(limit, window_secs)` | `set_withdrawal_limit` |
| `settlement_proposed` | `(Symbol, id: u64)` | `Settlement` | `propose_settlement`, `propose_partial_settlement` |
| `settlement_approved` | `(Symbol, settlement_id: u64)` | `Settlement` | `approve_settlement`, `batch_approve_settlements` (per settlement) |
| `settlement_partial_approved` | `(Symbol, settlement_id: u64)` | `Settlement` | `approve_partial_settlement` |
| `settlement_executed` | `(Symbol, settlement_id: u64)` | `Settlement` | `execute_settlement` |
| `settlement_partial_executed` | `(Symbol, settlement_id: u64)` | `Settlement` | `partially_execute_settlement` |
| `settlement_cancelled` | `(Symbol, settlement_id: u64)` | `Settlement` | `cancel_settlement`, `batch_cancel_settlements` (per settlement) |
| `settlement_force_cancelled` | `(Symbol, settlement_id: u64)` | `(Address, Settlement)` — `(admin, settlement)` | `force_cancel_settlement` (#457; admin-only emergency override, distinct from `settlement_cancelled`) |
| `settlement_approval_revoked` | `(Symbol, settlement_id: u64)` | `(Address, Settlement)` — `(signer, settlement)`; `settlement` reflects the approvals and `approval_weight` after the revocation (#577) | `revoke_approval`, `batch_revoke_approvals` (per settlement actually revoked; #1173) |
| `settlement_expired` | `(Symbol, settlement_id: u64)` | `Settlement` — the settlement in its final state, with `status == Expired` (#576) | `expire_settlement` |
| `settlement_held` | `(Symbol, settlement_id: u64)` | `SettlementHoldReason` | `hold_settlement` |
| `settlement_released` | `(Symbol, settlement_id: u64)` | `Settlement` | `release_hold` |
| `merchant_payout_updated` | `(Symbol, merchant: Address)` | `Address` (new_payout_address) | `update_merchant_payout_address` |
| `token_allowed` | `(Symbol,)` | `Address` (token) | `add_allowed_token` |
| `token_removed` | `(Symbol,)` | `Address` (token) | `remove_allowed_token` |
| `dispute_raised` | `(Symbol, id: u64)` | `Dispute` | `raise_dispute` |
| `dispute_expired` | `(Symbol, dispute_id: u64)` | `Dispute` | `expire_dispute` |
| `dispute_ttl_bumped` | `(Symbol, dispute_id: u64)` | `(Address, u64)` — `(admin, new_expires_at)` | `bump_dispute_ttl` (#1174; admin-only TTL refresh for an idle dispute, emitted on every successful call) |
| `dispute_resolved` | `(Symbol, dispute_id: u64)` | `Dispute` | `resolve_dispute` |
| `dispute_resolved_split` | `(Symbol, dispute_id: u64)` | `Dispute` | `resolve_dispute_split` |
| `dispute_resolution_voted` | `(Symbol, dispute_id: u64)` | `Dispute` | `vote_dispute_resolution` |
| `deposit` | `(Symbol, from: Address)` | `i128` (amount) | `deposit`, `batch_deposit` (per token deposited) |
| `withdraw` | `(Symbol, to: Address)` | `i128` (amount) | `withdraw` |
| `treasury_drained` | `(Symbol,)` | `Address` (recipient) | `withdraw_all` |
| `signer_weight_set` | `(Symbol, signer: Address)` | `u32` (weight) | `set_signer` |
| `signer_label_set` | `(Symbol, signer: Address)` | `String` (label) | `set_signer_label` (#568; informational only, never consulted for authorisation) |
| `signer_removed` | `(Symbol,)` | `Address` (signer) | `remove_signer` |
| `rotation_proposed` | `(Symbol, id: u64)` | `SignerRotationProposal` | `propose_signer_rotation` |
| `rotation_approved` | `(Symbol, rotation_id: u64)` | `SignerRotationProposal` | `approve_signer_rotation` |
| `rotation_executed` | `(Symbol, rotation_id: u64)` | `SignerRotationProposal` | `approve_signer_rotation` (published in addition to `rotation_approved`, only when the approval reaches threshold) |
| `rotation_cancelled` | `(Symbol, rotation_id: u64)` | `SignerRotationProposal` | `cancel_rotation` |
| `signer_change_proposed` | `(Symbol, id: u64)` | `SignerChangeProposal` | `propose_signer_change` |
| `signer_change_executed` | `(Symbol, id: u64)` | `SignerChangeProposal` | `execute_signer_change` |
| `signer_change_cancelled` | `(Symbol, id: u64)` | `SignerChangeProposal` | `cancel_signer_change` |

**`Settlement`** (`crates/multisig/src/lib.rs`): `id: u64`, `merchant_address: Address`,
`amount: i128`, `approvals: Vec<Address>`, `approval_weight: u32`,
`status: SettlementStatus`, `hold_reason: SettlementHoldReason`, `proposed_at: u64`.

`SettlementStatus`: `Pending | Executed | PartiallySettled | PartiallyExecuted | OnHold | Cancelled | Expired`.
`SettlementHoldReason`: `None | ComplianceReview | FraudCheck | KycPending | AdminHold`.

**`Dispute`**: `id: u64`, `settlement_id: u64`, `claimant: Address`, `counterparty: Address`,
`amount: i128`, `status: DisputeStatus`, `resolution_approvals: Vec<Address>`,
`resolution_weight: u32`, `resolution_for_claimant: bool`, `dispute_expires_at: u64`.
`DisputeStatus`: `Raised | ResolvedClaimant | ResolvedCounterparty | Expired`.

**`SignerRotationProposal`**: `id: u64`, `old_signer: Address`, `new_signer: Address`,
`approvals: Vec<Address>`, `approval_weight: u32`, `status: RotationStatus`.
`RotationStatus`: `Pending | Executed | Cancelled`.

**`SignerChangeProposal`**: `id: u64`, `kind: SignerChangeKind`, `proposed_at: u64`,
`executable_at: u64`, `status: SignerChangeStatus`.
`SignerChangeKind`: `SetSigner(Address, u32) | RemoveSigner(Address) | UpdateThreshold(u32)`.
`SignerChangeStatus`: `Pending | Executed | Cancelled`.

### Notes for indexers

- `settlement_approved`/`settlement_cancelled`/`settlement_approval_revoked` are each
  published from two different entrypoints (a single-ID path and a batch path) with an
  identical topic/data shape — there is nothing in the event itself that distinguishes
  which path triggered it. `batch_revoke_approvals` skips IDs that are unknown, not
  approved by the signer, or already revoked (consistent with the other batch
  entrypoints), so a skipped ID simply produces no `settlement_approval_revoked`.
- `pause_with_reason` publishes `treasury_paused` (unchanged `Address` payload) followed
  by `treasury_pause_reason_set` carrying the reason; `unpause` clears the stored reason
  and emits only `treasury_unpaused`.
- `rotation_executed` and `rotation_approved` can both be published for the same
  `approve_signer_rotation` call, in that order, when the approval happens to meet
  threshold on this call.

### Treasury: emergency_withdraw_details

Topics: `(Symbol("emergency_withdraw_details"),)`; data:
`(stored_admin: Address, token: Address, recipient: Address, amount: i128)`.
Emitted alongside the legacy `emergency_withdraw(recipient, amount)` event after
the paused-only, unanimous registered-signer drain. The admin field identifies
stored ownership; it does not replace unanimous signer authentication.

### Treasury: settlement_expiry_updated payload

Topics remain `(Symbol("settlement_expiry_updated"),)`; data is now
`(old_seconds: u64, new_seconds: u64)`, replacing the previous new-value-only
payload. Update indexer decoding when deploying this version. The existing `u64`
configuration domain is preserved: zero means immediate eligibility for expiry;
the getter defaults to seven days before configuration.

### Treasury: timelock_delay_updated

Topics: `(Symbol("timelock_delay_updated"),)`; data:
`(old_seconds: u64, new_seconds: u64)`. Emitted by the stored-admin authenticated
delay setter after bounds validation. Existing proposals keep their timestamps.

---

## Access Control contract

Source: `contracts/access-control/src/lib.rs`.

| Event | Topics | Data type | Emitted by |
|---|---|---|---|
| `role_granted` | `(Symbol,)` | `(role: Symbol, account: Address)` | `grant_role` |
| `role_revoked` | `(Symbol,)` | `(role: Symbol, account: Address)` | `revoke_role` |
| `role_renounced` | `(Symbol,)` | `(role: Symbol, account: Address)` | `renounce_role` |
| `role_admin_set` | `(Symbol,)` | `(role: Symbol, admin_role: Symbol)` | `set_role_admin` |
| `role_admin_account_set` | `(Symbol,)` | `(role: Symbol, admin: Address)` | `set_role_admin_account` |

Events are published only after the state change succeeds. A failed call (unauthorized,
invalid role, already granted, not granted, etc.) panics and emits no event.

`role_granted`, `role_revoked`, and `role_renounced` are contract-wide (no second topic), so
indexers must decode the data payload to key by `role` or `account`. The latest
`role_granted`/`role_revoked`/`role_renounced` for a given `(role, account)` pair reflects
whether that account holds the role; `role_renounced` is the self-service counterpart of
`role_revoked`. `role_admin_set` and `role_admin_account_set` record changes to who administers
a role, and carry the same meaning as the `(role, ...)` pairs in the data payload.
## Storage Layout contract

Source: `contracts/storage-layout/src/lib.rs`. (#1122)

Events are emitted on every successful balance mutation so off-chain watchers
can follow state without polling.

| Event | Topics | Data type | Emitted by |
|---|---|---|---|
| `balance_set` | `(Symbol, account: Address)` | `(old: Option<i128>, new: i128)` | `set_balance` |
| `balance_adjusted` | `(Symbol, account: Address)` | `(old: i128, new: i128)` | `adjust_balance` (non-zero delta only) |
| `balance_cleared` | `(Symbol, account: Address)` | `old: i128` | `clear_balance` (when a balance actually existed) |

`balance_set` carries the previous balance as `Option<i128>` (`None` on first
write, `Some(previous)` on overwrites). `balance_adjusted` is only published
when `delta != 0`; zero-delta calls are no-ops and produce no event.
`balance_cleared` is only published when a balance record was actually removed;
clearing an absent balance is a no-op and produces no event.
## Time-lock contract

Source: `contracts/time-lock/src/events.rs` (lock and pause helpers) and
`contracts/time-lock/src/lib.rs` (`initialize` and the proposal entrypoints publish inline).

| Event | Topics | Data type | Emitted by |
|---|---|---|---|
| `time_lock_initialized` | `(Symbol,)` | `Address` (admin) | `initialize` |
| `LOCKED` | `(Symbol, id: u64)` | `TimeLock` (`status == Active`) | `create_lock` |
| `RELEASED` | `(Symbol, id: u64)` | `TimeLock` (`status == Released`) | `release` |
| `CANCELLED` | `(Symbol, id: u64)` | `TimeLock` (`status == Cancelled`) | `cancel_lock` |
| `PAUSED` | `(Symbol,)` | `()` | `pause` |
| `UNPAUSED` | `(Symbol,)` | `()` | `unpause` |
| `timelock_proposed` | `(Symbol, target: Address)` | `TimelockProposal` (`status == Active`) | `propose_timelock` |
| `timelock_executed` | `(Symbol, target: Address)` | `TimelockProposal` (`status == Executed`) | `execute_timelock` |
| `timelock_cancelled` | `(Symbol, target: Address)` | `TimelockProposal` (`status == Cancelled`) | `cancel_timelock` |

Lock and pause event names are uppercase because they are built with `symbol_short!`;
`time_lock_initialized` and the proposal events are built with `Symbol::new` and are
lowercase. Match names exactly.

**`TimeLock`** (`contracts/time-lock/src/types.rs`): `id: u64`, `depositor: Address`,
`beneficiary: Address`, `amount: i128`, `release_at: u64`, `status: LockStatus`.
`LockStatus`: `Active | Released | Cancelled`.

**`TimelockProposal`** (`contracts/time-lock/src/types.rs`): `target: Address`,
`delay_secs: u64`, `proposed_at: u64`, `executable_at: u64`, `status: TimelockStatus`.
`TimelockStatus`: `Active | Executed | Cancelled`.

### Notes for indexers

- There is no separate "execution" event for locks. A lock is paid out only by `release`,
  which emits `RELEASED`.
- `LOCKED`, `RELEASED` and `CANCELLED` share the lock ID as their second topic, so one
  lock's history can be streamed by ID and ordered by ledger sequence and event position.
  `RELEASED` and `CANCELLED` are only emitted for locks in `Active` status.
- `PAUSED` and `UNPAUSED` carry no admin address and no ID; they are contract-wide.
  Attribute them from the transaction that emitted them.
- Proposal events are keyed by `target`, and the payload is the full record after the
  transition, so `timelock_executed` and `timelock_cancelled` carry the final status
  directly. Only one active proposal may exist per target at a time.
