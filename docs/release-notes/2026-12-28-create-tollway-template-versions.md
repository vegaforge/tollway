---
date: 2026-12-28
feature: create-tollway scaffolds the template's own framework version
scope: fix
packages: [create-tollway]
scenario-impact: none
---

# create-tollway stops overwriting template framework versions with stale constants

`create-tollway` no longer rewrites a scaffolded project's framework
dependency (`express`, `hono`, `next`) to a hardcoded constant that had
drifted out of sync with the templates. The framework version a scaffolded
project ships is now whatever the template's own `package.json` declares, and
a test fails if `fillVersions` changes it.

Three smaller CLI bugs are fixed alongside it: `--yes` alone now scaffolds the
defaults instead of exiting with no output (only `--help` does that); the
final message names the template and directory actually chosen, not the
defaults; and the template and package-manager prompts are validated the same
way the `--template` and `--package-manager` flags are.

The build now fails if a template depends on a `@vegaforge/tollway-*` package
missing from the tsup version map, instead of failing at scaffold time with
"Could not determine the installed version". A new
`scripts/check-create-tollway-templates.sh`, wired into `preflight.sh`,
scaffolds every template into a temporary directory outside the monorepo,
installs it from packed workspace tarballs the way a user would, and runs its
test script — the templates are not pnpm workspace members, so this is the
only thing that ever exercised their source. It caught a real bug along the
way: every template's own payment test asserted against a different Stellar
asset than the one its route actually accepts, so the "paid" request was
rejected with 402 instead of settling. Fixed by matching the test's mock
payment header to the route's configured default asset.
