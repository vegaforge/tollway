# Tollway Rust SDK

Cargo workspace for the Tollway Rust SDK. The workspace layout, naming, error
model, async API shape, MSRV, and dependency policy are documented in
[ADR-2026-12-18-rust-sdk](../../docs/adr/ADR-2026-12-18-rust-sdk.md).

## Workspace layout

| Crate | Purpose | Status |
| --- | --- | --- |
| `crates/tollway-core` | Core types, error catalog, codecs, receipts, and policy engine | Scaffold |
| `crates/tollway-client` | Paying HTTP client and Stellar settlers | Scaffold |
| `crates/tollway-server` | Framework-agnostic paywall gate and adapters (Axum, Actix-web, Tower) | Scaffold |
| `crates/tollway-test-support` | Locates the repo root and strictly loads `spec/vectors/*.json` | Ready |
| `crates/tollway-sdk` | Early crate from #537 (`x402`, `mpp_charge`, `mpp_channel`, `receipt_store`) | Early crate (25 tests; cannot pay a live service yet) |

Every crate sets `#![forbid(unsafe_code)]`, avoids custom `build.rs` scripts
and custom proc-macro crates, and inherits `rust-version = "1.85"` (MSRV) from
the workspace manifest.

## What is checked, and what is not

In `tollway-sdk`, before anything is signed, the requirement or challenge must
match the approved offer's asset, payee, network, and maximum amount, and a
channel voucher must rise by exactly the increment and stay within the deposit.
The receipt store only accepts a signed receipt (`{ "receipt": body, "signature": ... }`)
and binds every query value.

What is not built yet, so the SDK cannot be used against a live service:

- **Soroban authorization.** The caller builds the XDR preimage; the crate does
  not. The x402 `exact` payload and the MPP charge credential built in
  `tollway-sdk` are not the formats `@x402/stellar` and `@stellar/mpp` send, so
  a real facilitator or gate will not accept them.
- **No HTTP client.** Nothing sends a request, retries, or reads a response.
- **No receipt verification.** The store does not check a receipt's signature
  before inserting it.
- **No strkey encoding.** Account and contract ids are passed as strings and
  not validated.
- **Feature crates are scaffolds.** `tollway-core`, `tollway-client`, and
  `tollway-server` land their implementations in follow-up issues against the
  shared conformance vectors loaded through `tollway-test-support`.

## Docs and examples

- Docs: `apps/web/src/content/docs/sdks/rust.mdx`
- Examples: `sdks/rust/examples/agent.rs`, `sdks/rust/examples/agent_pay.rs`, `sdks/rust/examples/axum_service.rs`

Examples are compiled in CI/preflight check mode; service examples may require
feature flags depending on adapter wiring.

## Release

Tagged releases use `sdks/rust/vX.Y.Z` and `.github/workflows/release-rust.yml`.
Publish order is dependency-first (`tollway-core`, `tollway-client`,
`tollway-server`, `tollway-sdk`). crates.io Trusted Publishing (OIDC) must be
configured by a maintainer for each crate and workflow before publish can
succeed.

## Develop

The toolchain is pinned in `rust-toolchain.toml` at the repository root
(`1.93.1`), `Cargo.lock` is committed, and `deny.toml` enforces advisories,
licenses, bans, and crates.io-only sources.

```sh
./scripts/preflight.sh          # fmt, clippy, tests, cargo-deny, release build
./scripts/preflight.sh --fast   # without the release build
```

Licensed under the Apache License 2.0; see [LICENSE](LICENSE) and the full text
at the repository root.
