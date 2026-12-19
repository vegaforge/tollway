---
date: 2026-12-19
feature: Generate the shared error catalog from TypeScript
scope: packages
packages: [@vegaforge/tollway-core, @vegaforge/tollway-server]
scenario-impact: none
---

# Error catalog

`spec/errors.json` now lists every Tollway error code with its HTTP status (or `null`), retry guidance, owning package and meaning. `spec/errors.schema.json` validates the catalog, and `docs/gate-errors.md` is generated from the same TypeScript definitions. A drift test fails CI when a code changes without regenerating the artifacts.
