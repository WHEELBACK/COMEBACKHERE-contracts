# Treasury Contract

The Treasury contract manages funds and settlements using a multi-signature approval process. It supports settlement proposals, partial settlements, disputes, and signer rotations.

---

## Flow Diagrams

The sequence diagrams below describe the primary flows supported by the treasury. Each diagram uses the actors that call the on-chain entrypoints and shows which events are emitted.

### 1. Proposal and Approval Flow

A signer proposes a settlement; one or more signers approve it; once cumulative weight meets the threshold a signer executes it.

```mermaid
sequenceDiagram
    actor Signer1
    actor Signer2
    participant Treasury

    Signer1->>Treasury: propose_settlement(signer, merchant, amount)
    Treasury-->>Signer1: settlement_id
    Note over Treasury: status = Pending<br/>approval_weight = signer1_weight
    Treasury--)Signer1: event: settlement_proposed

    Signer2->>Treasury: approve_settlement(signer2, settlement_id)
    Treasury-->>Signer2: Settlement
    Note over Treasury: approval_weight += signer2_weight
    Treasury--)Signer2: event: settlement_approved

    Signer1->>Treasury: execute_settlement(signer1, settlement_id, token)
    Note over Treasury: Checks approval_weight >= threshold
    Treasury->>Treasury: token.transfer(treasury → merchant)
    Note over Treasury: status = Executed
    Treasury--)Signer1: event: settlement_executed
```

### 2. Partial Execution Flow

A signer proposes a settlement and a partial amount is approved and transferred instead of the full amount.

```mermaid
sequenceDiagram
    actor Signer1
    actor Signer2
    participant Treasury

    Signer1->>Treasury: propose_partial_settlement(signer1, merchant, amount)
    Treasury-->>Signer1: settlement_id
    Treasury--)Signer1: event: settlement_proposed

    Signer2->>Treasury: approve_partial_settlement(signer2, settlement_id, partial_amount)
    Treasury-->>Signer2: Settlement
    Treasury--)Signer2: event: settlement_partial_approved

    Signer1->>Treasury: partially_execute_settlement(signer1, settlement_id, partial_amount, token)
    Note over Treasury: Checks approval_weight >= threshold
    Treasury->>Treasury: token.transfer(treasury → merchant, partial_amount)
    Note over Treasury: status = PartiallyExecuted
    Treasury--)Signer1: event: settlement_partial_executed
```

### 3. Hold Flow

An admin places a settlement on hold (e.g. for compliance review) and later releases it so it can proceed.

```mermaid
sequenceDiagram
    actor Admin
    actor Signer
    participant Treasury

    Signer->>Treasury: propose_settlement(signer, merchant, amount)
    Treasury-->>Signer: settlement_id
    Treasury--)Signer: event: settlement_proposed

    Admin->>Treasury: hold_settlement(admin, settlement_id, ComplianceReview)
    Note over Treasury: status = OnHold<br/>hold_reason = ComplianceReview
    Treasury--)Admin: event: settlement_held

    Note over Admin: Off-chain review completes

    Admin->>Treasury: release_hold(admin, settlement_id)
    Note over Treasury: status = Pending<br/>hold_reason = None
    Treasury--)Admin: event: settlement_released

    Signer->>Treasury: execute_settlement(signer, settlement_id, token)
    Treasury->>Treasury: token.transfer(treasury → merchant)
    Note over Treasury: status = Executed
    Treasury--)Signer: event: settlement_executed
```

### 4. Dispute Flow

A claimant raises a dispute on a pending settlement; signers vote on the resolution; once threshold is met the dispute is resolved and the settlement hold is lifted.

```mermaid
sequenceDiagram
    actor Claimant
    actor Signer1
    actor Signer2
    actor Admin
    participant Treasury

    Claimant->>Treasury: raise_dispute(claimant, settlement_id, counterparty, amount, expires_at)
    Treasury-->>Claimant: dispute_id
    Note over Treasury: settlement status = OnHold<br/>dispute status = Raised
    Treasury--)Claimant: event: dispute_raised

    Signer1->>Treasury: vote_dispute_resolution(signer1, dispute_id, in_favor_of_claimant=true)
    Treasury--)Signer1: event: dispute_resolution_voted

    Signer2->>Treasury: vote_dispute_resolution(signer2, dispute_id, in_favor_of_claimant=true)
    Note over Treasury: resolution_weight >= threshold<br/>dispute status = ResolvedClaimant<br/>settlement status = Pending
    Treasury--)Signer2: event: dispute_resolution_voted

    alt Admin resolves directly instead of signer votes
        Admin->>Treasury: resolve_dispute(admin, dispute_id, in_favor_of_claimant)
        Note over Treasury: dispute status = ResolvedClaimant or ResolvedCounterparty<br/>settlement status = Pending
        Treasury--)Admin: event: dispute_resolved
    end

    alt Admin resolves with a split
        Admin->>Treasury: resolve_dispute_split(admin, dispute_id, claimant_bps, token)
        Treasury->>Treasury: token.transfer(treasury → claimant, claimant_share)
        Treasury->>Treasury: token.transfer(treasury → counterparty, counterparty_share)
        Note over Treasury: dispute status = ResolvedSplit<br/>settlement status = Pending
        Treasury--)Admin: event: dispute_resolved_split
    end
```

### 5. Dispute Expiry Flow

If a dispute passes its `expires_at` deadline without resolution, an admin can expire it, releasing the settlement back to `Pending`.

```mermaid
sequenceDiagram
    actor Admin
    participant Treasury

    Note over Treasury: dispute status = Raised<br/>ledger.timestamp() > dispute.expires_at

    Admin->>Treasury: expire_dispute(admin, dispute_id)
    Note over Treasury: dispute status = Expired<br/>settlement status = Pending
    Treasury--)Admin: event: dispute_expired
```

---

## Entrypoints

| Function | Auth Required | Parameters | Returns | Errors |
|----------|---------------|------------|---------|--------|
| `initialize` | `admin` | `admin: Address, threshold: u32` | `Result<(), TreasuryError>` | `AlreadyInitialized`, `ZeroThreshold` |
| `set_signer` | `admin` | `admin: Address, signer: Address, weight: u32` | `()` | `Unauthorized` |
| `propose_settlement` | `signer` | `signer: Address, merchant_address: Address, amount: i128` | `u64` | `ContractPaused`, `UnauthorizedSigner`, `InvalidAmount` |
| `propose_partial_settlement` | `signer` | `signer: Address, merchant_address: Address, amount: i128` | `u64` | `ContractPaused`, `UnauthorizedSigner`, `InvalidAmount` |
| `approve_settlement` | `signer` | `signer: Address, settlement_id: u64` | `Settlement` | `ContractPaused`, `UnauthorizedSigner`, `SettlementNotFound`, `AlreadyExecuted` |
| `revoke_approval` | `signer` | `signer: Address, settlement_id: u64` | `Result<Settlement, TreasuryError>` | `ContractPaused`, `UnauthorizedSigner`, `SettlementNotFound`, `AlreadyExecuted`, `ApprovalNotFound` |
| `batch_revoke_approvals` | `signer` | `signer: Address, ids: Vec<u64>` | `Result<Vec<Settlement>, TreasuryError>` | `ContractPaused`, `UnauthorizedSigner`, `BatchTooLarge` |
| `approve_partial_settlement` | `signer` | `signer: Address, settlement_id: u64, partial_amount: i128` | `Settlement` | `ContractPaused`, `UnauthorizedSigner`, `SettlementNotFound`, `AlreadyExecuted`, `InvalidAmount` |
| `batch_approve_settlements` | `signer` | `signer: Address, ids: Vec<u64>` | `Vec<Settlement>` | `ContractPaused`, `UnauthorizedSigner`, `BatchTooLarge`, `WeightOverflow` |
| `batch_propose_settlements` | `signer` | `signer: Address, items: Vec<(Address, i128)>` | `Vec<u64>` | `ContractPaused`, `UnauthorizedSigner`, `BatchTooLarge`, `InvalidAmount`, `ComplianceCheckFailed` |
| `execute_settlement` | `signer` | `signer: Address, settlement_id: u64, token_contract: Address` | `()` | `ContractPaused`, `UnauthorizedSigner`, `SettlementNotFound`, `SettlementOnHold`, `AlreadyExecuted`, `ThresholdNotConfigured`, `ThresholdNotMet`, `InvalidTokenContract`, `TokenNotAllowed` |
| `partially_execute_settlement` | `signer` | `signer: Address, settlement_id: u64, partial_amount: i128, token_contract: Address` | `()` | `ContractPaused`, `UnauthorizedSigner`, `SettlementNotFound`, `AlreadyExecuted`, `ThresholdNotConfigured`, `ThresholdNotMet`, `InvalidTokenContract`, `InvalidAmount` |
| `cancel_settlement` | `signer` | `signer: Address, settlement_id: u64` | `()` | `ContractPaused`, `UnauthorizedSigner`, `SettlementNotFound`, `SettlementNotCancellable` |
| `force_cancel_settlement` | `admin` | `admin: Address, settlement_id: u64` | `()` | `Unauthorized`, `SettlementNotFound`, `ForceCancelNotAllowed` |
| `get_pending_settlements` | None | None | `Vec<Settlement>` | None |
| `get_pending_settlements_page` | None | `start: u64, limit: u64` | `Vec<Settlement>` | None |
| `get_settlement` | None | `settlement_id: u64` | `Settlement` | `SettlementNotFound` |
| `has_signer_approved` | None | `settlement_id: u64, signer: Address` | `Result<bool, TreasuryError>` | `SettlementNotFound` |
| `get_all_signers_page` | None | `start: u64, limit: u64` | `Vec<Address>` | None |
| `update_threshold` (**deprecated**, #570 — bypasses the signer-change timelock; use `propose_signer_change`/`execute_signer_change` instead) | `admin` | `admin: Address, new_threshold: u32` | `Result<(), TreasuryError>` | `Unauthorized`, `ZeroThreshold` |
| `pause` | `admin` | `admin: Address` | `()` | `Unauthorized` |
| `pause_with_reason` | `admin` | `admin: Address, reason: Symbol` | `()` | `Unauthorized` |
| `get_pause_reason` | None | None | `Option<Symbol>` | None |
| `get_paused_at` | None | None | `Option<u64>` | None |
| `unpause` | `admin` | `admin: Address` | `()` | `Unauthorized` |
| `raise_dispute` | `claimant` | `claimant: Address, settlement_id: u64, counterparty: Address, amount: i128` | `u64` | `ContractPaused`, `Unauthorized`, `InvalidAmount` |
| `resolve_dispute` | `admin` | `admin: Address, dispute_id: u64, in_favor_of_claimant: bool` | `()` | `Unauthorized`, `ContractPaused`, `DisputeNotFound`, `DisputeAlreadyResolved` |
| `resolve_dispute_split` | `admin` | `admin: Address, dispute_id: u64, claimant_bps: u32, token_contract: Address` | `()` | `Unauthorized`, `ContractPaused`, `DisputeNotFound`, `DisputeAlreadyResolved`, `InvalidSplitRatio` |
| `vote_dispute_resolution` | `signer` | `signer: Address, dispute_id: u64, in_favor_of_claimant: bool` | `()` | `ContractPaused`, `UnauthorizedSigner`, `DisputeNotFound`, `DisputeAlreadyResolved`, `ResolutionDirectionMismatch` |
| `bump_dispute_ttl` | `admin` | `admin: Address, dispute_id: u64` | `Result<(), TreasuryError>` | `Unauthorized`, `DisputeNotFound` |
| `deposit` | `from` | `from: Address, token_contract: Address, amount: i128` | `()` | `ContractPaused`, `Unauthorized`, `InvalidAmount` |
| `withdraw` | `to` | `to: Address, token_contract: Address, amount: i128` | `()` | `ContractPaused`, `Unauthorized`, `InvalidAmount`, `InsufficientBalance`, `DestinationNotAllowed`, `WithdrawalLimitExceeded` |
| `withdraw_all` | `admin` | `admin: Address, token_contract: Address, recipient: Address` | `()` | `Unauthorized`, `NotPaused`, `WithdrawalLimitExceeded` |
| `set_withdrawal_limit` | `admin` | `admin: Address, limit: i128, window_secs: u64` | `()` | `Unauthorized` |
| `get_withdrawal_limit` | None | None | `(i128, u64)` | None |
| `add_allowed_token` | `admin` | `admin: Address, token: Address` | `()` | `Unauthorized` |
| `remove_allowed_token` | `admin` | `admin: Address, token: Address` | `()` | `Unauthorized`, `TokenHasPendingSettlements` |
| `get_balance` | None | `address: Address, token_contract: Address` | `i128` | None |
| `get_allowed_tokens` | None | None | `Vec<Address>` | None |
| `propose_signer_rotation` | `proposer` | `proposer: Address, old_signer: Address, new_signer: Address` | `u64` | `UnauthorizedSigner` |
| `approve_signer_rotation` | `approver` | `approver: Address, rotation_id: u64` | `SignerRotationProposal` | `UnauthorizedSigner`, `RotationNotFound`, `RotationAlreadyExecuted` |
| `update_merchant_payout_address` | `merchant` | `merchant: Address, new_payout_address: Address` | `()` | `ContractPaused`, `Unauthorized` |
| `get_merchant_payout_address` | None | `merchant: Address` | `Option<Address>` | None |
| `hold_settlement` | `admin` | `admin: Address, settlement_id: u64, reason: SettlementHoldReason` | `()` | `Unauthorized`, `SettlementNotFound`, `AlreadyExecuted` |
| `release_hold` | `admin` | `admin: Address, settlement_id: u64` | `()` | `Unauthorized`, `SettlementNotFound`, `NotOnHold` |
| `bump_settlement_ttl` | `admin` | `admin: Address, settlement_id: u64` | `()` | `Unauthorized`, `SettlementNotFound` |
| `upgrade` | `admin` | `admin: Address, new_wasm_hash: BytesN<32>` | `()` | `Unauthorized` |
| `get_schema_version` | None | None | `u32` | None |

## `batch_propose_settlements` semantics

`batch_propose_settlements` lets a signer propose several settlements in a single
transaction. The signer's authorization is required once for the whole call, and
the batch is bounded by `MAX_BATCH_SIZE` — submitting more than `MAX_BATCH_SIZE`
items fails with `BatchTooLarge`.

Each item is validated before any settlement is created: the amount must be
positive (`InvalidAmount`), and when a `ComplianceId` is configured the compliance
gate is checked for every item (`ComplianceCheckFailed`). Validation failures
reject the whole batch so no partial state is left behind. Each created settlement
emits a `settlement_proposed` event, and the returned `Vec<u64>` contains the new
settlement IDs in the same order as the input items.

## `has_signer_approved`

`has_signer_approved(settlement_id, signer)` is a lightweight read that reports
whether `signer` has already approved the given settlement, without requiring
clients to load and scan the full `Settlement.approvals` list. It returns
`SettlementNotFound` for unknown settlement IDs.

## `get_all_signers_page`

`get_all_signers_page(start, limit)` enumerates signers in pages so large signer
sets can be read without exceeding response size limits. `start` is a zero-based
offset into the signer list and `limit` is capped at `MAX_SIGNER_PAGE_LIMIT` (the
maximum page size); larger values are clamped to that maximum. Ordering is stable:
signers are returned in the same order as `get_all_signers`, so successive pages
can be walked by advancing `start` by the number of entries returned. `get_all_signers`
remains available for compatibility.

## `batch_approve_settlements` skip semantics

`batch_approve_settlements` accepts a list of settlement IDs and approves each
`Pending` one in a single transaction. IDs that cannot be approved are **silently
skipped** rather than aborting the batch — a single bad ID never rolls back the
approvals already recorded for valid IDs.

The following ID categories are skipped without error:

| Category | Settlement status | Notes |
|----------|------------------|-------|
| Unknown ID | *(no record exists)* | The ID was never proposed or has been pruned. |
| Already executed | `Executed` or `PartiallyExecuted` | The settlement has been paid out. |
| Expired | `Expired` | The settlement TTL elapsed before it was executed. |
| Cancelled | `Cancelled` | An admin or signer cancelled the settlement. |
| On hold | `OnHold` | Blocked by an open dispute; cannot be approved until released. |

**Integrator guidance**: integrators can safely resubmit a partially-failed or
stale batch. The returned `Vec<Settlement>` contains exactly the settlements that
were approved in *this* call; previously-approved IDs in the same signer's list
are deduplicated (no double-count of weight) and produce no error.

## `batch_revoke_approvals` skip semantics

`batch_revoke_approvals(signer, ids)` revokes the signer's approval on each
settlement in `ids` in a single transaction, bounded by `MAX_BATCH_SIZE`. A batch
larger than `MAX_BATCH_SIZE` fails with `BatchTooLarge` before any state is
touched.

Consistent with `batch_approve_settlements`, IDs that cannot be revoked are
**silently skipped** rather than aborting the batch — a single bad ID never rolls
back the revocations already recorded for valid IDs. The following categories are
skipped without error:

| Category | Settlement status | Notes |
|----------|------------------|-------|
| Unknown ID | *(no record exists)* | The ID was never proposed or has been pruned. |
| Already executed | `Executed` or `PartiallyExecuted` | The settlement has been paid out. |
| Expired | `Expired` | The settlement TTL elapsed before it was executed. |
| Cancelled | `Cancelled` | An admin or signer cancelled the settlement. |
| On hold | `OnHold` | Blocked by an open dispute; cannot be revoked until released. |
| Not approved | `Pending` | The signer has no recorded approval on this settlement. |
| Duplicate ID | any | Repeated IDs in the same call are deduplicated; weight is subtracted at most once. |

Each successful revocation emits `settlement_approval_revoked` and subtracts the
signer's weight from that settlement's `approval_weight`, saturating at zero so
the subtraction can never underflow. The returned `Vec<Settlement>` contains
exactly the settlements revoked in *this* call.

## `bump_dispute_ttl`

`bump_dispute_ttl(admin, dispute_id)` is an admin-only entrypoint that refreshes
the TTL of a dispute that has received no votes or status changes for a long
period (for example an idle `Raised` dispute that would otherwise archive).
Dispute paths already bump TTL on activity; this entrypoint covers the idle case.
It requires `admin` auth (`Unauthorized`) and returns `DisputeNotFound` for
unknown IDs.

## Pause reason and pause timestamp

`pause_with_reason(admin, reason: Symbol)` pauses the treasury exactly like
`pause(admin)` while also recording a short reason. `get_pause_reason()` returns
`Option<Symbol>` — `Some(reason)` while paused with a recorded reason, `None`
otherwise. `pause(admin)` continues to work unchanged and records no reason.

`get_paused_at()` returns `Option<u64>` — the ledger timestamp at which the
treasury was paused, or `None` when not paused. `pause` and `pause_with_reason`
set it; `unpause` clears both the pause reason and the paused-at timestamp. A
second pause call while already paused leaves the recorded timestamp unchanged.
Event payloads remain backward compatible.

## Storage keys

| Key | Type | Written by | Cleared by |
|-----|------|------------|------------|
| `Paused` | `bool` | `pause`, `pause_with_reason` | `unpause` |
| `PauseReason` | `Option<Symbol>` | `pause_with_reason` | `unpause` |
| `PausedAt` | `Option<u64>` | `pause`, `pause_with_reason` | `unpause` |

## CLI usage examples

Replace `$TREASURY_CONTRACT`, `$ADMIN`, `$SIGNER`, `$MERCHANT`, `$TOKEN`, and `$NETWORK` with your deployed values.

### initialize

```sh
stellar contract invoke \
  --id $TREASURY_CONTRACT \
  --source $ADMIN \
  --network $NETWORK \
  -- initialize \
  --admin $ADMIN \
  --threshold 2
```

### propose_settlement

```sh
stellar contract invoke \
  --id $TREASURY_CONTRACT \
  --source $SIGNER \
  --network $NETWORK \
  -- propose_settlement \
  --signer $SIGNER \
  --merchant_address $MERCHANT \
  --amount 10000000
```

Returns the new settlement ID (`u64`).

### approve_settlement

```sh
stellar contract invoke \
  --id $TREASURY_CONTRACT \
  --source $SIGNER2 \
  --network $NETWORK \
  -- approve_settlement \
  --signer $SIGNER2 \
  --settlement_id 0
```

### execute_settlement

```sh
stellar contract invoke \
  --id $TREASURY_CONTRACT \
  --source $SIGNER \
  --network $NETWORK \
  -- execute_settlement \
  --signer $SIGNER \
  --settlement_id 0 \
  --token_contract $TOKEN
```

---

## Revoking a settlement approval (#577)

A signer who has approved a `Pending` settlement can withdraw that approval with `revoke_approval(signer, settlement_id)` any time before the settlement is executed. The signer's weight is subtracted from the settlement's `approval_weight`; if that drops the total below the threshold, `execute_settlement` fails with `ThresholdNotMet` again until enough approvals are re-collected. The call fails with `ApprovalNotFound` if `signer` has not approved, and with `AlreadyExecuted` once the settlement is no longer `Pending`. Each revocation emits `settlement_approval_revoked` so other signers and indexers are informed.

The weight subtracted is the signer's *current* weight (the counterpart of `record_approval`, which adds the weight in force at approval time), saturating at zero. If a signer's weight was changed with `set_signer` after they approved, re-check `approval_weight` on the returned `Settlement`.

## Removing an allowed token (#567)

`remove_allowed_token` refuses to remove a token that is on the allowlist while any settlement is still `Pending`, failing with `TokenHasPendingSettlements`. A settlement does not record which token it will be paid in (the token is passed to `execute_settlement`), so every `Pending` settlement is treated as potentially depending on every allowlisted token. Removing a token that is not on the allowlist is unaffected.

Recommended order of operations for operators retiring a token:

1. Stop proposing new settlements that will be paid in that token.
2. Resolve every pending settlement: execute it, `cancel_settlement` it, or let it be expired (`expire_settlement`). Use `get_pending_settlements` / `get_pending_metrics` to confirm none remain.
3. Call `remove_allowed_token`.

## Multi-token deposit accounting (#448)

Deposit balances are stored under `DataKey::Balance(holder, token_contract)` in
`crates/multisig/src/lib.rs` — every entry is keyed by *both* the depositor/withdrawer address
and the token contract, so balances for concurrently-allowlisted tokens are segregated and never
mix. `deposit`, `batch_deposit`, `withdraw`, and `get_balance` all read/write this per-(holder,
token) bucket. Note `execute_settlement`/`partially_execute_settlement` don't consult
`DataKey::Balance` at all — they pay merchants directly out of the treasury's on-chain token
balance via `token::Client::transfer`, so the deposit ledger and the settlement flow are
independent accounting paths by design.

---

## Settlement Hold Reasons

`SettlementHoldReason` (defined in `crates/multisig/src/lib.rs`) is attached to a settlement via `hold_settlement` and cleared via `release_hold`. It records why a settlement was paused so operators and auditors can see which off-chain process is responsible for lifting the hold.

| Variant | Used when | Set by (off-chain process) |
|---------|-----------|-----------------------------|
| `None` | Settlement is not on hold (default state). | N/A |
| `ComplianceReview` | A settlement is flagged for manual compliance review before funds can move. | Compliance/AML review workflow |
| `FraudCheck` | Suspicious activity is detected on the settlement or associated merchant. | Fraud detection / risk system |
| `KycPending` | The merchant or counterparty has not completed KYC verification. | KYC/identity verification process |
| `AdminHold` | An operator manually pauses a settlement for a reason not covered above. | Manual admin action |

---

## Admin rotation

Treasury admin handover uses a two-step, expiring handover (`PendingAdmin`, #741)
implemented in `contracts/treasury/src/admin.rs`:

- `transfer_admin(admin, new_admin)` — the current admin nominates a successor. The
  nomination is stored as `PendingAdmin` with an expiry; it does not take effect
  immediately.
- `accept_admin(new_admin)` — the nominated address accepts the handover before the
  expiry, at which point it becomes the admin.
- `cancel_transfer_admin(admin)` — the current admin cancels a pending nomination.

If the pending nomination expires before it is accepted, the handover lapses and the
current admin remains in place. This two-step flow prevents an admin from being
locked out by a mistyped or compromised successor address.

## Emergency force-cancel

`force_cancel_settlement` (see #457) is an emergency-only admin override for a settlement that is permanently stuck in `Pending` or `OnHold` and unreachable through the normal `cancel_settlement`/dispute-resolution paths — for example when the signer weight required to reach quorum has become unavailable. Unlike `cancel_settlement`, it requires only `admin` auth rather than signer quorum, which is exactly why it must be used sparingly and only as a last resort: confirm normal recovery paths are genuinely unavailable before calling it. It force-cancels one specifically identified settlement by ID only — it never touches signer weights, thresholds, or other settlements. Every call emits a distinct `settlement_force_cancelled` event (separate from `settlement_cancelled`) carrying the invoking admin's address for audit purposes. If an admin-action timelock lands in this repo, this entrypoint should be gated behind it.

| Legacy entrypoint | Status | Replacement |
| --- | --- | --- |
| `update_threshold` | Deprecated; still emits `threshold_updated` and `update_threshold_deprecated` | `propose_signer_change(UpdateThreshold(..))`, then `execute_signer_change` after the delay |

`get_allowed_tokens_page(start, limit)` returns the insertion-ordered allowlist,
capped at 20 items. Zero limit, empty lists and past-end offsets return an empty
vector. Saturating addition handles large offsets safely. Removal preserves the
relative ordering of remaining tokens.

### Paginated disputes

`get_disputes_by_settlement_page(settlement_id, start, limit)` returns at most
50 records in insertion/ID order. Start is a zero-based offset; zero limit,
unknown settlement or a past-end start returns an empty vector. Saturating bounds
handle very large input values. `get_disputes_by_settlement` is the legacy full
vector reader retained for compatibility.

### Pending signer-change pagination

Already available: `list_pending_signer_changes(start_after, limit)` uses an
exclusive proposal-ID cursor (pass 0 initially), returns only Pending proposals
in ascending ID order, and caps the output at 50. Use the last returned ID as the
next cursor. Executed/cancelled proposals are omitted; zero limit returns an empty
page. It scans historical IDs to find pending proposals, so the cap bounds the
returned page rather than the total historical scan cost. This change confirms
the existing ABI and deliberately preserves its cursor semantics.
