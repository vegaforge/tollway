---
date: 2026-12-17
feature: Preflight and CI gates for language SDKs
scope: chore
packages: []
scenario-impact: none
---

# Preflight and CI gates for language SDKs

`./scripts/preflight.sh` now dispatches to `sdks/<language>/scripts/preflight.sh` for every SDK directory that has one, and `--fast` skips SDK builds as well as TypeScript builds. A new `scripts/sdk-preflight.sh` owns the dispatch, with a dry-run test in `scripts/tests/` that checks language selection and argument forwarding without installing a toolchain.

All toolchains are pinned in `mise.toml`, with Rust also pinned in `rust-toolchain.toml`. CI runs one job per SDK, only when that SDK or `spec/` changes, with caches keyed on each lockfile. The `quality` check still reports one result. An SDK directory without its own preflight script is reported and skipped until its scaffold lands. CONTRIBUTING now explains how to install the toolchains.
