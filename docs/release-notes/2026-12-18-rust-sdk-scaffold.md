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

## Changed by the maintainer before merging

- **Merged with the Rust work that landed first.** The scaffold was written when `sdks/rust` held one small crate. By merge time it held the gate, facilitator, stores, route table, reconcile, telemetry, tower layer, paying client, actix gate, CLI and fuzz targets. All of it now lives in `crates/tollway-sdk`, with its features, binary and examples; the fuzz crate points at it. The workspace sets MSRV 1.85 and `unsafe_code = "forbid"` for every member, and the combined code builds under both.
- **Preflight.** `sdks/rust/scripts/preflight.sh` runs format, clippy and tests for the workspace on the default features and again with `--all-features`, then `cargo deny check`.
- **Licenses.** `cargo deny` rejected `webpki-roots` (CDLA-Permissive-2.0), which `reqwest`'s bundled-roots feature brings in. The client now uses the platform trust store (`rustls-tls-native-roots`) instead of adding a license to the allow list. Advisories, bans, licenses and sources all pass on cargo-deny 0.20.2, the version CI installs (its checksum matches the pin), and all 239 locked crates are clean in OSV. cargo-deny older than 0.20 cannot read the advisory database's CVSS 4.0 entries, so run the pinned version locally.

Still open, and tracked in a follow-up issue: `tollway-core`, `tollway-client` and `tollway-server` are placeholders; the modules in `tollway-sdk` have not been split into them, and the ADR stays `Proposed, awaiting maintainer approval`.
