---
date: 2026-12-18
feature: Language-neutral wire specification for Tollway SDKs
scope: docs
packages: []
scenario-impact: none
---

# Language-neutral wire specification

Documented the Tollway wire contract in `spec/` so non-TypeScript SDKs can implement compatible server/client behavior without reverse-engineering the code. The spec now covers HTTP transport (x402/MPP headers and encoding), offer selection and `offerHash`, receipt v1/v2 signing/verification rules, gate settlement/binding/idempotency behavior, and the client payer flow.

Ambiguities and drift points are recorded as open questions (including offer-hash field naming drift and the remaining cross-SDK error catalog tracked by #395) instead of guessing.

Closes #391
