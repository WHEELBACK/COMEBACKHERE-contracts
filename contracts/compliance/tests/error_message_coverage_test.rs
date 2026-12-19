// Exhaustive coverage for `compliance_error_message`.
//
// `ContractError` is an alias of `ComplianceError`, so one enum covers both names.
// The `match` below has no wildcard arm: adding a variant to `ComplianceError`
// fails compilation here until it is listed, and the assertions then require
// the new variant to map to a non-empty message.

use compliance::{compliance_error_message, ComplianceError, ContractError};

/// Lists every variant explicitly. No `_` arm, so a new variant is a compile error.
fn all_variants() -> [ComplianceError; 12] {
    fn _exhaustive(e: ComplianceError) {
        match e {
            ComplianceError::AlreadyInitialized
            | ComplianceError::Unauthorized
            | ComplianceError::ContractPaused
            | ComplianceError::BatchTooLarge
            | ComplianceError::AddressIndexFull
            | ComplianceError::BulkOperationCooldown
            | ComplianceError::UnexpectedSchemaVersion
            | ComplianceError::OperatorCannotClearAdminBlock
            | ComplianceError::OperatorSetFull
            | ComplianceError::InvalidJurisdictionCode
            | ComplianceError::NoPendingAdmin
            | ComplianceError::InvalidTierLimit => {}
        }
    }
    [
        ComplianceError::AlreadyInitialized,
        ComplianceError::Unauthorized,
        ComplianceError::ContractPaused,
        ComplianceError::BatchTooLarge,
        ComplianceError::AddressIndexFull,
        ComplianceError::BulkOperationCooldown,
        ComplianceError::UnexpectedSchemaVersion,
        ComplianceError::OperatorCannotClearAdminBlock,
        ComplianceError::OperatorSetFull,
        ComplianceError::InvalidJurisdictionCode,
        ComplianceError::NoPendingAdmin,
        ComplianceError::InvalidTierLimit,
    ]
}

#[test]
fn every_variant_has_a_non_empty_message() {
    for err in all_variants() {
        assert!(
            !compliance_error_message(err).is_empty(),
            "{err:?} maps to an empty message"
        );
    }
}

#[test]
fn messages_are_unique_per_variant() {
    let variants = all_variants();
    for (i, a) in variants.iter().enumerate() {
        for b in &variants[i + 1..] {
            assert_ne!(
                compliance_error_message(*a),
                compliance_error_message(*b),
                "{a:?} and {b:?} share a message"
            );
        }
    }
}

#[test]
fn contract_error_alias_maps_to_message() {
    assert_eq!(
        compliance_error_message(ContractError::BatchTooLarge),
        compliance_error_message(ComplianceError::BatchTooLarge)
    );
}
