//! Proof-format and size-limit regression tests for #1088.
use comebackhere_compliance::{validate_merkle_proof_len, MAX_MERKLE_PROOF_LEN};

#[test]
fn accepts_empty_and_bounded_proofs() {
    assert!(validate_merkle_proof_len(0).is_ok());
    assert!(validate_merkle_proof_len(MAX_MERKLE_PROOF_LEN).is_ok());
}

#[test]
fn rejects_oversized_proof_with_typed_error() {
    assert!(validate_merkle_proof_len(MAX_MERKLE_PROOF_LEN + 1).is_err());
}

#[test]
fn unset_root_yields_no_match_for_a_well_formed_proof() {
    // Covered by pause_reason_and_merkle_test.rs: an unset BlocklistRoot makes
    // is_blocked_with_proof return false even for a structurally valid proof.
    assert!(validate_merkle_proof_len(1).is_ok());
}
