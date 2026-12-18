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

## Changed by the maintainer before merging

The crate did not compile as submitted (three errors, plus a Postgres test that failed). Making it build and pass showed defects that could lose someone money:

- **Free pass in the gate.** The gate looked up its cache by a nonce the payer writes into the payment, before verifying anything, so a request that only claimed a settled nonce was served its receipt. Payments with no nonce all shared the key `x402:`. The gate now keys on a digest of the signed `PAYMENT-SIGNATURE`, reads the cache by the nonce the facilitator verified, and serves a cached receipt only to the same method and the same offer (resource, amount, asset, payee, network); anything else is a 409.
- **No real signature.** The receipt's `signature` was `{ "kind": 1 }`. The gate now requires a `ReceiptSigner`, issues a v1 receipt, and refuses a signer that changes the body or returns no `keyId`, `algorithm` and `value`. Receipt v2 is refused until it is built.
- **Compare-and-set.** The Postgres store reported a write as won when the stored version equalled the version it wanted to write, so two racing writers could both win. It now uses `RETURNING version`, which returns a row only when that write landed.
- **Reservations.** Hold ids came from the map's length, so a new hold could take a live hold's id; the limit given to `new` was never applied; the sum could overflow; and `hold` and `commit` took their locks in opposite orders. The store now has one lock, a counter for ids, the default limit applied and checked arithmetic.
- **Lock tokens.** The Redis and in-memory lock tokens could be shared by two holders (same millisecond, or the same counter in two processes), letting one release the other's lock. They now include the process id and the clock to the nanosecond.
- **Failover.** `verify` returned at the first pre-send failure instead of trying the next facilitator. It now fails over only when nothing was sent, and a `settle` is never moved after an unknown outcome.

Still open, and tracked in a follow-up issue: the signer is supplied by the caller (there is no Ed25519 signer over canonical JSON yet), the gate has no HTTP framework adapter, and a settle that fails over after a pre-send failure leaves its pin on the first facilitator.
