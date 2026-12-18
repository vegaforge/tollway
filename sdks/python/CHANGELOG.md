# Changelog

All notable changes to `vegaforge-tollway` (the Tollway Python SDK) are
documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this package adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
Releases are tagged as `sdks/python/vX.Y.Z` and published to PyPI via GitHub
OIDC trusted publishing with build provenance attestations.

## [Unreleased]

## [0.1.0] - 2026-12-18

### Added

- Core types, RFC 8785 canonical JSON, offer hashing, and x402/MPP header codecs.
- Policy schema loader (`tollway.policy_loader`) and full policy engine (`tollway.policy`)
  with IANA calendar budgets, rolling windows, rate limits, anomaly stops, quarantine,
  and concurrency-safe reservations passing `spec/vectors/policy.json`.
- Receipt building, signing, and strict verification (`tollway.receipt`) for v1/v2
  receipts with Ed25519, ES256 (low-S), key sets, and hash-chained receipt log
  verification.
- Persistent `SqliteReceiptStore` and `MemoryReceiptStore` with cursor pagination.
- Paying `httpx` client transport (`tollway.client`) and framework-agnostic paywall
  gate (`tollway.gate`) with ASGI/FastAPI, WSGI/Flask, and Django adapters.
- Optional agent framework integrations (`[langchain]`, `[llamaindex]`,
  `[openai-agents]`) with budget-enforced paid HTTP tools and spend-tracking
  callbacks/hooks (`tollway.integrations`).
- Hypothesis property and differential test suite against `@vegaforge/tollway-core`
  via `scripts/spec/ts-oracle.mjs`, plus `mutmut` mutation testing configuration.
- Runnable offline examples under `sdks/python/examples/`, generated API reference
  in `apps/web/src/content/docs/sdks/python-api.mdx`, and OIDC PyPI release workflow.
