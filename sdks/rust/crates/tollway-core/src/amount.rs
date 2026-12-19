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
    let parsed = value
        .parse::<u128>()
        .map_err(|_| TollwayError::new(INVALID_AMOUNT, format!("{value:?} overflows u128")))?;
    let canonical = parsed.to_string();
    if canonical != value {
        return Err(TollwayError::new(
            INVALID_AMOUNT,
            format!("{value:?} is not a canonical integer string"),
        ));
    }
    Ok(parsed)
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
