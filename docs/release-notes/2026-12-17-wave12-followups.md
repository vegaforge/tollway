---
date: 2026-12-17
feature: Watchtower follow-ups, reservation settlement note and reconciliation runner tests
scope: feat
packages: ["@vegaforge/tollway-server", "@vegaforge/tollway-core", "@vegaforge/tollway-reconcile"]
scenario-impact: none
---

# Wave 12 follow-ups (#294, #357, #365)

## What changed

- Channel watchtower: added per-channel cursor persistence (`cursors`), optional
  `maxConcurrentWatchers` cap to bound live watcher loops, sweep/stop safety for
  in-flight settles, and adapters `createChannelStoreWatchRegistry` /
  `createChannelSettlerWatchSettlement` / `assertWatchtowerRefundWindow` to wire
  the watchtower to the channel store and settler.
- Policy reservations: documented the settlement-failure rule (release on
  provable non-settlement; commit when settlement may have happened) and the
  requirement for custom engines to implement `reserve`/`commit`/`release`
  together when enforcing budgets.
- Reconciliation runner: added tests covering crash resume and no-duplicate
  persisted outcomes for the same range.

## Compatibility

Additive APIs only. Existing watchtower `cursorStore` remains supported.

## Verification

- `pnpm --filter @vegaforge/tollway-server test -- --run src/channel-watchtower.test.ts`
- `pnpm --filter @vegaforge/tollway-core test -- --run src/policy-reservation.test.ts`
- `pnpm --filter @vegaforge/tollway-reconcile test -- --run src/runner.test.ts`
- `./scripts/preflight.sh` (before PR)
