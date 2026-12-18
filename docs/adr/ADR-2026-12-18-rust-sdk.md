# ADR: Rust SDK workspace layout and public API shape

- **Status:** Proposed, awaiting maintainer approval
- **Date:** 2026-12-18
- **Issue:** #430
- **Scope:** Adds the Cargo workspace layout, `deny.toml`, `LICENSE`, `tollway-test-support`, CODEOWNERS entry, and CI `cargo-deny` wiring under `sdks/rust/` and `.github/`. Does not change any `packages/*` or `apps/*` source.

## Context

Tollway's reference implementation is TypeScript (`packages/core`, `packages/client`, `packages/server`). Wave 12 adds first-class SDKs in Python, Rust, Go, JVM, and .NET held to the same wire specification (`spec/`) and conformance vectors (`spec/vectors/*.json`).

Before this ADR, PR #537 landed an early single-crate `tollway-sdk` in `sdks/rust/` with `x402`, `mpp_charge`, `mpp_channel`, and `receipt_store` modules and 25 passing tests (`sdks/rust/scripts/preflight.sh`), plus a pinned toolchain at the repository root (`rust-toolchain.toml`, Rust `1.93.1`). It did not yet establish a Cargo workspace separating core, client, server, and test support, did not forbid `unsafe` code across every crate, did not include `cargo-deny` checks, did not load `spec/vectors/*.json`, and had no ADR fixing module layout and API conventions for follow-up Rust issues (#431 through #455).

## Decision

1. **Cargo workspace layout (`resolver = "3"`).** Organize `sdks/rust/` as a virtual Cargo workspace with `crates/`:
   - `crates/tollway-core`: pure, runtime-agnostic foundation (types, error catalog matching `spec/errors.md`, integer base-unit amounts, Stellar network ids, RFC 8785 canonical JSON, offer hashing, header codecs, receipts, receipt logs, policy engine, router). No HTTP client or framework dependencies.
   - `crates/tollway-client`: paying HTTP client (`reqwest` middleware/wrapper), x402 and MPP settlers, and receipt stores. Depends on `tollway-core`.
   - `crates/tollway-server`: framework-agnostic paywall gate, facilitator client, route tables, settlement cache, and feature-gated adapters (Axum, Actix-web, Tower). Depends on `tollway-core`.
   - `crates/tollway-test-support` (`publish = false`): shared test utilities for locating the repository root and strictly loading `spec/vectors/*.json`.
   - `crates/tollway-sdk` (`publish = false`): preserves the existing PR #537 crate and its 25 tests intact while follow-up issues migrate functionality into `tollway-core`, `tollway-client`, and `tollway-server`.
2. **Naming conventions.** Follow Rust API guidelines: crates use `kebab-case` (`tollway-core`), modules and functions use `snake_case`, types and traits use `PascalCase`, and constants use `SCREAMING_SNAKE_CASE`. Wire JSON fields use `#[serde(rename_all = "camelCase")]` or explicit `#[serde(rename = "...")]` so Rust identifiers stay idiomatic while matching `spec/` byte for byte.
3. **Error type design.** Every crate returns `Result<T, TollwayError>` (or a crate-specific error convertible into `TollwayError`) built with `thiserror`. Expected gate rejections (such as unpaid 402 responses or policy blocks) are returned as typed outcome enums, never panics or stringly typed errors. `TollwayError` carries a stable machine-readable code matching `spec/errors.md` (`#431` fills the complete enum). No `unwrap()` or `expect()` on untrusted input in library code.
4. **Sync codecs, async I/O.** Pure CPU work in `tollway-core` (canonicalization, offer hashing, header encoding/decoding, signature verification, policy evaluation) is synchronous and runtime-agnostic. All network, store, and gate I/O in `tollway-client` and `tollway-server` is `async fn` using standard Rust `Future` traits (compatible with `tokio`), with transport and store boundaries expressed as traits so tests run without real network sockets.
5. **Conformance vector loading.** Tests read `spec/vectors/<name>.json` directly from the repository root via `tollway_test_support::load_vector`. The helper locates the root from `CARGO_MANIFEST_DIR`, rejects path traversal or subdirectories, and parses JSON with a custom `serde::de::Visitor` that fails on duplicate object keys at any nesting depth. Vectors are never copied into `sdks/rust/`.
6. **MSRV and toolchain.** Declare `rust-version = "1.85"` (the minimum version supporting Cargo `resolver = "3"`) in `[workspace.package]`. CI and local development pin Rust `1.93.1` in `rust-toolchain.toml` with `rustfmt` and `clippy`.
7. **Safety and security rules.** Every crate enables `#![forbid(unsafe_code)]` (and inherits `[workspace.lints.rust] unsafe_code = "forbid"`). No custom `build.rs` build scripts and no custom proc-macro crates are permitted (enforced by `.github/semgrep/rust/`).
8. **Dependency policy and justification.** `Cargo.lock` is committed and every gate runs with `--locked`. `sdks/rust/deny.toml` enforces vulnerability advisories, permissive OSI licenses (Apache-2.0, MIT, BSD-2-Clause, BSD-3-Clause, ISC, Unicode-3.0, Zlib, CC0-1.0; denying GPL/AGPL/SSPL/BUSL), no wildcard versions, and crates.io-only sources. Current workspace dependencies are strictly the minimal set already audited in `Cargo.lock`:
   - `thiserror` (`1`): ergonomic `std::error::Error` derivations across crates.
   - `serde` (`1`, `derive`) and `serde_json` (`1`): JSON parsing and serialization for wire types and strict vector loading.
   - `base64` (`0.22`): base64 and base64url header codecs.
   - `sha2` (`0.10`): SHA-256 hashing for offers, receipts, and commitments.
   - `ed25519-dalek` (`3`): Ed25519 signing and verification (patched `curve25519-dalek` 5.1.0+).
   - `rusqlite` (`0.44`, `bundled`): SQLite receipt store in `tollway-sdk` (patched `libsqlite3-sys`).
   New dependencies added by follow-up issues must pass `cargo deny check` and OSV scanning with zero exceptions.

## Diagram

```mermaid
flowchart TD
    vectors[spec/vectors/*.json] -->|strict parse at test time| support[tollway-test-support]
    support --> core[tollway-core]
    core --> client[tollway-client]
    core --> server[tollway-server]
    sdk[tollway-sdk legacy PR 537] --> gates
    core --> gates[fmt, clippy -D warnings, test, cargo deny]
    client --> gates
    server --> gates
    gates --> preflight[sdks/rust/scripts/preflight.sh]
    preflight --> root[scripts/preflight.sh]
```

## Consequences

- Follow-up Rust issues (#431–#455) share a fixed multi-crate workspace, error design, and strict vector loader without duplicating JSON fixtures.
- Existing PR #537 code in `tollway-sdk` continues to build and pass all 25 tests with `#![forbid(unsafe_code)]` while features are built out in the layered crates.
- `cargo-deny` runs both in local preflight and in CI (`sdk-rust`), catching license, advisory, and source regressions early.
- Changing crate boundaries, public error codes, or MSRV is a breaking change requiring a follow-up ADR.

## Alternatives considered

- **Single monolithic crate (`tollway`):** Forces pure policy/receipt consumers to pull in HTTP clients, SQLite, and web framework dependencies; separating `tollway-core`, `tollway-client`, and `tollway-server` mirrors the TypeScript monorepo layering.
- **Copying `spec/vectors/*.json` into `sdks/rust/`:** Causes silent drift between TypeScript and Rust conformance fixtures.
- **Deleting `tollway-sdk` from PR #537:** Would discard already-merged, tested work; keeping it as a workspace member preserves backward continuity until its modules migrate to `tollway-client`.
- **Allowing `unsafe` in select modules:** Unnecessary for Tollway's protocol and serialization workload; `#![forbid(unsafe_code)]` removes memory-safety risk across all crates.

## Verification

- `sdks/rust/scripts/preflight.sh` runs `cargo fmt --all --check`, `cargo clippy --workspace --locked --all-targets --all-features -- -D warnings`, `cargo test --workspace --locked --all-features`, `cargo deny check`, and `cargo build --workspace --locked --release`.
- `tollway-test-support` unit tests verify repo-root discovery, loading real files from `spec/vectors/`, rejecting path traversal, and rejecting duplicate JSON keys at top-level and nested objects.
- `tollway-core`, `tollway-client`, and `tollway-server` expose `VERSION` and pass smoke tests; `tollway-sdk` passes all 25 existing tests.
- Root `./scripts/preflight.sh` passes end to end.
