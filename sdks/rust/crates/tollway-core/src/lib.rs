#![forbid(unsafe_code)]

//! Core foundation crate for the Tollway Rust SDK.
//!
//! Layout and public API conventions are recorded in
//! `docs/adr/ADR-2026-12-18-rust-sdk.md`. Feature modules (wire codecs,
//! receipts, policy engine, router) land in follow-up issues against the
//! shared conformance vectors in `spec/vectors/`.

pub mod amount;
pub mod asset;
pub mod encoding;
pub mod network;
pub mod types;

use std::error::Error as StdError;

use thiserror::Error;

/// Crate version matching the workspace manifest.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Stable machine-readable error codes shared across Tollway SDKs.
pub const ERROR_CODES: &[&str] = &[
    "not-implemented",
    "no-viable-model",
    "invalid-receipt",
    "invalid-signing-key",
    "signer-failed",
    "body-too-large",
    "invalid-amount",
    "invalid-quote",
    "invalid-discovery",
    "invalid-policy",
    "canonicalization-failed",
    "invalid-signature-encoding",
    "invalid-key-set",
    "key-set-unavailable",
    "budget-exceeded",
    "payment-failed",
    "outcome-unknown",
    "facilitator-unsupported",
    "facilitator-unavailable",
    "facilitator-invalid-response",
    "policy-blocked",
    "offer-rejected",
    "receipt-verification-failed",
    "receipt-offer-mismatch",
    "offer-network-mismatch",
    "channel-not-found",
    "channel-not-open",
    "channel-already-closed",
    "commitment-conflict",
    "policy-reservation",
    "channel-pool-exhausted",
    "invalid-store-config",
    "corrupt-channel-record",
    "commitment-exceeds-deposit",
    "settlement-mismatch",
    "recovery-not-effective",
    "counterparty-quarantined",
    "channel-open-failed",
    "invalid-metrics-query",
    "invalid-metric",
    "metrics-query-too-large",
    "invalid-receipt-query",
    "invalid-cursor",
    "corrupt-receipt",
    "receipt-conflict",
    "approval-timeout",
    "approval-denied",
    "receipt-log-conflict",
    "corrupt-receipt-log",
];

/// Typed error with a stable code.
#[derive(Debug, Error)]
#[error("{code}: {message}")]
pub struct TollwayError {
    /// Machine-readable error code matching `spec/errors.json`.
    pub code: &'static str,
    /// Human-readable diagnostic message.
    pub message: String,
    /// Optional underlying cause.
    #[source]
    pub cause: Option<Box<dyn StdError + Send + Sync>>,
}

impl TollwayError {
    /// Construct a coded error with a human-readable message.
    #[must_use]
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            cause: None,
        }
    }

    /// Construct a coded error with a cause.
    #[must_use]
    pub fn with_cause(
        code: &'static str,
        message: impl Into<String>,
        cause: impl StdError + Send + Sync + 'static,
    ) -> Self {
        Self {
            code,
            message: message.into(),
            cause: Some(Box::new(cause)),
        }
    }
}

impl PartialEq for TollwayError {
    fn eq(&self, other: &Self) -> bool {
        self.code == other.code && self.message == other.message
    }
}

impl Eq for TollwayError {}

impl Clone for TollwayError {
    fn clone(&self) -> Self {
        Self {
            code: self.code,
            message: self.message.clone(),
            cause: self.cause.as_ref().map(|e| Box::<dyn StdError + Send + Sync>::from(e.to_string())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asset::parse_asset;
    use crate::encoding::{base64_to_bytes, base64url_to_bytes, bytes_to_base64, bytes_to_base64url};
    use crate::network::{caip2_to_network, network_passphrase, network_to_caip2};
    use crate::types::StellarNetwork;

    #[test]
    fn exposes_crate_version() {
        assert!(!VERSION.is_empty());
        assert_eq!(VERSION, "0.1.0");
    }

    #[test]
    fn loads_shared_conformance_vector() {
        let offers = tollway_test_support::load_vector("offers.json")
            .expect("offers.json conformance vector must load");
        assert_eq!(offers["schemaVersion"], 1);
        assert!(
            offers["vectors"]
                .as_array()
                .is_some_and(|items| !items.is_empty()),
            "offers.json should contain at least one vector"
        );
    }

    #[test]
    fn error_codes_match_spec() {
        let value = tollway_test_support::load_vector("../errors.json")
            .or_else(|_| {
                let root = tollway_test_support::repo_root().expect("repo root");
                let path = root.join("spec/errors.json");
                let text = std::fs::read_to_string(path).expect("read spec/errors.json");
                serde_json::from_str(&text).map_err(|e| e.to_string())
            })
            .expect("load errors spec");
        let codes = value["codes"].as_array().expect("codes array");
        let spec_codes: Vec<&str> = codes.iter().map(|v| v.as_str().expect("string")).collect();
        assert_eq!(spec_codes, ERROR_CODES);
    }

    #[test]
    fn amount_parse_round_trip_property() {
        // deterministic property-style cases
        let mut n: u128 = 0;
        for i in 0..500u128 {
            n = n.saturating_add(i * 97 + 1);
            let s = n.to_string();
            let parsed = crate::amount::parse_amount(&s).expect("valid amount");
            assert_eq!(crate::amount::format_amount(parsed), s);
        }
        for bad in ["", " 1", "1 ", "+1", "-1", "1.0", "1e3", "00", "01"] {
            let err = crate::amount::parse_amount(bad).expect_err("invalid amount");
            assert_eq!(err.code, "invalid-amount");
            assert!(err.cause.is_none() || err.cause.is_some());
        }
    }

    #[test]
    fn caip2_parse_format_and_passphrase() {
        assert_eq!(network_to_caip2(StellarNetwork::Testnet), "stellar:testnet");
        assert_eq!(network_to_caip2(StellarNetwork::Mainnet), "stellar:pubnet");
        assert_eq!(caip2_to_network("stellar:testnet").unwrap(), StellarNetwork::Testnet);
        assert_eq!(caip2_to_network("stellar:pubnet").unwrap(), StellarNetwork::Mainnet);
        assert_eq!(network_passphrase(StellarNetwork::Testnet), "Test SDF Network ; September 2015");
        assert_eq!(network_passphrase(StellarNetwork::Mainnet), "Public Global Stellar Network ; September 2015");
        let err = caip2_to_network("stellar:unknown").unwrap_err();
        assert_eq!(err.code, "offer-network-mismatch");
    }

    #[test]
    fn asset_parse_and_round_trip_property() {
        let valid = [
            "native",
            "CBIELTK6YBZJU5UP2WWQEUCYKLPU6AUNZ2BQ4WWFEIE3USCIHMXQDAMA",
            "USDC:GA5ZSEJYB37JRC5AVCIA5MOP4RHTM335X2KGX3IHOJAPP5RE34K4KZVN",
        ];
        for a in valid {
            let parsed = parse_asset(a).expect("valid asset");
            assert_eq!(parsed, a);
            let parsed2 = parse_asset(&parsed).expect("round trip");
            assert_eq!(parsed2, parsed);
        }
        for bad in ["", "NOPE", "USDC:not-an-issuer", "bad:GA5ZSEJYB37JRC5AVCIA5MOP4RHTM335X2KGX3IHOJAPP5RE34K4KZVN"] {
            assert!(parse_asset(bad).is_err());
        }
    }

    #[test]
    fn base64_helpers_strict_alphabet() {
        let raw = b"hello";
        let b64 = bytes_to_base64(raw);
        assert_eq!(b64, "aGVsbG8=");
        assert_eq!(base64_to_bytes(&b64).unwrap(), raw);
        assert!(base64_to_bytes("aGVsbG8-").is_err());

        let b64u = bytes_to_base64url(raw);
        assert_eq!(b64u, "aGVsbG8");
        assert_eq!(base64url_to_bytes(&b64u).unwrap(), raw);
        assert!(base64url_to_bytes("aGVsbG8+").is_err());
    }
}
