#!/usr/bin/env bash
#
# Scaffolds every create-tollway template into a fresh temporary directory
# outside the monorepo, installs it the way a user would, and runs its own
# test script. This is the only thing that exercises a template's source: the
# templates are not pnpm workspace members, so `pnpm test` never runs them.
#
# Run after `pnpm build`. Installs third-party dependencies (express, hono,
# next, react) from the npm registry, with lifecycle scripts disabled.
#
# Usage:
#   scripts/check-create-tollway-templates.sh

set -euo pipefail

cd "$(git rev-parse --show-toplevel)"
ROOT=$(pwd)

TOLLWAY_PACKAGES=(core server adapter-express adapter-hono adapter-next)
TEMPLATES=(express hono next)

WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
mkdir -p "$WORK/tarballs"

cat >"$WORK/relink-tarballs.mjs" <<'JS'
// Rewrites every @vegaforge/tollway-* dependency in a scaffolded project to
// the workspace tarball packed for it, the same way check-package-
// consumers.sh links locally instead of installing from the registry, and
// prints the tarball paths for the caller to pass to `npm install`.
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const [, , packageJsonPath, tarballsDirectory] = process.argv;
const manifest = JSON.parse(readFileSync(packageJsonPath, "utf8"));
const files = readdirSync(tarballsDirectory);
const tarballs = [];
for (const dependency of Object.keys(manifest.dependencies)) {
  if (!dependency.startsWith("@vegaforge/tollway-")) continue;
  const short = dependency.replace("@vegaforge/tollway-", "");
  const file = files.find((name) => name.startsWith(`vegaforge-tollway-${short}-`));
  if (!file) throw new Error(`no tarball packed for ${dependency}`);
  delete manifest.dependencies[dependency];
  tarballs.push(join(tarballsDirectory, file));
}
writeFileSync(packageJsonPath, `${JSON.stringify(manifest, null, 2)}\n`);
process.stdout.write(tarballs.join("\n"));
JS

echo "→ Packing ${#TOLLWAY_PACKAGES[@]} workspace packages the templates depend on..."
for pkg in "${TOLLWAY_PACKAGES[@]}"; do
  (cd "packages/$pkg" && pnpm pack --pack-destination "$WORK/tarballs" >/dev/null)
done

for template in "${TEMPLATES[@]}"; do
  echo ""
  echo "→ Scaffolding the $template template..."
  target="$WORK/$template-project"
  node packages/create-tollway/dist/cli.js \
    --template "$template" --dir "$target" --yes --package-manager npm

  mapfile -t tarballs < <(node "$WORK/relink-tarballs.mjs" "$target/package.json" "$WORK/tarballs")

  echo "→ Installing the $template project the way a user would..."
  (cd "$target" && npm install --no-audit --no-fund --loglevel=error "${tarballs[@]}")

  echo "→ Running the $template project's test script..."
  (cd "$target" && npm test)
done

echo ""
echo "All ${#TEMPLATES[@]} templates scaffold, install and pass their own tests outside the monorepo."
