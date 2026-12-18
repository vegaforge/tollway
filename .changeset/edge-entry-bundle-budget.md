---
"@vegaforge/tollway-server": minor
"@vegaforge/tollway-adapter-hono": patch
"@vegaforge/tollway-adapter-next": patch
---

Split the gate into a full entry and a light `@vegaforge/tollway-server/edge` entry (#355). The edge entry leaves out local Stellar pre-validation and the offer-receipt extension, so the minimal Worker bundle drops from 285,175 to 166,296 bytes gzipped. The Hono and Next adapters now import their runtime helpers from the edge entry. The main entry keeps both features, and `edge` is documented in the supported runtimes page.
