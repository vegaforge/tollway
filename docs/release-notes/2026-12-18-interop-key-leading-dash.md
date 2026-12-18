---
date: 2026-12-18
feature: Stop the interop matrix failing when a receipt key starts with a dash
scope: fix
packages: []
scenario-impact: none
---

# Interop matrix: keys that start with a dash

The interop matrix generates a new receipt key for every run and passes its base64url public key to the client as `--public-key <key>`. About one key in 64 starts with `-`, and `parseArgs` then refuses the value as an ambiguous option, so the matrix, and with it the `tests` job of an unrelated pull request, failed at random. The runner now passes `--key-id=<id>` and `--public-key=<key>`, and `spec/interop.md` says a client must accept that form.
