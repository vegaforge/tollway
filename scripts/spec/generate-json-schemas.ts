import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { keySetDocumentSchema } from "../../packages/core/src/receipt/key-set.js";
import {
  receiptBodyV1Schema,
  receiptBodyV2Schema,
  signedReceiptSchema,
} from "../../packages/core/src/receipt/schema.js";
import { paymentOfferSchema } from "../../packages/core/src/types.js";
import { wireJsonSchema } from "../../packages/core/src/wire-json-schema.js";
import { discoveryCatalogueSchema } from "../../packages/server/src/discovery.js";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const SCHEMA_DIR = join(ROOT, "packages", "core", "schema");
const BASE = "https://raw.githubusercontent.com/vegaforge/tollway/dev/packages/core/schema";
const CHECK = process.argv.includes("--check");

export function wireSchemas(): Map<string, Record<string, unknown>> {
  return new Map([
    [
      "payment-offer.schema.json",
      wireJsonSchema(paymentOfferSchema, {
        id: `${BASE}/payment-offer.schema.json`,
        title: "Tollway payment offer",
        description:
          "The offer an agent hashes and pays. Amounts are integer strings in base units.",
      }),
    ],
    [
      "receipt-v1.schema.json",
      wireJsonSchema(receiptBodyV1Schema, {
        id: `${BASE}/receipt-v1.schema.json`,
        title: "Tollway receipt body v1",
        description: "A version 1 receipt body before it is signed.",
      }),
    ],
    [
      "receipt-v2.schema.json",
      wireJsonSchema(receiptBodyV2Schema, {
        id: `${BASE}/receipt-v2.schema.json`,
        title: "Tollway receipt body v2",
        description: "A version 2 receipt body with offer, method and expiry bindings.",
      }),
    ],
    [
      "signed-receipt.schema.json",
      wireJsonSchema(signedReceiptSchema, {
        id: `${BASE}/signed-receipt.schema.json`,
        title: "Tollway signed receipt",
        description: "A receipt body with the signature that authenticates it.",
      }),
    ],
    [
      "key-set.schema.json",
      wireJsonSchema(keySetDocumentSchema, {
        id: `${BASE}/key-set.schema.json`,
        title: "Tollway receipt key set",
        description: "The published keys a verifier trusts for receipt signatures.",
      }),
    ],
    [
      "discovery.schema.json",
      wireJsonSchema(discoveryCatalogueSchema, {
        id: `${BASE}/discovery.schema.json`,
        title: "x402 Bazaar discovery catalogue page",
        description: "One page returned by a facilitator's /discovery/resources endpoint.",
      }),
    ],
  ]);
}

export function renderSchema(schema: Record<string, unknown>): string {
  return `${JSON.stringify(schema, null, 2)}\n`;
}

function main(): void {
  const schemas = wireSchemas();
  if (CHECK) {
    for (const [name, schema] of schemas) {
      const checkedIn = readFileSync(join(SCHEMA_DIR, name), "utf8");
      if (JSON.stringify(JSON.parse(checkedIn)) !== JSON.stringify(schema)) {
        throw new Error(
          `packages/core/schema/${name} is out of date; run: pnpm --filter @vegaforge/tollway-demo exec tsx ../../scripts/spec/generate-json-schemas.ts`,
        );
      }
    }
    return;
  }
  mkdirSync(SCHEMA_DIR, { recursive: true });
  for (const [name, schema] of schemas) {
    writeFileSync(join(SCHEMA_DIR, name), renderSchema(schema));
  }
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  main();
}
