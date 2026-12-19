//! Integer-string amounts in the asset's smallest unit (#431).
//!
//! Amounts are base-10 strings matching `/^[0-9]+$/` (`docs/receipt-format.md`),
//! never floats. Values are held as `u128` with checked arithmetic.

use crate::TollwayError;

/// Error code for a rejected amount, matching the TypeScript `invalid-amount`.
pub const INVALID_AMOUNT: &str = "invalid-amount";

/// CAIP-2 network identifiers for Tollware.
///
/// These are shared across all SDK languages and match the canonical form
/// specified in [CAIP-2](https://github.com/stellar/CAIPs/blob/master/CAIP-2/).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Network {
    /// Stellar testnet
    Testnet,
    /// Stellar mainnet (public)
    Mainnet,
}

impl Network {
    /// The CAIP-2 name for this network, e.g. `stellar:testnet`.
    pub fn caip2(self) -> &'static str {
        match self {
            Self::Testnet => "stellar:testnet",
            Self::Mainnet => "stellar:pubnet",
        }
    }

    /// Try to parse a CAIP-2 network string.
    ///
    /// Returns `None` for unrecognized network identifiers.
    pub fn try_from_caip2(caip2: &str) -> Option<Self> {
        match caip2 {
            "stellar:testnet" => Some(Self::Testnet),
            "stellar:pubnet" => Some(Self::Mainnet),
            _ => None,
        }
    }

    /// Whether this network is the testnet.
    pub fn is_testnet(self) -> bool {
        matches!(self, Self::Testnet)
    }

    /// Whether this network is the mainnet.
    pub fn is_mainnet(self) -> bool {
        matches!(self, Self::Mainnet)
    }
}

/// Error code for a rejected network, matching the TypeScript `invalid-network`.
pub const INVALID_NETWORK: &str = "invalid-network";

/// Parses a CAIP-2 network identifier string.
///
/// Returns `None` for unrecognized or malformed identifiers.
pub fn parse_network(caip2: &str) -> Result<Network, TollwayError> {
    Network::try_from_caip2(caip2)
        .ok_or_else(|| TollwayError::new(INVALID_NETWORK, format!("unknown CAIP-2 network: {caip2}")))
}

/// Formats a CAIP-2 network identifier into its string representation.
pub fn format_network(network: Network) -> String {
    network.caip2().to_string()
}

/// An asset code on Stellar, matching [SEP-24](https://github.com/stellar/stellar-protocol/blob/master/sep-0024.md).
///
/// Asset codes are 4-12 character alphabetic strings (or the native Stellar
/// lumen code `XLM`). Values are held as strings for transparency.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetCode(pub String);

impl AssetCode {
    /// Try to parse a Stellar asset code from a string.
    ///
    /// Returns `None` for invalid asset codes (wrong length, non-alphabetic,
    /// or the reserved `XLM` code used without the proper prefix).
    pub fn try_from_str(code: &str) -> Option<Self> {
        let inner = code.trim();
        // XLM is the native lumen code
        if inner == "XLM" || inner == "xlm" {
            return Some(Self("XLM".to_string()));
        }
        // Asset codes must be 4-12 alphabetic characters
        if inner.len() >= 4 && inner.len() <= 12 && inner.chars().all(|c| c.is_alphabetic()) {
            return Some(Self(inner.to_string()));
        }
        None
    }

    /// Get the inner asset code string.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for AssetCode {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

/// Error code for a rejected asset code, matching the TypeScript `invalid-asset`.
pub const INVALID_ASSET: &str = "invalid-asset";

/// Try to parse an asset code from a string.
///
/// Returns `None` for invalid asset codes.
pub fn parse_asset(code: &str) -> Option<AssetCode> {
    AssetCode::try_from_str(code)
}

/// Format an asset code into its string representation.
pub fn format_asset(asset: &AssetCode) -> String {
    asset.as_ref().to_string()
}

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
    a.checked_sub(b).ok_or_else(|| TollwayError::new(INVALID_AMOUNT, "amount subtraction underflows"))
}

/// Checked multiplication of an amount by a factor, or `invalid-amount` on overflow.
pub fn checked_mul(a: u128, b: u128) -> Result<u128, TollwayError> {
    a.checked_mul(b).ok_or_else(|| TollwayError::new(INVALID_AMOUNT, "amount multiplication overflows"))
}
