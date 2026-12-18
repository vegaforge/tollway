#!/usr/bin/env bash
#
# Runs the gates owned by each SDK. Every SDK supplies its own
# scripts/preflight.sh, so this dispatcher knows nothing about toolchains.
#
# Usage:
#   scripts/sdk-preflight.sh <repo-root> [--fast] [--language python|rust|go|jvm|dotnet]

set -euo pipefail

ROOT="${1:?repo root required}"
shift
SKIP_BUILD="false"
LANGUAGE=""
LANGS=(python rust go jvm dotnet)

while [ $# -gt 0 ]; do
  case "$1" in
    --fast)
      SKIP_BUILD="true"
      shift
      ;;
    --language)
      shift
      LANGUAGE="${1:-}"
      if [ -z "$LANGUAGE" ]; then
        echo "--language needs a value" >&2
        exit 2
      fi
      shift
      ;;
    *)
      echo "Unknown SDK preflight argument: $1" >&2
      exit 2
      ;;
  esac
done

if [ -n "$LANGUAGE" ]; then
  case " ${LANGS[*]} " in
    *" $LANGUAGE "*) ;;
    *)
      echo "Unknown SDK language: $LANGUAGE" >&2
      exit 2
      ;;
  esac
  LANGS=("$LANGUAGE")
fi

for language in "${LANGS[@]}"; do
  sdk="$ROOT/sdks/$language"
  [ -d "$sdk" ] || continue
  script="$sdk/scripts/preflight.sh"
  if [ ! -x "$script" ]; then
    echo "[$language] SDK directory present without scripts/preflight.sh; skipping until it is scaffolded"
    continue
  fi
  echo "[$language] SDK preflight"
  if [ "$SKIP_BUILD" = "true" ]; then
    (cd "$sdk" && ./scripts/preflight.sh --fast)
  else
    (cd "$sdk" && ./scripts/preflight.sh)
  fi
done
