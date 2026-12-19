# Errors (Anchor)

This file is the anchor for the shared error catalog tracked by #395.

- Gate/server rejection codes, statuses, retry guidance, and body shape are normative in [gate.md](./gate.md) and implemented by [packages/server/src/gate-errors.ts](../packages/server/src/gate-errors.ts#L10), [packages/server/src/gate-errors.ts](../packages/server/src/gate-errors.ts#L80), and [packages/server/src/gate-errors.ts](../packages/server/src/gate-errors.ts#L159).
- The generated catalog is [errors.json](./errors.json), validated by [errors.schema.json](./errors.schema.json). Its `codes` field is the stable list of core `TollwayError` codes; SDK clients must keep reading that field. Its `errors` field also describes gate/server codes, HTTP status, retryability, owner and meaning.
- The human-readable gate table in [docs/gate-errors.md](../docs/gate-errors.md) is generated from the same TypeScript definitions.
- `scripts/spec/generate-errors.ts` writes all three files; run it with `pnpm --filter @vegaforge/tollway-demo exec tsx ../../scripts/spec/generate-errors.ts`.

## Verification

- `pnpm --filter @vegaforge/tollway-core test` includes a drift test that regenerates the catalog and fails when a checked-in artifact is stale.
- Go and Rust SDK tests continue to read the `codes` array, so adding a server-only code does not add it to the core SDK list.
