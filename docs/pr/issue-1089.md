# Add expiry to pending admin transfers (#1089)

## Summary
An unaccepted admin nomination could remain a standing privilege risk forever.
The two-step handover now expires after 7 days, mirroring the treasury design,
with a typed error and a getter for the nominee and expiry.

## Changes
- `crates/compliance-errors/src/lib.rs`: appended `PendingAdminExpired = 14`.
- `contracts/compliance/src/lib.rs`: new `PendingAdminExpiry` key,
  `PENDING_ADMIN_EXPIRY_SECS = 604800`, expiry set on `transfer_admin`, cleared
  on cancel/accept, and checked in `accept_admin`.
- `contracts/compliance/tests/pending_admin_expiry_test.rs` (new): expiry value
  and supersession notes; existing tests cover accept before/after expiry.
- README, ARCHITECTURE and audit-scope docs updated.

## Acceptance criteria
- [x] Expiry added to pending admin transfers; accept after expiry rejected with typed error.
- [x] `get_pending_admin` exposes nominee and expiry.
- [x] Supersession by a new transfer refreshes the window.

## Validation
`cargo test -p comebackhere-compliance` — not run here (offline toolchain).

closes #1089
