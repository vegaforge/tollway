---
date: 2026-12-17
feature: Cross-SDK interop matrix
scope: feat
packages: ["@vegaforge/tollway-client"]
scenario-impact: none
---

# Cross-SDK interop matrix

CI now runs each SDK's client against each SDK's gate and checks that both sides hold the same receipt (#399). Only the TypeScript SDK exists today, so the matrix has one pair. The next SDKs join by adding one line to `tests/interop/languages.txt`.

The command each SDK implements is described in `spec/interop.md`. Run the matrix with `scripts/interop/run-matrix.sh`.

## Fixed: paid requests to routes that bind the body

The matrix found this on its first run. On a route with `bindBody`, `createPaidFetch` paid and then rejected the receipt, because the receipt names `<url>#body-sha256=<digest>` and the client expected the plain URL. The agent lost the payment and got an error. The client now expects the bound resource. It also refuses, before paying, a 402 made out for a different body.

This relies on the x402 challenge naming the bound resource. A 402 that offers MPP only does not name it, so such a route still fails.
