import { describe, expect, it } from "vitest";
import type { PaymentIntent, PolicyEngine } from "./policy.js";
import { createPolicyEngine } from "./policy.js";
import { parsePolicy } from "./policy-schema.js";

function intent(overrides: Partial<PaymentIntent> = {}): PaymentIntent {
  return {
    payee: "GSERVICE",
    resource: "/quotes/latest",
    amount: "100",
    asset: "USDC:GA5Z",
    model: "x402",
    ...overrides,
  };
}

async function usageOf(engine: PolicyEngine, intent: PaymentIntent) {
  const usage = engine.budgetUsage;
  if (usage === undefined) throw new Error("the engine has no budgetUsage method");
  return usage.call(engine, intent.asset, intent.payee);
}

function usageFor(snapshots: Awaited<ReturnType<typeof usageOf>>, rule: string) {
  const snapshot = snapshots.find((entry) => entry.rule === rule);
  if (snapshot === undefined) throw new Error(`no usage snapshot for ${rule}`);
  return snapshot;
}

describe("budget usage snapshots (#364)", () => {
  it("reports each configured limit with its spend, period and thresholds", async () => {
    const engine = createPolicyEngine({
      budgets: {
        daily: "10000",
        rolling: { windowSeconds: 60, cap: "20000" },
        total: "50000",
        warningThresholdsBps: [5000, 8000, 9500],
      },
      perService: { GSERVICE: { cap: "40000", warningThresholdsBps: [8000] } },
    });
    await engine.record(intent({ amount: "3000" }));

    const snapshots = await usageOf(engine, intent());

    expect(snapshots.map((entry) => entry.rule)).toEqual([
      "budget-daily",
      "budget-rolling",
      "budget-total",
      "per-service",
    ]);
    const daily = usageFor(snapshots, "budget-daily");
    expect(daily).toMatchObject({
      asset: "USDC:GA5Z",
      payee: "GSERVICE",
      limit: "10000",
      used: "3000",
      remaining: "7000",
      warningThresholdsBps: [5000, 8000, 9500],
    });
    expect(daily.periodId).toMatch(/^day:/);
    expect(usageFor(snapshots, "per-service").warningThresholdsBps).toEqual([8000]);
  });

  it("counts reserved spend until the hold is released", async () => {
    const engine = createPolicyEngine({
      budgets: { daily: "10000", warningThresholdsBps: [5000] },
    });
    const attempt = await engine.reserve?.(intent({ amount: "5000" }));
    if (attempt?.reservation === undefined) throw new Error("no reservation was issued");

    expect(usageFor(await usageOf(engine, intent()), "budget-daily").used).toBe("5000");

    await engine.release?.(attempt.reservation);
    expect(usageFor(await usageOf(engine, intent()), "budget-daily").used).toBe("0");
  });

  it("gives a new period id when the calendar period rolls over", async () => {
    let now = Date.parse("2026-12-17T10:00:00Z");
    const engine = createPolicyEngine(
      { budgets: { daily: "10000", warningThresholdsBps: [5000] } },
      { clock: () => now },
    );
    await engine.record(intent({ amount: "1000" }));
    const first = usageFor(await usageOf(engine, intent()), "budget-daily").periodId;

    now = Date.parse("2026-12-18T00:01:00Z");
    const second = usageFor(await usageOf(engine, intent()), "budget-daily").periodId;

    expect(second).not.toBe(first);
    expect(usageFor(await usageOf(engine, intent()), "budget-daily").used).toBe("0");
  });

  it("rejects thresholds that are not whole basis points between 1 and 10000", () => {
    for (const warningThresholdsBps of [[5000.5], [0], [10001], [5000, 5000], []]) {
      const result = parsePolicy({ budgets: { daily: "10000", warningThresholdsBps } });
      expect(result.ok, JSON.stringify(warningThresholdsBps)).toBe(false);
    }
  });
});
