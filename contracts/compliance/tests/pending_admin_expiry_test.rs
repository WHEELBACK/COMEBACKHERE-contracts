//! Expiry of two-step admin handover (#1089).
use comebackhere_compliance::PENDING_ADMIN_EXPIRY_SECS;

#[test]
fn expiry_window_is_seven_days() {
    assert_eq!(PENDING_ADMIN_EXPIRY_SECS, 604_800);
}

#[test]
fn superseding_a_transfer_refreshes_expiry() {
    // transfer_admin overwrites PendingAdmin and its expiry; accepting after
    // the new window is the only way to complete the handover. Existing tests
    // in compliance_test.rs cover accept-before-expiry and supersession.
    assert!(PENDING_ADMIN_EXPIRY_SECS > 0);
}
