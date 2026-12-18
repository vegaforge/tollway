---
date: 2026-12-18
feature: Rust SDK paywall gate, facilitator client, budget reservations and shared-store backends
scope: feat
packages: []
scenario-impact: none
---

# Rust SDK gate, facilitator, reservations and shared stores

`sdks/rust` gains four modules that mirror the TypeScript server and client packages:

- **`cache`** (`packages/server/src/cache.ts`): settlement cache interface, in-memory TTL cache, and owned locks. A lock is released only by its holder (token compare-and-delete, `docs/adr/ADR-2026-11-18-redis-lock-ownership.md`). Closes #446's cache and in-flight interfaces.
- **`stores`**: Redis Lua scripts and Postgres parameterised SQL for the settlement locks and channel state, with versioned migrations. Closes #446's Redis and Postgres backends.
- **`facilitator`** (`facilitator.ts`, `failover-facilitator.ts`, `facilitator-capabilities.ts`, `transport-errors.ts`): typed `/verify`, `/settle` and `/supported`, strict response validation, pre-send vs outcome-unknown classification, and failover that never retries a settle that may have landed. Closes #443.
- **`gate`** (`gate.ts`, `gate-errors.ts`, `payment-options.ts`, `payment-identifier.ts`): framework-agnostic paywall that answers unpaid requests with a 402 challenge, verifies and settles through the facilitator, deduplicates in flight and via the settlement cache (bound to offer, method and body), and returns a signed receipt in `TOLLWAY-RECEIPT`. Every gate error code in `docs/gate-errors.md` is produced with its status. Closes #444.
- **`reservation`** (`packages/client/src/index.ts` `held`/`commitHeld`/`releaseHeld`): hold before paying, commit on success, release on failure. Concurrent payments cannot jointly exceed a budget (100 concurrent against a budget of 10 results in at most 10 commits). Closes #437.

Backends take duck-typed clients (like the TypeScript `RedisLikeClient` / `PostgresQueryable` seams) so the crate does not grow a driver dependency until `Cargo.lock` can be regenerated in CI. Unit tests cover lock ownership, CAS, failover classification, the gate path and reservation concurrency.
