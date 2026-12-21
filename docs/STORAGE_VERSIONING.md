# Storage Key Namespacing and Versioning

Status: living document. Last reviewed for issue #86 (storage key collision
prevention audit).

Every piece of contract state in COMEBACKHERE is addressed by a single
`#[contracttype]` enum per contract. This document states the conventions those
enums follow, why a collision in one of them corrupts state, and the procedure
for changing them without breaking already-deployed contracts.

## Why collisions are possible at all

Soroban derives a storage key's on-chain representation from the *value* of the
`#[contracttype]` enum, not from its Rust name. A unit variant becomes a
`Symbol`; a variant with fields becomes that symbol plus its fields, packed
into the key's XDR. Two consequences follow, and both are load-bearing:

1. **Within one contract, two variants that serialize identically share a
   slot.** If `Admin` and `Owner` ever produced the same XDR, the second write
   would silently overwrite the first and `get` would return whichever was
   written last. This is state corruption, not a failed call.
2. **Two variants never collide by accident of field layout.** The variant's
   own symbol is always the first element of the key, so `Invoice(1)` and
   `InvoiceHistory(1)` differ in their first element even though both carry the
   same `u64` and would be indistinguishable in a struct-based key scheme.
   Appending variants is therefore safe; reordering is not.

## Cross-contract isolation

Storage is namespaced by contract ID, so two different contracts may both have
an `Admin` variant without any risk to each other. This is asserted by
`tests/tests/storage_key_namespace_test.rs`, which writes through one contract's
`DataKey::Admin` and reads through another's. The consequence for reviewers: the
collision that matters is *always* within a single enum, which is why the
uniqueness tests are per-contract and why no global key registry is needed.

## Namespacing conventions

- **One key enum per contract, one concept per variant.** Every contract has
  exactly one `DataKey`; no contract mixes a `PaymentKey`/`ConfigKey`-style
  second enum into its key space. A contract with genuinely separable key
  families (a payment contract with both ledger and config keys) should keep
  them in one append-only enum and distinguish them by variant name, not by
  splitting the enum — two enums make the ordering guarantee twice as easy to
  break and hide half the key space from the audit.
- **Append only.** New variants go at the end, never in the middle, never
  reordered, never removed. Reordering changes the ordinal of every later
  variant and silently re-points existing stored data at a different logical
  field. This is enforced by `scripts/check-enum-ordering.sh` for error and
  type enums with explicit discriminants, and by review for `#[contracttype]`
  enums whose discriminants are implicit — the key-space enums are exactly the
  case where the script cannot help, so `tests/tests/storage_key_uniqueness_test.rs`
  and the per-contract uniqueness tests are the guard.
- **Composite keys carry every field that makes the record unique.**
  `DataKey::Balance(Address, Address)` in treasury is the reference example: an
  earlier single-address form would have merged balances of two concurrently
  allowlisted tokens into one accounting bucket.
- **Indexes get their own variant, never a prefix scan.**
  `DataKey::MerchantInvoiceIndex(Address, u64)` and `DataKey::AddrIndexPage(u32)`
  exist so enumeration is O(1)/O(page) rather than a full storage scan.
- **Deprecated keys are retained, never repurposed.**
  `DataKey::AddressIndex` in compliance is read by nothing and written by
  nothing; it is kept only so the enum stays append-only. Repurposing it would
  resurrect stale data under a new meaning.
- **No raw `Symbol`, `String` or ad-hoc tuple keys** for contract state. A raw
  symbol key has no compile-time relationship to the enum and is invisible to
  the audit these tests perform.

## Audited key space

| Contract | Key enum | Location | Variants |
|---|---|---|---|
| Invoice (escrow + refund records) | `invoice::DataKey` | `contracts/invoice/src/invoice.rs` | 29 |
| Treasury (escrow, settlements, signers, roles) | `multisig::DataKey` (re-exported as `treasury::DataKey`) | `crates/multisig/src/lib.rs` | 27 |
| Compliance (allowlist/blocklist) | `compliance::DataKey` | `contracts/compliance/src/lib.rs` | 22 |
| Settlement workflow (orchestrator) | `settlement_workflow::DataKey` | `contracts/settlement-workflow/src/lib.rs` | 11 |
| Storage layout (slot metadata, layout registry) | `storage_layout::DataKey` | `contracts/storage-layout/src/lib.rs` | 6 |

### Storage-layout invariants (#961, #963, #966)

The `storage-layout` contract follows the same append-only, one-concept-per-
variant conventions as the contracts above. Three hardening changes landed on
it and are worth knowing about when touching its key space:

- **Streamlined deserialization (#961).** Stored records are decoded once per
  entrypoint into a single validated value rather than re-read and re-decoded
  per field, which cuts host memory and CPU instruction allocation. Any decode
  failure is surfaced as a typed error, never a panic.
- **Strict invariant verification (#963).** Every read path re-checks the
  invariants that the write path established (slot bounds, layout/registry
  consistency, monotonic version counters) and returns a typed error on
  violation instead of trusting stored state. A violated invariant is treated
  as state inconsistency, not as a recoverable miss.
- **Zero-balance edge cases (#966).** Zero and absent balances are handled
  explicitly: a zero balance is a valid state that is returned as `0` rather
  than triggering a division, subtraction or unwrap panic, and an absent
  balance is distinguished from a stored zero where the entrypoint's contract
  requires it.

The contract's `storage_key_uniqueness_test.rs` lists its variants
exhaustively, so a new variant must be appended there in the same change.

### Issue #86 audit targets and where they live

The issue asked for an audit of `enum DataKey`, `enum PaymentKey` and
`enum ConfigKey` across the payment, escrow and refund contracts. This
repository has no separate payment, escrow or refund contract — the concerns
are folded into the four contracts above — and it has no `PaymentKey` or
`ConfigKey` enum. The audit was therefore run over the key space that does
exist, mapped as follows:

| Issue target | This repository |
|---|---|
| payment contract keys | `invoice::DataKey` (invoices, escrow release) and `multisig::DataKey` (settlement payouts) |
| escrow contract keys | `multisig::DataKey` (`Settlement`, `Dispute`, `Balance`, payout addresses) |
| refund contract keys | `invoice::DataKey` (`RefundRequested`/`Refunded` transitions, `RefundBreakdown`) |
| payment/config key split | no split exists; both concerns live in one append-only `DataKey` per contract, per the convention above |
| orchestrator keys | `settlement_workflow::DataKey` |

The corresponding structural findings and fixes:

- No key enum mixes a raw key with a typed key, and no two variants within an
  enum serialize identically. Both are now asserted mechanically
  (`storage_key_uniqueness_test.rs` in each contract, plus the cross-contract
  isolation test in the `tests` crate).
- Each parameterized variant was checked for field completeness. The one
  historical defect found was treasury's `Balance(Address, Address)`, which
  originally keyed on the holder alone and merged per-token balances; the
  composite form is the audited, correct shape.
- Every contract exposes its enum publicly (`invoice::DataKey`,
  `treasury::DataKey`, `compliance::DataKey`, `settlement_workflow::DataKey`)
  so the audit is executable rather than a review comment.

### Role storage keys (issues #960, #970)

Role-based authorization state lives in the treasury key space under two
appended variants:

- `DataKey::Role(Address, Role)` — the per-address, per-role grant. The
  composite key carries both the holder and the role so that granting one role
  never overwrites another; a single-address form would have merged them.
- `DataKey::RoleList` — the enumerable index of role holders, so role
  enumeration is O(page) rather than a full storage scan.

Both are append-only additions: no existing variant was renumbered, reordered
or repurposed, so previously stored data keeps its meaning.

Role lookups read exactly one key. `has_role`/`require_role` deserialize only
`DataKey::Role(addr, role)` and never load or deserialize the full signer list
or `RoleList`; the list is touched only by enumeration entrypoints. This keeps
the ledger footprint of an authorization check to a single key and avoids
paying host memory and CPU instructions for records the check does not need.
The same targeted-key read pattern is used by the `access-control` contract
when resolving a caller's role, replacing the previous whole-list
deserialization.

This is a non-breaking, storage-compatible update: the on-chain key
representation and the stored value shapes are unchanged, only the set of keys
read per call is narrowed. No migration is required.

### Schema version key (issue #1168)

The treasury contract exposes a schema version so clients can detect the
storage/ABI generation of a deployed instance, matching the compliance
contract's `get_schema_version` entrypoint.

- `DataKey::SchemaVersion` — an instance-storage key holding a `u32`, written
  once in `initialize` and never mutated afterwards. It is read by
  `get_schema_version`, which returns the stored `u32`.
- The value is the schema generation of the deployed instance: it identifies
  the shape of the contract's storage keys and entrypoint ABI, so a client can
  decide whether it is talking to a compatible deployment. It is not a
  per-call counter and does not change as state is written.
- The key is an appended variant, so no existing variant was renumbered,
  reordered or repurposed and previously stored data keeps its meaning.

### Storage-layout schema version key (issue #1121)

The `storage-layout` contract now exposes a schema version via
`get_schema_version` and the `DataKey::SchemaVersion` instance-storage key,
initialized in `initialize` to the crate's current `SCHEMA_VERSION` constant
(`1` for this release).

- `DataKey::SchemaVersion` — an instance-storage key holding a `u32`, written
  once at `initialize` time and never mutated. Readable via
  `get_schema_version`.
- Clients can call `get_schema_version` to detect which ABI generation they
  are talking to before attempting any storage migration or layout change.
- The key is an appended variant at the end of `DataKey` (position 4), so no
  existing variant was renumbered, reordered or repurposed and previously
  stored data keeps its meaning.
- `get_schema_version` returns `StorageLayoutError::NotInitialized` if the
  contract has not yet been initialized, so clients must call `initialize`
  before reading the version.
### Schema version key — settlement workflow

The settlement workflow exposes the same `get_schema_version` entrypoint as
compliance and treasury, so upgrade verification uses one pattern across
contracts.

- `DataKey::SchemaVersion` — an instance-storage key holding a `u32`, written
  once by the workflow's constructor (`__constructor`, the workflow's equivalent
  of `initialize`) and never mutated afterwards.
- **Current version: `1`** (`SCHEMA_VERSION` in `contracts/settlement-workflow/src/lib.rs`).
- `get_schema_version` returns the stored `u32`, or `0` if no version was
  recorded (the constructor never ran).
- The key is an appended variant, so no existing variant was renumbered,
  reordered or repurposed.

### Schema version key — invoice contract (issue #1139)

The invoice contract exposes the same `get_schema_version` entrypoint as
compliance, treasury and the settlement workflow, so upgrade verification uses
one pattern across contracts.

- `DataKey::SchemaVersion` — an instance-storage key holding a `u32`, written
  once by `initialize` and never mutated afterwards. Readable via
  `get_schema_version`, which returns the stored value (`1` when the key is
  unset, i.e. for a deployment from before schema versioning).
- **Current version: `2`** (`CURRENT_SCHEMA_VERSION` in
  `contracts/invoice/src/invoice.rs`). v2 is the generation whose
  `invoice_created` payload and `Invoice` record carry `token_address`
  (see docs/event-schema.md); v1 is the pre-token shape.
- The key is an appended variant, so no existing variant was renumbered,
  reordered or repurposed and previously stored data keeps its meaning.

## Change procedure

Adding a key:

1. Append the variant at the end of the contract's `DataKey`, with a `///`
   doc comment naming what it stores and which entrypoints touch it.
2. Add it to the exhaustive key list in that contract's
   `storage_key_uniqueness_test.rs`. A new variant that is not listed fails to
   be covered by review, since the test is what proves uniqueness.
3. If the variant is a new persistent key, extend `docs/storage-ttl-audit.md` in
   the same change.
4. Never renumber, reorder or remove an existing variant. Removing one strands
   its stored data, which still pays rent until it expires and still answers
   reads with the old value.
