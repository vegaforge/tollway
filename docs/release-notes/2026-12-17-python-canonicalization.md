---
date: 2026-12-17
feature: Python SDK canonical JSON, offer hashing and header codecs
scope: feat
packages: []
scenario-impact: none
---

# Python SDK canonical JSON, offer hashing and header codecs

The Python SDK now exposes RFC 8785 canonicalization, `hash_offer` and the
x402 and Tollway header codecs (#405). Canonicalization rejects non-finite
numbers, non-string keys and lone surrogates instead of producing bytes a
different SDK would not reproduce. Offer hashing uses the same field projection
as the TypeScript SDK, and header decoding rejects the wrong base64 alphabet.

Shared vectors under `spec/vectors/` drive the tests: the existing canonical
and Ed25519 vector at its old location, plus generated offer, header and IEEE
754 number vectors. The SDK reads them at test time and never copies them.
`sdks/python/scripts/preflight.sh` runs all of these gates.
