---
date: 2026-12-19
feature: Publish JSON Schemas for Tollway wire types
scope: feat
packages: [@vegaforge/tollway-core, @vegaforge/tollway-server]
scenario-impact: none
---

# Wire JSON Schemas

`packages/core/schema/` now holds generated JSON Schema 2020-12 documents for payment offers, receipt v1 and v2 bodies, signed receipts, receipt key sets and discovery catalogue pages. Each document is produced from the zod schema Tollway uses with `z.toJSONSchema`, has a stable `$id`, and is checked against the generated file in CI. Strict objects stay strict and the receipt version union is emitted as `oneOf`.
