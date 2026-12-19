# Tollway Go SDK

Go SDK for Tollway. This module provides the Go implementation of the Tollway
wire contract under `github.com/vegaforge/tollway/sdks/go`.

Status: scaffolded (issue #456). Feature APIs land in follow-up issues against
the shared conformance vectors in `spec/vectors/`.

## Layout

- `tollway/` — SDK package (core types, codecs, policy, client/server surfaces as they land).
- `scripts/preflight.sh` — local/CI gates for this SDK.
- `go.mod` / `go.sum` — module definition and pinned dependencies.

The public API shape is defined by
[`docs/adr/ADR-2026-12-19-go-sdk.md`](../../docs/adr/ADR-2026-12-19-go-sdk.md).

## Development

Toolchain is pinned at the repository root in `mise.toml` (Go 1.23.5).

```sh
./scripts/preflight.sh          # gofmt, go vet, golangci-lint, go test -race, govulncheck
./scripts/preflight.sh --fast   # same gates (no build step for this SDK)
```

From the repository root, `./scripts/preflight.sh` dispatches this SDK through
`scripts/sdk-preflight.sh`.

## License

Apache-2.0. See [LICENSE](../../LICENSE).
