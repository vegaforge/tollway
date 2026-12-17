import { createHash } from "node:crypto";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";

const sha256 = (value: string) => createHash("sha256").update(value).digest("hex");

/** A language-neutral x402 facilitator that accepts `interop:<payer>:<nonce>` payments. */
export async function startFacilitator() {
  const settled: string[] = [];
  const server = createServer(async (req, res) => {
    const send = (status: number, body: unknown) => {
      res.writeHead(status, { "content-type": "application/json" });
      res.end(JSON.stringify(body));
    };
    if (req.url === "/supported") {
      const kind = {
        x402Version: 2,
        scheme: "exact",
        network: "stellar:testnet",
        extra: { areFeesSponsored: true },
      };
      return send(200, { kinds: [kind], extensions: [], signers: {} });
    }
    const chunks: Buffer[] = [];
    for await (const chunk of req) chunks.push(chunk as Buffer);
    let transaction: unknown;
    try {
      const request = JSON.parse(Buffer.concat(chunks).toString());
      transaction = request.paymentPayload?.payload?.transaction;
    } catch {
      return send(400, { error: "invalid JSON" });
    }
    const [tag, payer] = typeof transaction === "string" ? transaction.split(":") : [];
    const valid = tag === "interop" && Boolean(payer);
    if (req.url === "/verify") {
      return send(200, valid ? { isValid: true, payer } : { isValid: false, invalidReason: "bad" });
    }
    if (req.url === "/settle") {
      if (valid) settled.push(transaction as string);
      return send(200, {
        success: valid,
        payer,
        transaction: valid ? sha256(transaction as string) : "",
        network: "stellar:testnet",
        ...(valid ? {} : { errorReason: "bad" }),
      });
    }
    return send(404, { error: "not found" });
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address() as AddressInfo;
  return { url: `http://127.0.0.1:${port}`, settled, close: () => server.close() };
}
