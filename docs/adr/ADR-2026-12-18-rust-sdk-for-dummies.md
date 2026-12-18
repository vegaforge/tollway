# ADR for Dummies: Rust SDK layout

- **Status:** Proposed, awaiting maintainer approval
- **Date:** 2026-12-18
- **Technical ADR:** [ADR-2026-12-18-rust-sdk](ADR-2026-12-18-rust-sdk.md)

## The idea

We are organizing the Rust SDK into a clear multi-crate workspace with strict safety and supply-chain checks before more Rust features are built. Every crate forbids `unsafe` code, reads shared test fixtures directly from the repository, and is checked for formatting, lints, tests, licenses, and known vulnerabilities.

## What people see

1. Contributors working on core types, paying clients, or server gates know the exact crate (`tollway-core`, `tollway-client`, or `tollway-server`) where their code belongs.
2. Tests load shared examples from `spec/vectors/` through `tollway-test-support`, rejecting malformed files with duplicate keys so Rust and TypeScript stay in lockstep.
3. One command (`./scripts/preflight.sh`) formats, lints, tests, audits dependencies with `cargo-deny`, and builds the whole Rust workspace.
4. Existing early Rust code (`tollway-sdk`) keeps building and passing all 25 tests without disruption.

## Important limitation

This scaffold does not add live Stellar payments, HTTP networking, or receipt signature verification yet. Those features land in follow-up issues inside the crates defined here.

## What changes

- `sdks/rust/` becomes a Cargo workspace (`crates/tollway-core`, `crates/tollway-client`, `crates/tollway-server`, `crates/tollway-test-support`, and `crates/tollway-sdk`).
- Adds `sdks/rust/LICENSE`, `sdks/rust/deny.toml`, `#![forbid(unsafe_code)]` in every crate, a `cargo-deny` gate in preflight and CI, a `/sdks/rust/` CODEOWNERS entry, and this ADR pair.

## What does not change

No TypeScript package, no app, no payment behavior, and no CI approval rule.
