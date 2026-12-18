/**
 * MPP channel scenario: one cumulative voucher producing a channel receipt.
 *
 * The mock channel handler creates a signed challenge and accepts a
 * deterministic voucher without a live Stellar channel or RPC. The route,
 * gate, HTTP transport, and receipt verification remain the same as a live
 * channel run.
 */

import type { AddressInfo } from "node:net";
import { expressPaywall } from "@vegaforge/tollway-adapter-express";
import {
  Ed25519Signer,
  Ed25519Verifier,
  type ReceiptVerifier,
  type SignedReceipt,
  verifyReceipt,
} from "@vegaforge/tollway-core";
import {
  createInMemorySettlementCache,
  createMockFacilitator,
  createMockMppChannelHandler,
  createPaywall,
  decodeHeader,
  type SinglePaymentOptionConfig,
  TOLLWAY_CHANNEL_HEADER,
  TOLLWAY_RECEIPT_HEADER,
} from "@vegaforge/tollway-server";
import express from "express";
import { rateLimit } from "express-rate-limit";
import type { ScenarioResult } from "./types.js";

const DEMO_AMOUNT = "10000";
const CHANNEL_ID = `C${"A".repeat(55)}`;
const MOCK_SIGNATURE = "1".repeat(128);

const MOCK_PAYWALL: Pick<SinglePaymentOptionConfig, "asset" | "payTo" | "network"> = {
  asset: "USDC:GA5ZSEJYB37JRC5AVCIA5MOP4RHTM335X2KGX3IHOJAPP5RE34K4KZVN",
  payTo: "GSERVICEXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX",
  network: "testnet",
};

/** Runs one mock channel voucher and verifies its canonical receipt. */
export async function runMppChannelScenario(): Promise<
  ScenarioResult & { verifier: ReceiptVerifier }
> {
  const signer = await Ed25519Signer.generate("tollway-demo-mpp-channel");
  const handler = createMockMppChannelHandler();
  const gate = createPaywall(
    {
      ...MOCK_PAYWALL,
      amount: DEMO_AMOUNT,
      models: ["mpp-channel"],
    },
    {
      signer,
      facilitator: createMockFacilitator(),
      mppChannelHandler: handler,
      cache: createInMemorySettlementCache(),
    },
  );

  const app = express();
  // The demo server is local and short-lived, but it is still a route that does
  // work per request, so it carries a limit like any other.
  const limiter = rateLimit({ windowMs: 60_000, limit: 100 });
  app.get("/channel/quote", limiter, expressPaywall(gate), (_req, res) => {
    res.json({ symbol: "XLM/USD", price: "0.1234" });
  });

  const server = app.listen(0);
  await new Promise((resolve) => server.once("listening", resolve));
  const { port } = server.address() as AddressInfo;
  const resource = `http://127.0.0.1:${port}/channel/quote`;

  try {
    const challenged = await fetch(resource, {
      headers: { [TOLLWAY_CHANNEL_HEADER]: CHANNEL_ID },
    });
    if (challenged.status !== 402) {
      throw new Error(`expected 402, got ${challenged.status}`);
    }
    const challenge = challenged.headers.get("www-authenticate");
    if (!challenge) throw new Error("expected a channel challenge");

    const credential = handler.createCredential({
      challenge,
      cumulativeAmount: DEMO_AMOUNT,
      signature: MOCK_SIGNATURE,
    });
    const paid = await fetch(resource, {
      headers: {
        [TOLLWAY_CHANNEL_HEADER]: CHANNEL_ID,
        Authorization: credential,
      },
    });
    if (paid.status !== 200) {
      throw new Error(
        `expected 200 after MPP channel payment, got ${paid.status}: ${await paid.text()}`,
      );
    }

    const receipt = decodeHeader<SignedReceipt>(paid.headers.get(TOLLWAY_RECEIPT_HEADER) ?? "");
    if (receipt.receipt.model !== "mpp-channel") {
      throw new Error(`expected model mpp-channel, got "${receipt.receipt.model}"`);
    }
    const verifier = Ed25519Verifier.forSigner(signer);
    const verification = await verifyReceipt(receipt, verifier);
    const settlement = receipt.receipt.settlement;
    if (settlement.kind !== "channel-commitment") {
      throw new Error(`expected channel settlement, got "${settlement.kind}"`);
    }

    return {
      scenario: "mpp-channel",
      mock: true,
      resource: new URL(resource).pathname,
      amount: receipt.receipt.amount,
      asset: receipt.receipt.asset,
      settlement: `${settlement.channelId}:${settlement.sequence}`,
      receipt,
      receiptValid: verification.valid,
      verifier,
    };
  } finally {
    await new Promise((resolve) => server.close(resolve));
  }
}
