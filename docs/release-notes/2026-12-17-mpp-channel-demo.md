---
date: 2026-12-17
feature: Run the MPP channel scenario in the demo and CI
scope: feat
packages: ["@vegaforge/tollway-server"]
scenario-impact: updated
---

# MPP channel demo scenario

The demo now runs one cumulative MPP channel voucher in mock mode and verifies
the resulting channel receipt. `mpp-channel` is also a named CLI scenario,
and `all-models` includes it so CI exercises the channel gate on every commit.
The new offline server handler creates an HMAC-bound challenge and accepts a
deterministic voucher without a live Stellar channel or RPC.

Scenario: [docs/scenarios/mpp-channel.md](../scenarios/mpp-channel.md).
