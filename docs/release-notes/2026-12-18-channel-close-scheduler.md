---
date: 2026-12-18
feature: Background close scheduler for open channels
scope: feat
packages: ["@vegaforge/tollway-channels"]
scenario-impact: none
---

# Channel close scheduler

## What changed

- Added `createCloseScheduler` to `@vegaforge/tollway-channels`. It periodically lists open channels, evaluates `shouldClose`, and closes channels whose policy fires.
- The scheduler exposes `start()`, `stop()`, and `runOnce()`. `runOnce()` can be driven by an external cron; `start()` schedules jittered, non-overlapping ticks.
- Added `closeAll()` for session-end/shutdown to close every open channel and report per-channel outcomes.
- Close failures are reported via `onError` and retried on later ticks with per-channel backoff. A close already in progress is treated as non-fatal.
- Timers are unref'd when the runtime supports it so a scheduler alone does not keep a Node process alive.

## Why

`ChannelManager.shouldClose()` implemented the drawdown and idle-timeout heuristics, but nothing called it. Idle channels lock a funder's deposit until closed, so operators needed a built-in scheduler.

## Compatibility

- Additive API in `@vegaforge/tollway-channels`; no existing behaviour changes.
- Two schedulers sharing a store may both attempt a close, but the store's status compare-and-set allows only one close to settle.

## Verification

- `packages/channels/src/scheduler.test.ts`
- `./scripts/preflight.sh`
