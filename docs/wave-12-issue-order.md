# Wave 12 issue order

This page lists every open issue in the order it should be worked on, so that no contributor is assigned an issue that cannot start yet.

## How to use this page

- Work goes in phases. An issue's **Waits for** column lists the issues whose pull requests must be **merged** before it can start. An issue with nothing in that column can start now.
- Maintainers: assign an issue only when everything in its **Waits for** column has merged. Within a phase, the issues do not block each other and can be assigned to different people at the same time.
- Contributors: pick an issue whose **Waits for** column is empty or fully merged. If you are assigned an issue and a blocker has not merged, say so in the issue thread instead of starting on guesses.
- The issues near the start of each language column are on the critical path: the spec (#391), the conformance vectors (#392), the error catalog (#395), the mock facilitator (#398) and each language's scaffold (#403 Python, #430 Rust, #456 Go, #482 JVM, #489 .NET). Assign them first, to contributors who can finish within the week, because almost everything else waits for them.
- Every scaffold issue ends with an ADR that needs maintainer approval (AGENTS.md Directive 2). Review those ADRs quickly, because every other issue in that language follows them.
- Issues that change workflows, manifests, lockfiles or scripts need maintainer approval of the exact head before they can merge. Plan for that review time.

## At a glance

| Phase | What it unlocks | Issues |
|---|---|---|
| 1 | Start here: nothing blocks these | 32 |
| 2 | Core building blocks | 13 |
| 3 | Codecs, policy loading and facilitator clients | 13 |
| 4 | Receipts, policy engines and challenge parsing | 12 |
| 5 | Logs, reservations, settlers and gates | 23 |
| 6 | Clients, route tables, stores and tooling | 17 |
| 7 | Framework adapters, channels and agent integrations | 12 |
| 8 | Releases and the last integrations | 5 |

Total: 127 issues. #498 is not listed: it is a maintainer tracking issue that waits on upstream releases.

## Phase 1: Start here: nothing blocks these

### Spec and CI

| Issue | Title | Waits for |
|---|---|---|
| #391 | Write the language-neutral Tollway wire specification for SDKs in other languages | Nothing, start now |
| #392 | Generate cross-language conformance vectors for headers, offers and receipts from the TypeScript packages | Nothing, start now |
| #395 | Publish the error catalog as data: every Tollway error code with HTTP status, retryability and meaning | Nothing, start now |
| #396 | Publish JSON Schemas for offers, receipts, key sets and discovery documents generated from the zod schemas | Nothing, start now |
| #398 | Ship a standalone mock x402 facilitator container for SDK integration tests in every language | Nothing, start now |
| #400 | Teach preflight and CI to build, lint and test SDKs under sdks/ in Python, Rust, Go, JVM and .NET | Nothing, start now |
| #401 | Extend the PR security gate to Python, Rust, Go, JVM and .NET dependencies and install-time code | Nothing, start now |
| #402 | Add language tabs and per-language quickstarts to the docs site for the new SDKs | Nothing, start now |

### TypeScript

| Issue | Title | Waits for |
|---|---|---|
| #294 | Finish the channel watchtower: real settle path and registry, bounded RPC cost, missing tests, testnet test, operator docs (follow-up to #186) | Nothing, start now |
| #295 | Finish smart-account policy mapping: Soroban RPC reader, fixture tests, per-asset policy, testnet test (follow-up to #194) | Nothing, start now |
| #296 | Finish adaptive anomaly detection: step-increase property, persisted baseline, hub bridge event, early config checks (follow-up to #196) | Nothing, start now |
| #354 | Follow-up to #346: channel design decisions, shared channel store, failed-close settlement | Nothing, start now |
| #355 | Follow-up to #338: edge bundle size, body-binding decisions, new error codes | Nothing, start now |
| #356 | Follow-up to #349: one settle-after-work mechanism, payment-identifier decisions, new error codes | Nothing, start now |
| #357 | Follow-up to #341: budget reservation on ambiguous failures, reservation expiry, channel pool review | Nothing, start now |
| #358 | Follow-up to #304: move the SSE stream into packages/service with tenant scoping, and wire live views | Nothing, start now |
| #360 | Follow-up to #359: hold budget during approval, fill policyUsage | Nothing, start now |
| #363 | mpp-channel ClientSettler that opens channels on demand and pays by voucher: remaining work | Nothing, start now |
| #364 | Emit budget:warning at configurable thresholds from the client and observability | Nothing, start now |
| #365 | Run reconciliation on a schedule with cursors, persisted results and retries | Nothing, start now |
| #366 | Detect duplicate settlements across processes from a settlement log | Nothing, start now |
| #367 | Add OpenTelemetry traces and metrics around gate verify/settle and client pay | Nothing, start now |
| #368 | Service receipts API: ingest signed receipts, verify on write, query with cursors | Nothing, start now |
| #372 | Type-check and run every code snippet in the README and docs in CI | Nothing, start now |
| #373 | Run a background close scheduler for open channels with graceful shutdown | Nothing, start now |
| #496 | Move to Vitest 5: rewrite benchmarks for the bench fixture and fix the benchmark and mutation workflows | Nothing, start now |
| #497 | Move to TypeScript 7 (native compiler) or document the blocking tools | Nothing, start now |

### Python

| Issue | Title | Waits for |
|---|---|---|
| #403 | Python SDK: scaffold sdks/python with tooling, CI gates and the API-shape ADR | Nothing, start now |

### Rust

| Issue | Title | Waits for |
|---|---|---|
| #430 | Rust SDK: scaffold sdks/rust with tooling, CI gates and the API-shape ADR | Nothing, start now |

### Go

| Issue | Title | Waits for |
|---|---|---|
| #456 | Go SDK: scaffold sdks/go with tooling, CI gates and the API-shape ADR | Nothing, start now |

### JVM

| Issue | Title | Waits for |
|---|---|---|
| #482 | JVM SDK: scaffold sdks/jvm (Kotlin, usable from Java) with Gradle, CI gates and the API-shape ADR | Nothing, start now |

### .NET

| Issue | Title | Waits for |
|---|---|---|
| #489 | .NET SDK: scaffold sdks/dotnet with central package management, analyzers, CI gates and the API-shape ADR | Nothing, start now |

## Phase 2: Core building blocks

### Spec and CI

| Issue | Title | Waits for |
|---|---|---|
| #393 | Generate policy-evaluation conformance vectors: budgets, periods across time zones, rolling windows and rate limits | #392 |
| #394 | Generate receipt-log and checkpoint conformance vectors, including tamper and truncation cases | #392 |
| #397 | Write an OpenAPI 3.1 document for the Tollway service HTTP API and check it against the routes in CI | #368 |
| #399 | Cross-language interop matrix: every SDK client pays every SDK gate in CI | #398 |

### TypeScript

| Issue | Title | Waits for |
|---|---|---|
| #362 | Demote a counterparty from mpp-channel back to x402 when traffic drops: remaining work | #363 |
| #369 | Docker image and compose stack for the service with Postgres and Redis | #368 |
| #370 | Run the mpp-channel scenario in the demo, in mock mode and in CI | #363 |
| #371 | Add a high-frequency channel demo: hundreds of commitments and one on-chain close | #363 |

### Python

| Issue | Title | Waits for |
|---|---|---|
| #404 | Python SDK: core types, error codes, integer amounts and Stellar network ids matching tollway-core | #395, #403 |

### Rust

| Issue | Title | Waits for |
|---|---|---|
| #431 | Rust SDK: core types, error codes, integer amounts and Stellar network ids matching tollway-core | #395, #430 |

### Go

| Issue | Title | Waits for |
|---|---|---|
| #457 | Go SDK: core types, error codes, integer amounts and Stellar network ids matching tollway-core | #395, #456 |

### JVM

| Issue | Title | Waits for |
|---|---|---|
| #483 | JVM SDK: core types, RFC 8785 canonical JSON, offer hashing, header codecs and receipt sign/verify | #392, #482 |

### .NET

| Issue | Title | Waits for |
|---|---|---|
| #490 | .NET SDK: core types, RFC 8785 canonical JSON, offer hashing, header codecs and receipt sign/verify | #392, #489 |

## Phase 3: Codecs, policy loading and facilitator clients

### Python

| Issue | Title | Waits for |
|---|---|---|
| #405 | Python SDK: RFC 8785 canonical JSON, offer hashing and header codecs that pass the conformance vectors | #392, #403, #404 |
| #408 | Python SDK: load, migrate and strictly validate policy files against the published policy schema | #393, #403, #404 |
| #416 | Python SDK: facilitator client with response validation, capabilities check and failover | #398, #403, #404 |

### Rust

| Issue | Title | Waits for |
|---|---|---|
| #432 | Rust SDK: RFC 8785 canonical JSON, offer hashing and header codecs that pass the conformance vectors | #392, #430, #431 |
| #435 | Rust SDK: load, migrate and strictly validate policy files against the published policy schema | #393, #430, #431 |
| #443 | Rust SDK: facilitator client with response validation, capabilities check and failover | #398, #430, #431 |

### Go

| Issue | Title | Waits for |
|---|---|---|
| #458 | Go SDK: RFC 8785 canonical JSON, offer hashing and header codecs that pass the conformance vectors | #392, #456, #457 |
| #461 | Go SDK: load, migrate and strictly validate policy files against the published policy schema | #393, #456, #457 |
| #469 | Go SDK: facilitator client with response validation, capabilities check and failover | #398, #456, #457 |

### JVM

| Issue | Title | Waits for |
|---|---|---|
| #484 | JVM SDK: policy loading and policy engine passing the policy vectors | #393, #482, #483 |
| #486 | JVM SDK: framework-agnostic paywall gate and facilitator client | #398, #482, #483 |

### .NET

| Issue | Title | Waits for |
|---|---|---|
| #491 | .NET SDK: policy loading and policy engine passing the policy vectors | #393, #489, #490 |
| #493 | .NET SDK: paywall gate and ASP.NET Core middleware with endpoint metadata for prices | #398, #489, #490 |

## Phase 4: Receipts, policy engines and challenge parsing

### Python

| Issue | Title | Waits for |
|---|---|---|
| #406 | Python SDK: build, sign and strictly verify receipts v1 and v2 with Ed25519, ES256 and key sets | #403, #405 |
| #409 | Python SDK: policy engine with budget periods across time zones, rolling windows, rate limits and quarantine | #403, #408 |
| #411 | Python SDK: parse 402 challenges (x402 V2 and MPP), check offers and pick a payment option | #403, #405 |

### Rust

| Issue | Title | Waits for |
|---|---|---|
| #433 | Rust SDK: build, sign and strictly verify receipts v1 and v2 with Ed25519, ES256 and key sets | #430, #432 |
| #436 | Rust SDK: policy engine with budget periods across time zones, rolling windows, rate limits and quarantine | #430, #435 |
| #438 | Rust SDK: parse 402 challenges (x402 V2 and MPP), check offers and pick a payment option | #430, #432 |

### Go

| Issue | Title | Waits for |
|---|---|---|
| #459 | Go SDK: build, sign and strictly verify receipts v1 and v2 with Ed25519, ES256 and key sets | #456, #458 |
| #462 | Go SDK: policy engine with budget periods across time zones, rolling windows, rate limits and quarantine | #456, #461 |
| #464 | Go SDK: parse 402 challenges (x402 V2 and MPP), check offers and pick a payment option | #456, #458 |

### JVM

| Issue | Title | Waits for |
|---|---|---|
| #485 | JVM SDK: paying HTTP client (OkHttp interceptor and java.net.http) with x402 Stellar settlement | #398, #482, #484 |
| #487 | JVM SDK: Spring Boot starter with auto-configuration and a @Paid annotation for MVC and WebFlux | #482, #486 |

### .NET

| Issue | Title | Waits for |
|---|---|---|
| #492 | .NET SDK: paying HttpClient handler (DelegatingHandler) with x402 Stellar settlement | #398, #489, #491 |

## Phase 5: Logs, reservations, settlers and gates

### Python

| Issue | Title | Waits for |
|---|---|---|
| #407 | Python SDK: hash-chained receipt log with signed checkpoints and offline verification | #394, #403, #406 |
| #410 | Python SDK: concurrency-safe budget reservations: hold before paying, commit on success, release on failure | #403, #409 |
| #412 | Python SDK: x402 Stellar exact-scheme payer that builds and signs the Soroban transfer authorization | #398, #403, #411 |
| #413 | Python SDK: persistent client receipt store on SQLite with query by time, counterparty and resource | #403, #406, #409 |
| #417 | Python SDK: framework-agnostic paywall gate: challenge, verify, settle, cache and issue receipts | #403, #406, #416 |
| #420 | Python SDK: reconcile receipts against Stellar: transaction and channel readers with drift reports | #403, #406 |
| #428 | Python SDK: Hypothesis property and differential test suite against the TypeScript implementation | #403, #406, #409 |

### Rust

| Issue | Title | Waits for |
|---|---|---|
| #434 | Rust SDK: hash-chained receipt log with signed checkpoints and offline verification | #394, #430, #433 |
| #437 | Rust SDK: concurrency-safe budget reservations: hold before paying, commit on success, release on failure | #430, #436 |
| #439 | Rust SDK: x402 Stellar exact-scheme payer that builds and signs the Soroban transfer authorization | #398, #430, #438 |
| #440 | Rust SDK: persistent client receipt store on SQLite with query by time, counterparty and resource | #430, #433, #436 |
| #444 | Rust SDK: framework-agnostic paywall gate: challenge, verify, settle, cache and issue receipts | #430, #433, #443 |
| #447 | Rust SDK: reconcile receipts against Stellar: transaction and channel readers with drift reports | #430, #433 |
| #454 | Rust SDK: cargo-fuzz targets for header, offer, receipt and policy parsing | #430, #433, #435, #438 |

### Go

| Issue | Title | Waits for |
|---|---|---|
| #460 | Go SDK: hash-chained receipt log with signed checkpoints and offline verification | #394, #456, #459 |
| #463 | Go SDK: concurrency-safe budget reservations: hold before paying, commit on success, release on failure | #456, #462 |
| #465 | Go SDK: x402 Stellar exact-scheme payer that builds and signs the Soroban transfer authorization | #398, #456, #464 |
| #466 | Go SDK: persistent client receipt store on SQLite with query by time, counterparty and resource | #456, #459, #462 |
| #470 | Go SDK: framework-agnostic paywall gate: challenge, verify, settle, cache and issue receipts | #456, #459, #469 |
| #473 | Go SDK: reconcile receipts against Stellar: transaction and channel readers with drift reports | #456, #459 |
| #480 | Go SDK: native fuzz tests for header, offer, receipt and policy parsing | #456, #459, #461, #464 |

### JVM

| Issue | Title | Waits for |
|---|---|---|
| #488 | JVM SDK: Ktor server plugin, docs and Maven Central release | #482, #485, #486 |

### .NET

| Issue | Title | Waits for |
|---|---|---|
| #494 | .NET SDK: docs, examples and NuGet release with trusted publishing | #489, #492, #493 |

## Phase 6: Clients, route tables, stores and tooling

### Python

| Issue | Title | Waits for |
|---|---|---|
| #414 | Python SDK: MPP charge settler: pay per request with a Soroban SAC transfer credential | #403, #410, #412 |
| #418 | Python SDK: route table: many paid routes, methods and prices in one validated map | #403, #417 |
| #419 | Python SDK: Redis and Postgres backends for the settlement cache, in-flight locks and channel state | #403, #417 |
| #421 | Python SDK: OpenTelemetry traces and metrics for gate and client with the same names as the TS packages | #367, #403, #417 |
| #422 | Python SDK: paying HTTP client for httpx (sync and async) that handles 402, policy, budgets and receipts | #403, #406, #410, #412 |

### Rust

| Issue | Title | Waits for |
|---|---|---|
| #441 | Rust SDK: MPP charge settler: pay per request with a Soroban SAC transfer credential | #430, #437, #439 |
| #445 | Rust SDK: route table: many paid routes, methods and prices in one validated map | #430, #444 |
| #446 | Rust SDK: Redis and Postgres backends for the settlement cache, in-flight locks and channel state | #430, #444 |
| #448 | Rust SDK: OpenTelemetry traces and metrics for gate and client with the same names as the TS packages | #367, #430, #444 |
| #449 | Rust SDK: paying HTTP client as reqwest middleware that handles 402, policy, budgets and receipts | #430, #433, #437, #439 |
| #452 | Rust SDK: WebAssembly build of receipt and log verification for browsers and edge runtimes, with a differential test against TypeScript | #430, #434 |
| #453 | Rust SDK: single-binary CLI to verify receipts and logs, decode 402 headers and check policies offline | #430, #434, #436 |

### Go

| Issue | Title | Waits for |
|---|---|---|
| #467 | Go SDK: MPP charge settler: pay per request with a Soroban SAC transfer credential | #456, #463, #465 |
| #471 | Go SDK: route table: many paid routes, methods and prices in one validated map | #456, #470 |
| #472 | Go SDK: Redis and Postgres backends for the settlement cache, in-flight locks and channel state | #456, #470 |
| #474 | Go SDK: OpenTelemetry traces and metrics for gate and client with the same names as the TS packages | #367, #456, #470 |
| #475 | Go SDK: paying http.RoundTripper that handles 402, policy, budgets and receipts | #456, #459, #463, #465 |

## Phase 7: Framework adapters, channels and agent integrations

### Python

| Issue | Title | Waits for |
|---|---|---|
| #415 | Python SDK: MPP channel client: open channels, sign cumulative commitments and close | #403, #414 |
| #423 | Python SDK: ASGI middleware for Starlette and FastAPI, with a FastAPI dependency for per-route prices | #403, #417, #418 |
| #424 | Python SDK: Flask and generic WSGI adapter | #403, #417, #418 |
| #425 | Python SDK: Django middleware and view decorator, sync and async views | #403, #417, #418 |
| #426 | Python SDK: paid MCP tools: charge for tools on a Python MCP server and pay for them from a Python MCP client | #403, #417, #422 |
| #427 | Python SDK: integrations for LangChain, LlamaIndex and the OpenAI Agents SDK so agents pay for tools and HTTP calls within budget | #403, #422 |

### Rust

| Issue | Title | Waits for |
|---|---|---|
| #442 | Rust SDK: MPP channel client: open channels, sign cumulative commitments and close | #430, #441 |
| #450 | Rust SDK: tower layer and axum integration | #430, #444, #445 |
| #451 | Rust SDK: actix-web middleware | #430, #444, #445 |

### Go

| Issue | Title | Waits for |
|---|---|---|
| #468 | Go SDK: MPP channel client: open channels, sign cumulative commitments and close | #456, #467 |
| #476 | Go SDK: net/http middleware and chi integration | #456, #470, #471 |
| #479 | Go SDK: paid MCP tools on Go MCP servers and automatic payment from Go MCP clients | #456, #470, #475 |

## Phase 8: Releases and the last integrations

### Python

| Issue | Title | Waits for |
|---|---|---|
| #429 | Python SDK: docs, examples and PyPI release with trusted publishing and provenance | #403, #422, #423 |

### Rust

| Issue | Title | Waits for |
|---|---|---|
| #455 | Rust SDK: docs, examples and crates.io release with trusted publishing | #430, #449, #450 |

### Go

| Issue | Title | Waits for |
|---|---|---|
| #477 | Go SDK: Gin and Echo middleware | #456, #476 |
| #478 | Go SDK: tollway-gateway: a reverse proxy that charges for any upstream HTTP API, in any language, with config-file routes | #456, #472, #476 |
| #481 | Go SDK: docs, examples and module release tags with pkg.go.dev docs | #456, #475, #476 |

## Ordering notes

- **Soft orderings among the TypeScript follow-ups.** The channel demos (#370, #371) and counterparty demotion (#362) build on the mpp-channel client settler (#363). The service Docker stack (#369) and the OpenAPI document (#397) build on the finished receipts API and its PostgreSQL store (#368).
- **Telemetry names.** Each SDK's OpenTelemetry issue waits for #367, which settles the span and metric names, so every language reports the same names.
- **Budget reservations.** #357 decides how reservations treat ambiguous failures and expiry. The SDK reservation issues (#410, #437, #463) mirror today's TypeScript behaviour and link #357, so they do not wait for it, but if #357 merges first, follow it.
- **CI for the new SDKs.** #400 wires every language into preflight and CI, and #401 extends the security gate to the new package managers. The scaffolds can start before them (each scaffold adds a minimal hook for its own language), but merge #400 and #401 early so later SDK pull requests get the full gates.
- **Tooling moves.** #496 (Vitest 5) and #497 (TypeScript 7) touch the whole TypeScript workspace. They block nothing, but they conflict with many open pull requests, so schedule them when few TypeScript pull requests are in review.

Keep this page current: when an issue is added or its dependencies change, update its row and phase in the same pull request.
