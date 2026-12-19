import { readFile } from "node:fs/promises";
import { describe, expect, it } from "vitest";

const specFile = new URL("../../../spec/errors.json", import.meta.url);

type CatalogEntry = {
  code: string;
};
type Catalog = { schemaVersion: 1; codes: string[]; errors: CatalogEntry[] };

async function catalog(): Promise<Catalog> {
  return JSON.parse(await readFile(specFile, "utf8")) as Catalog;
}

describe("error catalog", () => {
  it("describes every catalog code exactly once", async () => {
    const errors = await catalog();
    expect(new Set(errors.errors.map((entry) => entry.code)).size).toBe(errors.errors.length);
    for (const code of errors.codes) {
      expect(errors.errors.filter((entry) => entry.code === code)).toHaveLength(1);
    }
  });
});
