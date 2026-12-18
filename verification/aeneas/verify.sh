#!/usr/bin/env bash
# Reproducible verification entry point for the 8 promoted Aeneas/Lean verified pure cores:
#   canonical: progression, c4-rules, economy
#   promoted:  combat, stat, geodata, planner, wish
#
#   verification/aeneas/verify.sh
#   VERIFY_KEYS="progression c4-rules economy" verification/aeneas/verify.sh   # subset
#
# Runs, in order:
#   1. cargo tests for the verified crates selected by VERIFY_KEYS
#   2. JS parity vector drift check against pinned ProgressionCap.js (when git history + node exist)
#   3. Charon+Aeneas re-extraction drift checks for every key in VERIFY_KEYS
#   4. Lean 4 proof builds + no-sorry/admit scans + #print axioms audits for every key in VERIFY_KEYS
#
# Default VERIFY_KEYS is all 8 promoted pairs when the variable is unset, so the local one-shot
# run covers every verified core. CI can pass a subset (for example one prototype per job) to split
# the heavy Lean builds. An explicitly empty or whitespace VERIFY_KEYS is rejected (exit 2) rather
# than silently falling back to the default.
#
# This script is intentionally separate from cargo build/test: the Aeneas/Lean toolchain
# is never a Cargo dependency, and normal `cargo test --workspace` only runs step 1's
# crate tests without needing any verification toolchain.
#
# Portable overrides:
#   AENEAS_TOOLCHAIN_DIR, AENEAS_LEAN_DIR, CHARON, AENEAS, RUSTUP_TOOLCHAIN,
#   LEAN_BIN, LAKE_BIN, NODE_BIN, VERIFY_CARGO_TARGET_DIR, VERIFY_KEYS, SKIP_JS=1
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO="$(cd "$HERE/../.." && pwd)"
export VERIFY_CARGO_TARGET_DIR="${VERIFY_CARGO_TARGET_DIR:-$REPO/target/verify-aeneas}"
NODE_BIN="${NODE_BIN:-node}"
JS_REF_COMMIT="b7df731ac2c00d773611f4e354ed4615398aa414"
ALL_KEYS="progression c4-rules economy combat stat geodata planner wish"
VERIFY_KEYS="${VERIFY_KEYS-$ALL_KEYS}"

crate_for_key() {
  case "$1" in
    progression) echo "l2-progression-verified" ;;
    c4-rules)    echo "l2-c4-rules-verified" ;;
    economy)     echo "l2-economy-verified" ;;
    combat)      echo "l2-combat-verified" ;;
    stat)        echo "l2-stat-verified" ;;
    geodata)     echo "l2-geodata-verified" ;;
    planner)     echo "l2-planner-verified" ;;
    wish)        echo "l2-wish-verified" ;;
    *) return 1 ;;
  esac
}

CARGO_PKGS=()
for key in $VERIFY_KEYS; do
  if ! pkg="$(crate_for_key "$key")"; then
    echo "error: unknown key in VERIFY_KEYS: $key" >&2
    echo "supported keys: $ALL_KEYS" >&2
    exit 2
  fi
  CARGO_PKGS+=(-p "$pkg")
done
if [ "${#CARGO_PKGS[@]}" -eq 0 ]; then
  echo "error: VERIFY_KEYS is empty; supported keys: $ALL_KEYS" >&2
  exit 2
fi

cd "$REPO"

echo "== 1/4 cargo tests: verified crates ($VERIFY_KEYS) =="
CARGO_TARGET_DIR="$VERIFY_CARGO_TARGET_DIR" cargo test "${CARGO_PKGS[@]}" --locked

echo "== 2/4 JS parity vector drift =="
if [ "${SKIP_JS:-0}" = "1" ]; then
  echo "skipped (SKIP_JS=1)"
elif command -v "$NODE_BIN" >/dev/null 2>&1 && git cat-file -e "$JS_REF_COMMIT^{commit}" 2>/dev/null; then
  "$NODE_BIN" "$HERE/gen-js-vectors.mjs" --check
else
  echo "warning: node or JS reference commit $JS_REF_COMMIT unavailable; skipping vector regeneration check" >&2
  echo "cargo JS parity tests still validate committed vectors against the Rust core" >&2
fi

echo "== 3/4 Aeneas extraction drift ($VERIFY_KEYS) =="
for key in $VERIFY_KEYS; do
  "$HERE/extract-lean.sh" "$key" --check
done

echo "== 4/4 Lean proofs and axiom audit ($VERIFY_KEYS) =="
for key in $VERIFY_KEYS; do
  "$HERE/../check-proofs.sh" "$key"
done

echo "ALL VERIFICATION CHECKS PASSED"
