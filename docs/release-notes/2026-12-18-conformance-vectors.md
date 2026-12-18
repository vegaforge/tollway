---
date: 2026-12-18
feature: Cross-language wire conformance vectors
scope: chore
packages: ["@vegaforge/tollway-core"]
scenario-impact: none
---

# Conformance vectors

Generated cross-language wire conformance vectors were added under
`spec/vectors/` for x402 and Tollway headers, offer hashing, and receipt v1/v2
verification. `scripts/spec/generate-vectors.ts` regenerates them from the
built TypeScript packages, and CI fails when the checked-in JSON drifts from
the code. The existing RFC 8785 and Ed25519/ES256 vectors were moved into the
same index without changing their contents, with a redirect note at the old
location. No runtime payment behaviour changed.
