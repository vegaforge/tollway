---
"@vegaforge/tollway-server": minor
"@vegaforge/tollway-client": minor
"@vegaforge/tollway-channels": minor
"@vegaforge/tollway-reconcile": minor
"@vegaforge/tollway-cli": minor
---

Move to `@stellar/stellar-sdk` 17 and `@x402/*` 2.34, and `mppx` to 0.16. stellar-sdk 17 rebuilds its `xdr` types (union `.switch()` becomes `.type`, accessor methods become properties, byte fields become `Uint8Array`), so any XDR value you pass to or read from these packages must come from stellar-sdk 17, and Node 22.12 or later is required. The server now accepts both `ADDRESS` and the Protocol 27 `ADDRESS_V2` auth credentials, which stellar-sdk 17 produces by default, in the static payment check and in the MPP payer proof; before this, a payer on stellar-sdk 17 would have been refused as `unsupported_credential_type`.
