/**
 * The MPP channel settler: pays an `mpp-channel` route with a cumulative
 * voucher on a Stellar payment channel, opening the channel on demand, and
 * returns the Tollway receipt the service sends back. Issue #363.
 *
 * Wire format, as the gate speaks it (docs/mpp-channels.md):
 * 1. The agent sends the request with `TOLLWAY-CHANNEL: C...`, naming the
 *    channel contract it pays from. The gate registers the channel by reading
 *    the contract, then answers 402 with an `mppx` channel challenge for it.
 * 2. The agent signs a voucher, `previous cumulative + price`, with
 *    `@stellar/mpp/channel/client` and retries with `Authorization: Payment`
 *    and the same `TOLLWAY-CHANNEL` header.
 * 3. The service verifies the voucher and answers with the resource and
 *    Tollway's signed receipt in `TOLLWAY-RECEIPT`, anchored at
 *    `{ kind: "channel-commitment", channelId, sequence }`.
 *
 * What the challenge names is checked against the approved offer and the chosen
 * channel before anything is signed, and `allowedChannels` pins `@stellar/mpp`
 * to that one channel. The receipt is the gate's: it is read from
 * `TOLLWAY-RECEIPT` and never built here.
 *
 * Which channel to pay from, and opening one when there is none, belongs to a
 * `ChannelProvider`. `createManagedChannelProvider` adapts a channel manager
 * from `@vegaforge/tollway-channels` without this package depending on it.
 *
 * Limit: `createPaidFetch` replays a request it already sent without the
 * `TOLLWAY-CHANNEL` header, which gets no channel challenge, so this settler
 * has no `settleExchange` and is used through `client.pay()`.
 */

import { stellar } from "@stellar/mpp/channel/client";
import type { Keypair } from "@stellar/stellar-sdk";
import {
  ChannelOpenFailedError,
  type PaymentOffer,
  type SignedReceipt,
  type StellarNetwork,
  TollwayError,
} from "@vegaforge/tollway-core";
import { Challenge, Store } from "mppx";
import { Mppx } from "mppx/client";
import { z } from "zod";
import type { ClientSettler, SettleRequest, SettlerEvent } from "./index.js";
import { MPP_NETWORK_ID } from "./mpp-charge-settler.js";
import { messageOf, readReceiptHeader, TOLLWAY_RECEIPT_HEADER } from "./receipt-header.js";
import { type AgentSigner, requireMppKey } from "./signer.js";

/** The header that names the channel an agent pays from. */
export const TOLLWAY_CHANNEL_HEADER = "TOLLWAY-CHANNEL";

/** The channel an agent pays from, and whether this call had to open it. */
export type ChannelChoice = { channelId: string; opened: boolean };

/**
 * Where the settler gets a channel to pay from. It returns the contract id of
 * an open channel that pays `offer.payTo` in `offer.asset` on `offer.network`,
 * opening one when there is none.
 */
export interface ChannelProvider {
  channelFor(offer: PaymentOffer): Promise<ChannelChoice>;
  /** Called when the service says a channel is closed or closing, so it is not chosen again. */
  discard?(channelId: string): void;
}

/** The part of a `ChannelManager` (`@vegaforge/tollway-channels`) the provider uses. */
export type ChannelManagerLike = {
  listChannels(filter: {
    status: "open";
    counterparty: string;
    asset: string;
    network: StellarNetwork;
  }): Promise<{ channels: ReadonlyArray<{ id: string; deposit: string; committed: string }> }>;
  open(input: {
    counterparty: string;
    asset: string;
    deposit: string;
    network: StellarNetwork;
  }): Promise<{ id: string }>;
};

export type ManagedChannelProviderOptions = {
  /**
   * The deposit for a channel opened for `offer`, as an integer string in the
   * asset's smallest unit. Use the channels package's deposit sizing (#340).
   */
  depositFor(offer: PaymentOffer): string;
};

/**
 * A provider backed by a channel manager: reuse an open channel to the payee
 * that still has room for one more payment, otherwise open one with
 * `depositFor(offer)`. A failed open that is not already a `ChannelOpenFailedError`
 * is reported as one with an `ambiguous` submission, because nothing here can
 * tell whether it reached the chain.
 */
export function createManagedChannelProvider(
  manager: ChannelManagerLike,
  options: ManagedChannelProviderOptions,
): ChannelProvider {
  const discarded = new Set<string>();
  // One open at a time per payee and asset, so concurrent payments share it.
  const opening = new Map<string, Promise<ChannelChoice>>();

  async function choose(offer: PaymentOffer): Promise<ChannelChoice> {
    const page = await manager.listChannels({
      status: "open",
      counterparty: offer.payTo,
      asset: offer.asset,
      network: offer.network,
    });
    const room = BigInt(offer.amount);
    const usable = page.channels.find(
      (channel) =>
        !discarded.has(channel.id) && BigInt(channel.deposit) - BigInt(channel.committed) >= room,
    );
    if (usable) return { channelId: usable.id, opened: false };
    try {
      const channel = await manager.open({
        counterparty: offer.payTo,
        asset: offer.asset,
        deposit: options.depositFor(offer),
        network: offer.network,
      });
      return { channelId: channel.id, opened: true };
    } catch (error) {
      if (error instanceof TollwayError) throw error;
      throw new ChannelOpenFailedError({
        counterparty: offer.payTo,
        asset: offer.asset,
        submission: "ambiguous",
        cause: error,
      });
    }
  }

  return {
    channelFor(offer) {
      const key = JSON.stringify([offer.network, offer.payTo, offer.asset]);
      const pending = opening.get(key) ?? choose(offer);
      opening.set(key, pending);
      return pending.finally(() => {
        if (opening.get(key) === pending) opening.delete(key);
      });
    },
    discard(channelId) {
      discarded.add(channelId);
    },
  };
}

type SignerOption =
  | {
      /** The agent's signer. It needs the `mppChannel` capability, which only a keypair signer has. */
      signer: AgentSigner;
      keypair?: undefined;
    }
  | {
      signer?: undefined;
      /** The Ed25519 key that signs vouchers. It must be the channel's commitment key. */
      keypair: Keypair;
    };

export type MppChannelSettlerOptions = SignerOption & {
  network: StellarNetwork;
  /** Chooses the channel to pay from, and opens one on demand. */
  channels: ChannelProvider;
  /** Fetch implementation. Defaults to `globalThis.fetch`. */
  fetch?: typeof globalThis.fetch;
  /** HTTP method of the paid request. Defaults to `GET`. */
  method?: string;
  /** Header the receipt arrives in. Defaults to `TOLLWAY-RECEIPT`. */
  receiptHeader?: string;
  /** Soroban RPC URL `@stellar/mpp` simulates commitments against. */
  rpcUrl?: string;
  /**
   * Where `@stellar/mpp` keeps the last cumulative amount it signed per
   * channel. The default lives in memory and is lost on restart; give a
   * persistent store in production so a restart cannot sign a lower total.
   */
  store?: Store.Store;
};

const channelRequestSchema = z.looseObject({
  amount: z.string().regex(/^[0-9]+$/),
  channel: z.string().min(1),
  methodDetails: z.looseObject({ network: z.string().optional() }).optional(),
});

type ChannelRequest = z.infer<typeof channelRequestSchema>;

/** `@stellar/mpp`'s channel method names networks "testnet" and "public". */
const CHANNEL_NETWORK_NAMES: Record<StellarNetwork, readonly string[]> = {
  testnet: ["testnet", "stellar:testnet"],
  mainnet: ["public", "stellar:pubnet"],
};

/** Channel codes after which the channel must not be used again. */
const DEAD_CHANNEL = /^(channel-closed|channel-settling|channel-closing)\b/;

export function createMppChannelSettler(options: MppChannelSettlerOptions): ClientSettler {
  if ((options.signer !== undefined) === (options.keypair !== undefined)) {
    throw new TypeError("createMppChannelSettler: provide exactly one of signer or keypair");
  }
  const { network, channels } = options;
  const doFetch = options.fetch ?? globalThis.fetch;
  const method = options.method ?? "GET";
  const receiptHeader = options.receiptHeader ?? TOLLWAY_RECEIPT_HEADER;
  const commitmentKey: Keypair =
    options.signer !== undefined
      ? requireMppKey(options.signer, "mpp-channel", network).keypair()
      : options.keypair;
  const store = options.store ?? Store.memory();
  let emit: ((event: SettlerEvent) => void) | undefined;

  function assertPayable({ offer, model }: SettleRequest): void {
    if (model !== "mpp-channel") {
      throw new TollwayError(
        "payment-failed",
        `the MPP channel settler cannot settle model "${model}"`,
      );
    }
    if (offer.network !== network) {
      throw new TollwayError(
        "payment-failed",
        `the MPP channel settler is configured for ${network}, but the offer is on ${offer.network}`,
      );
    }
  }

  /** The Stellar channel challenge for `channelId` that asks the offered amount. */
  function selectChallenge(
    first: Response,
    resource: string,
    offer: PaymentOffer,
    channelId: string,
  ): Challenge.Challenge {
    let challenges: Challenge.Challenge[];
    try {
      challenges = Challenge.fromResponseList(first);
    } catch (error) {
      throw new TollwayError(
        "payment-failed",
        `the 402 from ${resource} carries no readable MPP challenge: ${messageOf(error)}`,
      );
    }
    const candidates = challenges.filter(
      (challenge) => challenge.method === "stellar" && challenge.intent === "channel",
    );
    if (candidates.length === 0) {
      throw new TollwayError(
        "payment-failed",
        `the 402 from ${resource} has no Stellar MPP channel challenge for ${channelId}`,
      );
    }
    let firstReason: string | undefined;
    for (const candidate of candidates) {
      const parsed = channelRequestSchema.safeParse(candidate.request);
      const reason = parsed.success
        ? challengeMismatch(parsed.data, offer, channelId)
        : "its request is not a Stellar channel request";
      if (reason === null) return candidate;
      firstReason ??= reason;
    }
    throw new TollwayError(
      "payment-failed",
      `the MPP channel challenge from ${resource} does not match the offer: ${firstReason}`,
    );
  }

  function challengeMismatch(
    request: ChannelRequest,
    offer: PaymentOffer,
    channelId: string,
  ): string | null {
    if (request.channel !== channelId) {
      return `it names channel ${request.channel}, not ${channelId}`;
    }
    if (request.amount !== offer.amount) {
      return `it asks for ${request.amount}, but the offer was ${offer.amount}`;
    }
    const named = request.methodDetails?.network;
    if (named === undefined || !CHANNEL_NETWORK_NAMES[network].includes(named)) {
      return `it is for network ${named ?? "(none)"}, not ${network}`;
    }
    return null;
  }

  async function refusal(response: Response, resource: string, channelId: string): Promise<never> {
    let detail = `${response.status}`;
    try {
      const body: unknown = await response.json();
      const error = (
        body as { error?: { code?: unknown; message?: unknown; upstreamReason?: unknown } }
      ).error;
      const reason =
        typeof error?.upstreamReason === "string"
          ? error.upstreamReason
          : typeof error?.message === "string"
            ? error.message
            : undefined;
      if (reason !== undefined) detail = `${response.status} ${reason}`;
      if (reason !== undefined && DEAD_CHANNEL.test(reason)) {
        channels.discard?.(channelId);
        throw new TollwayError(
          "channel-not-open",
          `${resource} says channel ${channelId} cannot be used: ${reason}`,
        );
      }
    } catch (error) {
      if (error instanceof TollwayError) throw error;
      // A body that is not the gate's JSON error leaves the status as the detail.
    }
    throw new TollwayError(
      "payment-failed",
      `${resource} refused the voucher for channel ${channelId}: ${detail}`,
    );
  }

  function assertReceiptMatches(
    receipt: SignedReceipt,
    offer: PaymentOffer,
    channelId: string,
    resource: string,
  ): void {
    const body = receipt.receipt;
    const problems: string[] = [];
    if (body.model !== "mpp-channel") problems.push(`model is ${body.model}, not mpp-channel`);
    if (body.amount !== offer.amount)
      problems.push(`amount is ${body.amount}, not ${offer.amount}`);
    if (body.payee !== offer.payTo) problems.push(`payee is ${body.payee}, not ${offer.payTo}`);
    if (body.network !== offer.network) {
      problems.push(`network is ${body.network}, not ${offer.network}`);
    }
    if (body.settlement.kind !== "channel-commitment") {
      problems.push(`settlement is ${body.settlement.kind}, not a channel commitment`);
    } else if (body.settlement.channelId !== channelId) {
      problems.push(`channel is ${body.settlement.channelId}, not ${channelId}`);
    }
    if (problems.length > 0) {
      throw new TollwayError(
        "invalid-receipt",
        `the receipt from ${resource} does not match the offer: ${problems.join("; ")}`,
      );
    }
  }

  return {
    subscribe(emitEvent) {
      emit = emitEvent;
    },
    async settle(request: SettleRequest): Promise<SignedReceipt> {
      assertPayable(request);
      const { resource, offer } = request;
      const { channelId, opened } = await channels.channelFor(offer);
      if (opened) emit?.({ type: "channel:opened", channelId });

      const first = await doFetch(resource, {
        method,
        headers: { [TOLLWAY_CHANNEL_HEADER]: channelId },
      });
      if (first.status !== 402) {
        throw new TollwayError(
          "payment-failed",
          `expected a 402 challenge from ${resource}, got ${first.status}`,
        );
      }
      const challenge = selectChallenge(first, resource, offer, channelId);

      // One method per payment, pinned to the channel this payment uses; the
      // shared store carries the cumulative amount from payment to payment.
      const mppx = Mppx.create({
        methods: [
          stellar.channel({
            commitmentKey,
            allowedChannels: [channelId],
            network: MPP_NETWORK_ID[network],
            store,
            ...(options.rpcUrl !== undefined ? { rpcUrl: options.rpcUrl } : {}),
          }),
        ],
        fetch: doFetch,
        polyfill: false,
      });
      let credential: string;
      try {
        credential = await mppx.createCredential(first, undefined, {
          orderChallenges: (candidates) =>
            candidates.filter((candidate) => candidate.challenge.id === challenge.id),
        });
      } catch (error) {
        throw new TollwayError(
          "payment-failed",
          `could not create the MPP channel voucher for ${resource}: ${messageOf(error)}`,
        );
      }

      const paid = await doFetch(resource, {
        method,
        headers: { [TOLLWAY_CHANNEL_HEADER]: channelId, Authorization: credential },
      });
      if (!paid.ok) return refusal(paid, resource, channelId);

      const receipt = readReceiptHeader(paid, resource, receiptHeader);
      assertReceiptMatches(receipt, offer, channelId, resource);
      return receipt;
    },
  };
}
