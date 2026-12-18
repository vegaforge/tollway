import { describe, expect, it } from "vitest";
import { runAllModels } from "./all-models.js";
import { runMppChannelScenario } from "./mpp-channel.js";
import { runMppChargeScenario } from "./mpp-charge.js";
import { runX402Scenario } from "./x402.js";

describe("runAllModels", () => {
  it("runs every settlement model in mock mode, and every receipt verifies", async () => {
    const { results, allPassed } = await runAllModels();

    expect(results.map((result) => result.scenario)).toEqual([
      "x402",
      "mpp-charge",
      "mpp-channel",
      "payment-options",
    ]);
    expect(results.map((result) => result.receipt.receipt.model)).toEqual([
      "x402",
      "mpp-charge",
      "mpp-channel",
      "x402",
    ]);
    expect(results.every((result) => result.receiptValid)).toBe(true);
    expect(allPassed).toBe(true);
  });

  it("reports failure when any scenario's receipt does not verify", async () => {
    const { allPassed } = await runAllModels([
      () => runX402Scenario({ env: { MOCK_MODE: "true" } }),
      async () => ({ ...(await runMppChargeScenario()), receiptValid: false }),
      () => runMppChannelScenario(),
    ]);

    expect(allPassed).toBe(false);
  });

  it("propagates a scenario that throws instead of reporting success", async () => {
    await expect(
      runAllModels([
        async () => {
          throw new Error("settlement failed");
        },
      ]),
    ).rejects.toThrow("settlement failed");
  });
});
