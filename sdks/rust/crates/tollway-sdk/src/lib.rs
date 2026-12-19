#![forbid(unsafe_code)]

//! Rust SDK for Tollway.
//!
//! Modules mirror the TypeScript packages:
//! - [`x402`]: x402 V2 exact-scheme payer on Stellar (`packages/client/src/x402-settler.ts`).
//! - [`mpp_charge`]: MPP charge settler with a SAC transfer credential
//!   (`packages/client/src/mpp-charge-settler.ts`).
//! - [`mpp_channel`]: MPP channel client (`packages/client/src/mpp-channel-settler.ts`,
//!   `docs/mpp-channels.md`).
//! - [`challenge`]: 402 challenge decoding, offer checks and model choice
//!   (`packages/client/src/challenge.ts`, `offer-checks.ts`, `router.ts`, #438).
//! - [`policy_load`]: policy file load, migration and strict validation
//!   (`packages/core/src/policy-schema.ts`, `policy-loader.ts`, #435). Partial: see the module docs.
//! - [`receipt_store`]: persistent SQLite receipt history
//!   (`packages/client/src/sqlite-store.ts`).
//! - [`cache`]: settlement cache and owned in-flight locks
//!   (`packages/server/src/cache.ts`).
//! - [`channel_store`]: durable channel state with compare-and-set
//!   (`packages/server/src/channel-store.ts`).
//! - [`stores`]: Redis and Postgres backends for the cache locks and channels.
//! - [`facilitator`]: `/verify`, `/settle`, `/supported` with failover
//!   (`packages/server/src/facilitator.ts`).
//! - [`gate`]: framework-agnostic paywall gate (`packages/server/src/gate.ts`).
//! - [`gate_errors`]: gate rejection codes and statuses (`docs/gate-errors.md`).
//! - [`reservation`]: budget reservations: hold, commit, release
//!   (`packages/client/src/index.ts` held/commitHeld/releaseHeld).
//! - [`route_table`]: paid routes in one validated map
//!   (`packages/server/src/route-table.ts`, #445).
//! - [`reconcile`]: receipts against Stellar settlements
//!   (`packages/reconcile/src/*`, #447).
//! - [`telemetry`]: OpenTelemetry span and metric names (`packages/observability/`, #448).
//! - [`tower_gate`]: tower/axum gate layer (`crates/tollway-sdk/src/tower_gate.rs`, #450).
//!
//! Status: it builds, passes clippy and its own tests. It does not talk to a
//! service yet: the x402 and MPP credentials here are built from a preimage the
//! caller supplies, and are not the formats `@x402/stellar` and `@stellar/mpp` send.
//! See `README.md`.

use base64::Engine as _;

pub mod cache;
pub mod canonical;
pub mod challenge;
pub mod channel_store;
pub mod facilitator;
pub mod gate;
pub mod gate_errors;
pub mod keyset;
pub mod mpp_channel;
pub mod mpp_charge;
pub mod policy;
pub mod policy_load;
pub mod receipt;
pub mod receipt_store;
pub mod reconcile;
pub mod reservation;
pub mod route_table;
pub mod stores;
pub mod telemetry;
pub mod tower_gate;
#[cfg(feature = "tower")]
pub mod tower_layer;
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
    #[error("policy-blocked: {0}")]
    PolicyBlocked(String),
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
    #[error("gate: {0}")]
    Gate(String),
    #[error("facilitator: {0}")]
    Facilitator(String),
    #[error("reservation: {0}")]
    Reservation(String),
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

/// Encodes a value as URL-safe base64 (without padding), matching
/// `bytesToBase64Url` in `packages/core/src/encoding.ts`.
pub fn to_base64url(value: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(value)
}

/// Decodes a URL-safe base64 value (without padding), matching
/// `base64UrlToBytes` in `packages/core/src/encoding.ts`. Rejects the standard
/// base64 alphabet and padding, as the TypeScript helper does not emit them.
pub fn from_base64url(s: &str) -> Result<Vec<u8>> {
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(s)?)
}

#[cfg(test)]
mod base64url_tests {
    use super::*;

    #[test]
    fn round_trips_arbitrary_bytes() {
        for bytes in [
            Vec::new(),
            b"hello".to_vec(),
            vec![0x00, 0xff, 0xfe, 0x10],
            vec![0xfb, 0xff, 0xbf],
        ] {
            let encoded = to_base64url(&bytes);
            let decoded = from_base64url(&encoded).expect("encoded value must decode");
            assert_eq!(decoded, bytes);
        }
    }

    #[test]
    fn matches_the_typescript_encoding() {
        assert_eq!(to_base64url(b"hello"), "aGVsbG8");
        assert_eq!(to_base64url(&[0xfb, 0xff, 0xbf]), "-_-_");
    }

    #[test]
    fn rejects_standard_alphabet_and_padding() {
        assert!(from_base64url("aGVsbG8=").is_err());
        assert!(from_base64url("+/8").is_err());
    }
}
