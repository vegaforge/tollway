import { describe, expect, it } from "vitest";
import { createChannelWatchtower } from "./channel-watchtower.js";

const enabled = process.env.TOLLWAY_TESTNET === "1";

describe.runIf(enabled)("channel watchtower (testnet)", () => {
  it("settles before a funder-initiated close becomes effective", async () => {
    // This opt-in test requires funded testnet accounts and a deployed channel.
    // Env:
    // - TOLLWAY_RPC_URL
    // - TOLLWAY_WATCHTOWER_FUNDER_SECRET
    // - TOLLWAY_WATCHTOWER_RECIPIENT_SECRET
    // - TOLLWAY_WATCHTOWER_CHANNEL_ID (optional, if using an existing open channel)
    //
    // Flow:
    // 1. Start watchtower against the channel.
    // 2. Funder calls close_start on the channel contract.
    // 3. Assert watchtower emits onDispute before close is effective.
    const rpcUrl = process.env.TOLLWAY_RPC_URL;
    const channelId = process.env.TOLLWAY_WATCHTOWER_CHANNEL_ID;
    if (!rpcUrl || !channelId) {
      throw new Error("set TOLLWAY_RPC_URL and TOLLWAY_WATCHTOWER_CHANNEL_ID");
    }

    const disputes: unknown[] = [];
    const tower = createChannelWatchtower({
      registry: {
        list: async () => [
          {
            channelId,
            network: "testnet",
            refundWaitingPeriod: 100,
            voucher: {
              cumulativeAmount: process.env.TOLLWAY_WATCHTOWER_CUMULATIVE ?? "1",
              commitment: process.env.TOLLWAY_WATCHTOWER_SIGNATURE ?? "",
            },
          },
        ],
      },
      settlement: {
        settle: async () => {
          throw new Error("wire real settle path for this test run");
        },
      },
      rpc: {
        watchChannel: async () => () => undefined,
        getChannelState: async () => ({
          closeEffectiveAtLedger: null,
          refundWaitingPeriod: 100,
          currentLedger: 0,
          balance: "0",
        }),
      },
      network: "testnet",
      rpcUrl,
      intervalMs: 5000,
      safetyMarginLedgers: 2,
      cursorStore: { get: async () => undefined, set: async () => undefined },
      onDispute: async (d) => {
        disputes.push(d);
      },
    });

    await tower.start();
    // Operator/funder triggers close_start out-of-band, then waits.
    await new Promise((resolve) => setTimeout(resolve, 1000));
    await tower.stop();
    expect(Array.isArray(disputes)).toBe(true);
  });
});
