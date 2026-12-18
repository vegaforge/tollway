import type { MppChannelPayment, PaymentOffer } from "@vegaforge/tollway-core";
import { describe, expect, it } from "vitest";
import { createMockMppChannelHandler } from "./mpp-channel.js";
import { parseMppChannelCredential } from "./mpp-channel-credential.js";

const CHANNEL = `C${"A".repeat(55)}`;
const OTHER_CHANNEL = `C${"B".repeat(55)}`;
const SIGNATURE = "1".repeat(128);

const offer: PaymentOffer = {
  resource: "/quote",
  amount: "10000",
  asset: "USDC:GA5ZSEJYB37JRC5AVCIA5MOP4RHTM335X2KGX3IHOJAPP5RE34K4KZVN",
  payTo: "GSERVICEXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX",
  network: "testnet",
  models: ["mpp-channel"],
};

async function challengeFor(
  handler: ReturnType<typeof createMockMppChannelHandler>,
  channelId = CHANNEL,
  priced: PaymentOffer = offer,
): Promise<string> {
  const result = await handler.challenge({
    offer: priced,
    request: { method: "GET", url: "http://localhost/quote" },
    channelId,
  });
  if (!result.ok) throw new Error(`no challenge: ${result.reason}`);
  const header = result.headers["www-authenticate"];
  if (!header) throw new Error("no www-authenticate header");
  return header;
}

function paymentFrom(credential: string): MppChannelPayment {
  const parsed = parseMppChannelCredential(credential);
  if (!parsed.ok) throw new Error(parsed.reason);
  return parsed.payment;
}

describe("createMockMppChannelHandler", () => {
  it("refuses a channel id that is not a contract address", async () => {
    const handler = createMockMppChannelHandler();
    const result = await handler.challenge({
      offer,
      request: { method: "GET", url: "http://localhost/quote" },
      channelId: "not-a-contract",
    });
    expect(result).toMatchObject({ ok: false, code: "channel-refused" });
  });

  it("accepts a voucher it challenged and anchors it at sequence 1, then 2", async () => {
    const handler = createMockMppChannelHandler();
    const challenge = await challengeFor(handler);
    const first = paymentFrom(
      handler.createCredential({ challenge, cumulativeAmount: "10000", signature: SIGNATURE }),
    );
    const verified = await handler.verify({ payment: first, offer });
    expect(verified.valid).toBe(true);
    if (!verified.valid) return;
    const settled = await handler.settle({
      payment: first,
      offer,
      payer: verified.payer,
      nonce: verified.nonce,
    });
    expect(settled).toMatchObject({
      settled: true,
      settlement: { kind: "channel-commitment", channelId: CHANNEL, sequence: 1 },
    });

    const second = paymentFrom(
      handler.createCredential({ challenge, cumulativeAmount: "20000", signature: SIGNATURE }),
    );
    await handler.settle({ payment: second, offer, payer: verified.payer, nonce: "n2" });
    const third = await handler.settle({
      payment: paymentFrom(
        handler.createCredential({ challenge, cumulativeAmount: "30000", signature: SIGNATURE }),
      ),
      offer,
      payer: verified.payer,
      nonce: "n3",
    });
    expect(third).toMatchObject({ settlement: { sequence: 3 } });
  });

  it("refuses a voucher that does not raise the cumulative amount", async () => {
    const handler = createMockMppChannelHandler();
    const challenge = await challengeFor(handler);
    const payment = paymentFrom(
      handler.createCredential({ challenge, cumulativeAmount: "10000", signature: SIGNATURE }),
    );
    const verified = await handler.verify({ payment, offer });
    if (!verified.valid) throw new Error(verified.reason);
    await handler.settle({ payment, offer, payer: verified.payer, nonce: verified.nonce });

    const again = await handler.verify({ payment, offer });
    expect(again).toMatchObject({ valid: false, reason: expect.stringMatching(/already/) });
  });

  it("refuses a credential for a different amount or a close", async () => {
    const handler = createMockMppChannelHandler();
    const challenge = await challengeFor(handler);
    const payment = paymentFrom(
      handler.createCredential({ challenge, cumulativeAmount: "10000", signature: SIGNATURE }),
    );
    expect(await handler.verify({ payment, offer: { ...offer, amount: "99" } })).toMatchObject({
      valid: false,
      reason: expect.stringMatching(/amount/),
    });
    expect(await handler.verify({ payment: { ...payment, action: "close" }, offer })).toMatchObject(
      { valid: false, reason: expect.stringMatching(/close-not-supported/) },
    );
  });

  it("refuses a credential whose channel differs from its challenge", async () => {
    const handler = createMockMppChannelHandler();
    const challenge = await challengeFor(handler);
    const payment = paymentFrom(
      handler.createCredential({ challenge, cumulativeAmount: "10000", signature: SIGNATURE }),
    );
    expect(
      await handler.verify({ payment: { ...payment, channelId: OTHER_CHANNEL }, offer }),
    ).toMatchObject({ valid: false, reason: expect.stringMatching(/different channel/) });
  });

  it("derives the idempotency key from the channel, amount and signature", async () => {
    const handler = createMockMppChannelHandler();
    const challenge = await challengeFor(handler);
    const payment = paymentFrom(
      handler.createCredential({ challenge, cumulativeAmount: "10000", signature: SIGNATURE }),
    );
    const key = await handler.idempotencyKey({ payment });
    expect(await handler.idempotencyKey({ payment })).toBe(key);
    expect(
      await handler.idempotencyKey({ payment: { ...payment, cumulativeAmount: "10001" } }),
    ).not.toBe(key);
  });
});
