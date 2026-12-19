---
date: 2026-12-19
feature: Publish hash-chained receipt log and checkpoint conformance vectors
scope: docs
packages: [@vegaforge/tollway-core]
scenario-impact: none
---

# Receipt log conformance vectors

Other-language verifiers can now prove they detect the same receipt-log tampering as the TypeScript implementation. `spec/vectors/receipt-log-ts.json` covers empty, single-entry and multi-entry logs, valid checkpoints, modified entries, removed middle entries, swapped entries, forged checkpoint signatures, checkpoints longer than the log, and tail truncation with and without a later checkpoint. Invalid cases record the first failing sequence number and the TypeScript failure kind.

A generator writes the file from the real `createReceiptLog`, and the drift gate checks it on every build.
