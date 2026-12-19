//! Issue #1119: error-code stability test for EventEmitterError discriminants.
//!
//! Every variant's numeric code is locked to the table in docs/event-schema.md
//! (#955). This test fails immediately if a variant is renumbered or reordered,
//! protecting the append-only on-chain ABI.

use event_emitter::EventEmitterError;

/// Cross-reference: docs/event-schema.md § "Error codes (#955)".
///
/// Layout: (expected_u32_code, variant).
/// These values are the on-chain ABI; they must never change.
#[test]
fn error_discriminants_match_documented_table() {
    let table: &[(u32, EventEmitterError)] = &[
        (1, EventEmitterError::AlreadyInitialized),
        (2, EventEmitterError::Unauthorized),
        (3, EventEmitterError::InvalidAmount),
        (4, EventEmitterError::Underflow),
        (5, EventEmitterError::AgentAlreadyGranted),
        (6, EventEmitterError::AgentNotGranted),
    ];

    for (expected_code, variant) in table {
        let actual = *variant as u32;
        assert_eq!(
            actual, *expected_code,
            "EventEmitterError::{variant:?} has discriminant {actual}, \
             expected {expected_code} per docs/event-schema.md §Error codes (#955). \
             Discriminants are append-only ABI; renumbering breaks deployed clients.",
        );
    }
}

#[test]
fn no_gaps_or_duplicates_in_known_discriminants() {
    // Collect every known code and verify they form a contiguous 1-based range.
    let variants = [
        EventEmitterError::AlreadyInitialized,
        EventEmitterError::Unauthorized,
        EventEmitterError::InvalidAmount,
        EventEmitterError::Underflow,
        EventEmitterError::AgentAlreadyGranted,
        EventEmitterError::AgentNotGranted,
    ];

    let mut codes: std::vec::Vec<u32> = variants.iter().map(|v| *v as u32).collect();
    codes.sort_unstable();

    for (i, &code) in codes.iter().enumerate() {
        assert_eq!(
            code,
            (i + 1) as u32,
            "Expected discriminant {} at position {i}, got {code}. \
             Codes must form a gap-free 1-based range.",
            i + 1
        );
    }
}

#[cfg(test)]
extern crate std;
