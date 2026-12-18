---
date: 2026-12-18
feature: Python SDK agent framework integrations, Hypothesis differential test suite, mutmut mutation baseline, docs, examples, and PyPI OIDC release workflow
scope: feat
packages: []
scenario-impact: none
---

# Python SDK agent integrations, differential testing, docs, and PyPI release

Completes three milestones for `vegaforge-tollway` (#427, #428, #429):

- **Agent framework integrations (#427):** Adds optional extras (`[langchain]`, `[llamaindex]`, `[openai-agents]`) under `tollway.integrations` without importing any framework from core `import tollway`. Each framework gets a budget-enforced `paid_fetch` tool that reports cost and receipt id (never raw signatures) and refuses cleanly with the policy rule/reason when blocked, plus a callback or run hook exposing spend so far to framework tracing (`TollwaySpendCallbackHandler`, `TollwayLlamaIndexCallbackHandler`, `TollwayRunHooks`). Includes offline fake-model tests against a local ASGI Paywall and mock facilitator plus one runnable example per framework.
- **Receipt verification, policy engine, and Hypothesis differential tests (#428):** Adds `tollway.receipt` (Ed25519, ES256 low-S, key sets, and hash-chained receipt log verification) and `tollway.policy` (`PolicyEngine` with IANA calendar periods, rolling windows, rate limits, EWMA adaptive anomaly detection, quarantine, and reservations), passing all `spec/vectors/receipts.json` and `spec/vectors/policy.json` conformance vectors. Adds schema-valid and invalid Hypothesis strategies (`tests/strategies.py`), a zero-dependency Node JSON-lines TypeScript oracle (`scripts/spec/ts-oracle.mjs`), differential tests (`tests/test_differential.py`) printing ready-to-add vector snippets on failure, bounded fixed-seed CI execution plus a nightly workflow (`.github/workflows/python-differential-nightly.yml`), and `mutmut` mutation testing recorded in `docs/mutation-testing.md`.
- **Docs, examples, API reference, and PyPI release (#429):** Expands `apps/web/src/content/docs/sdks/python.mdx` to cover install, agent payments, FastAPI/Flask/Django charging, policies, receipts, and receipt log verification (all Python blocks executed by `tests/test_docs_snippets.py`), generates `apps/web/src/content/docs/sdks/python-api.mdx` from docstrings (`scripts/generate_api_docs.py` with CI drift check), adds offline runnable examples under `sdks/python/examples/` verified by `tests/test_examples.py`, adds `sdks/python/CHANGELOG.md`, updates `docs/adr/ADR-2026-12-17-python-sdk.md` (status kept `Proposed, awaiting maintainer approval`), and adds `.github/workflows/release-python.yml` publishing to PyPI via OIDC trusted publishing and GitHub build provenance attestations on tag `sdks/python/vX.Y.Z`.
