import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import {
  base64UrlToBytes,
  buildReceipt,
  bytesToBase64Url,
  EcdsaP256Verifier,
  Ed25519Signer,
  Ed25519Verifier,
  hashOffer,
  type ReceiptVerification,
  signReceipt,
  verifyReceipt,
} from "../../packages/core/dist/index.js";
import {
  decodeHeader,
  decodePaymentRequiredHeader,
  decodePaymentResponseHeader,
  decodePaymentSignatureHeader,
  encodeHeader,
  encodePaymentRequiredHeader,
  encodePaymentResponseHeader,
  encodePaymentSignatureHeader,
  PAYMENT_REQUIRED_HEADER,
  PAYMENT_RESPONSE_HEADER,
  PAYMENT_SIGNATURE_HEADER,
  readHeader,
  readMppCredential,
  TOLLWAY_RECEIPT_HEADER,
} from "../../packages/server/dist/index.js";

type Vector = {
  name: string;
  input: unknown;
  expected: unknown;
  why: string;
};

type VectorFile = {
  schemaVersion: 1;
  generatedBy: string;
  vectors: Vector[];
};

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const OUT = join(ROOT, "spec", "vectors");
const CHECK = process.argv.includes("--check");

const ED25519_TEST2_SEED = "TM0Imyj_ltqdtsNG7BFOD1uKMZ81q6Yk2oz27U-4pvs";
const ED25519_TEST1_SEED = "nWGxne_9WmC6hEr0kuwsxEEJmV5ObXcvJwKqx5yUIC2";
const P256_N = BigInt("0xffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc632551");

const paymentRequirements = {
  scheme: "exact",
  network: "stellar:testnet",
  asset: "CBIELTK6YBZJU5UP2WWQEUCYKLPU6AUNZ2BQ4WWFEIE3USCIHMXQDAMA",
  amount: "10000000",
  payTo: "GPAYEESKFIBHLLNBWMG6YXZIJPUKETNUEPAUU5DGKUHX5F5V5NXHSXDM",
  maxTimeoutSeconds: 60,
  extra: { areFeesSponsored: true },
};

const challenge = {
  x402Version: 2,
  resource: { url: "https://api.example.com/quotes/latest" },
  accepts: [paymentRequirements],
  extensions: { "payment-identifier": { id: "pi-fixed-0001" } },
};

const payment = {
  x402Version: 2,
  accepted: paymentRequirements,
  payload: { transaction: "AAAAAgAAAAB4NDAyLXRyYW5zYWN0aW9u" },
};

const settlement = {
  success: true,
  transaction: "d".repeat(64),
  network: "stellar:testnet",
};

const offer = {
  resource: "https://api.example.com/quotes/latest",
  amount: "10000000",
  asset: "CBIELTK6YBZJU5UP2WWQEUCYKLPU6AUNZ2BQ4WWFEIE3USCIHMXQDAMA",
  payTo: "GPAYEESKFIBHLLNBWMG6YXZIJPUKETNUEPAUU5DGKUHX5F5V5NXHSXDM",
  network: "testnet",
  models: ["x402"],
  facilitatorUrl: "https://facilitator.example.com",
};

const receiptInput = {
  id: "rcpt-conformance-0001",
  payer: "GPAYER4FQMHOXSP5XGSAK5JRTVLWJUJHLAI6NTGCIWBYLBH2F4QRAFXN",
  payee: "GPAYEESKFIBHLLNBWMG6YXZIJPUKETNUEPAUU5DGKUHX5F5V5NXHSXDM",
  amount: "10000000",
  asset: "CBIELTK6YBZJU5UP2WWQEUCYKLPU6AUNZ2BQ4WWFEIE3USCIHMXQDAMA",
  resource: "https://api.example.com/quotes/latest",
  model: "x402",
  settlement: { kind: "transaction", txHash: "a".repeat(64) },
  network: "testnet",
  issuedAt: "2026-12-18T00:00:00.000Z",
};

function sorted(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(sorted);
  if (value !== null && typeof value === "object") {
    return Object.fromEntries(
      Object.keys(value as Record<string, unknown>)
        .sort()
        .map((key) => [key, sorted((value as Record<string, unknown>)[key])]),
    );
  }
  return value;
}

const LINE_WIDTH = 100;

function isPrimitive(value: unknown): boolean {
  return value === null || typeof value !== "object";
}

/**
 * Writes JSON the way the repository's formatter does, so a checked-in vector
 * file passes the format check without the generator starting another program:
 * two-space indentation, objects always expanded, and an array of plain values
 * on one line when it fits in the line width.
 */
function format(value: unknown, indent: string): string {
  if (Array.isArray(value)) {
    if (value.length === 0) return "[]";
    if (value.every(isPrimitive)) {
      const oneLine = `[${value.map((item) => JSON.stringify(item)).join(", ")}]`;
      if (indent.length + oneLine.length < LINE_WIDTH) return oneLine;
    }
    const inner = `${indent}  `;
    return `[\n${value.map((item) => `${inner}${format(item, inner)}`).join(",\n")}\n${indent}]`;
  }
  if (value !== null && typeof value === "object") {
    const entries = Object.entries(value as Record<string, unknown>);
    if (entries.length === 0) return "{}";
    const inner = `${indent}  `;
    return `{\n${entries
      .map(([key, item]) => `${inner}${JSON.stringify(key)}: ${format(item, inner)}`)
      .join(",\n")}\n${indent}}`;
  }
  return JSON.stringify(value);
}

function stable(value: unknown): string {
  return `${format(sorted(value), "")}\n`;
}

function expectThrow(name: string, input: unknown, fn: () => unknown, why: string): Vector {
  try {
    fn();
  } catch {
    return { name, input, expected: { throws: true }, why };
  }
  throw new Error(`${name}: expected the decoder to throw`);
}

function readScalar(bytes: Uint8Array): bigint {
  let value = 0n;
  for (const byte of bytes) value = (value << 8n) | BigInt(byte);
  return value;
}

function writeScalar(value: bigint, bytes: Uint8Array): void {
  for (let index = bytes.length - 1; index >= 0; index -= 1) {
    bytes[index] = Number(value & 0xffn);
    value >>= 8n;
  }
}

async function main(): Promise<void> {
  const offerHash = await hashOffer(offer as never);
  const multiOffer = { ...offer, models: ["mpp-charge", "x402"] };
  const multiOfferHash = await hashOffer(multiOffer as never);

  const x402ChallengeHeader = encodePaymentRequiredHeader(challenge as never);
  const x402PaymentHeader = encodePaymentSignatureHeader(payment as never);
  const x402ResponseHeader = encodePaymentResponseHeader(settlement as never);
  const base64urlProbePayment = {
    ...payment,
    extensions: { probe: "\ufffd\ufffd\ufffd" },
  };
  const base64urlProbeHeader = encodePaymentSignatureHeader(base64urlProbePayment as never);
  const base64urlProbeValue = Buffer.from(base64urlProbeHeader, "base64").toString("base64url");
  try {
    decodePaymentSignatureHeader(base64urlProbeValue);
    throw new Error("x402 base64url probe was accepted");
  } catch (error) {
    if (error instanceof Error && error.message === "x402 base64url probe was accepted")
      throw error;
  }
  const tollwayReceipt = { id: "r-1", amount: "10000", note: "ü" };
  const tollwayHeader = encodeHeader(tollwayReceipt);
  const tollwayStandardHeader = Buffer.from(JSON.stringify(tollwayReceipt)).toString("base64");

  const signer = await Ed25519Signer.fromPrivateKey(ED25519_TEST2_SEED, "rfc8032-test2");
  const verifier = Ed25519Verifier.forSigner(signer);
  const wrongSigner = await Ed25519Signer.fromPrivateKey(ED25519_TEST1_SEED, "rfc8032-test1");
  const v1Body = buildReceipt(receiptInput as never);
  const v2Body = buildReceipt({
    ...receiptInput,
    offerHash,
    method: "GET",
    expiresAt: "2026-12-19T00:00:00.000Z",
  } as never);
  const v1 = await signReceipt(v1Body, signer);
  const v2 = await signReceipt(v2Body, signer);
  const wrongKey = await signReceipt(v1Body, wrongSigner);
  const tampered = {
    ...v2,
    receipt: { ...v2.receipt, amount: "20000000" },
  };
  const unknownVersion = {
    ...v2,
    receipt: { ...v2.receipt, version: 3 },
  };
  const badSignatureEncoding = {
    ...v2,
    signature: { ...v2.signature, value: "%%%not-base64%%%" },
  };

  const canonical = JSON.parse(readFileSync(join(OUT, "canonical-and-ed25519.json"), "utf8")) as {
    schema: { es256TestKey: { x: string; y: string } };
    es256Vectors: Array<{ signatureBase64url: string; input: unknown }>;
  };
  const es256Vector = canonical.es256Vectors[0];
  if (!es256Vector) throw new Error("the canonical vector file has no ES256 vector");
  const es256Signature = base64UrlToBytes(es256Vector.signatureBase64url);
  const highS = new Uint8Array(es256Signature);
  const scalar = new Uint8Array(highS.slice(32));
  writeScalar(P256_N - readScalar(scalar), scalar);
  highS.set(scalar, 32);
  const es256Verifier = new EcdsaP256Verifier({
    "rfc6979-a25": canonical.schema.es256TestKey,
  });
  const highSVector = {
    receipt: es256Vector.input,
    signature: {
      keyId: "rfc6979-a25",
      algorithm: "ES256",
      value: bytesToBase64Url(highS),
    },
  };

  const checks: Array<[string, ReceiptVerification]> = [
    [
      "v1 valid",
      await verifyReceipt(v1, verifier, { now: Date.parse("2026-12-18T12:00:00.000Z") }),
    ],
    [
      "v2 valid",
      await verifyReceipt(v2, verifier, { now: Date.parse("2026-12-18T12:00:00.000Z") }),
    ],
    ["tampered", await verifyReceipt(tampered, verifier)],
    ["wrong key", await verifyReceipt(wrongKey, verifier)],
    ["unknown version", await verifyReceipt(unknownVersion, verifier)],
    ["bad encoding", await verifyReceipt(badSignatureEncoding, verifier)],
    [
      "high s",
      await verifyReceipt(highSVector, es256Verifier, {
        now: Date.parse("2026-11-23T12:00:00.000Z"),
      }),
    ],
  ];
  for (const [name, result] of checks) {
    const valid = result.valid;
    const shouldBeValid = name === "v1 valid" || name === "v2 valid";
    if (valid !== shouldBeValid) throw new Error(`${name}: unexpected verification result`);
  }
  const verificationByName = new Map(checks);
  function verificationExpected(name: string): unknown {
    const result = verificationByName.get(name);
    if (!result) throw new Error(`missing verification result: ${name}`);
    if (!result.valid) return { valid: false, reason: result.reason };
    return { valid: true, receipt: result.receipt.receipt };
  }

  const files: Record<string, VectorFile> = {
    "headers.json": {
      schemaVersion: 1,
      generatedBy: "scripts/spec/generate-vectors.ts",
      vectors: [
        {
          name: "x402-payment-required-standard-base64",
          input: { header: PAYMENT_REQUIRED_HEADER, value: challenge },
          expected: { header: x402ChallengeHeader, decoded: challenge },
          why: "x402 V2 headers use standard base64 of JSON.",
        },
        {
          name: "x402-payment-signature-standard-base64",
          input: { header: PAYMENT_SIGNATURE_HEADER, value: payment },
          expected: { header: x402PaymentHeader, decoded: payment },
          why: "A stock x402 client sends the signed payload in standard base64.",
        },
        {
          name: "x402-payment-response-standard-base64",
          input: { header: PAYMENT_RESPONSE_HEADER, value: settlement },
          expected: { header: x402ResponseHeader, decoded: settlement },
          why: "The settled response belongs to x402 and uses its codec.",
        },
        {
          name: "x402-payment-signature-rejects-base64url",
          input: {
            header: PAYMENT_SIGNATURE_HEADER,
            value: base64urlProbeValue,
          },
          expected: { throws: true },
          why: "The x402 codec rejects the URL-safe alphabet.",
        },
        expectThrow(
          "x402-payment-required-rejects-invalid-base64",
          { header: PAYMENT_REQUIRED_HEADER, value: "%%%not-base64%%%" },
          () => decodePaymentRequiredHeader("%%%not-base64%%%"),
          "A value outside standard base64 is refused before JSON parsing.",
        ),
        expectThrow(
          "x402-payment-response-rejects-invalid-base64",
          { header: PAYMENT_RESPONSE_HEADER, value: "%%%not-base64%%%" },
          () => decodePaymentResponseHeader("%%%not-base64%%%"),
          "A response header outside standard base64 is refused before JSON parsing.",
        ),
        {
          name: "tollway-receipt-base64url",
          input: { header: TOLLWAY_RECEIPT_HEADER, value: tollwayReceipt },
          expected: { header: tollwayHeader, decoded: decodeHeader(tollwayHeader) },
          why: "Tollway-owned headers are JSON in base64url.",
        },
        {
          name: "tollway-receipt-decoder-accepts-standard-base64",
          input: { header: TOLLWAY_RECEIPT_HEADER, value: tollwayStandardHeader },
          expected: { decoded: decodeHeader(tollwayStandardHeader) },
          why: "Receipt readers accept both alphabets for compatibility.",
        },
        expectThrow(
          "tollway-header-rejects-invalid-base64",
          { header: TOLLWAY_RECEIPT_HEADER, value: "%%%not-base64%%%" },
          () => decodeHeader("%%%not-base64%%%"),
          "A Tollway header outside base64url is refused before JSON parsing.",
        ),
        expectThrow(
          "tollway-header-rejects-non-alphabet-chars",
          { header: TOLLWAY_RECEIPT_HEADER, value: "eyJh!!IjoxMjN9" },
          () => decodeHeader("eyJh!!IjoxMjN9"),
          "Characters outside base64url are rejected instead of silently ignored.",
        ),
        expectThrow(
          "tollway-header-rejects-excess-padding",
          { header: TOLLWAY_RECEIPT_HEADER, value: "eyJhIjoxfQ===" },
          () => decodeHeader("eyJhIjoxfQ==="),
          "Excess trailing padding is non-canonical and rejected.",
        ),
        expectThrow(
          "tollway-header-rejects-interior-padding",
          { header: TOLLWAY_RECEIPT_HEADER, value: "eyJh=IjoxMjN9" },
          () => decodeHeader("eyJh=IjoxMjN9"),
          "Interior padding characters are non-canonical and rejected.",
        ),
        {
          name: "header-lookup-is-case-insensitive",
          input: {
            headers: { "payment-required": ["first", "second"] },
            name: PAYMENT_REQUIRED_HEADER,
          },
          expected: {
            value: readHeader({ "payment-required": ["first", "second"] }, PAYMENT_REQUIRED_HEADER),
          },
          why: "Lookup ignores case and repeated headers use the first value.",
        },
        {
          name: "mpp-authorization-skips-other-schemes",
          input: {
            headers: {
              Authorization: "Bearer abc, Payment cmVjZWlwdA, Digest def",
            },
          },
          expected: {
            value: readMppCredential({
              Authorization: "Bearer abc, Payment cmVjZWlwdA, Digest def",
            }),
          },
          why: "Only the Payment scheme token carries an MPP credential.",
        },
        {
          name: "mpp-authorization-case-insensitive-scheme",
          input: { headers: { authorization: "payment cmVjZWlwdA" } },
          expected: {
            value: readMppCredential({ authorization: "payment cmVjZWlwdA" }),
          },
          why: "The Authorization name and Payment scheme are matched case-insensitively.",
        },
        {
          name: "mpp-authorization-absent",
          input: { headers: { Authorization: "Bearer abc" } },
          expected: {
            value: readMppCredential({ Authorization: "Bearer abc" }) ?? null,
          },
          why: "A non-Payment scheme is not an MPP credential.",
        },
      ],
    },
    "offers.json": {
      schemaVersion: 1,
      generatedBy: "scripts/spec/generate-vectors.ts",
      vectors: [
        {
          name: "single-option-offer",
          input: offer,
          expected: { offerHash },
          why: "A one-option x402 challenge hashes its offered options in order.",
        },
        {
          name: "multi-option-offer-order-is-significant",
          input: multiOffer,
          expected: { offerHash: multiOfferHash, differentFrom: offerHash },
          why: "The service's preference order is part of the offer.",
        },
        {
          name: "offer-hash-is-stable",
          input: offer,
          expected: { offerHash },
          why: "Rehashing the same offer gives the same base64url SHA-256 digest.",
        },
      ],
    },
    "receipts.json": {
      schemaVersion: 1,
      generatedBy: "scripts/spec/generate-vectors.ts",
      vectors: [
        {
          name: "v1-valid-ed25519",
          input: {
            body: v1.receipt,
            signature: v1.signature,
            keys: { [signer.keyId]: bytesToBase64Url(signer.publicKey) },
            now: "2026-12-18T12:00:00.000Z",
          },
          expected: verificationExpected("v1 valid"),
          why: "A v1 receipt is a canonical JSON body signed with Ed25519.",
        },
        {
          name: "v2-valid-ed25519",
          input: {
            body: v2.receipt,
            signature: v2.signature,
            keys: { [signer.keyId]: bytesToBase64Url(signer.publicKey) },
            offerHash,
            now: "2026-12-18T12:00:00.000Z",
          },
          expected: verificationExpected("v2 valid"),
          why: "A v2 receipt binds the selected offer and HTTP method.",
        },
        {
          name: "tampered-amount",
          input: { signed: tampered, keys: { [signer.keyId]: bytesToBase64Url(signer.publicKey) } },
          expected: verificationExpected("tampered"),
          why: "Changing a covered field breaks the canonical signature.",
        },
        {
          name: "wrong-trusted-key",
          input: { signed: wrongKey, keys: { [signer.keyId]: bytesToBase64Url(signer.publicKey) } },
          expected: verificationExpected("wrong key"),
          why: "A signature from another published test key must not verify.",
        },
        {
          name: "unknown-version",
          input: {
            signed: unknownVersion,
            keys: { [signer.keyId]: bytesToBase64Url(signer.publicKey) },
          },
          expected: verificationExpected("unknown version"),
          why: "An unknown receipt version fails the schema before signature verification.",
        },
        {
          name: "bad-signature-encoding",
          input: {
            signed: badSignatureEncoding,
            keys: { [signer.keyId]: bytesToBase64Url(signer.publicKey) },
          },
          expected: verificationExpected("bad encoding"),
          why: "A signature value outside base64url is refused without throwing.",
        },
        {
          name: "high-s-es256-rejected",
          input: {
            signed: highSVector,
            keys: canonical.schema.es256TestKey,
            now: "2026-11-23T12:00:00.000Z",
          },
          expected: verificationExpected("high s"),
          why: "ES256 accepts only a canonical low-s P1363 signature.",
        },
      ],
    },
  };

  // receipt log vectors (separate generator, same drift gate)
  const { buildReceiptLogVectors, renderReceiptLogVectors } = await import(
    "./generate-log-vectors.ts"
  );

  mkdirSync(OUT, { recursive: true });
  const allFiles: Record<string, string> = {};
  for (const [name, content] of Object.entries(files)) {
    allFiles[name] = stable(content);
  }
  allFiles["receipt-log-ts.json"] = renderReceiptLogVectors(await buildReceiptLogVectors());

  for (const [name, output] of Object.entries(allFiles)) {
    const path = join(OUT, name);
    if (CHECK) {
      const checkedIn = readFileSync(path, "utf8");
      if (checkedIn !== output) {
        throw new Error(
          `${name} is out of date; run: node --experimental-strip-types scripts/spec/generate-vectors.ts`,
        );
      }
    } else {
      writeFileSync(path, output);
    }
  }
}

await main();
