---
date: 2026-12-19
feature: Rust SDK core network, asset and base64url helpers
scope: feat
packages: []
scenario-impact: none
---

# Rust SDK core network, asset and base64url helpers

`tollway-core` gains a `network` module with CAIP-2 parse/format for Stellar networks and their passphrases, matching `packages/server/src/stellar-caip2.ts`. It also gains an `asset` module that parses `native`, Soroban contract addresses and `CODE:ISSUER` assets with the strkey checksum on the issuer. `amount` adds `checked_sub` and `checked_mul`, and `TollwayError` exposes `code()` and `message()`.

`tollway-sdk` adds `to_base64url` and `from_base64url`, matching `packages/core/src/encoding.ts`. This is a partial implementation of #551; the remaining work (the error catalog test, header codecs and property tests, and the Go x402 payer and policy engine) stays in #551, #552, #465 and #462.

This reworks the Rust parts of #559.
