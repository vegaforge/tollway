---
date: 2026-12-21
feature: upgrade the toolchains, dependencies, CI and container images to their latest releases
scope: chore
packages: ["@vegaforge/tollway-adapter-hono", "@vegaforge/tollway-service"]
scenario-impact: none
---

# Upgrade the toolchains, dependencies, CI and container images

Everything the repository builds with or depends on moved to its latest release, in every language, except the items listed under "Left as they are". No payment behaviour changed.

## Behaviour a user can see

- **Node 22.12 or later for the service.** `@vegaforge/tollway-service` now runs on Hono 5, which is ESM only and needs Node 22.12; it was `>=20`. The container image moves from Node 22 to Node 26.
- **Hono 5 is accepted** by `@vegaforge/tollway-adapter-hono` (`^4 || ^5`).

## What moved

- **Package manager.** pnpm 10.28 to 12.30. pnpm 11 and later ignore the `pnpm` field of `package.json`, so the nine security overrides moved to `pnpm-workspace.yaml` (a plain version bump would have dropped them silently). `peerDependencyRules` became a `:peer` override. `esbuild` and `workerd` install scripts stay off, now stated explicitly, and pnpm's new "agent skills" linking is turned off (`skills.dirs: []`). The `vite` override is dropped: Vite 7 is gone, and pnpm 12 applies overrides to peer ranges.
- **TypeScript 7.1.** `tsc` is TypeScript 7; `typescript` is an alias for the TypeScript 6 API package, because `tsup` and api-extractor need the compiler API that 7.0 removed. TypeScript 7 no longer loads `@types/*` implicitly, so the seven packages that relied on it declare `types: ["node"]`. `baseUrl` is gone from two configs and the doc-snippet checker.
- **Vitest 5.1** and `jest-dom` 8. The 23 benchmarks use the new `bench` fixture, with their timing options on `.run()`. The CI regression gate reads Vitest 5's JSON report (`--reporter=json`); a run compared with itself reports every benchmark unchanged, and a deliberate 2x slowdown is flagged.
- **Vite 8**, `@vitejs/plugin-react` 6, `fast-check` 5 (`import * as fc`), Hono 5, `ioredis-mock` 9, Miniflare 5 (workers are now a `config` with a module manifest, in `tests/edge`), `@changesets/cli` 3 with `changesets/action` 2 (renamed inputs), Biome 2.6, Fumadocs 17 with Fumadocs MDX 16 (collections moved to `src/lib/source.ts`, no generation step), `mppx` 0.16, and every minor and patch release.
- **Mutation testing** runs on Vitest 5 (Stryker 10.2). Vitest 5 reports an import that fails during collection as an error in the initial test run, where Vitest 4 did not. Two tests read generators from `scripts/` outside the package (`policy-vectors.test.ts` in core and `spec-generators.test.ts` in server), which cannot exist inside Stryker's sandbox, so each package's `stryker.config.mjs` leaves that one test out of the sandbox. Both initial runs pass (477 and 642 tests).
- **Biome 2.6** formats Markdown. That is switched off (`markdown.formatter.enabled: false`) so this change does not rewrite 344 documents, including `AGENTS.md`; the two code-formatting differences it does make are applied. Turning Markdown formatting on is its own change.
- **Rust.** Toolchain 1.100.1; `reqwest` 0.13 with the platform trust store, `reqwest-middleware` 0.5, `sha2` 0.11, `thiserror` 2, `base64` 0.23. `cargo-deny` 0.22.3 (CI) allows `CDLA-Permissive-2.0` for the one crate `webpki-root-certs`, which only the `wasm32` target of `rustls-platform-verifier` uses. All 274 locked crates are clean in OSV.
- **Python.** Every dependency upgraded and the caps widened for Django 6.1 and mypy 2.5. `uv` 0.14.
- **CI.** Seven GitHub Actions to their latest releases (each pinned by commit), `cargo-semver-checks` 0.52, Deno 2.9.9, Bun 1.5, .NET 10.0.405. Dependabot's holds for the upgrades this change makes are removed.
- **Container images.** The service and mock facilitator build on Node 26 (pnpm installed with npm, since Node 25 and later do not ship corepack), the Go gateway on Go 1.27 and distroless Debian 13. Digests are pinned.

## Left as they are

- **`@stellar/stellar-sdk` stays on 16.4.1 and `@x402/*` on 2.31.** `@x402/*` 2.32 and later need stellar-sdk 17, and `@stellar/mpp` 0.7.1, its newest release, does not run on 17: it calls `.toEnvelope().v1()`, which 17 removed. The local-network suite fails on exactly that (MPP charge, `createCredential`), so MPP charge payments would break. Both stay until `@stellar/mpp` supports 17. Everything else in #501 is unchanged; Dependabot holds both.
- **`mppx` stays at 0.16.0, not the latest 0.23.** From 0.17.0 on, npm's resolver spins at 100% CPU while installing the published packages (checked by running `scripts/check-package-consumers.sh` with a 100-second limit across a bisect of 0.9.0 to 0.23.6: 0.16.0 passes in 19 seconds; 0.17.0, 0.17.1, 0.17.4, 0.18.1, 0.21.4 and 0.23.6 do not finish, and 0.17.0 was watched at 98% CPU for over two minutes). A user's `npm install` would hang the same way. The manifests of 0.16.0 and 0.17.0 have identical dependencies and peers, so the cause is not yet known. Dependabot holds `>=0.17.0`.
- `@types/node` stays on 22, because the packages still run on Node 22.
- The JVM build JDK (21, building for Java 17) is set by the JVM SDK ADR; the JVM libraries are already at their latest releases.
- `postgres:17` and `redis:7` in `docker-compose.yml` and the pinned Stellar quickstart image: moving them changes data directories or the local network, which needs its own decision.
- Markdown formatting by Biome, as above.

## Checks

Type-check, lint, format, knip, doc snippets, the build, API reports, package exports, the package-consumer check and all unit and property tests pass locally, as do Python (ruff, mypy strict, 803 tests) and Rust (clippy, 193 tests, cargo-deny, OSV). The Docker builds, the Stellar integration suite, Gradle and the .NET build run in CI.
