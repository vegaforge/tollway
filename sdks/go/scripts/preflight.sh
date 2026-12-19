#!/usr/bin/env bash
# The Go SDK's gates. The root preflight calls this script.
set -euo pipefail

cd "$(dirname "$0")/.."

SKIP_BUILD="false"
for arg in "$@"; do
  case "$arg" in
    --fast) SKIP_BUILD="true" ;;
    *)
      echo "Unknown Go preflight argument: $arg" >&2
      exit 2
      ;;
  esac
done

if ! command -v go >/dev/null 2>&1; then
  echo "go not found on PATH; install Go (see mise.toml)" >&2
  exit 1
fi

fmt_out="$(gofmt -l .)"
if [ -n "$fmt_out" ]; then
  echo "gofmt found unformatted files:" >&2
  echo "$fmt_out" >&2
  exit 1
fi

go vet ./...
go test -race ./...

if command -v golangci-lint >/dev/null 2>&1; then
  golangci-lint run
else
  echo "[go] golangci-lint not found; skipping (CI installs it)"
fi

if command -v govulncheck >/dev/null 2>&1; then
  govulncheck ./...
else
  echo "[go] govulncheck not found; skipping (CI installs it)"
fi

if [ "$SKIP_BUILD" = "true" ]; then
  echo "[go] Build skipped (--fast)."
else
  go build ./...
fi
