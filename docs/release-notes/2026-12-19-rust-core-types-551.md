---
date: 2026-12-19
feature: Rust SDK core types, error catalog, CAIP-2/asset parsing and base64 helpers
scope: feat
packages: []
scenario-impact: none
---

# Rust SDK core types and validators

`tollway-core` now exposes the stable error code list from `spec/errors.json`
as `ERROR_CODES`, checked by a test, and `TollwayError` carries a code, message
and optional cause. Wire types for settlement models, networks and
`PaymentOffer` match the TypeScript `PaymentOffer` JSON names.

The crate also has strict standard base64 and unpadded base64url helpers
matching `packages/core/src/encoding.ts`; the base64url helpers move here from
`tollway-sdk`. Network rejection uses `offer-network-mismatch`, and invalid
assets use `invalid-receipt`, matching the shared catalog.

This reworks #561 for #551. The remaining Rust and Go work stays tracked in
#552, #465 and #462.
