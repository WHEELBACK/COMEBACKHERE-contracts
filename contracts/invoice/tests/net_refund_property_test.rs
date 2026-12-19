//! Property tests for `calculate_net_refund` invariants (#1151).

use invoice::{calculate_net_refund_with_network_fee, InvoiceError, MAX_REFUND_FEE_BPS};
use proptest::prelude::*;

proptest! {
    #[test]
    fn net_is_non_negative_and_equals_gross_minus_fees(
        gross in 0i128..=1_000_000_000_000_000i128,
        fee_bps in 0u32..=10_000u32,
        fee_frac in 0u32..=10_000u32,
    ) {
        let network_fee = gross * fee_frac as i128 / 10_000;
        let r = calculate_net_refund_with_network_fee(gross, fee_bps, network_fee).unwrap();
        prop_assert!(r.net_amount >= 0);
        prop_assert_eq!(r.net_amount, (gross - r.processing_fee - r.network_fee).max(0));
        prop_assert_eq!(r.processing_fee, gross * fee_bps as i128 / 10_000);
    }

    #[test]
    fn out_of_range_inputs_return_typed_errors(
        gross in any::<i128>(),
        fee_bps in any::<u32>(),
        network_fee in any::<i128>(),
    ) {
        // Never panics: either a valid breakdown or a typed error.
        match calculate_net_refund_with_network_fee(gross, fee_bps, network_fee) {
            Ok(r) => prop_assert!(r.net_amount >= 0),
            Err(e) => prop_assert!(matches!(
                e,
                InvoiceError::InvalidAmount
                    | InvoiceError::RefundFeeTooHigh
                    | InvoiceError::ArithmeticOverflow
            )),
        }
    }
}

#[test]
fn fee_bps_above_max_is_rejected() {
    assert!(calculate_net_refund_with_network_fee(100, MAX_REFUND_FEE_BPS + 1, 0).is_err());
}
