---
date: 2026-12-18
feature: Python SDK receipt store on SQLite
scope: feat
packages: []
scenario-impact: none
---

# Python SDK receipt store on SQLite

The Python SDK keeps a receipt store with memory and SQLite backends (#413). Receipts are checked structurally and by an optional verifier before they are stored, a second receipt under the same id with different content raises `receipt-conflict`, and queries by time, payee, asset, model and resource page by a keyset cursor, with `invalid-cursor` for anything the store did not produce. Spend history is read back from the store so a restarted agent knows what it spent, and the SQLite file is created owner-only. The file layout matches the TypeScript store; migrations are versioned and tested from an empty database and from version 1. The signature verifier is a hook until the Python receipt verifier lands (#509).
