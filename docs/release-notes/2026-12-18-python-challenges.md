---
date: 2026-12-18
feature: Python SDK 402 challenges, offer checks and model selection
scope: feat
packages: []
scenario-impact: none
---

# Python SDK 402 challenges, offer checks and model selection

The Python SDK reads a 402 into one offer (#411): x402 V2 from `PAYMENT-REQUIRED` with the standard base64 alphabet only, and MPP `Payment` challenges parsed the way `mppx` does, with other `WWW-Authenticate` schemes ignored. A 402 that asks for different terms over each format is refused. Offer checks use the same rejection codes as TypeScript, with `offer-network-mismatch` for the wrong network. Model selection honours the service's order and the client's allowed models, and raises `no-viable-model` when nothing fits. `TOLLWAY-QUOTE` tokens are shape-checked and raise `invalid-quote`. One difference: a classic or native asset offered next to an MPP charge cannot be compared by contract here, so it is refused.
