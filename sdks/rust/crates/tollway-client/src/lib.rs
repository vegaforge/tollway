#![forbid(unsafe_code)]
#![deny(missing_docs)]

//! Paying HTTP client crate for the Tollway Rust SDK.
//!
//! Layout and async API conventions are recorded in
//! `docs/adr/ADR-2026-12-18-rust-sdk.md`. Client modules land in follow-up
//! issues (#438, #439, #440, #441, #442, #449).

/// Crate version matching the workspace manifest.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Re-export of the core crate version for scaffold smoke checks.
pub const CORE_VERSION: &str = tollway_core::VERSION;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_core_version() {
        assert_eq!(VERSION, CORE_VERSION);
    }
}
