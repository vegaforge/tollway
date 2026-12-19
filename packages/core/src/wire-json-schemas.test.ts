import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { z } from "zod";

const root = new URL("../../../", import.meta.url);
const rootPath = fileURLToPath(new URL("../../../", import.meta.url));
const generator = join(rootPath, "scripts", "spec", "generate-json-schemas.ts");

function readJson(path: string): unknown {
  return JSON.parse(readFileSync(new URL(path, root), "utf8")) as unknown;
}

function schemaValidator(path: string) {
  const schema = readJson(path);
  return z.fromJSONSchema(schema as Parameters<typeof z.fromJSONSchema>[0]);
}

describe("wire JSON Schemas", () => {
  it("matches the checked-in generated files", { timeout: 30000 }, () => {
    expect(() =>
      execFileSync(
        "pnpm",
        ["--filter", "@vegaforge/tollway-demo", "exec", "tsx", generator, "--check"],
        { cwd: rootPath, stdio: "pipe" },
      ),
    ).not.toThrow();
  });

  it("validates every offer vector against the generated offer schema", () => {
    const validate = schemaValidator("packages/core/schema/payment-offer.schema.json");
    const vectors = readJson("spec/vectors/offers.json") as {
      vectors: readonly { name: string; input: unknown }[];
    };
    for (const vector of vectors.vectors) {
      expect(validate.safeParse(vector.input).success, vector.name).toBe(true);
    }
  });

  it("validates every receipt vector body against the generated receipt schema", () => {
    const validate = schemaValidator("packages/core/schema/signed-receipt.schema.json");
    const vectors = readJson("spec/vectors/receipts.json") as {
      vectors: readonly {
        name: string;
        input: { body: unknown; signature: unknown };
        expected: { valid: boolean };
      }[];
    };
    for (const vector of vectors.vectors) {
      const result = validate.safeParse({
        receipt: vector.input.body,
        signature: vector.input.signature,
      });
      expect(result.success, vector.name).toBe(vector.expected.valid);
    }
  });

  it("keeps strict wire objects strict and receipt unions discriminated", () => {
    const offer = readJson("packages/core/schema/payment-offer.schema.json") as {
      additionalProperties: boolean;
    };
    const receipt = readJson("packages/core/schema/signed-receipt.schema.json") as {
      properties: { receipt: { oneOf?: unknown[] } };
    };
    expect(offer.additionalProperties).toBe(false);
    expect(receipt.properties.receipt.oneOf).toHaveLength(2);
  });

  it("validates a published key set against the generated key set schema", () => {
    const validate = schemaValidator("packages/core/schema/key-set.schema.json");
    const canonical = readJson("spec/vectors/canonical-and-ed25519.json") as {
      schema: { es256TestKey: Record<string, unknown> };
    };
    const {
      d: _privateKey,
      description: _description,
      signatureEncoding: _encoding,
      ...key
    } = canonical.schema.es256TestKey;
    expect(validate.safeParse({ keys: [{ ...key, status: { state: "active" } }] }).success).toBe(
      true,
    );
  });
});
