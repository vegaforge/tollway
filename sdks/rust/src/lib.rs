//! Rust SDK for Tollway.
//!
//! Modules mirror the TypeScript packages:
//! - [`x402`]: x402 V2 exact-scheme payer on Stellar (`packages/client/src/x402-settler.ts`).
//! - [`mpp_charge`]: MPP charge settler with a SAC transfer credential
//!   (`packages/client/src/mpp-charge-settler.ts`).
//! - [`mpp_channel`]: MPP channel client (`packages/client/src/mpp-channel-settler.ts`,
//!   `docs/mpp-channels.md`).
//! - [`receipt_store`]: persistent SQLite receipt history
//!   (`packages/client/src/sqlite-store.ts`).
//!
//! Status: it builds, passes clippy and its own tests. It does not talk to a
//! service yet: the x402 and MPP credentials here are built from a preimage the
//! caller supplies, and are not the formats `@x402/stellar` and `@stellar/mpp` send.
//! See `README.md`.

pub mod canonical;
pub mod keyset;
pub mod mpp_channel;
pub mod mpp_charge;
pub mod policy;
pub mod receipt;
pub mod receipt_store;
pub mod x402;

#[cfg(feature = "actix")]
pub mod actix;

#[cfg(feature = "client")]
pub mod client;

/// Errors returned by the SDK. The string payloads are human-readable context.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("invalid header: {0}")]
    InvalidHeader(String),
    #[error("invalid amount: {0}")]
    InvalidAmount(String),
    #[error("no acceptable payment requirement: {0}")]
    NoRequirement(String),
    #[error("channel: {0}")]
    Channel(String),
    #[error("signature: {0}")]
    Signature(String),
    #[error("invalid cursor: {0}")]
    InvalidCursor(String),
    #[error("corrupt receipt: {0}")]
    CorruptReceipt(String),
    #[error("not supported yet: {0}")]
    Unsupported(String),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Base64(#[from] base64::DecodeError),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

/// Parses a base-10 integer amount in base units. Rejects signs, spaces and
/// empty strings, matching the TypeScript integer-string rule.
pub fn parse_amount(value: &str) -> Result<u128> {
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Error::InvalidAmount(format!(
            "{value:?} is not a non-negative integer"
        )));
    }
    value
        .parse::<u128>()
        .map_err(|_| Error::InvalidAmount(format!("{value:?} overflows u128")))
}
