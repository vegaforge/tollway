---
date: 2026-12-18
feature: Rust SDK Cargo workspace scaffold, cargo-deny gate, conformance vector helper, and API-shape ADR
scope: chore
packages: []
scenario-impact: none
---

# Rust SDK scaffold and API-shape ADR

`sdks/rust/` is now organized as a Cargo workspace (`resolver = "3"`, MSRV 1.85) with `tollway-core`, `tollway-client`, `tollway-server`, `tollway-test-support`, and the existing `tollway-sdk` crate preserved as a workspace member so all 25 existing tests keep passing.

Every crate enables `#![forbid(unsafe_code)]` with no custom `build.rs` or proc-macro crates. `tollway-test-support` locates the repository root and strictly loads `spec/vectors/*.json` while rejecting path traversal and duplicate JSON keys. `sdks/rust/deny.toml` and `sdks/rust/scripts/preflight.sh` add `cargo deny check` alongside `cargo fmt --all --check`, `cargo clippy --workspace --locked --all-targets --all-features -- -D warnings`, and `cargo test --workspace --locked --all-features`, wired into the `sdk-rust` CI job with a checksum-verified `cargo-deny` binary.

The workspace layout, error design, sync/async API conventions, vector loading, MSRV, and dependency policy are documented in [ADR-2026-12-18-rust-sdk](../adr/ADR-2026-12-18-rust-sdk.md) and its companion [ADR-2026-12-18-rust-sdk-for-dummies](../adr/ADR-2026-12-18-rust-sdk-for-dummies.md) (both `Proposed, awaiting maintainer approval`), and `.github/CODEOWNERS` now covers `/sdks/rust/`.
