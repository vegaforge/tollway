---
date: 2026-12-20
feature: Go SDK facilitator client, capability validation, failover and transport error classification
scope: feat
packages: [sdks/go]
scenario-impact: none
---

# Go SDK facilitator client

Adds the Go SDK's x402 V2 facilitator client (`NewHTTPFacilitator` and `NewMockFacilitator`) with bounded response bodies, strict response validation and error mapping, paywall-to-capabilities validation (`ParseFacilitatorCapabilities`, `ValidatePaywall`, `NewFacilitatorValidator`), a pinning multi-facilitator failover client (`NewFailoverFacilitator`), and pre-send versus outcome-unknown transport error classification.

- `/supported` now requires a `kinds` array, matching the TypeScript parser.
- Each facilitator call enforces the configured timeout, including with a caller-supplied HTTP client.
- The mock facilitator derives its payer, nonce and transaction hash the same way as the TypeScript mock, and no longer panics on the payer address.
- Tests cover HTTP request shapes, rejections, malformed bodies, timeouts, capability parsing and validation, failover pinning, pre-send retry, outcome-unknown handling, health cool-downs and transport error classification.

Pull request: <https://github.com/vegaforge/tollway/pull/580> (issue #469).
