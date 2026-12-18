---
date: 2026-12-17
feature: Standalone mock x402 facilitator container
scope: feat
packages: []
scenario-impact: none
---

# Standalone mock x402 facilitator container

SDK tests in every language can now run against a real HTTP facilitator without testnet access (#398). `tools/mock-facilitator/` serves the x402 V2 `/verify`, `/settle` and `/supported` shapes, derives the same payer, nonce and transaction values as the in-process TS fake, and exposes a per-request fault header plus a control endpoint for verify rejection, settle failure, settle timeout, invalid settle bodies and unsupported networks. Every call is recorded at `GET /_calls`.

The service binds `127.0.0.1` by default and refuses to start on mainnet. Its Dockerfile uses a digest-pinned Node base and a non-root user, and CI builds the image when its inputs change. It holds no keys and checks shape only, never signatures.
