# Dispute Resolver

A Soroban contract for opening, resolving, and cancelling disputes.

## Public functions

- `initialize(admin)` registers the contract administrator.
- `open_dispute(claimant, respondent, arbiter, amount, reason)` opens a dispute.
- `resolve_for_claimant(arbiter, id)` resolves an open dispute for the claimant.
- `resolve_for_respondent(arbiter, id)` resolves an open dispute for the respondent.
- `cancel_dispute(claimant, id)` cancels an open dispute.
- `get_dispute(id)` retrieves a dispute.
- `list_disputes(admin)` lists dispute IDs and is admin-only.

## States

`DisputeStatus` is monotonic:

- `Open`
- `Resolved`
- `Cancelled`

Resolved and cancelled disputes are terminal. Each action requires the documented caller's authorization.
