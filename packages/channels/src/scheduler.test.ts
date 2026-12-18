import { describe, expect, it, vi } from "vitest";
import type { MppChannelAdapter } from "./adapter.js";
import { CloseNotSubmittedError } from "./errors.js";
import { createChannelManager } from "./manager.js";
import { createCloseScheduler } from "./scheduler.js";
import { createMemoryCommitmentStore } from "./store.js";

const OPEN = {
  counterparty: "GSERVICE",
  asset: "CUSDC",
  deposit: "1000",
  network: "testnet" as const,
};

function deferred() {
  let resolve!: () => void;
  const promise = new Promise<void>((complete) => {
    resolve = complete;
  });
  return { promise, resolve };
}

function adapter(
  close: (channelId: string) => Promise<void> | void = () => {},
): MppChannelAdapter & { closeCalls: string[] } {
  const closeCalls: string[] = [];
  let n = 0;
  return {
    closeCalls,
    async openChannel() {
      n += 1;
      return { channelId: `C${n}`, openTxHash: `tx-open-${n}` };
    },
    async getChannelState() {
      return { balance: "1000", currentLedger: 100 };
    },
    async getState() {
      return { balance: "1000", currentLedger: 100, refundWaitingPeriod: 50 };
    },
    async startClose() {
      return { txHash: "tx-start", closeEffectiveAtLedger: 150 };
    },
    async refund() {
      return { txHash: "tx-refund", refundedAmount: "1000" };
    },
    async findChannelSettlement() {
      return null;
    },
    async signCommitment(input) {
      return { commitment: `sig:${input.cumulativeAmount}` };
    },
    async closeChannel(input) {
      closeCalls.push(input.channelId);
      await close(input.channelId);
      const settledAmount = input.cumulativeAmount;
      return {
        settlementTxHash: `tx-close-${input.channelId}`,
        settledAmount,
        returnedRemainder: (BigInt(input.deposit) - BigInt(settledAmount)).toString(),
      };
    },
  };
}

function fakeTimers() {
  let now = Date.parse("2026-01-01T00:00:00.000Z");
  const tasks: Array<{ id: number; at: number; fn: () => void }> = [];
  let nextId = 1;
  let drain: (() => Promise<void>) | undefined;
  return {
    now: () => now,
    setDrain(fn: () => Promise<void>) {
      drain = fn;
    },
    setNow(value: number) {
      now = value;
    },
    setTimeout(fn: () => void, ms: number) {
      const id = nextId++;
      tasks.push({ id, at: now + ms, fn });
      return { id, unref: vi.fn() };
    },
    clearTimeout(handle: unknown) {
      const id = (handle as { id: number }).id;
      const idx = tasks.findIndex((t) => t.id === id);
      if (idx >= 0) tasks.splice(idx, 1);
    },
    async advance(ms: number) {
      const target = now + ms;
      for (;;) {
        tasks.sort((a, b) => a.at - b.at);
        const next = tasks[0];
        if (!next || next.at > target) break;
        tasks.shift();
        now = next.at;
        next.fn();
        if (drain) await drain();
        await Promise.resolve();
        await Promise.resolve();
        await Promise.resolve();
      }
      now = target;
      if (drain) await drain();
      await Promise.resolve();
      await Promise.resolve();
    },
    pendingCount() {
      return tasks.length;
    },
  };
}

describe("createCloseScheduler", () => {
  it("rejects invalid options", () => {
    const manager = createChannelManager({ adapter: adapter() });
    expect(() => createCloseScheduler({ manager, intervalMs: 0 })).toThrow(RangeError);
    expect(() => createCloseScheduler({ manager, intervalMs: 100, jitterRatio: 2 })).toThrow(
      RangeError,
    );
    expect(() => createCloseScheduler({ manager, intervalMs: 100, concurrency: 0 })).toThrow(
      RangeError,
    );
  });

  it("closes only channels whose policy fires", async () => {
    const ad = adapter();
    const store = createMemoryCommitmentStore();
    const manager = createChannelManager({
      adapter: ad,
      store,
      closePolicy: { drawdownThreshold: 0.8 },
    });
    const rich = await manager.open({ ...OPEN, deposit: "1000" });
    const spent = await manager.open({ ...OPEN, deposit: "100" });
    await manager.commit(spent.id, "90");

    const scheduler = createCloseScheduler({
      manager,
      intervalMs: 1000,
      jitterRatio: 0,
      random: () => 0,
    });
    await scheduler.runOnce();

    expect(ad.closeCalls).toEqual([spent.id]);
    expect((await manager.get(rich.id))?.status).toBe("open");
    expect((await manager.get(spent.id))?.status).toBe("closed");
  });

  it("does not overlap ticks when a close is slow", async () => {
    const timers = fakeTimers();
    let inFlight = 0;
    let maxInFlight = 0;
    const entered = deferred();
    const release = deferred();
    const ad = adapter(async () => {
      inFlight += 1;
      maxInFlight = Math.max(maxInFlight, inFlight);
      entered.resolve();
      await release.promise;
      inFlight -= 1;
    });
    const store = createMemoryCommitmentStore();
    const manager = createChannelManager({
      adapter: ad,
      store,
      closePolicy: { idleTimeoutSeconds: 0 },
      now: () => new Date(timers.now()).toISOString(),
    });
    await manager.open(OPEN);

    const scheduler = createCloseScheduler({
      manager,
      intervalMs: 100,
      jitterRatio: 0,
      random: () => 0,
      timers,
      clock: timers.now,
    });
    scheduler.start();
    await timers.advance(100);
    await entered.promise;
    await timers.advance(500);
    expect(maxInFlight).toBe(1);
    expect(ad.closeCalls.length).toBe(1);

    release.resolve();
    await scheduler.stop();
    expect(ad.closeCalls.length).toBe(1);
  });

  it("jitter keeps delay within [interval, interval*(1+jitterRatio)]", async () => {
    const timers = fakeTimers();
    const delays: number[] = [];
    const origSet = timers.setTimeout.bind(timers);
    const timersSpy = {
      ...timers,
      setTimeout(fn: () => void, ms: number) {
        delays.push(ms);
        return origSet(fn, ms);
      },
    };
    const manager = createChannelManager({
      adapter: adapter(),
      closePolicy: { idleTimeoutSeconds: 9999 },
    });
    const scheduler = createCloseScheduler({
      manager,
      intervalMs: 1000,
      jitterRatio: 0.2,
      random: () => 0.5,
      timers: timersSpy,
      clock: timers.now,
    });
    scheduler.start();
    expect(delays[0]).toBe(1100);
    await scheduler.stop();
  });

  it("stop() waits for an in-flight close and prevents new ticks", async () => {
    const timers = fakeTimers();
    const entered = deferred();
    const release = deferred();
    const ad = adapter(async () => {
      entered.resolve();
      await release.promise;
    });
    const manager = createChannelManager({
      adapter: ad,
      closePolicy: { idleTimeoutSeconds: 0 },
      now: () => new Date(timers.now()).toISOString(),
    });
    await manager.open(OPEN);
    const scheduler = createCloseScheduler({
      manager,
      intervalMs: 100,
      jitterRatio: 0,
      random: () => 0,
      timers,
      clock: timers.now,
    });
    scheduler.start();
    await timers.advance(100);
    await entered.promise;
    let stopped = false;
    const stopPromise = scheduler.stop().then(() => {
      stopped = true;
    });
    await Promise.resolve();
    expect(stopped).toBe(false);
    release.resolve();
    await stopPromise;
    expect(stopped).toBe(true);
    expect(ad.closeCalls).toEqual(["C1"]);
    await timers.advance(1000);
    expect(ad.closeCalls).toEqual(["C1"]);
  });

  it("stop() is safe to call twice", async () => {
    const manager = createChannelManager({ adapter: adapter() });
    const scheduler = createCloseScheduler({ manager, intervalMs: 100, jitterRatio: 0 });
    scheduler.start();
    await scheduler.stop();
    await scheduler.stop();
  });

  it("coalesces concurrent runOnce calls and stop waits for them", async () => {
    const entered = deferred();
    const release = deferred();
    const ad = adapter(async () => {
      entered.resolve();
      await release.promise;
    });
    const manager = createChannelManager({
      adapter: ad,
      closePolicy: { idleTimeoutSeconds: 0 },
      now: () => "2026-01-01T00:10:00.000Z",
    });
    await manager.open(OPEN);
    const scheduler = createCloseScheduler({ manager, intervalMs: 100 });
    const firstRun = scheduler.runOnce();
    const secondRun = scheduler.runOnce();
    await entered.promise;
    const stopPromise = scheduler.stop();
    let stopped = false;
    void stopPromise.then(() => {
      stopped = true;
    });
    await Promise.resolve();
    expect(stopped).toBe(false);
    release.resolve();
    await Promise.all([firstRun, secondRun, stopPromise]);
    expect(stopped).toBe(true);
    expect(ad.closeCalls).toEqual(["C1"]);
  });

  it("unrefs the timer so it does not keep the process alive", async () => {
    const handles: Array<{ unref: ReturnType<typeof vi.fn> }> = [];
    const timers = fakeTimers();
    const wrapped = {
      ...timers,
      setTimeout(fn: () => void, ms: number) {
        const h = timers.setTimeout(fn, ms) as { id: number; unref: ReturnType<typeof vi.fn> };
        handles.push(h);
        return h;
      },
    };
    const manager = createChannelManager({
      adapter: adapter(),
      closePolicy: { idleTimeoutSeconds: 9999 },
    });
    const scheduler = createCloseScheduler({
      manager,
      intervalMs: 1000,
      jitterRatio: 0,
      random: () => 0,
      timers: wrapped,
      clock: timers.now,
    });
    scheduler.start();
    expect(handles.length).toBe(1);
    expect(handles.at(0)?.unref).toHaveBeenCalled();
    await scheduler.stop();
  });

  it("stop() can time out", async () => {
    const timers = fakeTimers();
    const entered = deferred();
    const slowAdapter = adapter(async () => {
      entered.resolve();
      await new Promise<void>(() => {});
    });
    const slowManager = createChannelManager({
      adapter: slowAdapter,
      closePolicy: { idleTimeoutSeconds: 0 },
      now: () => new Date(timers.now()).toISOString(),
    });
    await slowManager.open(OPEN);
    const scheduler = createCloseScheduler({
      manager: slowManager,
      intervalMs: 100,
      jitterRatio: 0,
      random: () => 0,
      timers,
      clock: timers.now,
    });
    scheduler.start();
    await timers.advance(100);
    await entered.promise;
    const stopPromise = scheduler.stop({ timeoutMs: 50 });
    const timeoutCheck = expect(stopPromise).rejects.toThrow(/timed out/);
    await timers.advance(50);
    await timeoutCheck;
  });

  it("reports a failing close and backs off before retrying it", async () => {
    const timers = fakeTimers();
    let fail = true;
    const errors: string[] = [];
    const ad = adapter(async (id) => {
      if (fail) throw new CloseNotSubmittedError(id, new Error("boom"));
    });
    const store = createMemoryCommitmentStore();
    const manager = createChannelManager({
      adapter: ad,
      store,
      closePolicy: { idleTimeoutSeconds: 0 },
      now: () => new Date(timers.now()).toISOString(),
    });
    await manager.open(OPEN);
    const scheduler = createCloseScheduler({
      manager,
      intervalMs: 100,
      jitterRatio: 0,
      random: () => 0,
      timers,
      clock: timers.now,
      onError: (err, id) => errors.push(`${id}:${err.message}`),
    });

    await scheduler.runOnce();
    expect(errors).toHaveLength(1);
    expect(errors[0]).toContain("C1:");
    expect(ad.closeCalls).toEqual(["C1"]);

    await scheduler.runOnce();
    expect(ad.closeCalls).toEqual(["C1"]);

    timers.setNow(Date.parse("2026-01-01T00:00:10.000Z"));
    fail = false;
    await scheduler.runOnce();
    expect(ad.closeCalls).toEqual(["C1", "C1"]);
    expect((await manager.get("C1"))?.status).toBe("closed");
  });

  it("one failing channel does not block others", async () => {
    const ad = adapter(async (id) => {
      if (id === "C1") throw new Error("nope");
    });
    const store = createMemoryCommitmentStore();
    const manager = createChannelManager({
      adapter: ad,
      store,
      closePolicy: { idleTimeoutSeconds: 0 },
      now: () => "2026-01-01T00:10:00.000Z",
    });
    await manager.open(OPEN);
    await manager.open(OPEN);
    const errors: string[] = [];
    const scheduler = createCloseScheduler({
      manager,
      intervalMs: 100,
      jitterRatio: 0,
      onError: (_e, id) => errors.push(id),
    });
    await scheduler.runOnce();
    expect(errors).toEqual(["C1"]);
    expect((await manager.get("C1"))?.status).toBe("closing");
    expect((await manager.get("C2"))?.status).toBe("closed");
  });

  it("respects concurrency limit", async () => {
    let inFlight = 0;
    let maxInFlight = 0;
    const secondEntered = deferred();
    const release = deferred();
    const ad = adapter(async () => {
      inFlight += 1;
      maxInFlight = Math.max(maxInFlight, inFlight);
      if (inFlight === 2) secondEntered.resolve();
      await release.promise;
      inFlight -= 1;
    });
    const manager = createChannelManager({
      adapter: ad,
      closePolicy: { idleTimeoutSeconds: 0 },
      now: () => "2026-01-01T00:10:00.000Z",
    });
    await manager.open(OPEN);
    await manager.open(OPEN);
    await manager.open(OPEN);
    const scheduler = createCloseScheduler({
      manager,
      intervalMs: 100,
      jitterRatio: 0,
      concurrency: 2,
    });
    const run = scheduler.runOnce();
    await secondEntered.promise;
    expect(maxInFlight).toBe(2);
    release.resolve();
    await run;
    expect(ad.closeCalls).toHaveLength(3);
  });

  it("closeAll closes every open channel and reports per-channel results", async () => {
    const ad = adapter(async (id) => {
      if (id === "C2") throw new Error("bad");
    });
    const manager = createChannelManager({
      adapter: ad,
      closePolicy: { idleTimeoutSeconds: 99999 },
      now: () => "2026-01-01T00:00:00.000Z",
    });
    await manager.open(OPEN);
    await manager.open(OPEN);
    await manager.open(OPEN);
    const closed: string[] = [];
    const scheduler = createCloseScheduler({
      manager,
      intervalMs: 1000,
      jitterRatio: 0,
      onClosed: (result) => closed.push(result.channelId),
    });
    const result = await scheduler.closeAll();
    const kinds = result.outcomes.map((o) => o.kind).sort();
    expect(kinds).toEqual(["closed", "closed", "error"]);
    // The listing order is the store's own, so compare the set of closed ids.
    expect([...closed].sort()).toEqual(["C1", "C3"]);
    const err = result.outcomes.find((o) => o.kind === "error");
    expect(err && "channelId" in err && err.channelId).toBe("C2");
  });
});

describe("close scheduler over a shared store", () => {
  it("two schedulers close a channel once (shared store, compare-and-set)", async () => {
    const store = createMemoryCommitmentStore();
    let closeCount = 0;
    let stateReads = 0;
    const bothStateReads = deferred();
    const make = () => {
      let n = 0;
      const ad: MppChannelAdapter = {
        async openChannel() {
          n += 1;
          return { channelId: `S${n}`, openTxHash: `tx-${n}` };
        },
        async getChannelState() {
          stateReads += 1;
          if (stateReads === 2) bothStateReads.resolve();
          await bothStateReads.promise;
          return { balance: "1000", currentLedger: 1 };
        },
        async getState() {
          return { balance: "1000", currentLedger: 1, refundWaitingPeriod: 1 };
        },
        async startClose() {
          return { txHash: "t", closeEffectiveAtLedger: 2 };
        },
        async refund() {
          return { txHash: "t", refundedAmount: "0" };
        },
        async findChannelSettlement() {
          return null;
        },
        async signCommitment(input) {
          return { commitment: `sig:${input.cumulativeAmount}` };
        },
        async closeChannel(input) {
          closeCount += 1;
          return {
            settlementTxHash: "tx-close",
            settledAmount: input.cumulativeAmount,
            returnedRemainder: "1000",
          };
        },
      };
      return createChannelManager({
        adapter: ad,
        store,
        closePolicy: { idleTimeoutSeconds: 0 },
        now: () => "2026-01-01T00:10:00.000Z",
      });
    };

    const m1 = make();
    const channel = await m1.open(OPEN);
    const m2 = make();

    const s1 = createCloseScheduler({
      manager: m1,
      store,
      intervalMs: 1000,
      jitterRatio: 0,
    });
    const s2 = createCloseScheduler({
      manager: m2,
      store,
      intervalMs: 1000,
      jitterRatio: 0,
    });
    await Promise.all([s1.runOnce(), s2.runOnce()]);

    const stored = await store.getChannel(channel.id);
    expect(stored?.status).toBe("closed");
    expect(closeCount).toBe(1);
  });
});
