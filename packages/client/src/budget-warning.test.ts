import {
  buildReceipt,
  createPolicyEngine,
  Ed25519Signer,
  type PaymentOffer,
  type SignedReceipt,
  signReceipt,
} from "@vegaforge/tollway-core";
import { beforeAll, describe, expect, it, vi } from "vitest";
import { type ClientEvent, type ClientSettler, createClient, type SettleRequest } from "./index.js";
import { connectClientToObservability } from "./observability-bridge.js";

const PAYER = "GPAYERXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX";
const PAYEE = "GSERVICEXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX";

let signer: Ed25519Signer;

beforeAll(async () => {
  signer = await Ed25519Signer.generate("test-budget-warning-key");
});

type Warning = Extract<ClientEvent, { type: "budget:warning" }>;

function offer(resource: string, amount: string): PaymentOffer {
  return {
    resource,
    amount,
    asset: "USDC:GA5Z",
    payTo: PAYEE,
    network: "testnet",
    models: ["x402"],
  };
}

function signingSettler(now: () => number): ClientSettler {
  return {
    async settle(input: SettleRequest): Promise<SignedReceipt> {
      return signReceipt(
        buildReceipt({
          payer: PAYER,
          payee: input.offer.payTo,
          amount: input.offer.amount,
          asset: input.offer.asset,
          resource: input.offer.resource,
          model: input.model,
          settlement: { kind: "transaction", txHash: `warning-${input.offer.amount}` },
          network: input.offer.network,
          issuedAt: new Date(now()).toISOString(),
        }),
        signer,
      );
    },
  };
}

function warningsFrom(events: ClientEvent[]): Warning[] {
  return events.filter((event): event is Warning => event.type === "budget:warning");
}

describe("client budget warnings (#364)", () => {
  it("emits one warning per threshold crossed, with the usage that crossed it", async () => {
    const policy = createPolicyEngine({
      budgets: { daily: "10000", warningThresholdsBps: [5000, 8000, 9500] },
    });
    const client = createClient({ network: "testnet", settler: signingSettler(Date.now), policy });
    const events: ClientEvent[] = [];
    client.on((event) => events.push(event));

    for (const amount of ["5000", "3000", "1500", "500"]) {
      const resource = `/pay/${amount}`;
      await client.pay({ resource, offer: offer(resource, amount) });
    }

    const warnings = warningsFrom(events);
    expect(warnings.map((warning) => warning.thresholdBps)).toEqual([5000, 8000, 9500]);
    expect(warnings.map((warning) => warning.used)).toEqual(["5000", "8000", "9500"]);
    expect(warnings.map((warning) => warning.remaining)).toEqual(["5000", "2000", "500"]);
    expect(warnings.every((warning) => warning.limit === "10000")).toBe(true);
    expect(warnings.every((warning) => warning.rule === "budget-daily")).toBe(true);
    expect(warnings.every((warning) => warning.asset === "USDC:GA5Z")).toBe(true);
  });

  it("does not repeat a threshold in the same period", async () => {
    const policy = createPolicyEngine({
      budgets: { daily: "10000", warningThresholdsBps: [5000] },
    });
    const client = createClient({ network: "testnet", settler: signingSettler(Date.now), policy });
    const events: ClientEvent[] = [];
    client.on((event) => events.push(event));

    for (const amount of ["3000", "3000"]) {
      const resource = `/pay/${amount}-${events.length}`;
      await client.pay({ resource, offer: offer(resource, amount) });
    }

    expect(warningsFrom(events)).toHaveLength(1);
  });

  it("re-arms the thresholds when the budget period rolls over", async () => {
    let now = Date.parse("2026-12-17T10:00:00Z");
    const policy = createPolicyEngine(
      { budgets: { daily: "10000", warningThresholdsBps: [5000] } },
      { clock: () => now },
    );
    const client = createClient({
      network: "testnet",
      settler: signingSettler(() => now),
      policy,
      clock: () => now,
    });
    const events: ClientEvent[] = [];
    client.on((event) => events.push(event));

    await client.pay({ resource: "/day-one", offer: offer("/day-one", "5000") });
    now = Date.parse("2026-12-18T00:01:00Z");
    await client.pay({ resource: "/day-two", offer: offer("/day-two", "5000") });

    const warnings = warningsFrom(events);
    expect(warnings).toHaveLength(2);
    expect(warnings[0]?.periodId).not.toBe(warnings[1]?.periodId);
  });

  it("emits one warning when concurrent payments cross the same threshold", async () => {
    const policy = createPolicyEngine({
      budgets: { daily: "10000", warningThresholdsBps: [5000] },
    });
    const client = createClient({ network: "testnet", settler: signingSettler(Date.now), policy });
    const events: ClientEvent[] = [];
    client.on((event) => events.push(event));

    await Promise.all(
      ["/parallel-one", "/parallel-two"].map(async (resource) =>
        client.pay({ resource, offer: offer(resource, "3000") }),
      ),
    );

    expect(warningsFrom(events)).toHaveLength(1);
  });

  it("warns for per-service and rolling-window caps", async () => {
    const policy = createPolicyEngine({
      budgets: { rolling: { windowSeconds: 3600, cap: "10000" }, warningThresholdsBps: [5000] },
      perService: { [PAYEE]: { cap: "10000", warningThresholdsBps: [8000] } },
    });
    const client = createClient({ network: "testnet", settler: signingSettler(Date.now), policy });
    const events: ClientEvent[] = [];
    client.on((event) => events.push(event));

    await client.pay({ resource: "/caps", offer: offer("/caps", "8000") });

    expect(
      warningsFrom(events)
        .map((warning) => warning.rule)
        .sort(),
    ).toEqual(["budget-rolling", "per-service"]);
  });

  it("bridges warnings to observability without failing pay when delivery fails", async () => {
    const policy = createPolicyEngine({
      budgets: { daily: "10000", warningThresholdsBps: [5000, 9500] },
    });
    const client = createClient({ network: "testnet", settler: signingSettler(Date.now), policy });
    const emit = vi.fn().mockResolvedValue({ delivered: 0 });
    const onError = vi.fn();
    const bridge = connectClientToObservability(client, { emit }, { agentId: "agent-1", onError });

    await client.pay({ resource: "/bridged", offer: offer("/bridged", "5000") });

    expect(emit).toHaveBeenCalledTimes(1);
    const event = emit.mock.calls[0]?.[0] as {
      type: string;
      at: string;
      data: Record<string, unknown>;
    };
    expect(event.type).toBe("budget.warning");
    expect(event.data).toMatchObject({
      agentId: "agent-1",
      rule: "budget-daily",
      usedAmount: "5000",
      limitAmount: "10000",
      asset: "USDC:GA5Z",
      thresholdBps: 5000,
    });
    expect(Number.isNaN(Date.parse(String(event.at)))).toBe(false);

    emit.mockRejectedValueOnce(new Error("webhook down"));
    await client.pay({ resource: "/bridged-2", offer: offer("/bridged-2", "5000") });
    await Promise.resolve();
    await Promise.resolve();

    expect(onError).toHaveBeenCalledWith(expect.objectContaining({ message: "webhook down" }));
    bridge.close();
  });
});
