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

- **Tower layer and axum** (#450): `tower_gate` provides a `Clone` gate with single-route and route-table modes, 402/409/error bodies matching the TS adapters, and a `Receipt` extractor contract that rejects unpaid routes. `tower_layer` (feature `tower`) wraps any tower service, buffers the body once for body binding and passes it on. `examples/paid_route.rs` charges for one route in-process.

Not run locally; relying on CI. Gate verification in `tower_gate` is a structural stub pending the real facilitator.
