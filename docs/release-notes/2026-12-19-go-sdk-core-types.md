---
date: 2026-12-19
feature: Go SDK core types, error codes, amounts, Stellar network mapping, asset parsing, and base64 helpers
scope: feat
packages: [sdks/go]
scenario-impact: none
---

# Go SDK core types

Adds the initial Go SDK core package (`sdks/go/tollway`) with shared settlement/network/offer types, stable `TollwayError` codes, integer-string amount parsing, Stellar CAIP-2 parse/format and passphrase mapping, asset validation (native, Soroban contract address, or `CODE:ISSUER` with strkey checksum), and strict base64/base64url helpers. Includes tests that verify the error code list against `spec/errors.json` and round-trip/property checks for amounts and assets.

Pull request: <https://github.com/vegaforge/tollway/pull/TBD> (issue #457).
