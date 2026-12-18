---
date: 2026-12-17
feature: Lower the edge bundle with a light gate entry point
scope: feat
packages: ["@vegaforge/tollway-server", "@vegaforge/tollway-adapter-hono", "@vegaforge/tollway-adapter-next"]
scenario-impact: none
---

# Lower the edge bundle with a light gate entry point

Workers can now import the gate without the Stellar SDK's XDR layer or `viem` (#355). The new `@vegaforge/tollway-server/edge` entry point leaves out local Stellar pre-validation and the offer-receipt extension. The main `@vegaforge/tollway-server` entry keeps both features by default.

## What changed

- **`@vegaforge/tollway-server/edge`** exports `createPaywall`, `createHttpFacilitator`, `createMockFacilitator`, `createInMemorySettlementCache` and the adapter runtime helpers, with the same `createPaywall` behaviour except that pre-validation and `offerReceipt` are not included. Setting `offerReceipt` on the edge gate throws a clear `TypeError`.
- **Bundle size:** the minimal Worker in `tests/edge/src/minimal-worker.ts` dropped from 285,175 to 166,296 bytes gzipped. The budget in `tests/edge/bundle-budget.json` is lowered from 300,000 to 175,000 bytes.
- **Adapters:** `@vegaforge/tollway-adapter-hono` and `@vegaforge/tollway-adapter-next` import their runtime helpers from the edge entry, so a Worker using them stays on the light path.
- **Docs:** the supported runtimes page documents the edge entry and the new numbers. The body-binding decisions and the three body error codes (`body-too-large` 413, `body-not-supported` 415, `body-not-provided` 500) are unchanged and now recorded in the issue thread.

## Verification

- `pnpm --filter @vegaforge/tollway-server test` passed, including new tests for the edge gate skipping local pre-validation and refusing `offerReceipt`.
- `pnpm --filter @vegaforge/tollway-edge-tests edge:size` reported 166,296 bytes gzipped, within the 175,000 byte budget.
- `scripts/bench-compare.sh` passed against `dev` with no confirmed gate regression.
