import { readdirSync, readFileSync } from "node:fs";
import { resolve } from "node:path";
import { defineConfig } from "tsup";

const workspaceRoot = resolve(import.meta.dirname, "../..");
const packageNames = ["adapter-express", "adapter-hono", "adapter-next", "core", "server"];
const versions = Object.fromEntries(
  packageNames.map((name) => {
    const packagePath = resolve(workspaceRoot, "packages", name, "package.json");
    const manifest = JSON.parse(readFileSync(packagePath, "utf8")) as {
      name: string;
      version: string;
    };
    return [manifest.name, manifest.version];
  }),
);

// Fail the build if a template depends on a @vegaforge/tollway-* package that
// is missing from the version map above, instead of failing at scaffold time
// with "Could not determine the installed version" (#636).
const templatesDirectory = resolve(import.meta.dirname, "templates");
for (const template of readdirSync(templatesDirectory)) {
  const templatePackagePath = resolve(templatesDirectory, template, "package.json");
  const templateManifest = JSON.parse(readFileSync(templatePackagePath, "utf8")) as {
    dependencies?: Record<string, string>;
  };
  for (const dependency of Object.keys(templateManifest.dependencies ?? {})) {
    if (dependency.startsWith("@vegaforge/tollway-") && !(dependency in versions)) {
      throw new Error(
        `create-tollway: template "${template}" depends on ${dependency}, which is missing from the tsup version map`,
      );
    }
  }
}

export default defineConfig({
  entry: ["src/cli.ts"],
  format: ["esm"],
  platform: "node",
  target: "node22",
  clean: true,
  banner: { js: "#!/usr/bin/env node" },
  define: { "globalThis.__TOLLWAY_VERSIONS__": JSON.stringify(versions) },
});
