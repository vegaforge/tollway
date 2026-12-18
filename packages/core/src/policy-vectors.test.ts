import { readFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import {
  buildPolicyVectors,
  renderPolicyVectors,
} from "../../../scripts/spec/generate-policy-vectors.js";

const vectorFile = fileURLToPath(new URL("../../../spec/vectors/policy.json", import.meta.url));

describe("policy conformance vectors", () => {
  it("contains at least 60 uniquely named cases", async () => {
    const document = await buildPolicyVectors();
    const names = document.vectors.map((vector) => vector.name);

    expect(names.length).toBeGreaterThanOrEqual(60);
    expect(new Set(names).size).toBe(names.length);
  });

  it("matches the committed vector file exactly", async () => {
    const document = await buildPolicyVectors();
    const committed = await readFile(vectorFile, "utf8");

    expect(committed).toBe(renderPolicyVectors(document));
  });

  it("records valid traces and explicit invalid-policy paths", async () => {
    const document = await buildPolicyVectors();

    for (const vector of document.vectors) {
      if (vector.error) {
        expect(vector.error.code).toBe("invalid-policy");
        expect(
          vector.error.issues.some((issue) => issue.path.join(".") === vector.error?.expectedPath),
        ).toBe(true);
      } else {
        expect(vector.decision).toBeDefined();
        expect(vector.trace).toBeDefined();
      }
    }
  });
});
