import { mkdir, mkdtemp, readdir, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { afterEach, describe, expect, it } from "vitest";
import { parseOptions, scaffold } from "../src/cli.js";

const packageRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");

const temporaryDirectories: string[] = [];

async function temporaryDirectory(): Promise<string> {
  const directory = await mkdtemp(join(tmpdir(), "create-tollway-"));
  temporaryDirectories.push(directory);
  return directory;
}

afterEach(async () => {
  await Promise.all(
    temporaryDirectories
      .splice(0)
      .map((directory) => rm(directory, { recursive: true, force: true })),
  );
});

describe("create-tollway arguments", () => {
  it("parses all supported flags", () => {
    expect(
      parseOptions([
        "--template",
        "hono",
        "--dir",
        "paid-api",
        "--package-manager",
        "pnpm",
        "--yes",
        "--force",
      ]),
    ).toEqual({
      template: "hono",
      dir: "paid-api",
      packageManager: "pnpm",
      yes: true,
      force: true,
      help: false,
    });
  });

  it("rejects unknown templates and package managers", () => {
    expect(() => parseOptions(["--template", "fastify"])).toThrow(
      "--template must be express, hono, or next",
    );
    expect(() => parseOptions(["--package-manager", "bun"])).toThrow(
      "--package-manager must be npm, pnpm, or yarn",
    );
  });

  it("marks --help without scaffolding any defaults", () => {
    expect(parseOptions(["--help"])).toEqual({ yes: false, force: false, help: true });
  });

  it("--yes alone scaffolds the defaults instead of exiting quietly", () => {
    expect(parseOptions(["--yes"])).toEqual({
      template: undefined,
      dir: undefined,
      packageManager: undefined,
      yes: true,
      force: false,
      help: false,
    });
  });
});

describe("create-tollway directory safety and versions", () => {
  it("refuses a non-empty directory without force", async () => {
    const parent = await temporaryDirectory();
    const target = join(parent, "project");
    await mkdir(target);
    await writeFile(join(target, "keep.txt"), "keep");
    await expect(
      scaffold({ template: "express", dir: target, yes: true, force: false, help: false }),
    ).rejects.toThrow("Refusing to write into non-empty directory");
  });

  it("preserves .env when forced and substitutes workspace versions", async () => {
    const parent = await temporaryDirectory();
    const target = join(parent, "project");
    await mkdir(target);
    await writeFile(join(target, ".env"), "PRIVATE=value\n");
    await scaffold({
      template: "hono",
      dir: target,
      packageManager: "pnpm",
      yes: true,
      force: true,
      help: false,
    });
    const env = await readFile(join(target, ".env"), "utf8");
    const manifest = JSON.parse(await readFile(join(target, "package.json"), "utf8")) as {
      dependencies: Record<string, string>;
    };
    const readme = await readFile(join(target, "README.md"), "utf8");
    const entries = await readdir(target);
    expect(env).toBe("PRIVATE=value\n");
    expect(manifest.dependencies["@vegaforge/tollway-server"]).toBe("^0.0.1");
    expect(Object.values(manifest.dependencies)).not.toContain("workspace:*");
    expect(Object.values(manifest.dependencies)).not.toContain("latest");
    expect(entries).toContain(".env");
    expect(readme).toContain("pnpm install");
  });

  it.each(["express", "hono", "next"] as const)("ships the %s project files", async (template) => {
    const parent = await temporaryDirectory();
    const target = join(parent, "project");
    await scaffold({ template, dir: target, yes: true, force: false, help: false });
    await expect(readFile(join(target, ".env.example"), "utf8")).resolves.toContain(
      "MOCK_MODE=true",
    );
    await expect(readFile(join(target, "README.md"), "utf8")).resolves.toContain("run test");
    await expect(readFile(join(target, "test/paid-route.test.ts"), "utf8")).resolves.toContain(
      "verifyReceipt",
    );
  });

  it.each(["express", "hono", "next"] as const)(
    "keeps the %s template's own framework version instead of a stale constant",
    async (template) => {
      const parent = await temporaryDirectory();
      const target = join(parent, "project");
      const templateManifest = JSON.parse(
        await readFile(join(packageRoot, "templates", template, "package.json"), "utf8"),
      ) as { dependencies: Record<string, string> };
      const frameworkPackage = template === "next" ? "next" : template;
      const declaredVersion = templateManifest.dependencies[frameworkPackage];

      const result = await scaffold({
        template,
        dir: target,
        yes: true,
        force: false,
        help: false,
      });

      const manifest = JSON.parse(await readFile(join(target, "package.json"), "utf8")) as {
        dependencies: Record<string, string>;
      };
      expect(manifest.dependencies[frameworkPackage]).toBe(declaredVersion);
      expect(result).toEqual({ target, template, packageManager: "npm" });
    },
  );

  it("names the template and directory actually chosen, not the defaults", async () => {
    const parent = await temporaryDirectory();
    const target = join(parent, "project");
    const result = await scaffold({
      template: "hono",
      dir: target,
      packageManager: "yarn",
      yes: true,
      force: false,
      help: false,
    });
    expect(result).toEqual({ target, template: "hono", packageManager: "yarn" });
  });

  it("every template's @vegaforge/tollway-* dependency has a version in the workspace", async () => {
    const packagesRoot = resolve(packageRoot, "..");
    const versionedPackages = ["adapter-express", "adapter-hono", "adapter-next", "core", "server"];
    const knownDependencies = new Set(
      await Promise.all(
        versionedPackages.map(async (name) => {
          const manifest = JSON.parse(
            await readFile(join(packagesRoot, name, "package.json"), "utf8"),
          ) as { name: string };
          return manifest.name;
        }),
      ),
    );
    for (const template of ["express", "hono", "next"] as const) {
      const manifest = JSON.parse(
        await readFile(join(packageRoot, "templates", template, "package.json"), "utf8"),
      ) as { dependencies: Record<string, string> };
      for (const dependency of Object.keys(manifest.dependencies)) {
        if (dependency.startsWith("@vegaforge/tollway-")) {
          expect(knownDependencies.has(dependency)).toBe(true);
        }
      }
    }
  });
});
