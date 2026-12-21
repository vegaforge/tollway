#!/usr/bin/env node
// The TypeScript side of the JVM client's integration test (issue #485):
// a real Tollway gate (createPaywall behind expressPaywall) settling through
// the mock facilitator (tools/mock-facilitator), plus a canned Soroban RPC and
// Horizon answering from client-vectors.json so no network is touched.
//
// Prints one JSON line with the URLs and the gate's receipt key, then serves
// until stdin closes. Run by TsGateIntegrationTest when
// TOLLWAY_JVM_INTEGRATION=1; needs `pnpm install` and the core, server and
// adapter-express packages built.
//
// The mock facilitator reports a synthetic payer. A real facilitator reports
// the account whose authorization entry it verified, and the client binds
// the receipt's payer to its signer, so verify() is wrapped to read the payer
// from the transaction's authorization entry, as a real facilitator would.

import { readFileSync } from "node:fs";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const repo = join(here, "..", "..", "..");
const fromPackage = (name) => {
  const require = createRequire(join(repo, "packages", name, "package.json"));
  return (specifier) => import(pathToFileURL(require.resolve(specifier)).href);
};

const core = await import(pathToFileURL(join(repo, "packages", "core", "dist", "index.js")).href);
const server = await import(
  pathToFileURL(join(repo, "packages", "server", "dist", "index.js")).href
);
const adapter = await import(
  pathToFileURL(join(repo, "packages", "adapter-express", "dist", "index.js")).href
);
const { default: express } = await fromPackage("adapter-express")("express");
const stellar = await fromPackage("client")("@stellar/stellar-sdk");
const mock = await import(
  pathToFileURL(join(repo, "tools", "mock-facilitator", "src", "service.ts")).href
);

const vectors = JSON.parse(
  readFileSync(
    join(here, "..", "tollway-client", "src", "test", "resources", "client-vectors.json"),
    "utf8",
  ),
);
const x402 = vectors.x402;
const accepted = JSON.parse(Buffer.from(x402.paymentRequired, "base64").toString("utf8"))
  .accepts[0];

const host = "127.0.0.1";
const listen = (httpServer) =>
  new Promise((resolve, reject) => {
    httpServer.once("error", reject);
    httpServer.listen(0, host, () => resolve(`http://${host}:${httpServer.address().port}`));
  });

// The mock facilitator, as other SDKs run it.
const facilitatorServer = mock.createMockServer(
  mock.configFromEnv({ MOCK_FACILITATOR_NETWORK: "stellar:testnet" }),
);
const facilitatorUrl = await listen(facilitatorServer.server);

/** The address that signed the transfer's authorization entry. */
function payerOf(payment) {
  const transaction = payment?.payload?.payload?.transaction;
  const tx = stellar.TransactionBuilder.fromXdr(transaction, stellar.Networks.TESTNET);
  const entry = tx.operations[0].auth[0];
  return stellar.Address.fromScAddress(entry.credentials().address().address()).toString();
}

const http = server.createHttpFacilitator(facilitatorUrl, {
  extra: { areFeesSponsored: true },
  maxTimeoutSeconds: accepted.maxTimeoutSeconds,
});
const facilitator = {
  ...http,
  async verify(args) {
    const verified = await http.verify(args);
    return verified.valid ? { ...verified, payer: payerOf(args.payment) } : verified;
  },
};

const signer = await core.Ed25519Signer.generate("jvm-integration");
const app = express();
const gateServer = createServer(app);
const gateUrl = await listen(gateServer);
// The receipt names the resource as the agent requested it. Behind an adapter
// the gate sees only the path, so the public URL is configured, as both the
// TypeScript and JVM clients bind the receipt's resource to the offer exactly.
const gate = server.createPaywall(
  {
    amount: accepted.amount,
    asset: accepted.asset,
    payTo: accepted.payTo,
    network: "testnet",
    extra: { areFeesSponsored: true },
    resource: `${gateUrl}/quotes`,
  },
  { signer, facilitator },
);
app.get("/quotes", adapter.expressPaywall(gate), (_req, res) => {
  res.type("text/plain").send("quote");
});

// Canned Soroban RPC and Horizon: the answers the TypeScript vector was built from.
let simulations = 0;
const stellarServer = createServer((req, res) => {
  const json = (body) => {
    res.writeHead(200, { "content-type": "application/json" });
    res.end(JSON.stringify(body));
  };
  if (req.method === "GET" && req.url.startsWith("/ledgers")) {
    json({ _embedded: { records: x402.ledgerCloseTimes.map((closed_at) => ({ closed_at })) } });
    return;
  }
  let raw = "";
  req.on("data", (chunk) => {
    raw += chunk;
  });
  req.on("end", () => {
    const call = JSON.parse(raw);
    const result =
      call.method === "getLatestLedger"
        ? x402.latestLedger
        : x402.simulations[simulations++ % x402.simulations.length];
    json({ jsonrpc: "2.0", id: call.id, result });
  });
});
const stellarUrl = await listen(stellarServer);

process.stdout.write(
  `${JSON.stringify({
    gateUrl: `${gateUrl}/quotes`,
    facilitatorUrl,
    rpcUrl: `${stellarUrl}/rpc`,
    horizonUrl: stellarUrl,
    payerSeed: x402.payerSeed,
    receiptKeyId: signer.keyId,
    receiptPublicKey: Buffer.from(signer.publicKey).toString("base64url"),
  })}\n`,
);

const shutdown = () => {
  for (const s of [gateServer, stellarServer, facilitatorServer.server]) s.close();
  process.exit(0);
};
process.stdin.on("end", shutdown);
process.stdin.on("close", shutdown);
process.stdin.resume();
