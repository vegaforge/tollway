import { getChannelState, watchChannel } from "@stellar/mpp/channel/server";
import type { StellarNetwork } from "@vegaforge/tollway-core";
import type { ChannelSettler } from "./channel-settlement.js";
import type { ChannelStore } from "./channel-store.js";

export type WatchtowerChannel = {
  channelId: string;
  network: StellarNetwork;
  refundWaitingPeriod: number;
  /** The latest accepted cumulative voucher, if one exists. */
  voucher?: { cumulativeAmount: string; commitment: string };
};

export type ChannelState = {
  closeEffectiveAtLedger: number | null;
  refundWaitingPeriod: number;
  currentLedger: number;
  balance: string;
};

export type WatchtowerEvent = {
  type: "close_start" | "close";
  effectiveAtLedger: number;
  currentLedger: number;
};

export type ChannelWatchRegistry = {
  list(): Promise<readonly WatchtowerChannel[]>;
};

export type WatchtowerCursorStore = {
  get(): Promise<number | undefined>;
  set(ledger: number): Promise<void>;
};

/** Persists the last processed ledger per watched channel. */
export type WatchtowerCursorMap = {
  get(channelId: string): Promise<number | undefined>;
  set(channelId: string, ledger: number): Promise<void>;
};

export type ChannelWatchRpc = {
  watchChannel(input: {
    channel: string;
    network: StellarNetwork;
    rpcUrl: string;
    intervalMs: number;
    startLedger?: number;
    onEvent(event: WatchtowerEvent): void | Promise<void>;
    onError(error: unknown): void | Promise<void>;
    signal: AbortSignal;
  }): Promise<() => void> | (() => void);
  getChannelState(input: {
    channel: string;
    network: StellarNetwork;
    rpcUrl: string;
  }): Promise<ChannelState>;
};

export type ChannelWatchSettlement = {
  settle(input: {
    channelId: string;
    cumulativeAmount: string;
    commitment: string;
  }): Promise<{ txHash: string; settledAmount: string }>;
};

export type ChannelDispute = {
  channelId: string;
  effectiveAtLedger: number;
  currentLedger: number;
  settledAmount: string;
  txHash: string;
};

export type ChannelLoss = {
  channelId: string;
  effectiveAtLedger: number;
  currentLedger: number;
  amountAtRisk: string;
  reason: "already-effective" | "settlement-failed";
};

export type CreateChannelWatchtowerOptions = {
  registry: ChannelWatchRegistry;
  settlement: ChannelWatchSettlement;
  rpc: ChannelWatchRpc;
  network: StellarNetwork;
  rpcUrl: string;
  intervalMs: number;
  safetyMarginLedgers: number;
  /**
   * Cursor persistence. Use `cursorStore` for one shared cursor, or
   * `cursors` to persist the last processed ledger per channel.
   */
  cursorStore?: WatchtowerCursorStore;
  cursors?: WatchtowerCursorMap;
  /**
   * Maximum channels watched concurrently. Extra channels are still checked by
   * the sweep, but no live `watchChannel` loop is started for them. Defaults to
   * no cap.
   */
  maxConcurrentWatchers?: number;
  onDispute?(dispute: ChannelDispute): void | Promise<void>;
  onLoss?(loss: ChannelLoss): void | Promise<void>;
  onError?(error: unknown, channelId?: string): void | Promise<void>;
  /** Injectable timer for deterministic tests. */
  setTimeout?(callback: () => void, delayMs: number): ReturnType<typeof setTimeout>;
  clearTimeout?(handle: ReturnType<typeof setTimeout>): void;
};

export type ChannelWatchtower = {
  start(): Promise<void>;
  stop(): Promise<void>;
};

const MPP_NETWORK: Record<StellarNetwork, "stellar:testnet" | "stellar:pubnet"> = {
  testnet: "stellar:testnet",
  mainnet: "stellar:pubnet",
};

/** Adapter for the pinned `@stellar/mpp@0.7.1` watcher and state simulation APIs. */
export function createStellarChannelWatchRpc(simulationTimeoutMs?: number): ChannelWatchRpc {
  return {
    watchChannel(input) {
      return watchChannel({
        channel: input.channel,
        network: MPP_NETWORK[input.network],
        rpcUrl: input.rpcUrl,
        intervalMs: input.intervalMs,
        startLedger: input.startLedger,
        signal: input.signal,
        onEvent(event) {
          if (event.type !== "close") return;
          void input.onEvent({
            type: event.effectiveAtLedger > event.ledger ? "close_start" : "close",
            effectiveAtLedger: event.effectiveAtLedger,
            currentLedger: event.ledger,
          });
        },
        onError: input.onError,
      });
    },
    async getChannelState(input) {
      const state = await getChannelState({
        channel: input.channel,
        network: MPP_NETWORK[input.network],
        rpcUrl: input.rpcUrl,
        simulationTimeoutMs,
      });
      return {
        closeEffectiveAtLedger: state.closeEffectiveAtLedger,
        refundWaitingPeriod: state.refundWaitingPeriod,
        currentLedger: state.currentLedger,
        balance: state.balance.toString(),
      };
    },
  };
}

const DEFAULT_BACKOFF_MS = 250;

export function createChannelWatchtower(
  options: CreateChannelWatchtowerOptions,
): ChannelWatchtower {
  if (!Number.isSafeInteger(options.intervalMs) || options.intervalMs <= 0) {
    throw new TypeError("intervalMs must be a positive integer");
  }
  if (!Number.isSafeInteger(options.safetyMarginLedgers) || options.safetyMarginLedgers < 0) {
    throw new TypeError("safetyMarginLedgers must be a non-negative integer");
  }
  if (
    options.maxConcurrentWatchers !== undefined &&
    (!Number.isSafeInteger(options.maxConcurrentWatchers) || options.maxConcurrentWatchers <= 0)
  ) {
    throw new TypeError("maxConcurrentWatchers must be a positive integer");
  }
  if (!options.cursorStore && !options.cursors) {
    throw new TypeError("a cursorStore or cursors map is required");
  }

  const controller = new AbortController();
  const stopTimers = new Set<ReturnType<typeof setTimeout>>();
  const stops = new Map<string, () => void>();
  const inFlight = new Set<Promise<void>>();
  let started = false;
  let sweepTimer: ReturnType<typeof setInterval> | undefined;

  const setTimer = options.setTimeout ?? setTimeout;
  const clearTimer = options.clearTimeout ?? clearTimeout;
  const sharedCursor = options.cursorStore;
  const cursorFor = (channelId: string): WatchtowerCursorStore => ({
    get: async () =>
      options.cursors ? options.cursors.get(channelId) : sharedCursor?.get(),
    set: async (ledger) => {
      if (options.cursors) return options.cursors.set(channelId, ledger);
      if (!sharedCursor) throw new Error("cursor store is not configured");
      return sharedCursor.set(ledger);
    },
  });

  async function reportError(error: unknown, channelId?: string): Promise<void> {
    await options.onError?.(error, channelId);
  }

  async function settleBeforeClose(
    channel: WatchtowerChannel,
    event: WatchtowerEvent,
  ): Promise<void> {
    const state = await options.rpc.getChannelState({
      channel: channel.channelId,
      network: channel.network,
      rpcUrl: options.rpcUrl,
    });
    const effectiveAtLedger = event.effectiveAtLedger;
    const currentLedger = Math.max(event.currentLedger, state.currentLedger);
    const voucher = channel.voucher;
    if (effectiveAtLedger <= currentLedger) {
      await options.onLoss?.({
        channelId: channel.channelId,
        effectiveAtLedger,
        currentLedger,
        amountAtRisk: state.balance,
        reason: "already-effective",
      });
      return;
    }
    if (!voucher) return;

    const deadline = effectiveAtLedger - options.safetyMarginLedgers;
    let delay = DEFAULT_BACKOFF_MS;
    let lastError: unknown;
    while (!controller.signal.aborted) {
      const latest = await options.rpc.getChannelState({
        channel: channel.channelId,
        network: channel.network,
        rpcUrl: options.rpcUrl,
      });
      if (latest.currentLedger >= deadline) break;
      try {
        const settled = await options.settlement.settle({
          channelId: channel.channelId,
          cumulativeAmount: voucher.cumulativeAmount,
          commitment: voucher.commitment,
        });
        await options.onDispute?.({
          channelId: channel.channelId,
          effectiveAtLedger,
          currentLedger: latest.currentLedger,
          settledAmount: settled.settledAmount,
          txHash: settled.txHash,
        });
        return;
      } catch (error) {
        lastError = error;
      }
      await new Promise<void>((resolve) => {
        let handle: ReturnType<typeof setTimeout> | undefined;
        const finish = (): void => {
          controller.signal.removeEventListener("abort", finish);
          if (handle !== undefined) {
            stopTimers.delete(handle);
            clearTimer(handle);
          }
          resolve();
        };
        handle = setTimer(() => {
          if (handle !== undefined) stopTimers.delete(handle);
          controller.signal.removeEventListener("abort", finish);
          resolve();
        }, delay);
        stopTimers.add(handle);
        controller.signal.addEventListener("abort", finish, { once: true });
      });
      delay = Math.min(delay * 2, options.intervalMs);
    }

    if (!controller.signal.aborted) {
      await options.onLoss?.({
        channelId: channel.channelId,
        effectiveAtLedger,
        currentLedger: (
          await options.rpc.getChannelState({
            channel: channel.channelId,
            network: channel.network,
            rpcUrl: options.rpcUrl,
          })
        ).currentLedger,
        amountAtRisk: state.balance,
        reason: "settlement-failed",
      });
      if (lastError !== undefined) await reportError(lastError, channel.channelId);
    }
  }

  async function handleEvent(channel: WatchtowerChannel, event: WatchtowerEvent): Promise<void> {
    await cursorFor(channel.channelId).set(event.currentLedger);
    if (event.type === "close_start") {
      const task = settleBeforeClose(channel, event);
      inFlight.add(task);
      try {
        await task;
      } finally {
        inFlight.delete(task);
      }
      return;
    }
    stops.get(channel.channelId)?.();
    stops.delete(channel.channelId);
  }

  const settling = new Set<string>();

  async function settleIfNeeded(channel: WatchtowerChannel, event: WatchtowerEvent): Promise<void> {
    if (settling.has(channel.channelId) || controller.signal.aborted) return;
    settling.add(channel.channelId);
    try {
      await handleEvent(channel, event);
    } finally {
      settling.delete(channel.channelId);
    }
  }

  async function sweep(channels: readonly WatchtowerChannel[]): Promise<void> {
    for (const channel of channels) {
      if (controller.signal.aborted) return;
      try {
        const state = await options.rpc.getChannelState({
          channel: channel.channelId,
          network: channel.network,
          rpcUrl: options.rpcUrl,
        });
        if (state.closeEffectiveAtLedger !== null) {
          await settleIfNeeded(channel, {
            type: "close_start",
            effectiveAtLedger: state.closeEffectiveAtLedger,
            currentLedger: state.currentLedger,
          });
        }
      } catch (error) {
        await reportError(error, channel.channelId);
      }
    }
  }

  return {
    async start(): Promise<void> {
      if (started) return;
      started = true;
      const channels = await options.registry.list();
      let smallestRefundPeriod = Number.MAX_SAFE_INTEGER;
      for (const [index, channel] of channels.entries()) {
        smallestRefundPeriod = Math.min(smallestRefundPeriod, channel.refundWaitingPeriod);
        if (
          channel.refundWaitingPeriod <
          Math.ceil(options.intervalMs / 5000) + options.safetyMarginLedgers
        ) {
          throw new TypeError(
            `channel ${channel.channelId} refundWaitingPeriod is too short for the watcher interval and safety margin`,
          );
        }
        const capped =
          options.maxConcurrentWatchers !== undefined && index >= options.maxConcurrentWatchers;
        if (capped) continue;
        const startLedger = await cursorFor(channel.channelId).get();
        const stop = await options.rpc.watchChannel({
          channel: channel.channelId,
          network: channel.network,
          rpcUrl: options.rpcUrl,
          intervalMs: options.intervalMs,
          startLedger,
          signal: controller.signal,
          onEvent: (event) => {
            void settleIfNeeded(channel, event).catch((error) =>
              reportError(error, channel.channelId),
            );
          },
          onError: (error) => reportError(error, channel.channelId),
        });
        stops.set(channel.channelId, stop);
      }
      if (channels.length > 0) {
        const sweepMs = Math.max(
          options.intervalMs,
          (smallestRefundPeriod - options.safetyMarginLedgers) * 5_000,
        );
        sweepTimer = setInterval(() => {
          const initialSweep = sweep(channels);
          void initialSweep;
        }, sweepMs);
        if (typeof sweepTimer === "object" && sweepTimer !== null && "unref" in sweepTimer) {
          sweepTimer.unref();
        }
        await sweep(channels);
      }
    },
    async stop(): Promise<void> {
      controller.abort();
      if (sweepTimer !== undefined) clearInterval(sweepTimer);
      for (const stop of stops.values()) stop();
      for (const handle of stopTimers) clearTimer(handle);
      await Promise.all(inFlight);
      stops.clear();
      stopTimers.clear();
    },
  };
}

/** Lists open channels from a {@link ChannelStore} for the watchtower. */
export function createChannelStoreWatchRegistry(store: ChannelStore): ChannelWatchRegistry {
  return {
    async list() {
      const records = await store.list();
      return records
        .filter((record) => record.status === "open")
        .map((record) => ({
          channelId: record.channelId,
          network: record.network,
          refundWaitingPeriod: record.refundWaitingPeriod,
          ...(record.latest
            ? {
                voucher: {
                  cumulativeAmount: record.latest.cumulativeAmount,
                  commitment: record.latest.signature,
                },
              }
            : {}),
        }));
    },
  };
}

/** Adapts a {@link ChannelSettler} to the watchtower settlement interface. */
export function createChannelSettlerWatchSettlement(
  settler: Pick<ChannelSettler, "settle">,
): ChannelWatchSettlement {
  return {
    async settle(input) {
      const outcome = await settler.settle(input.channelId);
      if (outcome.status === "closed" || outcome.status === "already-closed") {
        if (!outcome.record) {
          throw new Error(`channel ${input.channelId} closed without a settlement record`);
        }
        return { txHash: outcome.record.txHash, settledAmount: outcome.record.settledAmount };
      }
      throw new Error(`channel ${input.channelId} settlement not completed: ${outcome.status}`);
    },
  };
}

/** Enforces the watchtower reaction-time rule at registration time. */
export function assertWatchtowerRefundWindow(input: {
  channelId: string;
  refundWaitingPeriod: number;
  intervalMs: number;
  safetyMarginLedgers: number;
}): void {
  const minimum = Math.ceil(input.intervalMs / 5000) + input.safetyMarginLedgers;
  if (input.refundWaitingPeriod < minimum) {
    throw new TypeError(
      `channel ${input.channelId} refundWaitingPeriod is too short for the watcher interval and safety margin`,
    );
  }
}
