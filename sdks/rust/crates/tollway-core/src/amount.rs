//! Integer-string amounts in the asset's smallest unit (#431).
//!
//! Amounts are base-10 strings matching `/^[0-9]+$/` (`docs/receipt-format.md`),
//! never floats. Values are held as `u128` with checked arithmetic.

use crate::TollwayError;

/// Error code for a rejected amount, matching the TypeScript `invalid-amount`.
pub const INVALID_AMOUNT: &str = "invalid-amount";

/// Parses an amount string. Rejects signs, whitespace, exponents, decimals,
/// empty strings and values above `u128::MAX` with `invalid-amount`.
pub fn parse_amount(value: &str) -> Result<u128, TollwayError> {
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err(TollwayError::new(
            INVALID_AMOUNT,
            format!("{value:?} is not a non-negative integer string"),
        ));
    }
    value
        .parse::<u128>()
        .map_err(|_| TollwayError::new(INVALID_AMOUNT, format!("{value:?} overflows u128")))
}

/// Formats an amount so that `parse_amount(&format_amount(n)) == Ok(n)`.
pub fn format_amount(value: u128) -> String {
    value.to_string()
}

/// Checked addition of two amounts, or `invalid-amount` on overflow.
pub fn checked_add(a: u128, b: u128) -> Result<u128, TollwayError> {
    a.checked_add(b)
        .ok_or_else(|| TollwayError::new(INVALID_AMOUNT, "amount addition overflows"))
}

/// Checked subtraction of two amounts, or `invalid-amount` on underflow.
pub fn checked_sub(a: u128, b: u128) -> Result<u128, TollwayError> {
    a.checked_sub(b)
        .ok_or_else(|| TollwayError::new(INVALID_AMOUNT, "amount subtraction underflows"))
}

/// Checked multiplication of an amount by a factor, or `invalid-amount` on overflow.
pub fn checked_mul(a: u128, b: u128) -> Result<u128, TollwayError> {
    a.checked_mul(b)
        .ok_or_else(|| TollwayError::new(INVALID_AMOUNT, "amount multiplication overflows"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amount_round_trips_through_parse_and_format() {
        for value in [0_u128, 1, 10_000_000, u128::MAX] {
            let parsed = parse_amount(&format_amount(value)).expect("formatted amount must parse");
            assert_eq!(parsed, value);
        }
    }

    #[test]
    fn rejects_non_integer_amounts() {
        for value in ["", "-1", "+1", "1.0", "1e6", " 1", "1 ", "abc"] {
            let error = parse_amount(value).expect_err("value must be rejected");
            assert_eq!(error.code(), INVALID_AMOUNT);
        }
    }

    #[test]
    fn checked_arithmetic_reports_overflow_and_underflow() {
        assert_eq!(checked_add(1, 2).expect("addition fits"), 3);
        assert_eq!(checked_sub(3, 2).expect("subtraction fits"), 1);
        assert_eq!(checked_mul(2, 3).expect("multiplication fits"), 6);
        assert_eq!(
            checked_add(u128::MAX, 1)
                .expect_err("addition overflows")
                .code(),
            INVALID_AMOUNT
        );
        assert_eq!(
            checked_sub(0, 1)
                .expect_err("subtraction underflows")
                .code(),
            INVALID_AMOUNT
        );
        assert_eq!(
            checked_mul(u128::MAX, 2)
                .expect_err("multiplication overflows")
                .code(),
            INVALID_AMOUNT
        );
    }
}
