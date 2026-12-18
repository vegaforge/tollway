---
"@vegaforge/tollway-core": minor
"@vegaforge/tollway-server": minor
---

Add a hysteresis `demotionThreshold` to the default router, a cross-process `SettlementLog` (in-memory and Redis) that reports a duplicated settlement with both references, and a `twoPhase.beforeSettle` hook on the gate.
