#![forbid(unsafe_code)]
#![deny(missing_docs)]

//! Framework-agnostic paywall gate and adapter crate for the Tollway Rust SDK.
//!
//! Layout and async API conventions are recorded in
//! `docs/adr/ADR-2026-12-18-rust-sdk.md`. Gate, facilitator and framework
//! adapters (Axum, Actix-web, Tower) land in follow-up issues (#443–#452).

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
