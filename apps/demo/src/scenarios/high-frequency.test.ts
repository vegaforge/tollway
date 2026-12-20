import { verifyReceipt } from "@vegaforge/tollway-core";
import { describe, expect, it } from "vitest";
import { PAYMENT_AMOUNT, PAYMENT_COUNT, runHighFrequencyScenario } from "./high-frequency.js";

describe("runHighFrequencyScenario", () => {
  it("opens one channel, pays hundreds of vouchers and closes once on chain", async () => {
    const result = await runHighFrequencyScenario();

    expect(result.paymentCount).toBe(PAYMENT_COUNT);
    expect(result.paymentCount).toBeGreaterThanOrEqual(200);
    expect(result.openTransactions).toBe(1);
    expect(result.closeTransactions).toBe(1);
    expect(result.onChainTransactions).toBe(2);
    expect(result.receiptsValid).toBe(true);
    expect(result.lastReceipt.receipt.model).toBe("mpp-channel");
    expect(result.lastReceipt.receipt.settlement).toEqual({
      kind: "channel-commitment",
      channelId: result.channelId,
      sequence: PAYMENT_COUNT,
    });

    const committed = (BigInt(PAYMENT_AMOUNT) * BigInt(PAYMENT_COUNT)).toString();
    expect(result.closed.settledAmount).toBe(committed);
    expect(result.closed.returnedRemainder).toBe(committed);
    expect(result.closed.settlementTxHash).toBe("tx-close-1");

    const verdict = await verifyReceipt(result.lastReceipt, result.verifier);
    expect(verdict.valid).toBe(true);
  });
});
