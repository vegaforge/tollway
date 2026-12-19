---
date: 2026-12-19
feature: Rust SDK canonical JSON, offer hashing, integer amounts and v1/v2 receipt bodies
scope: feat
packages: []
scenario-impact: none
---

# Rust SDK core types, canonical JSON and receipt bodies

`sdks/rust` now writes RFC 8785 canonical JSON, hashes offers, parses and formats integer-string amounts, and builds version 1 and version 2 receipt bodies. These are partial implementations of #431, #432 and #433; the remaining work is tracked in follow-up issues.

The `tollway-core` crate gains an `amount` module with `parse_amount`, `format_amount` and `checked_add`. `canonical_json` sorts object members by UTF-16 code units and writes numbers with ECMAScript rules; `hash_offer` returns the base64url SHA-256 of the six required and three optional offer fields. `build_receipt` returns version 1 when neither `offerHash` nor `method` is given, version 2 when both are given, and an `invalid-receipt` error when only one is given.
