#![forbid(unsafe_code)]

//! Core foundation crate for the Tollway Rust SDK.
//!
//! Layout and public API conventions are recorded in
//! `docs/adr/ADR-2026-12-18-rust-sdk.md`. Feature modules (wire codecs,
//! receipts, policy engine, router) land in follow-up issues against the
//! shared conformance vectors in `spec/vectors/`.

pub mod amount;

use thiserror::Error;

/// Crate version matching the workspace manifest.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Scaffold error type for `tollway-core`.
///
/// The full cross-language error catalog (`spec/errors.md`) lands in #431.
/// Additional error codes are tracked in #395 and may be added over time.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum TollwayError {
    /// A caller supplied an invalid input or invariant violation.
    #[error("invalid-input: {message}")]
    InvalidInput {
        /// Human-readable diagnostic message.
        message: String,
    },
    /// An amount string is not a valid non-negative integer in base units.
    #[error("invalid-amount: {message}")]
    InvalidAmount {
        /// Human-readable diagnostic message.
        message: String,
    },
    /// A CAIP-2 network identifier is malformed or unsupported.
    #[error("invalid-network: {message}")]
    InvalidNetwork {
        /// Human-readable diagnostic message.
        message: String,
    },
    /// An asset code is not a valid Stellar asset code.
    #[error("invalid-asset: {message}")]
    InvalidAsset {
        /// Human-readable diagnostic message.
        message: String,
    },
    /// A base64-decodable value could not be decoded.
    #[error("invalid-base64: {message}")]
    InvalidBase64 {
        /// Human-readable diagnostic message.
        message: String,
    },
    /// A value could not be parsed as the expected type.
    #[error("parse-error: {message}")]
    ParseError {
        /// Human-readable diagnostic message.
        message: String,
    },
    /// A required field is missing.
    #[error("missing-field: {message}")]
    MissingField {
        /// Human-readable diagnostic message.
        message: String,
    },
    /// A value is outside the allowed range.
    #[error("out-of-range: {message}")]
    OutOfRange {
        /// Human-readable diagnostic message.
        message: String,
    },
    /// A signature verification failed.
    #[error("signature-failure: {message}")]
    SignatureFailure {
        /// Human-readable diagnostic message.
        message: String,
    },
    /// A hash collision or mismatch detected.
    #[error("hash-mismatch: {message}")]
    HashMismatch {
        /// Human-readable diagnostic message.
        message: String,
    },
    /// A receipt or offer could not be processed.
    #[error("processing-failed: {message}")]
    ProcessingFailed {
        /// Human-readable diagnostic message.
        message: String,
    },
    /// A quota or rate limit has been exceeded.
    #[error("rate-limit-exceeded: {message}")]
    RateLimitExceeded {
        /// Human-readable diagnostic message.
        message: String,
    },
    /// A policy check failed.
    #[error("policy-failed: {message}")]
    PolicyFailed {
        /// Human-readable diagnostic message.
        message: String,
    },
}

impl TollwayError {
    /// Construct a coded error with a human-readable message.
    #[must_use]
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self::Coded {
            code,
            message: message.into(),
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
