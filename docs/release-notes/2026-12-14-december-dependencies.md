---
date: 2026-12-14
feature: December dependency updates, security fixes and Dependabot grouping
scope: chore
packages: []
scenario-impact: none
---

# December dependency updates, security fixes and Dependabot grouping

This change takes the week's grouped dependency updates, closes the open
Dependabot security alerts that have a fix, and stops Dependabot from opening
pull requests that cannot pass on their own.

## Dependency updates

- The production group (Dependabot #495): `next` 16.5.1, `ai` 7.1.4,
  `@hono/node-server` 2.1.11, `jose` 6.3.1, fumadocs 16.20.4 and `ioredis`
  6.1.1. Two updates from that group are held back (#501): `@x402/*` 2.34
  depends on `@stellar/stellar-sdk` 17, whose XDR objects the gate's local
  validation does not accept from Tollway's stellar-sdk 16, so every x402
  payment on a local network was rejected; and `mppx` 0.22 makes `npm install`
  hang in the package-consumer check.
- The development group (Dependabot #389): api-extractor, knip, lefthook,
  turbo, fast-check, Playwright, axe, `@types/react` and jsdom.
- `actions/setup-node` 7.2.0 and `github/codeql-action` 4.39.6. CodeQL's
  `init` and `analyze` steps move together: Dependabot had opened one pull
  request for each, and CodeQL fails whenever the two run different versions.

## The docs site config no longer depends on the working directory

Knip 6.55 loads `apps/web/next.config.mjs` from the repository root. The
config called `createMDX()` with its defaults, which resolve
`source.config.ts` and `.source` from the working directory, so knip failed to
load it. Both paths are now resolved from the config file itself. Next.js
behaves as before.

## Security fixes

- `cross-spawn` 7.1.x and `ws` 8.23.x through pnpm overrides, for the open
  critical and high advisories. Both arrive transitively (through the MCP SDK,
  execa, viem and miniflare).
- api-extractor 7.61 moves to a fixed `minimatch` 11. typedoc and Stryker
  still require `minimatch` 10, and its fix exists only in 11, which removes
  an API typedoc calls (forcing it breaks the docs API reference). Those two
  moderate advisories, in build tools that only match the repository's own
  patterns, stay open until typedoc and Stryker move to `minimatch` 11.
- The PR security gate's Python tools move to Semgrep 1.189.0, which clears
  the `opentelemetry-api` advisories. Semgrep still pins `mcp==1.29.0` and
  `wcmatch~=8.3`, so those two advisories stay open until Semgrep releases a
  version that allows the fixed releases. They affect only the CI scanner's
  own environment. The repository's Semgrep rule tests pass on 1.189.0.

## Dependabot

- CodeQL action updates arrive as one grouped pull request.
- Updates that need deliberate work are held: `@x402/*` above 2.31 and
  `mppx` above 0.8 (#501), Vitest 5, whose rewritten
  benchmark API breaks the benchmark and mutation workflows (#496),
  TypeScript 7 (#497), and `@types/node` majors beyond the Node 22 that
  `engines.node` supports.
