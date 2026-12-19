---
date: 2026-12-19
feature: Rust SDK reads 402 challenges (x402 V2 and MPP), checks the offer and picks a settlement model
scope: feat
packages: []
scenario-impact: none
---

# Rust SDK challenge handling

`sdks/rust` gains a `challenge` module (#438). It takes the status and headers of one 402 response, builds the offer the way `packages/client/src/challenge.ts` does, runs the offer checks from `offer-checks.ts`, and picks the settlement model with the router's preference order. Nothing sends an HTTP request, and the module has no HTTP dependency.

Not included yet: `TOLLWAY-QUOTE` handling, body-bound offers, the offer hash from `spec/vectors/offers.json`, and the path-and-query resource rule from `receipt-binding.ts`. The resource is compared exactly, without its fragment, which is stricter than TypeScript.

The crate's CI gates have not been run on this change.
