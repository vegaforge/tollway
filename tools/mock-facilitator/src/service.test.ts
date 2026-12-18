import { afterAll, beforeAll, beforeEach, describe, expect, it } from "vitest";
import { mockAccount, mockHex } from "../../../packages/server/src/hash.js";
import { createMockServer, listen, type MockFacilitatorConfig, resolveNetwork } from "./service.js";

const config: MockFacilitatorConfig = {
  network: "stellar:testnet",
  fault: "none",
  settleDelayMs: 10,
};
const { server, app } = createMockServer(config);
let address: string;
let close: () => Promise<void>;

const payment = {
  paymentPayload: {
    x402Version: 2,
    accepted: { network: "stellar:testnet", resource: "https://example.test/quotes" },
    payload: { transaction: "mock-signed-auth-entry" },
  },
  paymentRequirements: {
    scheme: "exact",
    network: "stellar:testnet",
    resource: "https://example.test/quotes",
    asset: "CAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
    amount: "10000",
    payTo: "GAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
  },
};

function post(path: string, body: unknown, headers?: Record<string, string>): Promise<Response> {
  return fetch(`${address}${path}`, {
    method: "POST",
    headers: { "content-type": "application/json", ...headers },
    body: JSON.stringify(body),
  });
}

async function control(body: Record<string, unknown>): Promise<void> {
  const response = await post("/_control", body);
  expect(response.status).toBe(200);
}

async function waitForSettleCall(): Promise<void> {
  const deadline = Date.now() + 1_000;
  while (Date.now() < deadline) {
    if (app.calls().some((call) => call.path === "/settle" && call.fault === "settle-timeout")) {
      return;
    }
    await new Promise((resolve) => setTimeout(resolve, 5));
  }
  throw new Error("mock facilitator did not record the settle call");
}

beforeAll(async () => {
  const running = await listen(server, "127.0.0.1", 0);
  address = running.address;
  close = running.close;
});
afterAll(async () => {
  await close();
});
beforeEach(async () => {
  await control({ fault: "none", settleDelayMs: 10, clearCalls: true });
});

describe("mock facilitator", () => {
  it("refuses mainnet configuration", () => {
    for (const network of ["mainnet", "pubnet", "stellar:pubnet"]) {
      expect(() => resolveNetwork(network)).toThrow(/refuses to start with a mainnet/);
    }
    expect(resolveNetwork(undefined)).toBe("stellar:testnet");
  });

  it("serves the x402 V2 supported shape", async () => {
    const response = await fetch(`${address}/supported`);
    expect(response.status).toBe(200);
    expect(await response.json()).toEqual({
      kinds: [
        {
          x402Version: 2,
          scheme: "exact",
          network: "stellar:testnet",
          extra: { areFeesSponsored: true },
        },
      ],
      extensions: [],
      signers: {},
    });
  });

  it("derives the payer and nonce exactly like the in-process fake", async () => {
    const response = await post("/verify", payment);
    expect(response.status).toBe(200);
    const body = (await response.json()) as { isValid: boolean; payer: string; nonce: string };
    expect(body.isValid).toBe(true);
    expect(body.payer).toBe(mockAccount("mock-signed-auth-entry"));
    expect(body.nonce).toBe(mockHex("mock-signed-auth-entry", 32));
  });

  it("settles with a deterministic transaction hash", async () => {
    const response = await post("/settle", payment);
    expect(response.status).toBe(200);
    const body = (await response.json()) as {
      success: boolean;
      transaction: string;
      network: string;
    };
    expect(body.success).toBe(true);
    expect(body.network).toBe("stellar:testnet");
    const nonce = mockHex("mock-signed-auth-entry", 32);
    expect(body.transaction).toBe(mockHex(`${nonce}:https://example.test/quotes`));
  });

  it("rejects verify on demand through a header", async () => {
    const response = await post("/verify", payment, {
      "x-mock-facilitator-fault": "verify-reject",
    });
    expect(await response.json()).toEqual({
      isValid: false,
      invalidReason: "verify rejected by mock",
    });
  });

  it("fails settle through the control endpoint", async () => {
    await control({ fault: "settle-fail" });
    const response = await post("/settle", payment);
    const body = (await response.json()) as { success: boolean; errorReason: string };
    expect(body.success).toBe(false);
    expect(body.errorReason).toBe("settle failed by mock");
  });

  it("returns an invalid settle body on demand", async () => {
    const response = await post("/settle", payment, {
      "x-mock-facilitator-fault": "settle-invalid-body",
    });
    expect(await response.json()).toEqual({ success: "yes", transaction: 42 });
  });

  it("holds a settle until the caller times out", async () => {
    await control({ fault: "settle-timeout", settleDelayMs: 120 });
    const controller = new AbortController();
    const request = fetch(`${address}/settle`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(payment),
      signal: controller.signal,
    });
    await waitForSettleCall();
    controller.abort();
    await expect(request).rejects.toThrow();
    expect(app.calls().at(-1)?.fault).toBe("settle-timeout");
  });

  it("advertises an unsupported network on demand", async () => {
    await control({ fault: "unsupported-network" });
    const supported = (await (await fetch(`${address}/supported`)).json()) as {
      kinds: { network: string }[];
    };
    expect(supported.kinds[0]?.network).toBe("stellar:unsupported");
    const verified = (await (await post("/verify", payment)).json()) as {
      isValid: boolean;
      invalidReason: string;
    };
    expect(verified).toEqual({ isValid: false, invalidReason: "unsupported network" });
  });

  it("records calls and keeps the recording endpoint read-only", async () => {
    await post("/verify", payment);
    await post("/settle", payment);
    await fetch(`${address}/supported`);
    const rejection = await post("/_calls", {});
    expect(rejection.status).toBe(405);
    const recorded = (await (await fetch(`${address}/_calls`)).json()) as {
      calls: { path: string; method: string }[];
    };
    expect(recorded.calls.map((call) => call.path)).toEqual(["/verify", "/settle", "/supported"]);
    expect(recorded.calls.map((call) => call.method)).toEqual(["POST", "POST", "GET"]);
    expect(app.calls()).toHaveLength(3);
  });

  it("rejects malformed requests at the boundary", async () => {
    const response = await post("/verify", { paymentPayload: {} });
    expect(response.status).toBe(400);
  });
});
