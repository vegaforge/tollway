/**
 * High-frequency channel demo: one channel, hundreds of off-chain vouchers and
 * one on-chain close (docs/design.md, Phase 2 exit).
 *
 * The channel manager opens a channel through a demo-local offline adapter
 * that counts on-chain transactions, signs one cumulative commitment per
 * payment, and closes once with the latest commitment. Every payment goes
 * through the real Express adapter and gate, accepted by the mock channel
 * handler, and every receipt is checked with the service's signing key. Only
 * the Stellar contract and RPC are replaced.
 */

import type { AddressInfo } from "node:net";
import { expressPaywall } from "@vegaforge/tollway-adapter-express";
import {
  type CloseAdapterInput,
  createChannelManager,
  type MppChannelAdapter,
} from "@vegaforge/tollway-channels";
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

/** How many off-chain vouchers the demo sends on one channel. */
export const PAYMENT_COUNT = 500;

/** Price of one request: 0.001 USDC in 7-decimal base units. */
export const PAYMENT_AMOUNT = "10000";

const CHANNEL_ID = `C${"A".repeat(55)}`;

const MOCK_PAYWALL: Pick<SinglePaymentOptionConfig, "asset" | "payTo" | "network"> = {
  asset: "USDC:GA5ZSEJYB37JRC5AVCIA5MOP4RHTM335X2KGX3IHOJAPP5RE34K4KZVN",
  payTo: "GSERVICEXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX",
  network: "testnet",
};

/** The demo-local chain stand-in and what it counted. */
type OfflineChain = {
  adapter: MppChannelAdapter;
  transactions: { open: number; close: number };
  closeInputs: CloseAdapterInput[];
};

/**
 * An offline one-way-channel contract. Opening and closing are its only
 * on-chain transactions; signing a commitment is off chain and not counted.
 */
function createOfflineChain(deposit: string): OfflineChain {
  const transactions = { open: 0, close: 0 };
  const closeInputs: CloseAdapterInput[] = [];
  let ledger = 100_000;

  const adapter: MppChannelAdapter = {
    async openChannel() {
      transactions.open += 1;
      return {
        channelId: CHANNEL_ID,
        openTxHash: `tx-open-${transactions.open}`,
      };
    },
    async signCommitment({ cumulativeAmount }) {
      // The gate's credential parser expects a 128-character hex signature.
      // Deterministic per cumulative amount, like a real signed commitment.
      const half = BigInt(cumulativeAmount).toString(16).padStart(64, "0");
      return { commitment: half.repeat(2) };
    },
    async closeChannel(input) {
      transactions.close += 1;
      closeInputs.push(input);
      const remainder = BigInt(input.deposit) - BigInt(input.cumulativeAmount);
      return {
        settlementTxHash: `tx-close-${transactions.close}`,
        settledAmount: input.cumulativeAmount,
        returnedRemainder: remainder.toString(),
      };
    },
    async getChannelState() {
      ledger += 1;
      return { balance: deposit, currentLedger: ledger };
    },
    async getState() {
      ledger += 1;
      return { balance: deposit, currentLedger: ledger, refundWaitingPeriod: 100 };
    },
    async findChannelSettlement() {
      return null;
    },
    async startClose() {
      throw new Error("startClose is not used by the high-frequency demo");
    },
    async refund() {
      throw new Error("refund is not used by the high-frequency demo");
    },
  };
  return { adapter, transactions, closeInputs };
}

export type HighFrequencyResult = {
  channelId: string;
  paymentCount: number;
  openTransactions: number;
  closeTransactions: number;
  /** Opens plus closes: the only operations that touched the chain. */
  onChainTransactions: number;
  /** True only when every voucher's receipt verified. */
  receiptsValid: boolean;
  lastReceipt: SignedReceipt;
  verifier: ReceiptVerifier;
  closed: {
    settlementTxHash: string;
    settledAmount: string;
    returnedRemainder: string;
  };
};

export type HighFrequencyOptions = {
  /** Payments to send. Defaults to PAYMENT_COUNT. */
  payments?: number;
};

/**
 * Opens one channel, pays the gated route with hundreds of off-chain vouchers
 * and closes the channel once on chain. Throws if a receipt or the close does
 * not have the shape the demo is built to show.
 */
export async function runHighFrequencyScenario(
  options: HighFrequencyOptions = {},
): Promise<HighFrequencyResult> {
  const paymentCount = options.payments ?? PAYMENT_COUNT;
  if (!Number.isSafeInteger(paymentCount) || paymentCount < 1) {
    throw new TypeError(`payments must be a positive integer, got ${String(paymentCount)}`);
  }
  // Twice what the payments commit, so the 50% drawdown close trigger fires
  // exactly when the last voucher has been sent.
  const deposit = (BigInt(PAYMENT_AMOUNT) * BigInt(paymentCount) * 2n).toString();
  const chain = createOfflineChain(deposit);
  const signer = await Ed25519Signer.generate("tollway-demo-high-frequency");
  const handler = createMockMppChannelHandler();
  const gate = createPaywall(
    {
      ...MOCK_PAYWALL,
      amount: PAYMENT_AMOUNT,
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
  // Two requests per payment (challenge and paid retry), plus headroom.
  const limiter = rateLimit({ windowMs: 60_000, limit: paymentCount * 2 + 10 });
  app.get("/channel/quote", limiter, expressPaywall(gate), (_req, res) => {
    res.json({ symbol: "XLM/USD", price: "0.1234" });
  });

  const server = app.listen(0);
  await new Promise((resolve) => server.once("listening", resolve));
  const { port } = server.address() as AddressInfo;
  const resource = `http://127.0.0.1:${port}/channel/quote`;

  try {
    const manager = createChannelManager({
      adapter: chain.adapter,
      closePolicy: { drawdownThreshold: 0.5 },
    });
    const channel = await manager.open({
      counterparty: MOCK_PAYWALL.payTo,
      asset: MOCK_PAYWALL.asset,
      deposit,
      network: MOCK_PAYWALL.network,
    });

    const verifier = Ed25519Verifier.forSigner(signer);
    let receiptsValid = true;
    let lastReceipt: SignedReceipt | undefined;
    let lastCommitment: Awaited<ReturnType<typeof manager.commit>> | undefined;

    for (let index = 1; index <= paymentCount; index += 1) {
      const commitment = await manager.commit(channel.id, PAYMENT_AMOUNT);
      const challenged = await fetch(resource, {
        headers: { [TOLLWAY_CHANNEL_HEADER]: channel.id },
      });
      if (challenged.status !== 402) {
        throw new Error(`expected 402 on payment ${index}, got ${challenged.status}`);
      }
      const challenge = challenged.headers.get("www-authenticate");
      if (!challenge) throw new Error(`expected a channel challenge on payment ${index}`);

      const credential = handler.createCredential({
        challenge,
        cumulativeAmount: commitment.cumulativeAmount,
        signature: commitment.commitment,
      });
      const paid = await fetch(resource, {
        headers: {
          [TOLLWAY_CHANNEL_HEADER]: channel.id,
          Authorization: credential,
        },
      });
      if (paid.status !== 200) {
        throw new Error(
          `expected 200 on payment ${index}, got ${paid.status}: ${await paid.text()}`,
        );
      }

      const receipt = decodeHeader<SignedReceipt>(paid.headers.get(TOLLWAY_RECEIPT_HEADER) ?? "");
      const settlement = receipt.receipt.settlement;
      if (
        receipt.receipt.model !== "mpp-channel" ||
        settlement.kind !== "channel-commitment" ||
        settlement.channelId !== channel.id ||
        settlement.sequence !== index
      ) {
        throw new Error(
          `payment ${index} did not return a channel commitment receipt at sequence ${index}`,
        );
      }
      const verification = await verifyReceipt(receipt, verifier);
      if (!verification.valid) receiptsValid = false;
      lastReceipt = receipt;
      lastCommitment = commitment;
    }

    if (!lastReceipt || !lastCommitment) {
      throw new Error("the high-frequency run produced no vouchers");
    }

    if (!(await manager.shouldClose(channel.id))) {
      throw new Error("the channel should be ready to close after the last voucher");
    }
    const closing = await manager.close(channel.id);
    const closedChannel = await manager.get(channel.id);
    if (closedChannel?.status !== "closed") {
      throw new Error(`expected the channel to be closed, got "${String(closedChannel?.status)}"`);
    }
    if (chain.closeInputs.length !== 1) {
      throw new Error(`expected one close on chain, got ${chain.closeInputs.length}`);
    }
    const closeInput = chain.closeInputs[0];
    if (
      !closeInput ||
      closeInput.cumulativeAmount !== lastCommitment.cumulativeAmount ||
      closeInput.commitment !== lastCommitment.commitment
    ) {
      throw new Error("the close did not submit the latest cumulative commitment");
    }

    return {
      channelId: channel.id,
      paymentCount,
      openTransactions: chain.transactions.open,
      closeTransactions: chain.transactions.close,
      onChainTransactions: chain.transactions.open + chain.transactions.close,
      receiptsValid,
      lastReceipt,
      verifier,
      closed: {
        settlementTxHash: closing.settlementTxHash,
        settledAmount: lastCommitment.cumulativeAmount,
        returnedRemainder: closing.returnedRemainder,
      },
    };
  } finally {
    await new Promise((resolve) => server.close(resolve));
  }
}
