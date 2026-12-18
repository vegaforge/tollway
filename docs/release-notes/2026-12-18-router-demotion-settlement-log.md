---
date: 2026-12-18
feature: Router demotion, a settlement log for duplicates, and a two-phase beforeSettle hook
scope: feat
packages: ["@vegaforge/tollway-core", "@vegaforge/tollway-server"]
scenario-impact: none
---

# Router demotion, settlement log and beforeSettle

**Demotion (#362).** The default router can now move a counterparty from `mpp-channel` back to `x402` when its traffic falls below a threshold. `demotionThreshold` sets it; when only `channelThreshold` is set, demotion fires below 80% of its request rate, so a counterparty near the promotion line does not flip back and forth. The router is stateless, so closing the channel and the commitment in flight are not handled here.

**Settlement log (#366).** `createInMemorySettlementLog` and `createRedisSettlementLog` record each settlement under its `<model>:<nonce>` key and report a second settlement of the same key with both references. Redis uses `SET NX`, so the first writer wins across processes. The log is not wired into the gate yet.

**beforeSettle (#356).** A paywall's `twoPhase.beforeSettle` runs after the route handler succeeds and before `/settle`, the same contract as `createPaidCall`'s hook. Returning `false` abandons the settlement; throwing propagates and does not settle.

**Receipts API tests (#368).** The service gains tests for a forged receipt, a duplicate and a cross-tenant read. The PostgreSQL receipt store is not part of this change.
