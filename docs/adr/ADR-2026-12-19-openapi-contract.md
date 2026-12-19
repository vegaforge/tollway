# ADR: Commit a generated OpenAPI contract for the service

- **Status:** Proposed, awaiting maintainer approval
- **Date:** 2026-12-19
- **Issue:** #397
- **Scope:** `packages/service`, `packages/core/schema`, CI and the service docs page. Publishable service code changes; no runtime route behaviour changes.

## Context

`packages/service/src/openapi.ts` already builds an OpenAPI 3.1 document from the same `ServiceRoute` declarations that mount the Hono routes. `packages/service/src/app.ts` exposes that document at `GET /openapi.json`, so the runtime document cannot drift from the schemas used for request validation. The limitation is that a client generator must start a service to fetch the document, and a pull request can change a route without leaving a reviewable diff of the API contract.

Issue #396 adds stable JSON Schemas under `packages/core/schema/` for the wire shapes shared with SDK generators. OpenAPI 3.1 accepts JSON Schema 2020-12, so the service document can point at those definitions instead of copying them.

## Decision

1. Generate a committed `packages/service/openapi.json` from the service's live route declarations with a script, never by hand.
2. The generator uses the default CLI modules and the optional channels module, so every route the service can mount is present.
3. Component schemas for payment offers, signed receipts, receipt bodies, key sets and discovery pages are `$ref`s to the generated #396 schemas; the document does not redefine those shapes.
4. A service test starts the app in-process and asserts a two-way match between documented methods and paths and the routes it mounts, including the error responses and cursor parameters on the declarations.
5. A contract test validates real responses from the existing in-process test suite against the response schema in the document.
6. A drift test regenerates the committed document in `--check` mode and fails when it differs.
7. CI lints the committed document with a pinned Redocly CLI version. The service docs page links the committed contract and explains that `/openapi.json` serves the same document.
8. No SDK generation is part of this decision.

## Diagram

```mermaid
flowchart LR
  routes[ServiceRoute declarations] --> generator[generate-openapi.ts]
  schemas[packages/core/schema/*.json] -->|"$ref"| generator
  generator --> committed[packages/service/openapi.json]
  committed --> docs[service.mdx]
  committed --> lint[CI Redocly lint]
  routes --> runtime[createService in-process test]
  committed --> contract[two-way route and response test]
  contract --> runtime
```

## Consequences

Clients can generate from a file that is reviewed with route changes, without running a server. Route authors must regenerate the document in the same pull request, and the drift test makes an omitted regeneration fail CI. The committed file is a build artifact rather than a second source of truth because every byte is generated from route declarations and #396 schemas.

## Alternatives considered

- Hand-writing `openapi.yaml` was rejected because it creates a second source of truth that can drift from the zod schemas.
- Publishing only `/openapi.json` was rejected because client generators need a reviewable file and a CI-checkable contract.
- Copying #396 schemas into the document was rejected because SDK generators would still see two evolving definitions.

## Verification

- Targeted: `pnpm --filter @vegaforge/tollway-service exec vitest run src/openapi-contract.test.ts`.
- Generator drift: `pnpm --filter @vegaforge/tollway-demo exec tsx ../../scripts/spec/generate-openapi.ts --check`.
- Lint: `pnpm dlx @redocly/cli@2.97.0 lint packages/service/openapi.json`.
- Final: `./scripts/preflight.sh`, plus `MOCK_MODE=true pnpm --filter @vegaforge/tollway-demo start` because payment-path-adjacent types are published with the contract.
