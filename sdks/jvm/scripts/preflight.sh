#!/usr/bin/env bash
# The JVM SDK's gates. The root preflight calls this script through
# scripts/sdk-preflight.sh.
set -euo pipefail

cd "$(dirname "$0")/.."

SKIP_BUILD="false"
for arg in "$@"; do
  case "$arg" in
    --fast) SKIP_BUILD="true" ;;
    *)
      echo "Unknown JVM preflight argument: $arg" >&2
      exit 2
      ;;
  esac
done

# Strict dependency locks and gradle/verification-metadata.xml decide every
# artifact and its SHA-256, so a dependency cannot change under a green run.
# check = spotlessCheck (ktlint, palantir-java-format) + detekt + tests, with
# Kotlin and javac warnings as errors.
./gradlew --no-daemon check

if [ "$SKIP_BUILD" = "true" ]; then
  echo "[jvm] Build skipped (--fast)."
else
  ./gradlew --no-daemon assemble
fi
