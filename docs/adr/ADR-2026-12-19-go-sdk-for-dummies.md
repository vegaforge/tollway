# ADR: Go SDK module layout and public API shape (for dummies)

- **Status:** Proposed, awaiting maintainer approval
- **Date:** 2026-12-19
- **Issues:** #456

## What this means

We are adding a Go version of the Tollway SDK. This first step does not add
payment features yet. It sets the rules so every next Go PR builds in the same
place, with the same names, errors, and tests.

## The rules in plain language

- **One Go module** lives at `sdks/go/`. Code is in the `tollway` package.
- **Names follow Go style** (`PascalCase` exports). JSON field names match the
  Tollway spec.
- **Errors** are `TollwayError` values with a stable `Code` string (from
  `spec/errors.json`) so callers can check the code, not the message.
- **Normal functions are sync.** Functions that do network/IO take
  `context.Context` as the first argument.
- **Tests use the real spec vectors** from `spec/vectors/` in this repo; we do
  not copy those JSON files into the Go SDK.
- **Go version** is pinned by the repo toolchain (Go 1.23.5). No cgo, no
  download-at-build tools, no install scripts.
- **Checks:** `gofmt`, `go vet`, `go test -race`, `golangci-lint`,
  `govulncheck` (wired by `sdks/go/scripts/preflight.sh`).

## Why

It prevents later Go issues from disagreeing about layout, errors, or test data.

## What to verify

Run `cd sdks/go && ./scripts/preflight.sh`. It should pass.
