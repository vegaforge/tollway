#!/usr/bin/env bash
# Cross-SDK interop matrix: every client in tests/interop/languages.txt pays
# every gate through a mock facilitator, and both sides must hold the same
# receipt. The contract each SDK implements is spec/interop.md.
#
# Usage: scripts/interop/run-matrix.sh
# Build the workspace packages first (see the "Interop matrix" CI step).

set -euo pipefail

cd "$(dirname "$0")/../../tests/interop"
work=$(mktemp -d)
pids=()

stop() {
  # ${pids[@]+...} keeps bash 3.2 (macOS) happy when the array is empty.
  for pid in ${pids[@]+"${pids[@]}"}; do kill "$pid" 2>/dev/null || true; done
  for pid in ${pids[@]+"${pids[@]}"}; do wait "$pid" 2>/dev/null || true; done
  pids=()
}
trap 'stop; rm -rf "$work"' EXIT

# Waits for a background command to print its first line, or fails.
wait_for_line() { # <file> <pid> <name>
  for _ in $(seq 1 150); do
    [ "$(wc -l < "$1")" -ge 1 ] && return 0
    kill -0 "$2" 2>/dev/null || { echo "the $3 exited before it was ready" >&2; return 1; }
    sleep 0.2
  done
  echo "timed out waiting for the $3" >&2
  return 1
}

field() { node -e 'console.log(JSON.parse(require("fs").readFileSync(0, "utf8").split("\n")[0])[process.argv[1]])' "$2" < "$1"; }

run_cell() { # <gate name> <gate command> <client name> <client command>
  local dir="$work/$3-pays-$1"
  mkdir -p "$dir"
  # The commands come from languages.txt and are split on spaces on purpose.
  # shellcheck disable=SC2206
  local gate=($2) client=($4)

  node --import tsx src/facilitator.ts > "$dir/facilitator" &
  pids+=("$!")
  wait_for_line "$dir/facilitator" "$!" "facilitator" || return 1
  local facilitator
  facilitator=$(field "$dir/facilitator" url)

  "${gate[@]}" serve --facilitator "$facilitator" > "$dir/gate" &
  pids+=("$!")
  wait_for_line "$dir/gate" "$!" "$1 gate" || return 1
  local url key_id public_key
  url=$(field "$dir/gate" url)
  key_id=$(field "$dir/gate" keyId)
  public_key=$(field "$dir/gate" publicKey)

  # --name=value, not --name value: a base64url key starts with "-" one time in
  # 64, and an argument parser reads "--public-key -abc" as two flags.
  local keys=("--key-id=$key_id" "--public-key=$public_key")
  "${client[@]}" pay --url "$url/quote" "${keys[@]}" >> "$dir/client" || return 1
  "${client[@]}" pay --url "$url/infer" --method POST --body "prompt a" "${keys[@]}" >> "$dir/client" || return 1
  "${client[@]}" pay --url "$url/infer" --method POST --body "prompt b" "${keys[@]}" >> "$dir/client" || return 1

  node --import tsx src/check.ts "$dir/gate" "$dir/client" "$facilitator"
}

languages=$(grep -vE '^[[:space:]]*(#|$)' languages.txt)
failed=0
while read -r gate_name gate_command <&3; do
  while read -r client_name client_command <&4; do
    if run_cell "$gate_name" "$gate_command" "$client_name" "$client_command"; then
      echo "PASS $client_name client -> $gate_name gate"
    else
      echo "FAIL $client_name client -> $gate_name gate" >&2
      failed=1
    fi
    stop
  done 4<<< "$languages"
done 3<<< "$languages"
exit "$failed"
