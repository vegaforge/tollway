import { createHash, randomUUID } from "node:crypto";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { parseArgs } from "node:util";
import { getRequestListener } from "@hono/node-server";
import { Keypair } from "@stellar/stellar-sdk";
import { honoPaywall, RECEIPT_CONTEXT_KEY } from "@vegaforge/tollway-adapter-hono";
import {
  createClient,
  createKeypairSigner,
  createPaidFetch,
  createX402Settler,
} from "@vegaforge/tollway-client";
import { Ed25519Signer, Ed25519Verifier } from "@vegaforge/tollway-core";
import {
  createHttpFacilitator,
  createInMemorySettlementCache,
  createPaywall,
  type PaywallConfig,
} from "@vegaforge/tollway-server";
import { ExactStellarScheme } from "@x402/stellar/exact/client";
import { type Context, Hono } from "hono";

const PRICE = {
  amount: "10000",
  asset: "USDC:GA5ZSEJYB37JRC5AVCIA5MOP4RHTM335X2KGX3IHOJAPP5RE34K4KZVN",
  payTo: "GBBD47IF6LWK7P7MDEVSCWR7DPUWV3NY3DTQEVFL4NAT4AQH3ZLLFLA5",
  network: "testnet",
  models: ["x402"],
  extra: { areFeesSponsored: true },
} satisfies PaywallConfig;

const emit = (value: unknown) => process.stdout.write(`${JSON.stringify(value)}\n`);

function required(value: string | undefined, flag: string): string {
  if (!value) throw new Error(`missing --${flag}`);
  return value;
}

async function serve(facilitatorUrl: string) {
  const signer = await Ed25519Signer.generate("interop");
  const cache = createInMemorySettlementCache();
  // The mock payments are not real XDR, so tell the gate not to prevalidate them.
  const facilitator = {
    ...createHttpFacilitator(facilitatorUrl),
    acceptsMockPayments: true as const,
  };
  const app = new Hono();
  const server = createServer(getRequestListener(app.fetch));
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const url = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;

  const paywall = (path: string, extra: { bindBody?: { maxBytes: number } } = {}) =>
    honoPaywall(
      createPaywall(
        { ...PRICE, resource: `${url}${path}`, ...extra },
        { signer, facilitator, cache },
      ),
    );
  const record = (c: Context) => emit({ receipt: c.get(RECEIPT_CONTEXT_KEY) });

  app.get("/quote", paywall("/quote"), (c) => {
    record(c);
    return c.json({ quote: "ok" });
  });
  app.post("/infer", paywall("/infer", { bindBody: { maxBytes: 1024 } }), async (c) => {
    record(c);
    // A digest proves the handler saw the body without echoing it back.
    const sha256 = createHash("sha256")
      .update(await c.req.text())
      .digest("hex");
    return c.json({ sha256 });
  });

  emit({ url, keyId: signer.keyId, publicKey: signer.publicJwk().x });
}

async function pay(args: {
  url: string;
  method: string;
  body?: string;
  keyId: string;
  publicKey: string;
}) {
  // Replaces only the Soroban RPC signing step. Challenge parsing, headers,
  // retries and receipt checks are the SDK's own.
  ExactStellarScheme.prototype.createPaymentPayload = async function (x402Version) {
    const { address } = (this as unknown as { signer: { address: string } }).signer;
    return { x402Version, payload: { transaction: `interop:${address}:${randomUUID()}` } };
  };

  const signer = createKeypairSigner(Keypair.random(), "testnet");
  const client = createClient({
    network: "testnet",
    settlers: { x402: createX402Settler({ signer, network: "testnet" }) },
    verifier: new Ed25519Verifier({ [args.keyId]: args.publicKey }),
  });
  const paidFetch = createPaidFetch({ client, network: "testnet" });
  const response = await paidFetch(args.url, { method: args.method, body: args.body });
  if (!response.receipt) throw new Error(`no payment was made (HTTP ${response.status})`);
  emit({ status: response.status, body: await response.text(), receipt: response.receipt });
}

const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: {
    facilitator: { type: "string" },
    url: { type: "string" },
    method: { type: "string", default: "GET" },
    body: { type: "string" },
    "key-id": { type: "string" },
    "public-key": { type: "string" },
  },
});

if (positionals[0] === "serve") {
  await serve(required(values.facilitator, "facilitator"));
} else if (positionals[0] === "pay") {
  await pay({
    url: required(values.url, "url"),
    method: values.method,
    body: values.body,
    keyId: required(values["key-id"], "key-id"),
    publicKey: required(values["public-key"], "public-key"),
  });
} else {
  throw new Error("usage: interop serve|pay");
}
