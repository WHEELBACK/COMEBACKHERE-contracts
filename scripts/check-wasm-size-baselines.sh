#!/usr/bin/env bash
# check-wasm-size-baselines.sh — per-contract WASM size baseline regression guard.
#
# Documents and enforces per-contract WASM size baselines so size regressions
# are detected consistently for all contracts, not just treasury (#1133).
#
# Usage:
#   ./scripts/check-wasm-size-baselines.sh [--update]
#
# Options:
#   --update   Measure every built WASM and write its size as the new baseline
#              in scripts/baselines/<contract>.baseline, then exit 0.
#
# How it works:
#   1. For each .wasm under the release output directory, it looks for a
#      baseline file at scripts/baselines/<name>.baseline.
#   2. When a baseline exists, the script fails if the current size exceeds
#      baseline + MARGIN bytes.
#   3. When no baseline exists for a contract, the check is skipped for that
#      contract (use --update to record one).
#
# Refresh procedure (see also CONTRIBUTING.md):
#   1. Build release WASMs:
#        cargo build --target wasm32v1-none --release \
#          -p comebackhere-compliance \
#          -p comebackhere-invoice \
#          -p comebackhere-treasury \
#          -p comebackhere-settlement-workflow
#   2. Optimize with wasm-opt (matches CI):
#        for f in target/wasm32v1-none/release/*.wasm; do
#          wasm-opt -Oz --strip-debug --strip-dwarf --vacuum --all-features "$f" -o "$f"
#        done
#   3. Record new baselines:
#        ./scripts/check-wasm-size-baselines.sh --update
#   4. Commit the updated baseline files.
#
# Exit codes:
#   0 — every checked contract is within baseline + MARGIN
#   1 — one or more contracts exceed the allowed budget

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
BASELINES_DIR="${SCRIPT_DIR}/baselines"
WASM_DIR="${WASM_DIR:-target/wasm32v1-none/release}"
MARGIN="${WASM_SIZE_MARGIN:-2048}"

UPDATE=0
if [ "${1:-}" = "--update" ]; then
  UPDATE=1
fi

mkdir -p "$BASELINES_DIR"

if [ "$UPDATE" -eq 1 ]; then
  echo "=== Updating WASM size baselines ==="
  for wasm in "$WASM_DIR"/*.wasm; do
    [ -f "$wasm" ] || continue
    name=$(basename "$wasm" .wasm)
    size=$(stat --format=%s "$wasm")
    echo "$size" > "${BASELINES_DIR}/${name}.baseline"
    echo "  ${name}: ${size} bytes → ${BASELINES_DIR}/${name}.baseline"
  done
  echo "Done. Commit the updated baseline files."
  exit 0
fi

echo "=== Checking WASM size baselines (margin: ${MARGIN} bytes) ==="
EXIT_CODE=0

for wasm in "$WASM_DIR"/*.wasm; do
  [ -f "$wasm" ] || continue
  name=$(basename "$wasm" .wasm)
  size=$(stat --format=%s "$wasm")
  baseline_file="${BASELINES_DIR}/${name}.baseline"

  if [ ! -f "$baseline_file" ]; then
    echo "  SKIP  ${name}: no baseline recorded (run --update to create one)"
    continue
  fi

  baseline=$(tr -d '[:space:]' < "$baseline_file")
  if ! [[ "$baseline" =~ ^[0-9]+$ ]]; then
    echo "  ERROR ${name}: baseline file is not a valid byte count: '${baseline}'" >&2
    EXIT_CODE=1
    continue
  fi

  budget=$(( baseline + MARGIN ))
  delta=$(( size - baseline ))

  if [ "$size" -gt "$budget" ]; then
    echo "  FAIL  ${name}: ${size} B  (baseline ${baseline} B + ${MARGIN} B margin = ${budget} B; delta +${delta} B)"
    echo "        To accept this growth: ./scripts/check-wasm-size-baselines.sh --update"
    EXIT_CODE=1
  else
    echo "  OK    ${name}: ${size} B  (baseline ${baseline} B; delta ${delta:+${delta}} B)"
  fi
done

if [ "$EXIT_CODE" -eq 0 ]; then
  echo ""
  echo "All checked contracts are within their size budgets."
else
  echo ""
  echo "One or more contracts exceeded their baseline. See output above."
fi

exit $EXIT_CODE
