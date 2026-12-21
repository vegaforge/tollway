import { Ed25519Signer } from "@vegaforge/tollway-core";
import {
  createInMemorySettlementCache,
  createMockFacilitator,
  createMockMppChargeHandler,
  createPaywall,
  createRouteTable,
  decodePaymentRequiredHeader,
  decodePaymentResponseHeader,
  didKeyFromEd25519PublicKey,
  encodePaymentSignatureHeader,
  type MppChannelHandler,
  type MppChargeHandler,
  PAYMENT_REQUIRED_HEADER,
  PAYMENT_RESPONSE_HEADER,
  PAYMENT_SIGNATURE_HEADER,
  type PaywallConfig,
} from "@vegaforge/tollway-server";
import express from "express";
import { describe, expect, it } from "vitest";
import { expressPaywall, expressRouteTable, RECEIPT_LOCALS_KEY } from "./index.js";

const config = {
  amount: "10000",
  asset: "USDC:GA5Z",
  payTo: "GSERVICE",
  network: "testnet",
} satisfies PaywallConfig;

/**
 * A dynamic-price route: every call to the price function returns a higher
 * price, so a paid request that re-priced instead of using its quote would
 * settle a different amount than the 402 named.
 */
function dynamicConfig(price: () => string) {
  return {
    ...config,
    amount: price,
    minAmount: "1",
    maxAmount: "100000",
    quoteSecret: "adapter test quote secret",
  } satisfies PaywallConfig;
}

function risingPrice(): () => string {
  let calls = 0;
  return () => String(100 + ++calls);
}

/** Pays a 402 the way a stock x402 V2 client does: `accepts[0]` becomes `accepted`. */
function payFrom(paymentRequired: string | null | undefined, transaction: string): string {
  const accepted = decodePaymentRequiredHeader(paymentRequired ?? "").accepts[0];
  if (!accepted) throw new Error("the 402 offers no payment requirements");
  return encodePaymentSignatureHeader({ x402Version: 2, accepted, payload: { transaction } });
}

const throwingPrice = (): string => {
  throw new Error("pricing backend down");
};

/** A standard-base64 x402 V2 payment header, as a stock client writes it. */
function paymentHeader(transaction = "mock-signed-auth-entry"): string {
  return encodePaymentSignatureHeader({
    x402Version: 2,
    accepted: {
      scheme: "exact",
      network: "stellar:testnet",
      asset: config.asset,
      amount: config.amount,
      payTo: config.payTo,
      maxTimeoutSeconds: 60,
      extra: {},
    },
    payload: { transaction },
  });
}

async function startApp() {
  const signer = await Ed25519Signer.generate("test-key");
  const gate = createPaywall(config, { signer, facilitator: createMockFacilitator() });

  const app = express();
  app.get("/quotes/latest", expressPaywall(gate), (_req, res) => {
    res.json({ quote: 42, receiptId: res.locals[RECEIPT_LOCALS_KEY].receipt.id });
  });

  const server = app.listen(0);
  await new Promise((resolve) => server.once("listening", resolve));
  const address = server.address();
  if (!address || typeof address === "string") {
    throw new Error("expected a TCP address");
  }
  return {
    url: `http://127.0.0.1:${address.port}/quotes/latest`,
    close: () => new Promise((resolve) => server.close(resolve)),
  };
}

describe("expressPaywall", () => {
  it("answers 402 with a challenge when payment is missing", async () => {
    const app = await startApp();
    try {
      const response = await fetch(app.url);
      expect(response.status).toBe(402);
      const challenge = (await response.json()) as { accepts: Array<{ amount: string }> };
      expect(challenge.accepts[0]?.amount).toBe("10000");
    } finally {
      await app.close();
    }
  });

  it("serves the resource once a valid payment is supplied", async () => {
    const app = await startApp();
    try {
      const response = await fetch(app.url, {
        headers: { [PAYMENT_SIGNATURE_HEADER]: paymentHeader() },
      });
      expect(response.status).toBe(200);
      expect(response.headers.get("payment-response")).toBeTruthy();
      const body = (await response.json()) as { quote: number; receiptId: string };
      expect(body.quote).toBe(42);
      expect(body.receiptId).toBeTruthy();
    } finally {
      await app.close();
    }
  });
});

/** Decodes one part of a compact JWS, for checking what reached the wire. */
function jwsPart(token: unknown, index: 0 | 1): Record<string, unknown> {
  if (typeof token !== "string") throw new Error("expected a compact JWS string");
  const part = token.split(".")[index] ?? "";
  return JSON.parse(Buffer.from(part, "base64url").toString("utf8")) as Record<string, unknown>;
}

describe("expressPaywall with the x402 offer-receipt extension (#172)", () => {
  it("sends the signed offer on the 402 and the signed receipt on the paid response", async () => {
    const signer = await Ed25519Signer.generate("offer-receipt-express");
    const gate = createPaywall(
      { ...config, offerReceipt: true },
      { signer, facilitator: createMockFacilitator() },
    );
    const app = express();
    app.get("/quotes/latest", expressPaywall(gate), (_req, res) => res.json({ quote: 42 }));
    const server = app.listen(0);
    await new Promise((resolve) => server.once("listening", resolve));
    const address = server.address();
    if (!address || typeof address === "string") throw new Error("expected a TCP address");
    const url = `http://127.0.0.1:${address.port}/quotes/latest`;
    try {
      const unpaid = await fetch(url);
      expect(unpaid.status).toBe(402);
      const required = unpaid.headers.get(PAYMENT_REQUIRED_HEADER);
      const challenge = decodePaymentRequiredHeader(required ?? "");
      const extension = challenge.extensions?.["offer-receipt"] as {
        info: { offers: Array<{ format: string; signature: string }> };
      };
      const offer = extension.info.offers[0];
      expect(offer?.format).toBe("jws");
      expect(jwsPart(offer?.signature, 0)).toEqual({
        alg: "EdDSA",
        kid: didKeyFromEd25519PublicKey(signer.publicKey),
      });
      expect(jwsPart(offer?.signature, 1)).toMatchObject({ amount: "10000", payTo: "GSERVICE" });

      const paid = await fetch(url, {
        headers: { [PAYMENT_SIGNATURE_HEADER]: payFrom(required, "offer-receipt-express") },
      });
      expect(paid.status).toBe(200);
      const settle = decodePaymentResponseHeader(paid.headers.get(PAYMENT_RESPONSE_HEADER) ?? "");
      const offerReceipt = settle.extensions?.["offer-receipt"] as
        | { info: { receipt: { signature: string } } }
        | undefined;
      if (!offerReceipt) throw new Error("the settle response carries no offer receipt");
      const receipt = offerReceipt.info.receipt;
      expect(jwsPart(receipt.signature, 1)).toMatchObject({
        network: "stellar:testnet",
        // The same resource identifier the offer named.
        resourceUrl: jwsPart(offer?.signature, 1).resourceUrl,
      });
      expect(challenge.resource.url).toBe(jwsPart(offer?.signature, 1).resourceUrl);
    } finally {
      await new Promise((resolve) => server.close(resolve));
    }
  });
});

describe("expressRouteTable", () => {
  it("gates paid paths and passes free paths through", async () => {
    const signer = await Ed25519Signer.generate("route-table-express");
    const routes = createRouteTable(
      { "GET /paid/:id": config },
      { signer, facilitator: createMockFacilitator() },
    );
    const app = express();
    app.use(expressRouteTable(routes));
    app.get("/paid/:id", (_req, res) => res.send("paid"));
    app.get("/free", (_req, res) => res.send("free"));
    const server = app.listen(0);
    await new Promise((resolve) => server.once("listening", resolve));
    const address = server.address();
    if (!address || typeof address === "string") throw new Error("expected a TCP address");
    try {
      expect((await fetch(`http://127.0.0.1:${address.port}/paid/1`)).status).toBe(402);
      expect(await (await fetch(`http://127.0.0.1:${address.port}/free`)).text()).toBe("free");
    } finally {
      await new Promise((resolve) => server.close(resolve));
    }
  });
});

describe("expressPaywall with a shared settlement cache", () => {
  it("does not serve a second route for a payment made on the first", async () => {
    const signer = await Ed25519Signer.generate("test-key");
    const gate = createPaywall(config, {
      signer,
      facilitator: createMockFacilitator(),
      cache: createInMemorySettlementCache(),
    });

    const served: string[] = [];
    const app = express();
    app.get("/quotes/latest", expressPaywall(gate), (_req, res) => {
      served.push("latest");
      res.json({ quote: 42 });
    });
    app.get("/quotes/history", expressPaywall(gate), (_req, res) => {
      served.push("history");
      res.json({ quotes: [40, 41, 42] });
    });

    const server = app.listen(0);
    await new Promise((resolve) => server.once("listening", resolve));
    try {
      const address = server.address();
      if (!address || typeof address === "string") {
        throw new Error("expected a TCP address");
      }
      const base = `http://127.0.0.1:${address.port}`;
      const headers = { [PAYMENT_SIGNATURE_HEADER]: paymentHeader() };

      const paid = await fetch(`${base}/quotes/latest`, { headers });
      expect(paid.status).toBe(200);

      const replay = await fetch(`${base}/quotes/history`, { headers });
      expect(replay.status).toBe(409);
      expect(await replay.json()).toEqual({
        error: { code: "offer-mismatch", message: "payment already settled for a different offer" },
      });
      expect(served).toEqual(["latest"]);
    } finally {
      await new Promise((resolve) => server.close(resolve));
    }
  });
});

// Regression lock for ADR-2026-11-18-method-binding.
describe("expressPaywall method binding", () => {
  it("does not let a payment made for GET unlock POST on the same path", async () => {
    const signer = await Ed25519Signer.generate("test-key");
    const gate = createPaywall(config, {
      signer,
      facilitator: createMockFacilitator(),
      cache: createInMemorySettlementCache(),
    });
    const app = express();
    app.all("/report", expressPaywall(gate), (_req, res) => {
      res.json({ ok: true });
    });
    const server = app.listen(0);
    await new Promise((resolve) => server.once("listening", resolve));
    const address = server.address();
    if (!address || typeof address === "string") throw new Error("expected a TCP address");
    const url = `http://127.0.0.1:${address.port}/report`;
    const headers = { [PAYMENT_SIGNATURE_HEADER]: paymentHeader("mock-signed-auth-entry-method") };
    try {
      const read = await fetch(url, { headers });
      expect(read.status).toBe(200);
      const write = await fetch(url, { method: "POST", headers });
      expect(write.status).toBe(409);
    } finally {
      await new Promise((resolve) => server.close(resolve));
    }
  });
});

// MPP charge through the adapter: the challenge headers reach the client on
// the 402, an Authorization: Payment credential settles, and a refused
// credential comes back as the rejection status.
async function mppGate() {
  const signer = await Ed25519Signer.generate("test-key-mpp");
  const base = createMockMppChargeHandler();
  const handler: MppChargeHandler = {
    ...base,
    async challenge() {
      return {
        status: 402,
        headers: { "www-authenticate": 'Payment id="test"', "cache-control": "no-store" },
        body: null,
      };
    },
    async verify(input) {
      if (input.payment.payload === "Payment refused") {
        return { valid: false, reason: "mpp challenge was not issued by this server" };
      }
      return base.verify(input);
    },
  };
  return createPaywall(
    { ...config, models: ["x402", "mpp-charge"] },
    { signer, facilitator: createMockFacilitator(), mppChargeHandler: handler },
  );
}

describe("expressPaywall with mpp-charge", () => {
  async function start() {
    const gate = await mppGate();
    const app = express();
    app.get("/quotes/latest", expressPaywall(gate), (_req, res) => {
      res.json({ receiptModel: res.locals[RECEIPT_LOCALS_KEY].receipt.model });
    });
    const server = app.listen(0);
    await new Promise((resolve) => server.once("listening", resolve));
    const address = server.address();
    if (!address || typeof address === "string") throw new Error("expected a TCP address");
    return {
      url: `http://127.0.0.1:${address.port}/quotes/latest`,
      close: () => new Promise((resolve) => server.close(resolve)),
    };
  }

  it("sends the MPP challenge headers with the 402", async () => {
    const app = await start();
    try {
      const response = await fetch(app.url);
      expect(response.status).toBe(402);
      expect(response.headers.get("www-authenticate")).toBe('Payment id="test"');
      expect(response.headers.get("payment-required")).toBeTruthy();
    } finally {
      await app.close();
    }
  });

  it("settles an Authorization: Payment credential", async () => {
    const app = await start();
    try {
      const response = await fetch(app.url, { headers: { authorization: "Payment ok" } });
      expect(response.status).toBe(200);
      expect(((await response.json()) as { receiptModel: string }).receiptModel).toBe("mpp-charge");
    } finally {
      await app.close();
    }
  });

  it("answers a refused credential with the rejection status", async () => {
    const app = await start();
    try {
      const response = await fetch(app.url, { headers: { authorization: "Payment refused" } });
      expect(response.status).toBe(402);
      expect(await response.json()).toEqual({
        error: {
          code: "payment-invalid",
          message: "the payment was refused",
          upstreamReason: "mpp challenge was not issued by this server",
        },
      });
    } finally {
      await app.close();
    }
  });
});

describe("expressPaywall with a dynamic price", () => {
  async function startDynamic(price: () => string) {
    const signer = await Ed25519Signer.generate("dynamic-express");
    const gate = createPaywall(dynamicConfig(price), {
      signer,
      facilitator: createMockFacilitator(),
    });
    const app = express();
    app.get("/quotes/latest", expressPaywall(gate), (_req, res) => {
      res.json({ amount: res.locals[RECEIPT_LOCALS_KEY].receipt.amount });
    });
    const server = app.listen(0);
    await new Promise((resolve) => server.once("listening", resolve));
    const address = server.address();
    if (!address || typeof address === "string") throw new Error("expected a TCP address");
    return {
      url: `http://127.0.0.1:${address.port}/quotes/latest`,
      close: () => new Promise((resolve) => server.close(resolve)),
    };
  }

  it("settles the quoted amount from a payment built from the 402", async () => {
    const app = await startDynamic(risingPrice());
    try {
      const challenge = await fetch(app.url);
      expect(challenge.status).toBe(402);
      const header = challenge.headers.get(PAYMENT_REQUIRED_HEADER);
      const quoted = decodePaymentRequiredHeader(header ?? "").accepts[0];
      expect(quoted?.amount).toBe("101");
      expect(quoted?.extra.tollwayQuote).toEqual(expect.any(String));

      const paid = await fetch(app.url, {
        headers: { [PAYMENT_SIGNATURE_HEADER]: payFrom(header, "dynamic-express") },
      });
      expect(paid.status).toBe(200);
      expect(await paid.json()).toEqual({ amount: "101" });
    } finally {
      await app.close();
    }
  });

  it("answers 500 and charges nothing when the price function throws", async () => {
    const app = await startDynamic(throwingPrice);
    try {
      const response = await fetch(app.url, {
        headers: { [PAYMENT_SIGNATURE_HEADER]: paymentHeader("dynamic-express-throws") },
      });
      expect(response.status).toBe(500);
    } finally {
      await app.close();
    }
  });
});

describe("expressPaywall with a service policy", () => {
  it("sends a 429 denial with Retry-After", async () => {
    const signer = await Ed25519Signer.generate("policy-express");
    const gate = createPaywall(config, {
      signer,
      facilitator: createMockFacilitator(),
      servicePolicy: { spendPerWindow: { limit: "0", windowSeconds: 60 } },
      clock: () => 0,
    });
    const app = express();
    app.get("/quotes/latest", expressPaywall(gate), (_req, res) => {
      res.json({ quote: 42 });
    });
    const server = app.listen(0);
    await new Promise((resolve) => server.once("listening", resolve));
    const address = server.address();
    if (!address || typeof address === "string") throw new Error("expected a TCP address");
    try {
      const response = await fetch(`http://127.0.0.1:${address.port}/quotes/latest`, {
        headers: { [PAYMENT_SIGNATURE_HEADER]: paymentHeader("policy-express-payment") },
      });
      expect(response.status).toBe(429);
      expect(response.headers.get("retry-after")).toBe("60");
      expect(await response.json()).toEqual({
        error: { code: "service-policy:spend-exceeded", message: "service-policy:spend-exceeded" },
      });
    } finally {
      await new Promise((resolve) => server.close(resolve));
    }
  });
});

// MPP channel through the adapter: a request naming its channel gets the
// channel challenge on the 402, a refused channel and a refused voucher come
// back as 402 rejections, and a valid voucher settles with a receipt.
const CHANNEL = "CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC";

/** An mppx-format channel credential, built by hand so the adapter needs no mppx dependency. */
function channelCredential(amount: string): string {
  const b64 = (value: unknown) => Buffer.from(JSON.stringify(value)).toString("base64url");
  const challenge = {
    id: "chan",
    realm: "tollway",
    method: "stellar",
    intent: "channel",
    request: b64({ amount: config.amount, channel: CHANNEL }),
  };
  return `Payment ${b64({ challenge, payload: { action: "voucher", amount, signature: "ab".repeat(64) } })}`;
}

async function channelGate() {
  const signer = await Ed25519Signer.generate("test-key-channel");
  const handler: MppChannelHandler = {
    async idempotencyKey({ payment }) {
      return `${payment.channelId}:${payment.cumulativeAmount}`;
    },
    async challenge({ channelId }) {
      return channelId === CHANNEL
        ? { ok: true, headers: { "www-authenticate": 'Payment id="chan", intent="channel"' } }
        : {
            ok: false,
            code: "channel-refused",
            reason: "channel-recipient-mismatch: wrong payout address",
          };
    },
    async verify({ payment }) {
      return payment.cumulativeAmount === config.amount
        ? {
            valid: true,
            payer: "GFUNDER",
            nonce: `${payment.channelId}:${payment.cumulativeAmount}`,
          }
        : { valid: false, reason: "wrong-increment: the voucher adds 5, the offer costs 10000" };
    },
    async settle({ payment }) {
      return {
        settled: true,
        settlement: { kind: "channel-commitment", channelId: payment.channelId, sequence: 1 },
      };
    },
    async reconcile() {
      return { outcome: "nothing-pending" };
    },
  };
  return createPaywall(
    { ...config, models: ["x402", "mpp-channel"] },
    { signer, facilitator: createMockFacilitator(), mppChannelHandler: handler },
  );
}

describe("expressPaywall with mpp-channel", () => {
  async function start() {
    const gate = await channelGate();
    const app = express();
    app.get("/quotes/latest", expressPaywall(gate), (_req, res) => {
      res.json({ settlement: res.locals[RECEIPT_LOCALS_KEY].receipt.settlement });
    });
    const server = app.listen(0);
    await new Promise((resolve) => server.once("listening", resolve));
    const address = server.address();
    if (!address || typeof address === "string") throw new Error("expected a TCP address");
    return {
      url: `http://127.0.0.1:${address.port}/quotes/latest`,
      close: () => new Promise((resolve) => server.close(resolve)),
    };
  }

  it("sends the channel challenge when the request names its channel", async () => {
    const app = await start();
    try {
      const response = await fetch(app.url, { headers: { "tollway-channel": CHANNEL } });
      expect(response.status).toBe(402);
      expect(response.headers.get("www-authenticate")).toContain('intent="channel"');
    } finally {
      await app.close();
    }
  });

  it("refuses a channel that fails its on-chain checks", async () => {
    const app = await start();
    try {
      const response = await fetch(app.url, { headers: { "tollway-channel": "COTHER" } });
      expect(response.status).toBe(402);
      expect(await response.json()).toEqual({
        error: {
          code: "channel-refused",
          message: "channel-recipient-mismatch: wrong payout address",
        },
      });
    } finally {
      await app.close();
    }
  });

  it("settles a voucher with a channel-commitment receipt", async () => {
    const app = await start();
    try {
      const response = await fetch(app.url, {
        headers: { authorization: channelCredential("10000") },
      });
      expect(response.status).toBe(200);
      expect(response.headers.get("tollway-receipt")).toBeTruthy();
      expect(await response.json()).toEqual({
        settlement: { kind: "channel-commitment", channelId: CHANNEL, sequence: 1 },
      });
    } finally {
      await app.close();
    }
  });

  it("answers a refused voucher with 402", async () => {
    const app = await start();
    try {
      const response = await fetch(app.url, { headers: { authorization: channelCredential("5") } });
      expect(response.status).toBe(402);
      expect(await response.json()).toEqual({
        error: {
          code: "payment-invalid",
          message: "the payment was refused",
          upstreamReason: "wrong-increment: the voucher adds 5, the offer costs 10000",
        },
      });
    } finally {
      await app.close();
    }
  });
});
