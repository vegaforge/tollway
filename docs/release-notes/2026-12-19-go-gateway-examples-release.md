# Go SDK: tollway-gateway skeleton, examples and release process

- Adds `sdks/go/cmd/tollway-gateway`: strict JSON config (unknown fields rejected), route matching, 402 for unpaid requests, receipt header forwarded upstream, `/healthz` and `/readyz`, timeouts and a body size limit, graceful shutdown.
- Payment verification is not implemented. The default verifier refuses every request, so paid routes return 402 until a facilitator-backed verifier lands (depends on #476 and #472).
- Config is JSON only. YAML is not supported yet. Signer keys are read from the environment variable named in `signerKeyEnv`.
- Adds a container image recipe (`cmd/tollway-gateway/Dockerfile`, non-root, base images pinned by digest) and a compose example with a sample upstream under `sdks/go/examples/gateway/`. The digests were read from the registries and the image was not built.
- Adds `FuzzParseConfig` for the gateway config parser.
- Not included: Redis settlement cache, end-to-end test with the TS client.
- Adds testable `Example*` functions for `ParseAmount` and `Base64URLToBytes`.
- Not included: tagged-release workflow and `gorelease`/`apidiff` CI checks. Those need maintainer approval.
