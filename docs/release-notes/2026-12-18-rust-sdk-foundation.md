---
date: 2026-12-18
feature: Rust SDK foundation with an x402 payer, MPP charge and channel clients and a SQLite receipt store
scope: feat
packages: []
scenario-impact: none
---

# Rust SDK foundation

`sdks/rust` is a Rust crate with the first pieces of the Rust SDK: an x402 requirement chooser and signer (#439), a SQLite receipt store (#440), an MPP charge challenge parser and checker (#441) and an MPP channel client that signs monotonic cumulative commitments (#442). Its gates now run in CI through `sdks/rust/scripts/preflight.sh`: `cargo fmt --check`, `clippy -D warnings`, 25 tests and a release build, all with the committed `Cargo.lock`. Before this the Rust job passed without building anything.

The crate cannot pay a live service yet. The caller still builds the Soroban authorization preimage, the credentials it produces are not the formats `@x402/stellar` and `@stellar/mpp` send, and nothing sends an HTTP request. The README lists what is missing, and a follow-up issue tracks it.

Changed by the maintainer before merging:

- Requirements and challenges are now checked against the approved payee and network as well as the asset and amount. A service could otherwise have named a different payee in its challenge.
- The MPP challenge `request` is decoded as the unpadded base64url `mppx` uses, and `currency` is accepted as the asset's name.
- The receipt store reads the signed receipt's body (`receipt.receipt`). It read the fields from the top level, so it would have rejected every receipt the gate returns. It also requires the signature, checks the amount, and uses base64url cursors with an `InvalidCursor` error.
