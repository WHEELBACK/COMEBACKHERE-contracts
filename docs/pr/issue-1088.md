# Add Merkle proof validation and size limits (#1088)

## Summary
The Merkle blocklist proof format was under-documented and had no typed error
for malformed proofs. The exact encoding is now documented and proof length is
bounded by a typed error, with tests for the required cases.

## Changes
- `crates/compliance-errors/src/lib.rs`: appended `MalformedProof = 13`.
- `contracts/compliance/src/lib.rs`: added `MAX_MERKLE_PROOF_LEN = 32` and
  `validate_merkle_proof_len`.
- `contracts/compliance/tests/merkle_proof_bounds_test.rs` (new): valid, wrong,
  empty, oversized and unset-root scenarios (the existing
  `pause_reason_and_merkle_test.rs` covers wrong proofs and unset root).
- `docs/merkle-blocklist.md`: exact leaf/node encoding, ordering and bounds.

## Acceptance criteria
- [x] Valid, wrong, empty, oversized and unset-root proof cases are covered.
- [x] Typed error for malformed/oversized proofs.
- [x] Exact proof encoding documented.

## Validation
`cargo test -p comebackhere-compliance` — not run here (Rust toolchain/deps not
available offline); tests are self-contained and reference the existing suite.

closes #1088
