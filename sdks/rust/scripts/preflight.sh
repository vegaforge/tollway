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
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked

if [ "$SKIP_BUILD" = "true" ]; then
  echo "[rust] Build skipped (--fast)."
else
  cargo build --locked --release
fi
