import { ChannelAlreadyClosedError, ChannelNotFoundError } from "./errors.js";
import type { CommitmentStore } from "./store.js";
import type { Channel, ChannelManager } from "./types.js";

export type CloseSchedulerTimers = {
  setTimeout: (fn: () => void, ms: number) => unknown;
  clearTimeout: (id: unknown) => void;
};

export type CloseSchedulerOptions = {
  manager: ChannelManager;
  /**
   * Optional listing source. When supplied, it must be the same store used by
   * `manager`; otherwise the scheduler could list channels the manager cannot close.
   */
  store?: CommitmentStore;
  intervalMs: number;
  jitterRatio?: number;
  concurrency?: number;
  onClosed?: (result: {
    channelId: string;
    settlementTxHash: string;
    returnedRemainder: string;
  }) => void;
  onError?: (error: Error, channelId: string) => void;
  clock?: () => number;
  timers?: CloseSchedulerTimers;
  random?: () => number;
};

export type CloseScheduler = {
  start(): void;
  stop(options?: { timeoutMs?: number; signal?: AbortSignal }): Promise<void>;
  runOnce(): Promise<void>;
  closeAll(): Promise<CloseAllResult>;
};

export type CloseAllResult = {
  outcomes: ReadonlyArray<
    | { kind: "closed"; channelId: string; settlementTxHash: string; returnedRemainder: string }
    | { kind: "skipped"; channelId: string; reason: string }
    | { kind: "error"; channelId: string; error: Error }
  >;
};

const DEFAULT_JITTER_RATIO = 0.2;
const DEFAULT_CONCURRENCY = 1;
const DEFAULT_BACKOFF_MS = 1000;
const MAX_BACKOFF_MS = 60_000;

function toError(raw: unknown): Error {
  return raw instanceof Error ? raw : new Error(String(raw));
}

function validateOptions(options: CloseSchedulerOptions): void {
  if (!Number.isFinite(options.intervalMs) || options.intervalMs <= 0) {
    throw new RangeError(`intervalMs must be a positive number, got ${String(options.intervalMs)}`);
  }
  const jitter = options.jitterRatio ?? DEFAULT_JITTER_RATIO;
  if (!Number.isFinite(jitter) || jitter < 0 || jitter > 1) {
    throw new RangeError(`jitterRatio must be between 0 and 1, got ${String(jitter)}`);
  }
  const concurrency = options.concurrency ?? DEFAULT_CONCURRENCY;
  if (!Number.isInteger(concurrency) || concurrency < 1) {
    throw new RangeError(`concurrency must be an integer >= 1, got ${String(concurrency)}`);
  }
}

function unrefTimer(handle: unknown): void {
  if (
    handle !== null &&
    typeof handle === "object" &&
    "unref" in handle &&
    typeof (handle as { unref?: unknown }).unref === "function"
  ) {
    (handle as { unref: () => unknown }).unref();
  }
}

async function listAllOpenChannels(
  source: Pick<ChannelManager, "listChannels">,
): Promise<Channel[]> {
  const out: Channel[] = [];
  let cursor: string | undefined;
  for (let guard = 0; guard < 10_000; guard += 1) {
    const page = await source.listChannels(
      cursor === undefined ? { status: "open" } : { status: "open", cursor },
    );
    out.push(...page.channels);
    if (page.nextCursor === undefined) return out;
    cursor = page.nextCursor;
  }
  throw new Error("channel listing did not terminate");
}

export function createCloseScheduler(options: CloseSchedulerOptions): CloseScheduler {
  validateOptions(options);

  const intervalMs = options.intervalMs;
  const jitterRatio = options.jitterRatio ?? DEFAULT_JITTER_RATIO;
  const concurrency = options.concurrency ?? DEFAULT_CONCURRENCY;
  const clock = options.clock ?? (() => Date.now());
  const random = options.random ?? Math.random;
  const channelSource = options.store ?? options.manager;
  const timers: CloseSchedulerTimers = options.timers ?? {
    setTimeout: (fn, ms) => globalThis.setTimeout(fn, ms),
    clearTimeout: (id) => globalThis.clearTimeout(id as ReturnType<typeof globalThis.setTimeout>),
  };

  let timer: unknown;
  let stopped = false;
  let started = false;
  let activeRun: Promise<void> | undefined;

  const backoffUntil = new Map<string, number>();
  const backoffMs = new Map<string, number>();

  function nextDelay(): number {
    const jitter = Math.floor(intervalMs * jitterRatio * random());
    return intervalMs + jitter;
  }

  function scheduleNext(): void {
    if (!started || stopped) return;
    timer = timers.setTimeout(() => {
      timer = undefined;
      void tick();
    }, nextDelay());
    unrefTimer(timer);
  }

  async function runWithConcurrency<T>(
    items: readonly T[],
    limit: number,
    fn: (item: T) => Promise<void>,
  ): Promise<void> {
    let index = 0;
    const workers = Array.from({ length: Math.min(limit, items.length) }, async () => {
      for (;;) {
        const current = index;
        index += 1;
        if (current >= items.length) return;
        await fn(items[current] as T);
      }
    });
    await Promise.all(workers);
  }

  async function closeOne(channelId: string): Promise<void> {
    try {
      const result = await options.manager.close(channelId);
      backoffUntil.delete(channelId);
      backoffMs.delete(channelId);
      options.onClosed?.(result);
    } catch (raw) {
      const error = toError(raw);
      if (error instanceof ChannelAlreadyClosedError) {
        backoffUntil.delete(channelId);
        backoffMs.delete(channelId);
        return;
      }
      if (error instanceof ChannelNotFoundError) {
        backoffUntil.delete(channelId);
        backoffMs.delete(channelId);
        return;
      }
      const prev = backoffMs.get(channelId) ?? DEFAULT_BACKOFF_MS;
      const next = Math.min(prev * 2, MAX_BACKOFF_MS);
      backoffMs.set(channelId, next);
      backoffUntil.set(channelId, clock() + prev);
      options.onError?.(error, channelId);
    }
  }

  async function evaluateChannels(): Promise<void> {
    const channels = await listAllOpenChannels(channelSource);
    const nowMs = clock();
    const due: string[] = [];
    for (const channel of channels) {
      const until = backoffUntil.get(channel.id);
      if (until !== undefined && until > nowMs) continue;
      let should: boolean;
      try {
        should = await options.manager.shouldClose(channel.id);
      } catch (raw) {
        const error = toError(raw);
        if (error instanceof ChannelNotFoundError || error instanceof ChannelAlreadyClosedError) {
          continue;
        }
        options.onError?.(error, channel.id);
        continue;
      }
      if (should) due.push(channel.id);
    }
    await runWithConcurrency(due, concurrency, async (channelId) => {
      if (stopped) return;
      await closeOne(channelId);
    });
  }

  function runOnce(): Promise<void> {
    if (stopped) return Promise.resolve();
    if (activeRun) return activeRun;
    const current = evaluateChannels().finally(() => {
      if (activeRun === current) activeRun = undefined;
    });
    activeRun = current;
    return current;
  }

  async function tick(): Promise<void> {
    if (stopped) return;
    try {
      await runOnce();
    } catch (raw) {
      options.onError?.(toError(raw), "*");
    } finally {
      scheduleNext();
    }
  }

  async function closeAll(): Promise<CloseAllResult> {
    const channels = await listAllOpenChannels(channelSource);
    // Each worker writes to its own slot, so the outcomes come back in listing
    // order however the concurrent closes finish.
    const outcomes: Array<CloseAllResult["outcomes"][number] | undefined> = new Array(
      channels.length,
    );
    const slotOf = new Map(channels.map((channel, index) => [channel.id, index]));
    await runWithConcurrency(channels, concurrency, async (channel) => {
      const slot = slotOf.get(channel.id) ?? 0;
      try {
        const result = await options.manager.close(channel.id);
        outcomes[slot] = { kind: "closed", ...result };
        options.onClosed?.(result);
      } catch (raw) {
        const error = toError(raw);
        if (error instanceof ChannelAlreadyClosedError) {
          outcomes[slot] = { kind: "skipped", channelId: channel.id, reason: error.message };
          return;
        }
        outcomes[slot] = { kind: "error", channelId: channel.id, error };
        options.onError?.(error, channel.id);
      }
    });
    return { outcomes: outcomes.filter((outcome) => outcome !== undefined) };
  }

  function start(): void {
    if (started && !stopped) return;
    started = true;
    stopped = false;
    scheduleNext();
  }

  async function stop(stopOptions?: { timeoutMs?: number; signal?: AbortSignal }): Promise<void> {
    if ((!started || stopped) && !activeRun) return;
    stopped = true;
    started = false;
    if (timer !== undefined) {
      timers.clearTimeout(timer);
      timer = undefined;
    }
    const inFlight = activeRun;
    if (!inFlight) return;

    const timeoutMs = stopOptions?.timeoutMs;
    const signal = stopOptions?.signal;
    if (timeoutMs === undefined && signal === undefined) {
      await inFlight;
      return;
    }

    await new Promise<void>((resolve, reject) => {
      let done = false;
      const finish = (fn: () => void): void => {
        if (done) return;
        done = true;
        if (timeoutHandle !== undefined) timers.clearTimeout(timeoutHandle);
        if (signal) signal.removeEventListener("abort", onAbort);
        fn();
      };
      const onAbort = (): void => {
        const reason = signal?.reason;
        finish(() =>
          reject(reason instanceof Error ? reason : new Error(String(reason ?? "aborted"))),
        );
      };
      let timeoutHandle: unknown;
      if (timeoutMs !== undefined) {
        timeoutHandle = timers.setTimeout(() => {
          finish(() => reject(new Error(`close scheduler stop timed out after ${timeoutMs}ms`)));
        }, timeoutMs);
        unrefTimer(timeoutHandle);
      }
      if (signal) {
        if (signal.aborted) {
          onAbort();
          return;
        }
        signal.addEventListener("abort", onAbort, { once: true });
      }
      inFlight.then(
        () => finish(resolve),
        (err) => finish(() => reject(err)),
      );
    });
  }

  return { start, stop, runOnce, closeAll };
}
