---
date: 2026-12-18
feature: Rust SDK paying client, actix gate, tollway CLI and cargo-fuzz targets
scope: feat
packages: []
scenario-impact: none
---

# Rust SDK: client, actix middleware, CLI and fuzz targets

The Rust SDK gains four surfaces from the Wave 12 issue set:

- **Paying HTTP client** (`client` feature, #449): `PaidClient` wraps
  `reqwest::Client`, turns a 402 into a policy-checked payment, retries with
  `PAYMENT-SIGNATURE`, verifies `TOLLWAY-RECEIPT` and its offer binding, and
  returns the paid response. `PaymentMiddleware` exposes the same flow for
  `reqwest-middleware`. Only replayable `Bytes` bodies are paid for.
- **actix-web gate** (`actix` feature, #451): `TollwayGate` middleware reads the
  body once into `web::Bytes`, answers 402 with `PAYMENT-REQUIRED`, and stores
  the verified receipt on the request (`VerifiedReceipt`). Works with a single
  offer or a route table. Example: `sdks/rust/examples/actix_charge.rs`.
- **`tollway` CLI** (#453): `verify receipt`, `verify log`, `decode header`,
  `policy check`, `policy simulate`, with `--json`, stable exit codes (0/1/2),
  file or stdin input, and no network unless `--key-set-url`.
- **cargo-fuzz targets** (#454): isolated under `sdks/rust/fuzz/` for header
  decode, challenge parse, receipt parse/verify, key-set parse and policy
  load, seeded from `spec/vectors/`. Nightly-only; the SDK still builds on stable.

Supporting parsers added for the targets and CLI: `canonical` (sorted-key JSON
for signatures), `keyset`, `policy`, `receipt` (Ed25519 verify).

Closes #454, #453, #451, #449.
