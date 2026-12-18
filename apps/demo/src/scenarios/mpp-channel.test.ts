import { describe, expect, it } from "vitest";
import { runMppChannelScenario } from "./mpp-channel.js";

describe("runMppChannelScenario", () => {
  it("pays a channel voucher and verifies the receipt", async () => {
    const result = await runMppChannelScenario();

    expect(result.scenario).toBe("mpp-channel");
    expect(result.mock).toBe(true);
    expect(result.resource).toMatch(/\/channel\/quote$/);
    expect(result.amount).toBe("10000");
    expect(result.receipt.receipt.model).toBe("mpp-channel");
    expect(result.receipt.receipt.settlement).toEqual({
      kind: "channel-commitment",
      channelId: expect.stringMatching(/^C[A-Z2-7]{55}$/),
      sequence: 1,
    });
    expect(result.receiptValid).toBe(true);
  });
});
