import { Ed25519Signer } from "@vegaforge/tollway-core";
import { beforeAll, describe, expect, it, vi } from "vitest";
import { createPaywall } from "./edge.js";
import type { FacilitatorClient } from "./facilitator.js";
import type { PaywallConfig } from "./gate.js";
import { encodePaymentSignatureHeader, PAYMENT_SIGNATURE_HEADER } from "./headers.js";
import { AMOUNT, ASSET, PAY_TO, PAYER, REQUIREMENTS } from "./testing/stellar-envelopes.js";

const config = {
  amount: AMOUNT,
  asset: ASSET,
  payTo: PAY_TO,
  network: "testnet",
} satisfies PaywallConfig;

let signer: Ed25519Signer;
beforeAll(async () => {
  signer = await Ed25519Signer.generate("edge");
});

function realFacilitator() {
  const verify = vi.fn(async () => ({
    valid: true as const,
    payer: PAYER.publicKey(),
    nonce: "edge-nonce",
  }));
  const settle = vi.fn(async () => ({ settled: true as const, txHash: "ab".repeat(32) }));
  const client: FacilitatorClient = {
    async idempotencyKey() {
      return "edge-nonce";
    },
    verify,
    settle,
    async supported() {
      return { kinds: [], extensions: [], signers: {} };
    },
  };
  return { client, verify, settle };
}

describe("the edge entry point", () => {
  it("skips local Stellar pre-validation and lets the facilitator decide", async () => {
    const facilitator = realFacilitator();
    const gate = createPaywall(config, { signer, facilitator: facilitator.client });
    const outcome = await gate({
      method: "GET",
      url: "/quotes/latest",
      headers: {
        [PAYMENT_SIGNATURE_HEADER]: encodePaymentSignatureHeader({
          x402Version: 2,
          accepted: { ...REQUIREMENTS },
          payload: { transaction: "bm90LWFuLWVudmVsb3Bl" },
        }),
      },
    });

    expect(outcome.kind).toBe("settled");
    expect(facilitator.verify).toHaveBeenCalledTimes(1);
    expect(facilitator.settle).toHaveBeenCalledTimes(1);
  });

  it("refuses offerReceipt with a clear error", () => {
    expect(() =>
      createPaywall(
        { ...config, offerReceipt: true },
        { signer, facilitator: realFacilitator().client },
      ),
    ).toThrow(/not available from @vegaforge\/tollway-server\/edge/);
  });
});
