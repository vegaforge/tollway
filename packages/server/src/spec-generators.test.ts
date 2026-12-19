import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import {
  buildErrorCatalog,
  errorCatalogSchema,
  renderGateErrorsDoc,
} from "../../../scripts/spec/generate-errors.js";
import { wireSchemas } from "../../../scripts/spec/generate-json-schemas.js";
import {
  buildReceiptLogVectors,
  renderReceiptLogVectors,
} from "../../../scripts/spec/generate-log-vectors.js";

function readText(path: string): string {
  return readFileSync(new URL(`../../../${path}`, import.meta.url), "utf8");
}

function readJson(path: string): unknown {
  return JSON.parse(readText(path)) as unknown;
}

describe("spec generators", () => {
  it("matches the checked-in error catalog outputs", () => {
    const catalog = buildErrorCatalog();
    expect(readJson("spec/errors.json")).toEqual(catalog);
    expect(readJson("spec/errors.schema.json")).toEqual(errorCatalogSchema());
    expect(readText("docs/gate-errors.md")).toBe(renderGateErrorsDoc(catalog));
  });

  it("matches the checked-in wire JSON Schema files", () => {
    for (const [name, schema] of wireSchemas()) {
      expect(readJson(`packages/core/schema/${name}`), name).toEqual(schema);
    }
  });

  it("matches the checked-in receipt-log TypeScript vector file", async () => {
    const document = await buildReceiptLogVectors();
    expect(readText("spec/vectors/receipt-log-ts.json")).toBe(renderReceiptLogVectors(document));
  });

  it("names a failing kind and seq for every invalid receipt-log case", async () => {
    const document = await buildReceiptLogVectors();
    for (const vector of document.vectors) {
      const expected = vector.expected as {
        logVerification?: { valid: boolean; kind?: string; seq?: unknown };
        checkpointVerification?: { valid: boolean; reason?: string };
      };
      if (expected.logVerification && !expected.logVerification.valid) {
        expect(typeof expected.logVerification.kind).toBe("string");
        expect("seq" in expected.logVerification).toBe(true);
      }
      if (expected.checkpointVerification) {
        expect(typeof expected.checkpointVerification.valid).toBe("boolean");
      }
    }
  });
});
