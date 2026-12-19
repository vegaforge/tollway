import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import {
  base64UrlToBytes,
  buildReceipt,
  bytesToBase64Url,
  createMemoryReceiptLogStore,
  createReceiptLog,
  Ed25519Signer,
  Ed25519Verifier,
  signReceipt,
  verifyReceiptLog,
  verifyReceiptLogCheckpoint,
} from "../../packages/core/dist/index.js";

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

const PAYER = "GAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAWHF";
const PAYEE = "GBZXN7PIRZGNMHGA7MUUUF4GWPY5AYPV6LY4UV2GL6VJGIQRXFDNMADI";
const ASSET = "CBIELTK6YBZJU5UP2WWQEUCYKLPU6AUNZ2BQ4WWFEIE3USCIHMXQDAMA";
const T0 = Date.parse("2026-12-18T00:00:00.000Z");

export async function buildReceiptLogVectors(): Promise<VectorFile> {
  const canonical = JSON.parse(readFileSync(join(OUT, "canonical-and-ed25519.json"), "utf8")) as {
    schema: { signingTestKey: { private: string; public: string } };
  };
  // RFC 8032 test key (published, deterministic).
  const signer = await Ed25519Signer.fromPrivateKey(
    canonical.schema.signingTestKey.private,
    "rfc8032-test2",
  );
  const verifier = Ed25519Verifier.forSigner(signer);

  let tick = T0;
  const now = () => tick++;
  const log = createReceiptLog({
    store: createMemoryReceiptLogStore(),
    logId: "log-conformance-1",
    verifier,
    signer,
    now,
  });

  const receipts: Awaited<ReturnType<typeof signReceipt>>[] = [];
  for (let n = 0; n < 3; n += 1) {
    receipts.push(
      await signReceipt(
        buildReceipt({
          id: `rcpt-log-${n}`,
          payer: PAYER,
          payee: PAYEE,
          amount: String(1000 + n),
          asset: ASSET,
          resource: "/api/weather",
          model: "x402",
          settlement: { kind: "transaction", txHash: n.toString(16).padStart(64, "0") },
          network: "testnet",
          issuedAt: "2026-12-18T00:00:00.000Z",
        }),
        signer,
      ),
    );
  }

  // empty log
  const emptyHead = await log.head();
  const emptyCheckpoint = await log.checkpoint();
  const emptyCheckpointVerification = await verifyReceiptLogCheckpoint(emptyCheckpoint, verifier, {
    logId: "log-conformance-1",
  });
  const emptyVerify = await verifyReceiptLog([], {
    verifier,
    checkpoint: emptyCheckpoint,
    checkpointVerifier: verifier,
    logId: "log-conformance-1",
  });

  // one entry
  await log.append(receipts[0]);
  const oneEntries = await log.read(0, 10);
  const oneCheckpoint = await log.checkpoint();
  const oneVerify = await verifyReceiptLog(oneEntries, {
    verifier,
    checkpoint: oneCheckpoint,
    checkpointVerifier: verifier,
    logId: "log-conformance-1",
  });

  // many entries
  await log.append(receipts[1]);
  await log.append(receipts[2]);
  const manyEntries = await log.read(0, 10);
  const manyCheckpoint = await log.checkpoint();
  const manyVerify = await verifyReceiptLog(manyEntries, {
    verifier,
    checkpoint: manyCheckpoint,
    checkpointVerifier: verifier,
    logId: "log-conformance-1",
  });

  // tamper: modified entry (amount changed, breaks entry hash)
  const modified = structuredClone(manyEntries);
  const modifiedEntry = modified[1];
  if (modifiedEntry === undefined) throw new Error("expected a receipt log entry");
  modified[1] = {
    ...modifiedEntry,
    seq: modifiedEntry.seq ?? 2,
    receipt: {
      ...modifiedEntry.receipt,
      receipt: { ...modifiedEntry.receipt.receipt, amount: "9999" },
    },
  };
  const modifiedVerify = await verifyReceiptLog(modified, {
    verifier,
    checkpoint: manyCheckpoint,
    checkpointVerifier: verifier,
    logId: "log-conformance-1",
  });

  // removed middle entry
  const firstEntry = manyEntries[0];
  const thirdEntry = manyEntries[2];
  if (firstEntry === undefined || thirdEntry === undefined)
    throw new Error("expected receipt log entries");
  const removed = [firstEntry, thirdEntry];
  const removedVerify = await verifyReceiptLog(removed, {
    verifier,
    checkpoint: manyCheckpoint,
    checkpointVerifier: verifier,
    logId: "log-conformance-1",
  });

  // swapped pair
  const secondEntry = manyEntries[1];
  if (firstEntry === undefined || secondEntry === undefined || thirdEntry === undefined) {
    throw new Error("expected receipt log entries");
  }
  const swapped = [secondEntry, firstEntry, thirdEntry];
  const swappedVerify = await verifyReceiptLog(swapped, { verifier });

  // forged checkpoint signature: same key id and shape, but one signature byte is flipped
  const forgedSignature = base64UrlToBytes(manyCheckpoint.signature.value);
  const firstSignatureByte = forgedSignature[0];
  if (firstSignatureByte === undefined) throw new Error("expected a signature byte");
  forgedSignature[0] = firstSignatureByte ^ 1;
  const forgedCheckpoint = {
    checkpoint: manyCheckpoint.checkpoint,
    signature: { ...manyCheckpoint.signature, value: bytesToBase64Url(forgedSignature) },
  };
  const forgedCheckpointVerify = await verifyReceiptLogCheckpoint(forgedCheckpoint, verifier, {
    logId: "log-conformance-1",
  });
  const forgedInLog = await verifyReceiptLog(manyEntries, {
    verifier,
    checkpoint: forgedCheckpoint,
    checkpointVerifier: verifier,
    logId: "log-conformance-1",
  });

  // checkpoint longer than log
  const longerVerify = await verifyReceiptLog(oneEntries, {
    verifier,
    checkpoint: manyCheckpoint,
    checkpointVerifier: verifier,
    logId: "log-conformance-1",
  });

  // tail truncation with later checkpoint
  const truncatedWithCheckpoint = await verifyReceiptLog(manyEntries.slice(0, 2), {
    verifier,
    checkpoint: manyCheckpoint,
    checkpointVerifier: verifier,
    logId: "log-conformance-1",
  });
  // tail truncation without later checkpoint (cannot be detected by chain alone)
  const truncatedNoCheckpoint = await verifyReceiptLog(manyEntries.slice(0, 2), { verifier });

  const keys = { [signer.keyId]: bytesToBase64Url(signer.publicKey) };
  const vectors: Vector[] = [
    {
      name: "empty-log-valid",
      input: { logId: "log-conformance-1", entries: [], checkpoint: emptyCheckpoint, keys },
      expected: {
        head: emptyHead,
        checkpointVerification: emptyCheckpointVerification,
        logVerification: emptyVerify,
      },
      why: "An empty log anchored by a checkpoint over the genesis hash verifies.",
    },
    {
      name: "one-entry-valid",
      input: { logId: "log-conformance-1", entries: oneEntries, checkpoint: oneCheckpoint, keys },
      expected: { logVerification: oneVerify },
      why: "A single entry chained from the genesis hash verifies with its checkpoint.",
    },
    {
      name: "many-entries-valid",
      input: { logId: "log-conformance-1", entries: manyEntries, checkpoint: manyCheckpoint, keys },
      expected: { logVerification: manyVerify },
      why: "A multi-entry log verifies when hashes, links, receipts and checkpoint all agree.",
    },
    {
      name: "modified-entry-detected",
      input: { logId: "log-conformance-1", entries: modified, checkpoint: manyCheckpoint, keys },
      expected: { logVerification: modifiedVerify },
      why: "Changing a receipted field breaks the entry hash and is reported at the modified seq.",
    },
    {
      name: "removed-middle-entry-detected",
      input: { logId: "log-conformance-1", entries: removed, checkpoint: manyCheckpoint, keys },
      expected: { logVerification: removedVerify },
      why: "Removing an entry leaves a gap or broken link reported at the first failing seq.",
    },
    {
      name: "swapped-pair-detected",
      input: { logId: "log-conformance-1", entries: swapped, keys },
      expected: { logVerification: swappedVerify },
      why: "Reordering entries breaks seq/link/hash consistency and is detected.",
    },
    {
      name: "forged-checkpoint-signature-detected",
      input: { logId: "log-conformance-1", checkpoint: forgedCheckpoint, keys },
      expected: { checkpointVerification: forgedCheckpointVerify, logVerification: forgedInLog },
      why: "A checkpoint signed by an unknown key is rejected before anchoring the log.",
    },
    {
      name: "checkpoint-longer-than-log-detected",
      input: { logId: "log-conformance-1", entries: oneEntries, checkpoint: manyCheckpoint, keys },
      expected: { logVerification: longerVerify },
      why: "A checkpoint that claims more entries than the log contains reports truncation.",
    },
    {
      name: "tail-truncation-with-checkpoint-detected",
      input: {
        logId: "log-conformance-1",
        entries: manyEntries.slice(0, 2),
        checkpoint: manyCheckpoint,
        keys,
      },
      expected: { logVerification: truncatedWithCheckpoint },
      why: "A later checkpoint exposes tail truncation that the chain alone cannot see.",
    },
    {
      name: "tail-truncation-without-checkpoint-undetected",
      input: { logId: "log-conformance-1", entries: manyEntries.slice(0, 2), keys },
      expected: { logVerification: truncatedNoCheckpoint },
      why: "Without a newer checkpoint, dropping the tail leaves a valid shorter chain; this is the documented limit.",
    },
  ];

  for (const v of vectors) {
    const lv = (
      v.expected as { logVerification?: { valid: boolean; kind?: string; seq?: unknown } }
    ).logVerification;
    if (lv && !lv.valid) {
      if (typeof lv.kind !== "string") throw new Error(`${v.name}: invalid vector missing kind`);
      if (!("seq" in lv)) throw new Error(`${v.name}: invalid vector missing seq`);
    }
  }

  return { schemaVersion: 1, generatedBy: "scripts/spec/generate-log-vectors.ts", vectors };
}

export function renderReceiptLogVectors(file: VectorFile): string {
  return stable(file);
}

async function main(): Promise<void> {
  const file = await buildReceiptLogVectors();
  mkdirSync(OUT, { recursive: true });
  const path = join(OUT, "receipt-log-ts.json");
  const output = renderReceiptLogVectors(file);
  if (CHECK) {
    const checkedIn = readFileSync(path, "utf8");
    if (checkedIn !== output) {
      throw new Error(
        "receipt-log-ts.json is out of date; run: node --experimental-strip-types scripts/spec/generate-log-vectors.ts",
      );
    }
  } else {
    writeFileSync(path, output);
  }
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  await main();
}
