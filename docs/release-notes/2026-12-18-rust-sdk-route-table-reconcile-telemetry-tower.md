---
date: 2026-12-18
feature: Rust SDK route table, reconcile, telemetry and tower/axum gate layer
scope: feat
packages: []
scenario-impact: none
---

# Rust SDK route table, reconcile, telemetry and tower layer

`sdks/rust` gains four modules that port the corresponding TypeScript packages.

- **Route table** (#445): `route_table` compiles `"<METHOD> <pattern>"` entries once, rejects duplicates, ambiguous overlaps, unknown methods and invalid amounts, normalises paths for matching and receipt resources, and matches with TS precedence (exact over pattern, longer static prefix wins). `list()` returns routes and prices for discovery. A cross-route replay is rejected by distinct keys and resources.

- **Reconcile** (#447): `reconcile` reports `ok` / `drift` / `unverifiable` / `retryable` with the TS `ReconciliationResult` shape. Channel streams honour the stream-integrity ADR: foreign commitments, duplicate sequences, sequence gaps, non-monotonic cumulative amounts and under/over-settlement are detected. Charge confirmation compares receipt fields to the settlement transaction. Cursor-based resume supports interrupted runs.

- **OpenTelemetry** (#448): `telemetry` exports the same span names (`tollway.challenge`, `tollway.verify`, `tollway.settle`, `tollway.receipt.sign`, `tollway.client.*`) and metric names (`tollway.payments`, `tollway.settle.latency`, `tollway.budget.remaining`) as the TS and Python packages, with low-cardinality attributes only. An in-memory exporter drives tests; optional `tracing` feature is a no-op when unset.

- **Tower layer and axum** (#450): `tower_gate::Gate` puts a route table in front of the real paywall from `gate`. It matches the request, builds the paywall for the matched offer (one shared cache, facilitator and signer) and returns the paywall's own answer: the 402 challenge, a 409 for a payment used on another resource, or the signed receipt for a settled payment. `tower_layer` (feature `tower`) wraps any tower service, passes the request's headers and buffered body to the gate, hands the handler the receipt, and adds `TOLLWAY-RECEIPT` to the response. `examples/paid_route.rs` charges for one route in-process.

## Changed by the maintainer before merging

- **Free pass in the gate.** `Gate::check` granted access to any header that merely contained the route's amount and asset text, and the receipt it returned named a payer called `"payer"`. Anyone could get a paid response by sending `amount=100 asset=USDC`. The gate now delegates to `PaywallGate`, so a payment is verified by the facilitator, settled once and signed; a forged header gets a rejection.
- **Replay across paths.** The old gate remembered a header, not a payment. The real gate binds a cached receipt to the offer, so the same payment on another path is a 409.
- **Unbounded state.** A route with a `:param` makes one paywall per path a client asks for. The gate now keeps at most 1,024 and builds the rest per request, relying on the shared settlement cache.
- **Tower service.** `call` ran a fresh clone of the inner service instead of the one `poll_ready` had made ready; it now swaps them.
- **Build.** Two clippy findings in `route_table`, a byte-order mark at the start of `Cargo.toml`, `tower_layer.rs` and the example, a unit-value binding in a test, and lockfile entries for the optional `tower` and `tracing` dependencies (71 crates, none with an advisory).

Not done, and tracked in a follow-up issue: `Gate::check` blocks while the facilitator answers, there is no axum extractor type yet (`extract_receipt` works on the layer's request), and the reconcile chain readers (RPC and Horizon) are not written; `reconcile` compares what a caller reads from the chain.
