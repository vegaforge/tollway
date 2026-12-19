#!/usr/bin/env bash
# The Rust SDK's gates. The root preflight calls this script.
set -euo pipefail

cd "$(dirname "$0")/.."

SKIP_BUILD="false"
for arg in "$@"; do
  case "$arg" in
    --fast) SKIP_BUILD="true" ;;
    *)
      echo "Unknown Rust preflight argument: $arg" >&2
      exit 2
      ;;
  esac
done

# --locked: the committed Cargo.lock decides every version, so a dependency
# cannot change under a green run.
cargo fmt --all --check
cargo clippy --workspace --locked --all-targets -- -D warnings
cargo test --workspace --locked
# The optional features (tower, client, actix, cli-http) hold real code. A run
# on the default features alone would never compile them.
cargo clippy --workspace --locked --all-targets --all-features -- -D warnings
cargo test --workspace --locked --all-features
cargo deny check

# Docs/examples sanity (no network): ensure examples compile in check mode.
cargo check --workspace --locked --all-targets --all-features

if [ "$SKIP_BUILD" = "true" ]; then
  echo "[rust] Build skipped (--fast)."
else
  cargo build --workspace --locked --release
fi
