# Errors (Anchor)

This file is the anchor for the shared error catalog tracked by #395.

- Gate/server rejection codes, statuses, retry guidance, and body shape are normative in [gate.md](./gate.md) and implemented by [packages/server/src/gate-errors.ts](../packages/server/src/gate-errors.ts#L10), [packages/server/src/gate-errors.ts](../packages/server/src/gate-errors.ts#L80), and [packages/server/src/gate-errors.ts](../packages/server/src/gate-errors.ts#L159).
- The human-readable catalog is currently maintained in [docs/gate-errors.md](../docs/gate-errors.md).

## Open questions

- The full cross-SDK error catalog (including client-side `TollwayError` codes and MPP channel refusal catalog normalization) is incomplete; track and complete in #395: https://github.com/tollway-org/tollway/issues/395.
