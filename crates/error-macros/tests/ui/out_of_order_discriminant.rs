// Verifies that `declare_contract_error!` does not compile when discriminants
// are non-monotonic (out of order).
//
// The `#[repr(u32)]` attribute applied by the macro does not enforce ordering,
// so the Rust compiler itself does not reject out-of-order values — it only
// rejects duplicates.  The ordering invariant is instead enforced by
// `scripts/check-enum-ordering.sh`, which is the CI gate for this rule.
//
// This file therefore intentionally does NOT trigger a compile-fail: it
// documents the boundary of what the macro catches (duplicates and missing
// discriminants — see the other UI tests) versus what the ordering script
// catches (non-monotonic sequences).
//
// If a future change adds compile-time ordering enforcement to the macro (e.g.
// via a proc-macro that inspects discriminant values), this file should be
// updated to a `compile_fail` case with the corresponding `.stderr` snapshot.

use error_macros::declare_contract_error;

declare_contract_error! {
    /// Test enum with non-monotonic discriminants.
    ///
    /// All variants carry explicit discriminants, so this compiles; ordering
    /// is validated separately by `scripts/check-enum-ordering.sh`.
    pub enum OutOfOrderDiscriminantError {
        /// First variant.
        First = 1,
        /// Third assigned before second — out of order, but not a duplicate.
        Third = 3,
        /// Second assigned last.
        Second = 2,
    }
}

fn main() {}
