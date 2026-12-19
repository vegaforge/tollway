import { readFile } from "node:fs/promises";
import { describe, expect, it } from "vitest";
import {
  buildReceiptLogVectors,
  renderReceiptLogVectors,
} from "../../../../scripts/spec/generate-log-vectors.js";

const vectorFile = new URL("../../../../spec/vectors/receipt-log.json", import.meta.url);

describe("receipt log conformance vectors", () => {
  it("matches the committed vector file exactly", async () => {
    const document = await buildReceiptLogVectors();
    const committed = await readFile(vectorFile, "utf8");
    expect(committed).toBe(renderReceiptLogVectors(document));
  });

  it("names a failing kind and seq for every invalid case", async () => {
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
