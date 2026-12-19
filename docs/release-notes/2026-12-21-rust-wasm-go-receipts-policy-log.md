# Rust WASM verification and Go policy/log ports

- Rust: hardened receipt verification and key-set handling for strict schemas, ES256/P-256 signatures, typed failure reasons, async signer support, and hash-chained receipt-log verification.
- Rust: added `tollway-verify-wasm` for JSON-based `verifyReceipt`, `verifyKeySet`, and `verifyLog` in browser/edge targets, with a Node differential test scaffold and size-budget check script.
- Go: added strict policy loading/migration/validation with path-bearing errors and policy JSON schema agreement coverage.
- Go: added canonical JSON, receipt/key-set verification primitives, and hash-chained receipt-log append/checkpoint/verification support.
