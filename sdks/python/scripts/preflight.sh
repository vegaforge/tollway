#!/usr/bin/env bash
# The Python SDK's five gates. The root preflight calls this script.
set -euo pipefail

cd "$(dirname "$0")/.."
export UV_FROZEN=1

SKIP_BUILD="false"
for arg in "$@"; do
  case "$arg" in
    --fast) SKIP_BUILD="true" ;;
    *)
      echo "Unknown Python preflight argument: $arg" >&2
      exit 2
      ;;
  esac
done

uv run ruff format --check
uv run ruff check
uv run mypy --strict
HYPOTHESIS_PROFILE="${HYPOTHESIS_PROFILE:-ci}" uv run pytest --hypothesis-seed=20261218

if [ "$SKIP_BUILD" = "true" ]; then
  echo "[python] Build skipped (--fast)."
else
  uv build
fi
