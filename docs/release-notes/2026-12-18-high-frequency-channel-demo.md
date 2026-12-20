---
date: 2026-12-18
feature: High-frequency channel demo with hundreds of vouchers and one on-chain close
scope: feat
packages: ["@vegaforge/tollway-demo"]
scenario-impact: updated
---

# High-frequency channel demo

`apps/demo` now shows the Phase 2 exit criterion from `docs/design.md`: one
channel is opened, hundreds of off-chain vouchers pay a gated route, and the
channel is closed once on chain. `MOCK_MODE=true pnpm --filter
@vegaforge/tollway-demo start -- high-frequency` prints the payment count
against the on-chain transaction count: 500 payments against 2 transactions
(one open, one close). CI runs the scenario in mock mode on every commit.

The channel manager opens and closes the channel through a demo-local offline
adapter that counts those transactions. Each payment commits through the
manager, goes through the real Express adapter and gate with the mock channel
handler, and its receipt is verified with the service's signing key. Only the
Stellar contract and RPC are replaced.

Scenario: [docs/scenarios/high-frequency-channel.md](../scenarios/high-frequency-channel.md).
