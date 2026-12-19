import { execFileSync } from "node:child_process";
import { readFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

const specFile = new URL("../../../spec/errors.json", import.meta.url);
const root = fileURLToPath(new URL("../../../", import.meta.url));
const script = join(root, "scripts", "spec", "generate-errors.ts");

type CatalogEntry = {
  code: string;
};
type Catalog = { schemaVersion: 1; codes: string[]; errors: CatalogEntry[] };

async function catalog(): Promise<Catalog> {
  return JSON.parse(await readFile(specFile, "utf8")) as Catalog;
}

describe("error catalog", () => {
  it("matches the generator outputs", { timeout: 30000 }, () => {
    expect(() =>
      execFileSync(
        "pnpm",
        ["--filter", "@vegaforge/tollway-demo", "exec", "tsx", script, "--check"],
        { cwd: root, stdio: "pipe" },
      ),
    ).not.toThrow();
  });

  it("describes every catalog code exactly once", async () => {
    const errors = await catalog();
    expect(new Set(errors.errors.map((entry) => entry.code)).size).toBe(errors.errors.length);
    for (const code of errors.codes) {
      expect(errors.errors.filter((entry) => entry.code === code)).toHaveLength(1);
    }
  });
});
