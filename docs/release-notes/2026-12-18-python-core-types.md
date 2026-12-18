---
date: 2026-12-18
feature: Python SDK core types, amounts, networks and assets
scope: feat
packages: []
scenario-impact: none
---

# Python SDK core types, amounts, networks and assets

The Python SDK now carries the value types every other module needs (#404): settlement models, CAIP-2 network ids and passphrases, integer-string amounts held as `int`, asset identifiers with a strkey checksum on a classic asset's issuer, strict base64 and base64url helpers, and the `PaymentOffer` wire mapping. Amounts reject signs, whitespace, exponents, decimals and empty strings with `invalid-amount`. A test fails when the error code list drifts from `packages/core/src/errors.ts`, so a new TypeScript code cannot ship without the Python one. `spec/errors.json` from #395 does not exist yet, so the test reads the TypeScript union directly.
