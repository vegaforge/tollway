# Channel close scheduler

`shouldClose` decides whether an open channel has reached its drawdown or idle-timeout limit. `createCloseScheduler` is the background caller that turns that decision into closes.

## When to use it

- **Long-lived process**: call `start()` when the process starts and `await stop()` during shutdown.
- **External cron / serverless tick**: call `runOnce()` from the cron handler. Each call evaluates open channels once and returns after close attempts finish.

## Behaviour

- Evaluates open channels via `manager.listChannels({ status: "open" })`.
- Calls `manager.shouldClose(channelId)` and closes channels that return `true`.
- Ticks do not overlap; the next delay is scheduled after a tick finishes.
- Delay is `intervalMs + random(0, intervalMs * jitterRatio)` to spread wake-ups across processes.
- Timers are `unref()`'d when supported, so a scheduler alone does not keep a Node process alive. On runtimes without `unref`, the timer may keep the event loop alive until `stop()`.
- `stop()` prevents new closes and waits for in-flight work. Pass `timeoutMs` or an `AbortSignal` to bound shutdown.
- Close failures are reported to `onError(error, channelId)` and retried on later ticks with per-channel exponential backoff (capped). One failing channel does not block others.
- Channels already closing/closed are skipped; concurrent schedulers over a shared store rely on the store status compare-and-set so a channel is closed once.
- `closeAll()` closes every open channel (ignoring heuristics) and returns per-channel outcomes for session end.

## Example

```ts
import { createChannelManager, createCloseScheduler } from "@vegaforge/tollway-channels";

const scheduler = createCloseScheduler({
  manager,
  intervalMs: 60_000,
  jitterRatio: 0.2,
  concurrency: 2,
  onError: (error, channelId) => console.error("close failed", { channelId, error }),
});

scheduler.start();
process.on("SIGTERM", async () => {
  await scheduler.stop({ timeoutMs: 30_000 });
});
```
