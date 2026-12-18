---
date: 2026-12-18
feature: Python SDK facilitator client, paywall gate, channel manager and MPP charge settler
scope: feat
packages: []
scenario-impact: none
---

# Python SDK facilitator client, paywall gate, channel manager and MPP charge settler

The Python SDK gains an HTTP facilitator client with response validation, capability checks and failover (#416), a settlement cache, a channel manager that opens channels and signs monotonic cumulative commitments through an adapter (#415), a framework-agnostic paywall gate (#417) and an MPP charge settler (#414). HTTP uses `httpx`, which is now an optional extra (`vegaforge-tollway[http]`); the pure modules do not need it.

Three things were changed before this merged, because each could lose someone money:

- The gate looked up its settlement cache by a nonce the payer declares, before the facilitator had verified anything, so a request that only claimed a settled nonce was waved through. The cache is now read only after verification, with the nonce the facilitator returns, and a cached receipt is served only to the same method and the same offer (a different one is a 409).
- The gate issued receipts with an empty signature. It now requires a `receipt_signer`, signs a v1 receipt body, and refuses a signer that changes the body or returns an invalid receipt. Concurrent retries of one payment settle once.
- The MPP charge settler put the payer's secret key in the `Authorization` header it sent to the service. It now takes a `credential_builder` supplied by the caller and holds no key.

What remains, including TypeScript-identical 402 bytes, v2 receipts, every gate error code and the Soroban credential builder, is tracked in a follow-up issue.
