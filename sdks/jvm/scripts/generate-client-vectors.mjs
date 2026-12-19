#!/usr/bin/env node
/**
 * Generates the JVM client's cross-language vectors from the TypeScript client.
 *
 *   pnpm --filter @vegaforge/tollway-core --filter @vegaforge/tollway-client build
 *   node sdks/jvm/scripts/generate-client-vectors.mjs
 *   pnpm exec biome format --write sdks/jvm/tollway-client/src/test/resources/client-vectors.json
 *
 * Writes sdks/jvm/tollway-client/src/test/resources/client-vectors.json. Every
 * expected value comes from the TypeScript packages' public API, driven with a
 * stubbed fetch and a frozen clock, so the file records what TypeScript does:
 *
 * - challenge: createPaidFetch reads a 402 into an offer (challenge.ts).
 * - router: createDefaultRouter picks a settlement model (router.ts).
 * - x402: createX402Settler signs the x402 exact payment on Stellar with
 *   @x402/stellar, against canned Soroban RPC and Horizon answers; the vector
 *   holds those answers and the PAYMENT-SIGNATURE header it sent.
 *
 * Nothing here touches a network. The keys are derived from fixed labels and
 * hold no funds on any network.
 */

import { createHash } from "node:crypto";
import { mkdirSync } from "node:fs";
import { writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

import { decodePaymentHeader } from "./payment-payload.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const repo = join(here, "..", "..", "..");
const clientRequire = createRequire(join(repo, "packages", "client", "package.json"));
const load = (specifier) => import(pathToFileURL(clientRequire.resolve(specifier)).href);

const core = await import(pathToFileURL(join(repo, "packages", "core", "dist", "index.js")).href);
const client = await import(
  pathToFileURL(join(repo, "packages", "client", "dist", "index.js")).href
);
const stellar = await load("@stellar/stellar-sdk");
const { Keypair, Address, xdr, nativeToScVal, Networks, StrKey, Asset } = stellar;

const NOW_MS = Date.parse("2026-12-19T12:00:00.000Z");
const realNow = Date.now;
Date.now = () => NOW_MS;

const USDC_TESTNET = "CBIELTK6YBZJU5UP2WWQEUCYKLPU6AUNZ2BQ4WWFEIE3USCIHMXQDAMA";
const USDC_PUBNET = "CCW67TSZV3SSS2HXMBQ5JFGCKJNXKZM7UQUWUZPUTHXSTZLEO7SJMI75";
const seed = (label) => createHash("sha256").update(label).digest();
const PAYER = Keypair.fromRawEd25519Seed(seed("tollway-jvm-vector-payer"));
const PAYEE = Keypair.fromRawEd25519Seed(seed("tollway-jvm-vector-payee")).publicKey();
const ISSUER = Keypair.fromRawEd25519Seed(seed("tollway-jvm-vector-issuer")).publicKey();

const b64 = (value) => Buffer.from(JSON.stringify(value), "utf8").toString("base64");
const b64url = (value) => Buffer.from(JSON.stringify(value), "utf8").toString("base64url");

// ---- challenge ------------------------------------------------------------------------------

function requirement(overrides = {}) {
  return {
    scheme: "exact",
    network: "stellar:testnet",
    asset: USDC_TESTNET,
    amount: "10000",
    payTo: PAYEE,
    maxTimeoutSeconds: 60,
    extra: { areFeesSponsored: true },
    ...overrides,
  };
}

function paymentRequired(accepts, extras = {}) {
  return b64({
    x402Version: 2,
    resource: { url: "https://api.example.com/quotes", description: "quotes" },
    accepts,
    ...extras,
  });
}

function mpp(intent, request, extra = "") {
  return `Payment id="c-${intent}", realm="api.example.com", method="stellar", intent="${intent}", request="${b64url(request)}"${extra}`;
}

const chargeRequest = (overrides = {}) => ({
  amount: "10000",
  currency: USDC_TESTNET,
  recipient: PAYEE,
  methodDetails: { network: "stellar:testnet" },
  ...overrides,
});
const channelRequest = (overrides = {}) => ({
  amount: "10000",
  channel: "CAAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQC526",
  methodDetails: { network: "testnet" },
  ...overrides,
});

const sacTestnet = new Asset("USDC", ISSUER).contractId(Networks.TESTNET);
const bodyText = '{"symbol":"XLM"}';
const bodyDigest = createHash("sha256").update(bodyText).digest("base64url");

const challengeCases = [
  ["x402-only", {}, [["PAYMENT-REQUIRED", paymentRequired([requirement()])]]],
  [
    "x402-picks-stellar-exact-for-network",
    {},
    [
      [
        "PAYMENT-REQUIRED",
        paymentRequired([
          requirement({ scheme: "upto" }),
          requirement({ network: "stellar:pubnet", amount: "1" }),
          requirement({ amount: "20000" }),
        ]),
      ],
    ],
  ],
  [
    "x402-mainnet",
    { network: "mainnet" },
    [
      [
        "PAYMENT-REQUIRED",
        paymentRequired([requirement({ network: "stellar:pubnet", asset: USDC_PUBNET })]),
      ],
    ],
  ],
  [
    "x402-no-option-for-network",
    { network: "mainnet" },
    [["PAYMENT-REQUIRED", paymentRequired([requirement()])]],
  ],
  ["x402-not-base64-json", {}, [["PAYMENT-REQUIRED", "not base64!"]]],
  ["x402-version-1", {}, [["PAYMENT-REQUIRED", b64({ x402Version: 1, accepts: [requirement()] })]]],
  [
    "x402-decimal-amount",
    {},
    [["PAYMENT-REQUIRED", paymentRequired([requirement({ amount: "1.5" })])]],
  ],
  ["x402-empty-accepts", {}, [["PAYMENT-REQUIRED", paymentRequired([])]]],
  ["mpp-charge-only", {}, [["WWW-Authenticate", mpp("charge", chargeRequest())]]],
  [
    "x402-and-mpp-charge-agree",
    {},
    [
      ["PAYMENT-REQUIRED", paymentRequired([requirement()])],
      ["WWW-Authenticate", mpp("charge", chargeRequest())],
    ],
  ],
  [
    "x402-classic-asset-and-mpp-charge-sac",
    {},
    [
      ["PAYMENT-REQUIRED", paymentRequired([requirement({ asset: `USDC:${ISSUER}` })])],
      ["WWW-Authenticate", mpp("charge", chargeRequest({ currency: sacTestnet }))],
    ],
  ],
  [
    "x402-and-mpp-charge-disagree-on-amount",
    {},
    [
      ["PAYMENT-REQUIRED", paymentRequired([requirement()])],
      ["WWW-Authenticate", mpp("charge", chargeRequest({ amount: "10001" }))],
    ],
  ],
  [
    "x402-and-mpp-charge-disagree-on-payee",
    {},
    [
      ["PAYMENT-REQUIRED", paymentRequired([requirement()])],
      ["WWW-Authenticate", mpp("charge", chargeRequest({ recipient: ISSUER }))],
    ],
  ],
  ["mpp-channel-only", {}, [["WWW-Authenticate", mpp("channel", channelRequest())]]],
  [
    "x402-and-mpp-channel",
    {},
    [
      ["PAYMENT-REQUIRED", paymentRequired([requirement()])],
      ["WWW-Authenticate", mpp("channel", channelRequest())],
    ],
  ],
  [
    "x402-and-mpp-channel-other-amount",
    {},
    [
      ["PAYMENT-REQUIRED", paymentRequired([requirement()])],
      ["WWW-Authenticate", mpp("channel", channelRequest({ amount: "5" }))],
    ],
  ],
  [
    "all-three-in-one-header",
    {},
    [
      ["PAYMENT-REQUIRED", paymentRequired([requirement()])],
      [
        "WWW-Authenticate",
        `${mpp("charge", chargeRequest())}, ${mpp("channel", channelRequest())}`,
      ],
    ],
  ],
  [
    "all-three-in-two-headers",
    {},
    [
      ["PAYMENT-REQUIRED", paymentRequired([requirement()])],
      ["WWW-Authenticate", mpp("charge", chargeRequest())],
      ["WWW-Authenticate", mpp("channel", channelRequest())],
    ],
  ],
  [
    "bearer-challenge-is-not-mpp",
    {},
    [
      ["PAYMENT-REQUIRED", paymentRequired([requirement()])],
      ["WWW-Authenticate", 'Bearer realm="api.example.com"'],
    ],
  ],
  [
    "malformed-payment-challenge-is-ignored",
    {},
    [
      ["PAYMENT-REQUIRED", paymentRequired([requirement()])],
      [
        "WWW-Authenticate",
        'Payment id="x", realm="api.example.com", method="stellar", intent="charge"',
      ],
    ],
  ],
  [
    "mpp-charge-without-network-is-not-an-offer",
    {},
    [["WWW-Authenticate", mpp("charge", chargeRequest({ methodDetails: undefined }))]],
  ],
  [
    "mpp-charge-other-method-is-ignored",
    {},
    [
      [
        "WWW-Authenticate",
        mpp("charge", chargeRequest()).replace('method="stellar"', 'method="tempo"'),
      ],
    ],
  ],
  [
    "mpp-charge-other-network-is-ignored",
    {},
    [
      [
        "WWW-Authenticate",
        mpp("charge", chargeRequest({ methodDetails: { network: "stellar:pubnet" } })),
      ],
    ],
  ],
  [
    "mpp-charge-escaped-quoted-values",
    {},
    [["WWW-Authenticate", mpp("charge", chargeRequest(), ', description="a \\"quoted\\" note"')]],
  ],
  [
    "body-bound-resource",
    { method: "POST", body: bodyText },
    [
      [
        "PAYMENT-REQUIRED",
        paymentRequired([requirement()], {
          resource: { url: `https://api.example.com/quotes#body-sha256=${bodyDigest}` },
        }),
      ],
    ],
  ],
  [
    "body-bound-resource-other-body",
    { method: "POST", body: '{"symbol":"BTC"}' },
    [
      [
        "PAYMENT-REQUIRED",
        paymentRequired([requirement()], {
          resource: { url: `https://api.example.com/quotes#body-sha256=${bodyDigest}` },
        }),
      ],
    ],
  ],
  ["no-challenge", {}, []],
];

async function readChallenge(headers, options) {
  let offer;
  const paidFetch = client.createPaidFetch({
    network: options.network ?? "testnet",
    fetch: async () => new Response(null, { status: 402, headers }),
    client: {
      pay: async (request) => {
        offer = request.offer;
        throw new Error("captured");
      },
    },
  });
  try {
    await paidFetch("https://api.example.com/quotes", {
      method: options.method ?? "GET",
      ...(options.body === undefined ? {} : { body: options.body }),
    });
  } catch (error) {
    if (offer !== undefined) return { offer };
    return { error: { code: error.code, message: error.message } };
  }
  throw new Error("paid fetch returned without paying");
}

const challengeVectors = [];
for (const [name, options, headers] of challengeCases) {
  challengeVectors.push({
    name,
    request: {
      url: "https://api.example.com/quotes",
      method: options.method ?? "GET",
      body: options.body ?? null,
    },
    network: options.network ?? "testnet",
    headers,
    expected: await readChallenge(headers, options),
  });
}

// ---- router ---------------------------------------------------------------------------------

const offer = (models) => ({
  resource: "https://api.example.com/quotes",
  amount: "10000",
  asset: USDC_TESTNET,
  payTo: PAYEE,
  network: "testnet",
  models,
});

const routerCases = [
  ["offer-prefers-x402", {}, { offer: offer(["mpp-channel", "mpp-charge", "x402"]) }],
  ["offer-without-x402", {}, { offer: offer(["mpp-channel", "mpp-charge"]) }],
  [
    "policy-narrows-models",
    {},
    { offer: offer(["x402", "mpp-charge"]), allowedModels: ["mpp-charge"] },
  ],
  ["no-viable-model", {}, { offer: offer(["x402"]), allowedModels: ["mpp-charge"] }],
  ["override-wins", {}, { offer: offer(["x402"]), override: "mpp-charge" }],
  ["override-channel-quarantined", {}, { override: "mpp-channel", quarantined: true }],
  [
    "quarantined-drops-channel",
    {},
    { offer: offer(["mpp-channel", "mpp-charge"]), quarantined: true },
  ],
  ["quarantined-only-channel", {}, { offer: offer(["mpp-channel"]), quarantined: true }],
  ["no-offer-defaults-to-x402", {}, {}],
  ["no-offer-x402-not-allowed", {}, { allowedModels: ["mpp-channel", "mpp-charge"] }],
  ["no-offer-quarantined-channel-only", {}, { allowedModels: ["mpp-channel"], quarantined: true }],
  [
    "traffic-promotes-to-channel",
    { channelThreshold: { requestsPerMinute: 60, minWindowSeconds: 300 } },
    {
      offer: offer(["x402", "mpp-channel"]),
      traffic: { requestsPerMinute: 60, windowSeconds: 300 },
    },
  ],
  [
    "traffic-short-window-no-promotion",
    { channelThreshold: { requestsPerMinute: 60, minWindowSeconds: 300 } },
    {
      offer: offer(["x402", "mpp-channel"]),
      traffic: { requestsPerMinute: 600, windowSeconds: 299 },
    },
  ],
  [
    "traffic-promotion-needs-offer",
    { channelThreshold: { requestsPerMinute: 60, minWindowSeconds: 300 } },
    { offer: offer(["x402"]), traffic: { requestsPerMinute: 600, windowSeconds: 600 } },
  ],
  [
    "traffic-demotes-below-80-percent",
    { channelThreshold: { requestsPerMinute: 60, minWindowSeconds: 300 } },
    {
      offer: offer(["mpp-channel", "x402"]),
      allowedModels: ["mpp-channel", "x402"],
      traffic: { requestsPerMinute: 47, windowSeconds: 300 },
    },
  ],
  [
    "explicit-demotion-threshold",
    {
      channelThreshold: { requestsPerMinute: 60, minWindowSeconds: 300 },
      demotionThreshold: { requestsPerMinute: 10, minWindowSeconds: 60 },
    },
    {
      offer: offer(["mpp-channel"]),
      allowedModels: ["mpp-channel"],
      traffic: { requestsPerMinute: 30, windowSeconds: 300 },
    },
  ],
  ["invalid-threshold", { channelThreshold: { requestsPerMinute: 0, minWindowSeconds: 300 } }, {}],
];

const routerVectors = [];
for (const [name, options, input] of routerCases) {
  let expected;
  try {
    const router = core.createDefaultRouter(options);
    expected = {
      decision: await router.decide({
        counterparty: PAYEE,
        resource: "https://api.example.com/quotes",
        ...input,
      }),
    };
  } catch (error) {
    expected = { error: { code: error.code, message: error.message } };
  }
  routerVectors.push({
    name,
    options,
    input: { counterparty: PAYEE, resource: "https://api.example.com/quotes", ...input },
    expected,
  });
}

// ---- x402 exact on Stellar ------------------------------------------------------------------

const LATEST_LEDGER = 1_234_567;
const NONCE = "5678901234567890123";
const transferArgs = [
  nativeToScVal(PAYER.publicKey(), { type: "address" }),
  nativeToScVal(PAYEE, { type: "address" }),
  nativeToScVal("10000", { type: "i128" }),
];

function unsignedAuthEntry() {
  return new xdr.SorobanAuthorizationEntry({
    credentials: xdr.SorobanCredentials.sorobanCredentialsAddress(
      new xdr.SorobanAddressCredentials({
        address: Address.fromString(PAYER.publicKey()).toScAddress(),
        nonce: xdr.Int64.fromString(NONCE),
        signatureExpirationLedger: 0,
        signature: xdr.ScVal.scvVoid(),
      }),
    ),
    rootInvocation: new xdr.SorobanAuthorizedInvocation({
      function: xdr.SorobanAuthorizedFunction.sorobanAuthorizedFunctionTypeContractFn(
        new xdr.InvokeContractArgs({
          contractAddress: Address.fromString(USDC_TESTNET).toScAddress(),
          functionName: "transfer",
          args: transferArgs,
        }),
      ),
      subInvocations: [],
    }),
  });
}

function contractDataKey(contract, key) {
  return xdr.LedgerKey.contractData(
    new xdr.LedgerKeyContractData({
      contract: Address.fromString(contract).toScAddress(),
      key,
      durability: xdr.ContractDataDurability.persistent(),
    }),
  );
}

function transactionData(resourceFee, instructions, withAccount) {
  const balance = (account) =>
    contractDataKey(
      USDC_TESTNET,
      xdr.ScVal.scvVec([
        xdr.ScVal.scvSymbol("Balance"),
        nativeToScVal(account, { type: "address" }),
      ]),
    );
  const readOnly = [
    xdr.LedgerKey.contractData(
      new xdr.LedgerKeyContractData({
        contract: Address.fromString(USDC_TESTNET).toScAddress(),
        key: xdr.ScVal.scvLedgerKeyContractInstance(),
        durability: xdr.ContractDataDurability.persistent(),
      }),
    ),
  ];
  if (withAccount) {
    readOnly.push(
      xdr.LedgerKey.account(new xdr.LedgerKeyAccount({ accountId: PAYER.xdrPublicKey() })),
    );
  }
  return new xdr.SorobanTransactionData({
    ext: new xdr.SorobanTransactionDataExt(0),
    resources: new xdr.SorobanResources({
      footprint: new xdr.LedgerFootprint({
        readOnly,
        readWrite: [balance(PAYER.publicKey()), balance(PAYEE)],
      }),
      instructions,
      diskReadBytes: 1024,
      writeBytes: 512,
    }),
    resourceFee: xdr.Int64.fromString(String(resourceFee)),
  }).toXDR("base64");
}

const simulations = [
  {
    transactionData: transactionData(81234, 123456, false),
    minResourceFee: "81234",
    results: [
      { auth: [unsignedAuthEntry().toXDR("base64")], xdr: xdr.ScVal.scvVoid().toXDR("base64") },
    ],
    latestLedger: LATEST_LEDGER,
  },
  {
    transactionData: transactionData(95678, 234567, true),
    minResourceFee: "95678",
    results: [{ auth: [], xdr: xdr.ScVal.scvVoid().toXDR("base64") }],
    latestLedger: LATEST_LEDGER,
  },
];
const zeroHash = Buffer.alloc(32);
const ledgerHeader = new xdr.LedgerHeader({
  ledgerVersion: 23,
  previousLedgerHash: zeroHash,
  scpValue: new xdr.StellarValue({
    txSetHash: zeroHash,
    closeTime: xdr.Uint64.fromString(String(NOW_MS / 1000)),
    upgrades: [],
    ext: xdr.StellarValueExt.stellarValueBasic(),
  }),
  txSetResultHash: zeroHash,
  bucketListHash: zeroHash,
  ledgerSeq: LATEST_LEDGER,
  totalCoins: xdr.Int64.fromString("1000000000000000000"),
  feePool: xdr.Int64.fromString("0"),
  inflationSeq: 0,
  idPool: xdr.Uint64.fromString("0"),
  baseFee: 100,
  baseReserve: 5000000,
  maxTxSetSize: 1000,
  skipList: [zeroHash, zeroHash, zeroHash, zeroHash],
  ext: new xdr.LedgerHeaderExt(0),
});
const latestLedger = {
  id: "a".repeat(64),
  protocolVersion: 23,
  sequence: LATEST_LEDGER,
  ledgerCloseTime: String(NOW_MS / 1000),
  headerXdr: ledgerHeader.toXDR("base64"),
  metadataXdr: new xdr.LedgerCloseMeta(
    0,
    new xdr.LedgerCloseMetaV0({
      ledgerHeader: new xdr.LedgerHeaderHistoryEntry({
        hash: zeroHash,
        header: ledgerHeader,
        ext: new xdr.LedgerHeaderHistoryEntryExt(0),
      }),
      txSet: new xdr.TransactionSet({ previousLedgerHash: zeroHash, txes: [] }),
      txProcessing: [],
      upgradesProcessing: [],
      scpInfo: [],
    }),
  ).toXDR("base64"),
};
const ledgerCloseTimes = Array.from({ length: 20 }, (_, index) =>
  new Date(NOW_MS - index * 6_000).toISOString().replace(".000Z", "Z"),
);

const x402Requirement = requirement();
const x402Challenge = paymentRequired([x402Requirement]);
const rpcCalls = [];
let paymentHeader;
const stubFetch = async (input, init) => {
  const url = typeof input === "string" ? input : input.url;
  const body =
    init?.body ?? (typeof input === "object" && "text" in input ? await input.text() : undefined);
  if (url.startsWith("https://rpc.example.test")) {
    const call = JSON.parse(typeof body === "string" ? body : new TextDecoder().decode(body));
    rpcCalls.push(call.method);
    const result =
      call.method === "getLatestLedger"
        ? latestLedger
        : simulations[rpcCalls.filter((method) => method === "simulateTransaction").length - 1];
    return Response.json({ jsonrpc: "2.0", id: call.id, result });
  }
  if (url.startsWith("https://horizon-testnet.stellar.org/ledgers")) {
    return Response.json({
      _links: {},
      _embedded: {
        records: ledgerCloseTimes.map((closed_at, i) => ({
          sequence: LATEST_LEDGER - i,
          closed_at,
        })),
      },
    });
  }
  if (url === "https://api.example.com/quotes") {
    const headers = new Headers(init?.headers);
    if (!headers.has("PAYMENT-SIGNATURE")) {
      return new Response(null, { status: 402, headers: { "PAYMENT-REQUIRED": x402Challenge } });
    }
    paymentHeader = headers.get("PAYMENT-SIGNATURE");
    return new Response(null, { status: 403 });
  }
  throw new Error(`unexpected fetch ${url}`);
};
const realFetch = globalThis.fetch;
globalThis.fetch = stubFetch;
const settler = client.createX402Settler({
  signer: client.createKeypairSigner(PAYER.secret(), "testnet"),
  network: "testnet",
  rpcUrl: "https://rpc.example.test",
  fetch: stubFetch,
});
try {
  await settler.settle({
    resource: "https://api.example.com/quotes",
    offer: {
      resource: "https://api.example.com/quotes",
      amount: x402Requirement.amount,
      asset: x402Requirement.asset,
      payTo: x402Requirement.payTo,
      network: "testnet",
      models: ["x402"],
    },
    model: "x402",
  });
} catch (error) {
  if (paymentHeader === undefined) throw error;
}
globalThis.fetch = realFetch;
Date.now = realNow;
if (paymentHeader === undefined) throw new Error("the settler sent no PAYMENT-SIGNATURE");
const payload = decodePaymentHeader(paymentHeader);

const document = {
  formatVersion: 1,
  source:
    "sdks/jvm/scripts/generate-client-vectors.mjs, from @vegaforge/tollway-client and @vegaforge/tollway-core (TypeScript)",
  challenge: challengeVectors,
  router: routerVectors,
  x402: {
    why: "createX402Settler signs the x402 exact payment with @x402/stellar; the JVM payload must be byte-identical.",
    nowMs: NOW_MS,
    network: "testnet",
    payerSeed: StrKey.encodeEd25519SecretSeed(PAYER.rawSecretKey()),
    payer: PAYER.publicKey(),
    resource: "https://api.example.com/quotes",
    paymentRequired: x402Challenge,
    latestLedger,
    ledgerCloseTimes,
    simulations,
    rpcCalls,
    paymentSignature: paymentHeader,
    payload,
  },
};

const out = join(
  repo,
  "sdks",
  "jvm",
  "tollway-client",
  "src",
  "test",
  "resources",
  "client-vectors.json",
);
mkdirSync(dirname(out), { recursive: true });
await writeFile(out, `${JSON.stringify(document, null, 2)}\n`);
console.log(
  `wrote ${challengeVectors.length} challenge, ${routerVectors.length} router and 1 x402 vector to ${out}`,
);
