#![forbid(unsafe_code)]
#![deny(missing_docs)]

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

use thiserror::Error;

/// Crate version matching the workspace manifest.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Stable machine-readable error codes shared across Tollway SDKs.
///
/// Mirrors `spec/errors.json` (`packages/core/src/errors.ts`).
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
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum TollwayError {
    /// A caller supplied an invalid input or invariant violation.
    #[error("{code}: {message}")]
    Coded {
        /// Machine-readable error code matching `spec/errors.json`.
        code: &'static str,
        /// Human-readable diagnostic message.
        message: String,
        /// Optional underlying cause.
        #[source]
        cause: Option<Box<TollwayError>>,
    },
}

impl TollwayError {
    /// Construct a coded error with a human-readable message.
    #[must_use]
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self::Coded {
            code,
            message: message.into(),
            cause: None,
        }
    }

    /// Construct a coded error with a cause.
    #[must_use]
    pub fn with_cause(code: &'static str, message: impl Into<String>, cause: TollwayError) -> Self {
        Self::Coded {
            code,
            message: message.into(),
            cause: Some(Box::new(cause)),
        }
    }

    /// The stable machine-readable error code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Coded { code, .. } => code,
        }
    }

    /// The human-readable diagnostic message.
    #[must_use]
    pub fn message(&self) -> &str {
        match self {
            Self::Coded { message, .. } => message,
        }
    }

    /// The underlying cause, when present.
    #[must_use]
    pub fn cause(&self) -> Option<&TollwayError> {
        match self {
            Self::Coded { cause, .. } => cause.as_deref(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exposes_crate_version() {
        assert!(!VERSION.is_empty());
        assert_eq!(VERSION, "0.1.0");
    }

    #[test]
    fn exposes_error_code_message_and_cause() {
        let root = TollwayError::new("invalid-amount", "bad amount");
        let error = TollwayError::with_cause("payment-failed", "payment failed", root.clone());
        assert_eq!(error.code(), "payment-failed");
        assert_eq!(error.message(), "payment failed");
        assert_eq!(error.cause(), Some(&root));
        assert_eq!(error.to_string(), "payment-failed: payment failed");
    }

    #[test]
    fn error_codes_match_spec() {
        let root = tollway_test_support::repo_root().expect("repo root");
        let text =
            std::fs::read_to_string(root.join("spec/errors.json")).expect("read errors spec");
        let value: serde_json::Value = serde_json::from_str(&text).expect("parse errors spec");
        let codes = value["codes"].as_array().expect("codes array");
        let spec_codes: Vec<&str> = codes
            .iter()
            .map(|value| value.as_str().expect("string"))
            .collect();
        assert_eq!(spec_codes, ERROR_CODES);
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
}
