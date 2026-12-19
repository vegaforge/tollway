---
date: 2026-12-19
feature: Rust SDK core types, error catalog, CAIP-2/asset parsing, and base64 helpers
scope: feat
packages: [tollway-core]
scenario-impact: none
---

# Rust SDK core types (follow-up)

Completes the remaining `#431` core follow-up tracked by `#551` in `tollway-core`: exposes `TollwayError` code/message/cause, adds settlement/network/offer wire types, adds Stellar CAIP-2 parse/format with passphrase mapping, validates asset identifiers (native, Soroban contract address, or `CODE:ISSUER` with strkey checksum), and adds strict base64/base64url helpers. Adds tests including error-code coverage against `spec/errors.json` and amount/asset round-trip property-style checks.

Pull request: issue #551.
