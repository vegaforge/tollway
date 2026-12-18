# ADR: Python SDK module layout and public API shape

- **Status:** Proposed, awaiting maintainer approval
- **Date:** 2026-12-17
- **Issue:** #403
- **Scope:** Adds `sdks/python/` only. It does not change any `packages/*` or `apps/*` source.

## Context

Tollway is TypeScript today: `packages/core` holds types, receipts, policy and
the router; `packages/server` holds the gate. The wave of SDK issues adds
Python, Rust, Go, JVM and .NET clients and gates. `sdks/python/` already holds
`policy_loader.py` and its test without a manifest, so a later issue cannot run
its gates (`sdks/python/src/tollway/policy_loader.py:1`,
`sdks/python/tests/test_policy_loader.py:1`).

`scripts/preflight.sh` currently runs pnpm gates only (#400 adds SDK dispatch).
Conformance vectors are shared data under `spec/vectors/`; only
`docs/receipt-vectors/canonical-and-ed25519.json` exists so far. Every SDK must
read those files from the repository rather than copy them.

## Decision

1. Use a `src/` layout: `src/tollway/` is the import package, and the published
   distribution is `vegaforge-tollway`. Build with the `hatchling` backend
   declared in `pyproject.toml`; no `setup.py`, no install-time hooks.
2. Package layout: `tollway/__init__.py` re-exports the public API; planned
   modules are `errors.py`, `types.py`, `canonical.py`, `headers.py`,
   `receipt/`, `policy/`, `client/`, `server/`. `py.typed` ships in the wheel.
   Modules are `snake_case`, classes `PascalCase`, functions and constants
   `snake_case`; public names are re-exported from `tollway`.
3. Errors are one `TollwayError` with a `code` typed as a `Literal` matching
   `packages/core/src/errors.ts`. Expected gate rejections are returned as
   typed outcomes; transport and invariant failures raise `TollwayError` with
   a specific code. No bare `Exception` crosses the public boundary.
4. The API is async first: `async def` for anything that performs I/O. Pure
   codecs (canonical JSON, offer hash, header encode/decode) are synchronous.
   Sync wrappers for `httpx` are a later, explicit addition, not a second
   implementation.
5. Tests load vectors through `tests/vectors.py`, which resolves the repository
   root relative to its own file and reads `spec/vectors/<name>.json` at test
   time. Vector JSON with duplicate object keys is rejected. Vectors are never
   copied into the SDK.
6. Support Python 3.11, the oldest version still receiving security fixes when
   this ADR was written, through Python 3.14, the newest stable release. CI
   checks both ends. `requires-python = ">=3.11"`.
7. Dependencies are minimal and justified: `jsonschema` validates policy files
   against the published JSON Schema, and `cryptography` provides audited
   Ed25519 and ECDSA P-256 (ES256) receipt signing and verification. Optional
   extras (`[http]`, `[telemetry]`, `[flask]`, `[django]`, `[langchain]`,
   `[llamaindex]`, `[openai-agents]`) are never imported by `import tollway`.
   `ruff`, `mypy`, `types-jsonschema`, `pytest`, `hypothesis`, and `mutmut`
   are dev-only. `hatchling` is a build backend only. Exact versions are
   pinned in the committed `uv.lock`; no dependency runs an install script.
8. Versioning, changelog, and PyPI release policy (#429):
   - `vegaforge-tollway` follows Semantic Versioning 2.0.0. During `0.x`,
     breaking changes bump minor; once `1.0.0` ships, breaking changes require
     a major bump and an ADR.
   - `sdks/python/pyproject.toml` (`project.version`) and
     `tollway.__version__` stay in lockstep, and every release carries a dated
     section `## [X.Y.Z]` in `sdks/python/CHANGELOG.md` (Keep a Changelog).
   - Releases are triggered by pushing a Git tag `sdks/python/vX.Y.Z` after
     promotion to `main`. `.github/workflows/release-python.yml` verifies the
     tag matches `pyproject.toml`, `__version__`, and `CHANGELOG.md`, runs the
     Python SDK preflight, builds wheel and sdist distributions with `uv build`,
     attaches GitHub build provenance attestations (`actions/attest-build-provenance`),
     and publishes to PyPI via OIDC trusted publishing (`pypa/gh-action-pypi-publish`)
     with no stored API token.

```mermaid
flowchart TD
    spec[spec/vectors/*.json] -->|read at test time| helper[tests/vectors.py]
    helper --> tests[tests/test_*.py]
    tests --> gates[ruff, mypy --strict, pytest]
    src[src/tollway/*.py] --> wheel[vegaforge-tollway wheel + py.typed]
    gates --> preflight[sdks/python/scripts/preflight.sh]
    preflight --> root[scripts/preflight.sh]
```

## Consequences

- The SDK is importable and gated before any feature lands, so later issues
  build on a fixed layout.
- Changing the public module path or an error code is a breaking change and
  needs a new ADR.
- Python 3.11 syntax limits annotations to forms valid there; `from __future__
  import annotations` is used throughout.
- `jsonschema` is the only runtime dependency; a validation library such as
  Pydantic can be added later with its own justification.

## Alternatives considered

- Flat `tollway/` package at the SDK root: risks importing the wrong `tollway`
  from the repository root and cannot cleanly exclude tests from the wheel.
- `setup.py` or Poetry: adds a second build path; the repository already
  standardises on declared manifests and lockfiles.
- Sync-first API: would need a separate async implementation for server gates,
  where every payment call is already async in TypeScript.
- Copying vectors into the SDK: the copies drift from the source of truth.

## Verification

- `uv run ruff format --check`, `uv run ruff check`, `uv run mypy --strict`,
  `uv run pytest` and `uv build` pass through
  `sdks/python/scripts/preflight.sh`.
- A test imports `tollway` and checks the package version.
- A test resolves the repository root and reads a JSON vector through
  `tests/vectors.py`; a malformed vector with duplicate keys is rejected.
- `./scripts/preflight.sh` calls the Python script and `scripts/tests/` covers
  the dispatcher with a dry run.
