import { describe, expect, it, vi } from "vitest";
import {
  type ChannelWatchRpc,
  createChannelWatchtower,
  type WatchtowerChannel,
} from "./channel-watchtower.js";

const channel: WatchtowerChannel = {
  channelId: "CCHANNEL",
  network: "testnet",
  refundWaitingPeriod: 20,
  voucher: { cumulativeAmount: "42", commitment: "sig" },
};

function harness() {
  let event:
    | ((value: {
        type: "close_start" | "close";
        effectiveAtLedger: number;
        currentLedger: number;
      }) => void)
    | undefined;
  let currentLedger = 10;
  const rpc: ChannelWatchRpc = {
    watchChannel: vi.fn(async (input) => {
      event = input.onEvent;
      return vi.fn();
    }),
    getChannelState: vi.fn(async () => ({
      closeEffectiveAtLedger: null,
      refundWaitingPeriod: 20,
      currentLedger,
      balance: "100",
    })),
  };
  return {
    rpc,
    get event() {
      return event;
    },
    set ledger(value: number) {
      currentLedger = value;
    },
  };
}

describe("createChannelWatchtower", () => {
  it("settles the latest voucher on a future close", async () => {
    const h = harness();
    const disputes: unknown[] = [];
    const tower = createChannelWatchtower({
      registry: { list: async () => [channel] },
      settlement: {
        settle: vi.fn(async () => ({ txHash: "TX", settledAmount: "42" })),
      },
      rpc: h.rpc,
      network: "testnet",
      rpcUrl: "https://rpc.example",
      intervalMs: 1_000,
      safetyMarginLedgers: 1,
      cursorStore: { get: async () => 1, set: async () => undefined },
      onDispute: async (dispute) => {
        disputes.push(dispute);
      },
    });
    await tower.start();
    h.event?.({ type: "close_start", effectiveAtLedger: 30, currentLedger: 10 });
    await vi.waitFor(() => expect(disputes).toHaveLength(1));
    expect(disputes[0]).toMatchObject({ channelId: "CCHANNEL", settledAmount: "42", txHash: "TX" });
    await tower.stop();
  });

  it("reports a loss and submits nothing after the effective ledger", async () => {
    const h = harness();
    h.ledger = 40;
    const settle = vi.fn();
    const losses: unknown[] = [];
    const tower = createChannelWatchtower({
      registry: { list: async () => [channel] },
      settlement: { settle },
      rpc: h.rpc,
      network: "testnet",
      rpcUrl: "https://rpc.example",
      intervalMs: 1_000,
      safetyMarginLedgers: 1,
      cursorStore: { get: async () => undefined, set: async () => undefined },
      onLoss: async (loss) => {
        losses.push(loss);
      },
    });
    await tower.start();
    h.event?.({ type: "close_start", effectiveAtLedger: 30, currentLedger: 40 });
    await vi.waitFor(() => expect(losses).toHaveLength(1));
    expect(settle).not.toHaveBeenCalled();
    await tower.stop();
  });

  it("rejects a registration whose refund period cannot cover reaction time", async () => {
    const tower = createChannelWatchtower({
      registry: { list: async () => [{ ...channel, refundWaitingPeriod: 1 }] },
      settlement: { settle: async () => ({ txHash: "TX", settledAmount: "42" }) },
      rpc: harness().rpc,
      network: "testnet",
      rpcUrl: "https://rpc.example",
      intervalMs: 10_000,
      safetyMarginLedgers: 2,
      cursorStore: { get: async () => undefined, set: async () => undefined },
    });
    await expect(tower.start()).rejects.toThrow(/refundWaitingPeriod/);
  });

  it("retries settlement after a failure then reports the dispute", async () => {
    const h = harness();
    const disputes: unknown[] = [];
    const settle = vi
      .fn()
      .mockRejectedValueOnce(new Error("rpc down"))
      .mockResolvedValueOnce({ txHash: "TX2", settledAmount: "42" });
    const tower = createChannelWatchtower({
      registry: { list: async () => [channel] },
      settlement: { settle },
      rpc: h.rpc,
      network: "testnet",
      rpcUrl: "https://rpc.example",
      intervalMs: 1_000,
      safetyMarginLedgers: 1,
      // Run the retry backoff without waiting a real second.
      setTimeout: (handler) => setTimeout(handler, 0),
      cursorStore: { get: async () => undefined, set: async () => undefined },
      onDispute: async (dispute) => {
        disputes.push(dispute);
      },
    });
    await tower.start();
    h.event?.({ type: "close_start", effectiveAtLedger: 30, currentLedger: 10 });
    await vi.waitFor(() => expect(disputes).toHaveLength(1));
    expect(settle).toHaveBeenCalledTimes(2);
    await tower.stop();
  });

  it("reports a loss when settlement keeps failing past the safety margin", async () => {
    const h = harness();
    const settle = vi.fn(async () => Promise.reject(new Error("nope")));
    // The ledger moves past the safety margin only once a settle attempt failed,
    // so the result does not depend on how many times the state is read.
    h.rpc.getChannelState = vi.fn(async () => ({
      closeEffectiveAtLedger: 30,
      refundWaitingPeriod: 20,
      currentLedger: settle.mock.calls.length > 0 ? 29 : 10,
      balance: "100",
    }));
    const losses: unknown[] = [];
    const errors: unknown[] = [];
    const tower = createChannelWatchtower({
      registry: { list: async () => [channel] },
      settlement: { settle },
      rpc: h.rpc,
      network: "testnet",
      rpcUrl: "https://rpc.example",
      intervalMs: 1_000,
      safetyMarginLedgers: 1,
      // Run the retry backoff without waiting a real second.
      setTimeout: (handler) => setTimeout(handler, 0),
      cursorStore: { get: async () => undefined, set: async () => undefined },
      onLoss: async (loss) => {
        losses.push(loss);
      },
      onError: async (error) => {
        errors.push(error);
      },
    });
    await tower.start();
    h.event?.({ type: "close_start", effectiveAtLedger: 30, currentLedger: 10 });
    await vi.waitFor(() => expect(losses).toHaveLength(1));
    await vi.waitFor(() => expect(errors).toHaveLength(1));
    expect(losses[0]).toMatchObject({ reason: "settlement-failed", amountAtRisk: "100" });
    await tower.stop();
  });

  it("resumes from a persisted per-channel cursor", async () => {
    const h = harness();
    const cursors = new Map<string, number>([[channel.channelId, 77]]);
    const tower = createChannelWatchtower({
      registry: { list: async () => [channel] },
      settlement: { settle: vi.fn(async () => ({ txHash: "TX", settledAmount: "42" })) },
      rpc: h.rpc,
      network: "testnet",
      rpcUrl: "https://rpc.example",
      intervalMs: 1_000,
      safetyMarginLedgers: 1,
      cursors: {
        get: async (id) => cursors.get(id),
        set: async (id, ledger) => {
          cursors.set(id, ledger);
        },
      },
    });
    await tower.start();
    expect(h.rpc.watchChannel).toHaveBeenCalledWith(expect.objectContaining({ startLedger: 77 }));
    h.event?.({ type: "close", effectiveAtLedger: 5, currentLedger: 88 });
    await vi.waitFor(() => expect(cursors.get(channel.channelId)).toBe(88));
    await tower.stop();
  });

  it("sweep catches a missed close and settles it", async () => {
    const h = harness();
    h.rpc.getChannelState = vi.fn(async () => ({
      closeEffectiveAtLedger: 30,
      refundWaitingPeriod: 20,
      currentLedger: 10,
      balance: "100",
    }));
    const disputes: unknown[] = [];
    const tower = createChannelWatchtower({
      registry: { list: async () => [channel] },
      settlement: { settle: vi.fn(async () => ({ txHash: "TX", settledAmount: "42" })) },
      rpc: h.rpc,
      network: "testnet",
      rpcUrl: "https://rpc.example",
      intervalMs: 20,
      safetyMarginLedgers: 1,
      cursorStore: { get: async () => undefined, set: async () => undefined },
      onDispute: async (dispute) => {
        disputes.push(dispute);
      },
    });
    await tower.start();
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(disputes).toHaveLength(1);
    await tower.stop();
  });

  it("stop waits for an in-flight settle to finish", async () => {
    const h = harness();
    let resolveSettle: ((value: { txHash: string; settledAmount: string }) => void) | undefined;
    const settle = vi.fn(
      () =>
        new Promise<{ txHash: string; settledAmount: string }>((resolve) => {
          resolveSettle = resolve;
        }),
    );
    const tower = createChannelWatchtower({
      registry: { list: async () => [channel] },
      settlement: { settle },
      rpc: h.rpc,
      network: "testnet",
      rpcUrl: "https://rpc.example",
      intervalMs: 1_000,
      safetyMarginLedgers: 1,
      cursorStore: { get: async () => undefined, set: async () => undefined },
    });
    await tower.start();
    h.event?.({ type: "close_start", effectiveAtLedger: 30, currentLedger: 10 });
    await vi.waitFor(() => expect(settle).toHaveBeenCalledTimes(1));
    let stopped = false;
    const stopping = tower.stop().then(() => {
      stopped = true;
    });
    await Promise.resolve();
    expect(stopped).toBe(false);
    resolveSettle?.({ txHash: "TX", settledAmount: "42" });
    await stopping;
    expect(stopped).toBe(true);
  });
});
