---
date: 2026-12-17
feature: Python SDK scaffold and API-shape ADR
scope: feat
packages: []
scenario-impact: none
---

# Python SDK scaffold and API-shape ADR

A gated Python SDK now lives in `sdks/python/` with the distribution name
`vegaforge-tollway`. It has a committed `uv.lock`, a `src/` layout with
`py.typed`, ruff, mypy strict, pytest and a wheel build, all run by
`sdks/python/scripts/preflight.sh` and by the root preflight (#403). A test
helper loads shared vectors from `spec/vectors/` at test time.

Two ADRs (`ADR-2026-12-17-python-sdk` and its companion) fix the module layout,
naming, error type design, async-first API shape, vector loading, supported
Python versions and dependency policy before any feature work lands. The ADRs
remain Proposed until the maintainer approves them.
