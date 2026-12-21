import type * as ChannelClient from "@stellar/mpp/channel/client";
import { Keypair } from "@stellar/stellar-sdk";
import {
  buildReceipt,
  ChannelOpenFailedError,
  Ed25519Signer,
  type PaymentOffer,
  type SignedReceipt,
  signReceipt,
  TollwayError,
} from "@vegaforge/tollway-core";
import { Challenge, Credential } from "mppx";
import { beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import type { SettlerEvent } from "./index.js";
import {
  type ChannelChoice,
  type ChannelProvider,
  createManagedChannelProvider,
  createMppChannelSettler,
  type MppChannelSettlerOptions,
  TOLLWAY_CHANNEL_HEADER,
} from "./mpp-channel-settler.js";
import { TOLLWAY_RECEIPT_HEADER } from "./receipt-header.js";

// The real stellar.channel method simulates the commitment against Soroban
// RPC, so its createCredential is stubbed at the module boundary. Everything
// else is real: the method's name, intent and schema, mppx's challenge
// selection and credential format.
const channelMethod = vi.hoisted(() => ({
  parameters: [] as Array<Record<string, unknown>>,
  createCredential: vi.fn(),
}));

vi.mock("@stellar/mpp/channel/client", async () => {
  const actual = await vi.importActual<typeof ChannelClient>("@stellar/mpp/channel/client");
  type Parameters_ = Parameters<typeof actual.stellar.channel>[0];
  type CreateCredentialInput = Parameters<
    ReturnType<typeof actual.stellar.channel>["createCredential"]
  >[0];
  const wrapped = (parameters: Parameters_) => {
    channelMethod.parameters.push({ ...parameters });
    const method = actual.stellar.channel(parameters);
    return {
      ...method,
      createCredential: async (input: CreateCredentialInput) => {
        channelMethod.createCredential(input);
        return Credential.serialize({
          challenge: input.challenge,
          payload: { action: "voucher", amount: "20000", signature: "a".repeat(128) },
        });
      },
    };
  };
  return { ...actual, stellar: Object.assign(wrapped, { channel: wrapped }) };
});

const RESOURCE = "https://api.example.com/channel/quote";
const PAYEE = Keypair.random().publicKey();
const USDC = "CBIELTK6YBZJU5UP2WWQEUCYKLPU6AUNZ2BQ4WWFEIE3USCIHMXQDAMA";
const CHANNEL = "CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC";
const OTHER_CHANNEL = "CBIELTK6YBZJU5UP2WWQEUCYKLPU6AUNZ2BQ4WWFEIE3USCIHMXQDAMA";
const COMMITMENT_KEY = Keypair.random();

const offer: PaymentOffer = {
  resource: RESOURCE,
  amount: "10000",
  asset: USDC,
  payTo: PAYEE,
  network: "testnet",
  models: ["mpp-channel"],
};

function channelRequest(overrides: Record<string, unknown> = {}): Record<string, unknown> {
  return {
    amount: offer.amount,
    channel: CHANNEL,
    methodDetails: { network: "testnet" },
    ...overrides,
  };
}

function challengeHeader(
  request: Record<string, unknown> = channelRequest(),
  shape: { method?: string; intent?: string } = {},
): string {
  return Challenge.serialize(
    Challenge.from({
      id: `challenge-${Math.random().toString(36).slice(2)}`,
      realm: "tollway",
      method: shape.method ?? "stellar",
      intent: shape.intent ?? "channel",
      request,
      expires: new Date(Date.now() + 60_000).toISOString(),
    }),
  );
}

function challengeResponse(header: string | null = challengeHeader()): Response {
  return new Response(JSON.stringify({ error: "payment required" }), {
    status: 402,
    headers: header === null ? {} : { "WWW-Authenticate": header },
  });
}

let signedReceipt: SignedReceipt;

async function receiptFor(overrides: Partial<Parameters<typeof buildReceipt>[0]> = {}) {
  const signer = await Ed25519Signer.generate();
  return signReceipt(
    buildReceipt({
      payer: Keypair.random().publicKey(),
      payee: PAYEE,
      amount: offer.amount,
      asset: USDC,
      resource: RESOURCE,
      model: "mpp-channel",
      settlement: { kind: "channel-commitment", channelId: CHANNEL, sequence: 1 },
      network: "testnet",
      ...overrides,
    }),
    signer,
  );
}

beforeAll(async () => {
  signedReceipt = await receiptFor();
});

function receiptValue(receipt: unknown = signedReceipt): string {
  return Buffer.from(JSON.stringify(receipt)).toString("base64");
}

function paidResponse(
  headers: Record<string, string> = { [TOLLWAY_RECEIPT_HEADER]: receiptValue() },
): Response {
  return new Response(JSON.stringify({ quote: 1 }), { status: 200, headers });
}

function refusalResponse(status: number, reason: string, code = "payment-invalid"): Response {
  return new Response(JSON.stringify({ error: { code, message: code, upstreamReason: reason } }), {
    status,
  });
}

type Call = { url: string; init: RequestInit | undefined };

function scriptedFetch(...responses: Response[]) {
  const calls: Call[] = [];
  const fetch = vi.fn(async (url: string | URL | Request, init?: RequestInit) => {
    calls.push({ url: String(url), init });
    const next = responses.shift();
    if (!next) throw new Error("scripted fetch ran out of responses");
    return next;
  });
  return { fetch: fetch as unknown as typeof globalThis.fetch, calls };
}

function provider(opened = false, channelId = CHANNEL) {
  return {
    channelFor: vi.fn<(offer: PaymentOffer) => Promise<ChannelChoice>>(async () => ({
      channelId,
      opened,
    })),
    discard: vi.fn<(channelId: string) => void>(),
  } satisfies ChannelProvider;
}

function settler(
  fetch: typeof globalThis.fetch,
  channels: ChannelProvider = provider(),
  extra: Partial<MppChannelSettlerOptions> = {},
) {
  return createMppChannelSettler({
    keypair: COMMITMENT_KEY,
    network: "testnet",
    channels,
    fetch,
    ...extra,
  } as MppChannelSettlerOptions);
}

async function rejection(promise: Promise<unknown>): Promise<TollwayError> {
  const error = await promise.then(
    () => {
      throw new Error("expected a rejection");
    },
    (reason: unknown) => reason,
  );
  expect(error).toBeInstanceOf(TollwayError);
  return error as TollwayError;
}

const request = { resource: RESOURCE, offer, model: "mpp-channel" } as const;

beforeEach(() => {
  channelMethod.parameters.length = 0;
  channelMethod.createCredential.mockClear();
});

describe("createMppChannelSettler", () => {
  it("names the channel, answers its challenge with a voucher and returns the gate's receipt", async () => {
    const { fetch, calls } = scriptedFetch(challengeResponse(), paidResponse());
    const receipt = await settler(fetch).settle(request);

    expect(receipt).toEqual(signedReceipt);
    expect(calls).toHaveLength(2);
    expect(new Headers(calls[0]?.init?.headers).get(TOLLWAY_CHANNEL_HEADER)).toBe(CHANNEL);
    const second = new Headers(calls[1]?.init?.headers);
    expect(second.get(TOLLWAY_CHANNEL_HEADER)).toBe(CHANNEL);
    const authorization = second.get("Authorization") ?? "";
    expect(authorization).toMatch(/^Payment /);
    expect(Credential.deserialize(authorization).payload).toEqual({
      action: "voucher",
      amount: "20000",
      signature: "a".repeat(128),
    });
    expect(channelMethod.createCredential).toHaveBeenCalledTimes(1);
  });

  it("pins @stellar/mpp to the chosen channel, the network and one shared store", async () => {
    const first = scriptedFetch(challengeResponse(), paidResponse());
    const second = scriptedFetch(challengeResponse(), paidResponse());
    const channels = provider();
    const s = settler(first.fetch, channels);
    await s.settle(request);
    // A second payment through the same settler reuses the same store.
    const again = createMppChannelSettler({
      keypair: COMMITMENT_KEY,
      network: "testnet",
      channels,
      fetch: second.fetch,
      store: channelMethod.parameters[0]?.store as never,
    });
    await again.settle(request);

    expect(channelMethod.parameters[0]).toMatchObject({
      allowedChannels: [CHANNEL],
      network: "stellar:testnet",
      commitmentKey: COMMITMENT_KEY,
    });
    expect(channelMethod.parameters[0]?.store).toBeDefined();
    expect(channelMethod.parameters[1]?.store).toBe(channelMethod.parameters[0]?.store);
  });

  it("keeps one store across payments from the same settler", async () => {
    const { fetch } = scriptedFetch(
      challengeResponse(),
      paidResponse(),
      challengeResponse(),
      paidResponse(),
    );
    const s = settler(fetch);
    await s.settle(request);
    await s.settle(request);
    expect(channelMethod.parameters[1]?.store).toBe(channelMethod.parameters[0]?.store);
  });

  it("passes a custom store and RPC URL through", async () => {
    const { fetch } = scriptedFetch(challengeResponse(), paidResponse());
    const store = { custom: true } as never;
    await settler(fetch, provider(), { store, rpcUrl: "https://rpc.example" }).settle(request);
    expect(channelMethod.parameters[0]).toMatchObject({ store, rpcUrl: "https://rpc.example" });
  });

  it("tells the client when it opened a channel, and not when it reused one", async () => {
    const events: SettlerEvent[] = [];
    const opened = settler(
      scriptedFetch(challengeResponse(), paidResponse()).fetch,
      provider(true),
    );
    opened.subscribe?.((event) => events.push(event));
    await opened.settle(request);
    const reused = settler(
      scriptedFetch(challengeResponse(), paidResponse()).fetch,
      provider(false),
    );
    reused.subscribe?.((event) => events.push(event));
    await reused.settle(request);

    expect(events).toEqual([{ type: "channel:opened", channelId: CHANNEL }]);
  });

  it("refuses a challenge it should not sign, before creating a voucher", async () => {
    const cases: Array<[string, Response]> = [
      [
        "another channel",
        challengeResponse(challengeHeader(channelRequest({ channel: OTHER_CHANNEL }))),
      ],
      ["another amount", challengeResponse(challengeHeader(channelRequest({ amount: "99999" })))],
      [
        "another network",
        challengeResponse(
          challengeHeader(channelRequest({ methodDetails: { network: "public" } })),
        ),
      ],
      ["no network", challengeResponse(challengeHeader(channelRequest({ methodDetails: {} })))],
      [
        "a charge challenge",
        challengeResponse(challengeHeader(channelRequest(), { intent: "charge" })),
      ],
      ["no challenge", challengeResponse(null)],
      ["a malformed request", challengeResponse(challengeHeader({ amount: 5 }))],
    ];
    for (const [name, response] of cases) {
      const { fetch, calls } = scriptedFetch(response);
      const error = await rejection(settler(fetch).settle(request));
      expect(error.code, name).toBe("payment-failed");
      expect(calls, name).toHaveLength(1);
    }
    expect(channelMethod.createCredential).not.toHaveBeenCalled();
  });

  it("refuses when the first answer is not a 402", async () => {
    const { fetch } = scriptedFetch(new Response("free", { status: 200 }));
    const error = await rejection(settler(fetch).settle(request));
    expect(error.message).toMatch(/expected a 402/);
  });

  it("maps a refused voucher to payment-failed with the channel reason", async () => {
    const { fetch } = scriptedFetch(
      challengeResponse(),
      refusalResponse(402, "wrong-increment: the voucher must add exactly 10000"),
    );
    const error = await rejection(settler(fetch).settle(request));
    expect(error.code).toBe("payment-failed");
    expect(error.message).toMatch(/wrong-increment/);
  });

  it.each(["channel-closed", "channel-settling", "channel-closing"])(
    "maps %s to channel-not-open and stops choosing that channel",
    async (reason) => {
      const channels = provider();
      const { fetch } = scriptedFetch(
        challengeResponse(),
        refusalResponse(402, `${reason}: the channel is gone`),
      );
      const error = await rejection(settler(fetch, channels).settle(request));
      expect(error.code).toBe("channel-not-open");
      expect(channels.discard).toHaveBeenCalledWith(CHANNEL);
    },
  );

  it("reports a refusal that is not the gate's JSON by its status", async () => {
    const { fetch } = scriptedFetch(challengeResponse(), new Response("<html>", { status: 503 }));
    const error = await rejection(settler(fetch).settle(request));
    expect(error.code).toBe("payment-failed");
    expect(error.message).toMatch(/503/);
  });

  it("never invents a receipt: a paid answer without one is invalid-receipt", async () => {
    const { fetch } = scriptedFetch(challengeResponse(), paidResponse({}));
    const error = await rejection(settler(fetch).settle(request));
    expect(error.code).toBe("invalid-receipt");
  });

  it("refuses a receipt for another channel, model, amount, payee or network", async () => {
    const bad: Array<[string, SignedReceipt]> = [
      [
        "channel",
        await receiptFor({
          settlement: { kind: "channel-commitment", channelId: OTHER_CHANNEL, sequence: 1 },
        }),
      ],
      [
        "model",
        await receiptFor({ model: "x402", settlement: { kind: "transaction", txHash: "tx" } }),
      ],
      ["amount", await receiptFor({ amount: "1" })],
      ["payee", await receiptFor({ payee: Keypair.random().publicKey() })],
      ["network", await receiptFor({ network: "mainnet" })],
    ];
    for (const [name, receipt] of bad) {
      const { fetch } = scriptedFetch(
        challengeResponse(),
        paidResponse({ [TOLLWAY_RECEIPT_HEADER]: receiptValue(receipt) }),
      );
      const error = await rejection(settler(fetch).settle(request));
      expect(error.code, name).toBe("invalid-receipt");
    }
  });

  it("refuses a request it cannot pay, before any network call", async () => {
    const { fetch } = scriptedFetch();
    const s = settler(fetch);
    expect((await rejection(s.settle({ ...request, model: "x402" }))).message).toMatch(
      /cannot settle model/,
    );
    expect(
      (await rejection(s.settle({ ...request, offer: { ...offer, network: "mainnet" } }))).message,
    ).toMatch(/configured for testnet/);
    expect(fetch).not.toHaveBeenCalled();
  });

  it("needs exactly one of signer or keypair", () => {
    const base = { network: "testnet", channels: provider() } as const;
    expect(() => createMppChannelSettler(base as never)).toThrow(TypeError);
    expect(() =>
      createMppChannelSettler({ ...base, keypair: COMMITMENT_KEY, signer: {} } as never),
    ).toThrow(TypeError);
  });

  it("passes a channel-open failure from the provider on untouched", async () => {
    const failure = new ChannelOpenFailedError({
      counterparty: PAYEE,
      asset: USDC,
      submission: "not-submitted",
    });
    const channels = provider();
    channels.channelFor.mockRejectedValueOnce(failure);
    const { fetch } = scriptedFetch();
    await expect(settler(fetch, channels).settle(request)).rejects.toBe(failure);
    expect(fetch).not.toHaveBeenCalled();
  });
});

describe("createManagedChannelProvider", () => {
  const room = { id: CHANNEL, deposit: "100000", committed: "0" };
  const full = { id: OTHER_CHANNEL, deposit: "100000", committed: "95000" };

  function manager(channels: Array<{ id: string; deposit: string; committed: string }>) {
    return {
      listChannels: vi.fn(async () => ({ channels })),
      open: vi.fn(async () => ({ id: "CNEW" })),
    };
  }

  it("reuses an open channel with room for one more payment", async () => {
    const m = manager([full, room]);
    const choice = await createManagedChannelProvider(m, { depositFor: () => "1" }).channelFor(
      offer,
    );
    expect(choice).toEqual({ channelId: CHANNEL, opened: false });
    expect(m.open).not.toHaveBeenCalled();
    expect(m.listChannels).toHaveBeenCalledWith({
      status: "open",
      counterparty: PAYEE,
      asset: USDC,
      network: "testnet",
    });
  });

  it("opens a channel, sized by depositFor, when none has room", async () => {
    const m = manager([full]);
    const choice = await createManagedChannelProvider(m, {
      depositFor: (o) => String(BigInt(o.amount) * 100n),
    }).channelFor(offer);
    expect(choice).toEqual({ channelId: "CNEW", opened: true });
    expect(m.open).toHaveBeenCalledWith({
      counterparty: PAYEE,
      asset: USDC,
      deposit: "1000000",
      network: "testnet",
    });
  });

  it("opens once for concurrent payments to one payee", async () => {
    const m = manager([]);
    const p = createManagedChannelProvider(m, { depositFor: () => "1000000" });
    const [a, b] = await Promise.all([p.channelFor(offer), p.channelFor(offer)]);
    expect(a).toEqual(b);
    expect(m.open).toHaveBeenCalledTimes(1);
  });

  it("skips a channel the service said is closed", async () => {
    const m = manager([room]);
    const p = createManagedChannelProvider(m, { depositFor: () => "1000000" });
    p.discard?.(CHANNEL);
    expect(await p.channelFor(offer)).toEqual({ channelId: "CNEW", opened: true });
  });

  it("reports a failed open as possibly landed, unless it already says more", async () => {
    const m = manager([]);
    m.open.mockRejectedValueOnce(new Error("rpc timeout"));
    const p = createManagedChannelProvider(m, { depositFor: () => "1" });
    const error = await rejection(p.channelFor(offer));
    expect(error).toBeInstanceOf(ChannelOpenFailedError);
    expect((error as ChannelOpenFailedError).submission).toBe("ambiguous");

    const specific = new ChannelOpenFailedError({
      counterparty: PAYEE,
      asset: USDC,
      submission: "failed",
    });
    m.open.mockRejectedValueOnce(specific);
    await expect(p.channelFor(offer)).rejects.toBe(specific);
  });
});
