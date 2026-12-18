import { describe, expect, it } from "vitest";
import {
  createInMemorySettlementLog,
  createRedisSettlementLog,
  type RedisSettlementLogClient,
  type SettlementLog,
} from "./settlement-log.js";

/**
 * Issue #366: cross-process duplicate settlement detection.
 * Both in-memory and Redis implementations share the same contract.
 */

function entry(paymentKey: string, ref: string, settledAt = "2024-01-01T00:00:00.000Z") {
  return { paymentKey, ref, settledAt };
}

function runContractTests(name: string, make: () => SettlementLog): void {
  describe(name, () => {
    it("returns ok for the first entry with a given paymentKey", async () => {
      const log = make();
      const result = await log.record(entry("x402:abc", "proc-1"));
      expect(result).toEqual({ result: "ok" });
    });

    it("returns duplicate with both entries when the same paymentKey is recorded twice", async () => {
      const log = make();
      await log.record(entry("x402:abc", "proc-1", "2024-01-01T00:00:00.000Z"));
      const second = await log.record(entry("x402:abc", "proc-2", "2024-01-01T00:00:01.000Z"));
      expect(second.result).toBe("duplicate");
      if (second.result !== "duplicate") return;
      expect(second.report.paymentKey).toBe("x402:abc");
      expect(second.report.first.ref).toBe("proc-1");
      expect(second.report.second.ref).toBe("proc-2");
    });

    it("does not confuse different paymentKeys", async () => {
      const log = make();
      await log.record(entry("x402:abc", "proc-1"));
      const result = await log.record(entry("x402:def", "proc-2"));
      expect(result).toEqual({ result: "ok" });
    });

    it("reports the original first entry, not the second", async () => {
      const log = make();
      await log.record(entry("x402:abc", "first-ref", "2024-01-01T00:00:00.000Z"));
      await log.record(entry("x402:abc", "second-ref", "2024-01-01T00:00:01.000Z"));
      const third = await log.record(entry("x402:abc", "third-ref", "2024-01-01T00:00:02.000Z"));
      expect(third.result).toBe("duplicate");
      if (third.result !== "duplicate") return;
      // The first entry is always the original; subsequent duplicates still report it.
      expect(third.report.first.ref).toBe("first-ref");
      expect(third.report.second.ref).toBe("third-ref");
    });
  });
}

runContractTests("createInMemorySettlementLog", createInMemorySettlementLog);

// Minimal in-memory Redis mock sufficient for the settlement log's SET NX / GET pattern.
function makeRedisMock(): RedisSettlementLogClient {
  const store = new Map<string, string>();
  return {
    async set(key, value, mode) {
      if (mode === "NX") {
        if (store.has(key)) return null;
        store.set(key, value);
        return "OK";
      }
      store.set(key, value);
      return "OK";
    },
    async get(key) {
      return store.get(key) ?? null;
    },
  };
}

runContractTests("createRedisSettlementLog", () =>
  createRedisSettlementLog({ client: makeRedisMock() }),
);

describe("createRedisSettlementLog corrupt value", () => {
  it("reports a placeholder ref when the existing value cannot be parsed", async () => {
    const client = makeRedisMock();
    // Pre-seed a corrupt value so SET NX on the same key returns null.
    const preloaded: RedisSettlementLogClient = {
      async set(key, _value, _mode) {
        // Pretend the key already exists.
        void (await client.set(key, "not-json", "NX")); // seed corrupt value
        return null;
      },
      get: client.get.bind(client),
    };
    // Seed the corrupt value first.
    await client.set("tollway:settlement-log:x402:xyz", "not-json", "NX");

    const log = createRedisSettlementLog({ client });
    const result = await log.record(entry("x402:xyz", "proc-2"));
    expect(result.result).toBe("duplicate");
    if (result.result !== "duplicate") return;
    expect(result.report.first.ref).toBe("(unreadable)");
    expect(result.report.second.ref).toBe("proc-2");
    void preloaded; // suppress unused warning
  });
});
