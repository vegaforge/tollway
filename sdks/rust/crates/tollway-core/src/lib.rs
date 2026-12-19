#![forbid(unsafe_code)]

//! Core foundation crate for the Tollway Rust SDK.
//!
//! Layout and public API conventions are recorded in
//! `docs/adr/ADR-2026-12-18-rust-sdk.md`. Feature modules (wire codecs,
//! receipts, policy engine, router) land in follow-up issues against the
//! shared conformance vectors in `spec/vectors/`.

pub mod amount;
pub mod asset;
pub mod network;

use thiserror::Error;

/// Crate version matching the workspace manifest.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Scaffold error type for `tollway-core`.
///
/// The full cross-language error catalog (`spec/errors.md`) lands in #431.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum TollwayError {
    /// A caller supplied an invalid input or invariant violation.
    #[error("{code}: {message}")]
    Coded {
        /// Machine-readable error code matching `spec/errors.md`.
        code: &'static str,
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
    fn exposes_error_code_and_message() {
        let error = TollwayError::new("invalid-network", "unknown network");
        assert_eq!(error.code(), "invalid-network");
        assert_eq!(error.message(), "unknown network");
        assert_eq!(error.to_string(), "invalid-network: unknown network");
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
