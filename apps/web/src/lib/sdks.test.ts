import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";

import { LANGUAGE_GROUP_ID, languageIds, sdkById, sdks } from "./sdks";

const docs = `${join(import.meta.dirname, "..", "content", "docs")}/`;

describe("the SDK registry", () => {
  it("lists the six languages the docs promise", () => {
    expect(languageIds).toEqual(["typescript", "python", "rust", "go", "jvm", "dotnet"]);
    expect(new Set(languageIds).size).toBe(languageIds.length);
  });

  it("gives every SDK a quickstart page in the sidebar", () => {
    const meta = JSON.parse(readFileSync(`${docs}sdks/meta.json`, "utf8")) as { pages: string[] };
    for (const sdk of sdks) {
      expect(existsSync(`${docs}sdks/${sdk.id}.mdx`), `${sdk.id}.mdx`).toBe(true);
      expect(meta.pages, `${sdk.id} in meta.json`).toContain(sdk.id);
    }
    expect(existsSync(`${docs}sdks/index.mdx`)).toBe(true);
  });

  it("marks every quickstart page as a preview", () => {
    for (const sdk of sdks) {
      const page = readFileSync(`${docs}sdks/${sdk.id}.mdx`, "utf8");
      expect(page, `${sdk.id}.mdx`).toMatch(/\*\*Preview/);
    }
  });

  it("only promises an install command for an SDK that has a package", () => {
    for (const sdk of sdks) {
      if (sdk.packageName === null) {
        expect(sdk.install, sdk.id).toBeNull();
        expect(sdk.status, sdk.id).toBe("planned");
      } else {
        expect(sdk.install, sdk.id).not.toBeNull();
        expect(sdk.status, sdk.id).not.toBe("planned");
      }
    }
  });

  it("looks SDKs up by id and fails on an unknown one", () => {
    expect(sdkById("python").label).toBe("Python");
    expect(() => sdkById("cobol" as never)).toThrow(/unknown SDK language/);
  });

  it("uses one storage key for every tab group", () => {
    expect(LANGUAGE_GROUP_ID).toBe("tollway-language");
  });
});
