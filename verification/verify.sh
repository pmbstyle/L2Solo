#!/usr/bin/env bash
# Reproducible verification entry point for the Aeneas/Lean verified pure cores:
#   - l2-progression-verified (EXP/level progression)
#   - l2-c4-rules-verified    (stat caps, enchant scaling, death EXP brackets, weight penalty, ...)
#   - l2-economy-verified     (Adena/stack/warehouse/enchant conservation)
#
#   verification/verify.sh
#
# Runs, in order:
#   1. cargo tests for the verified crates (unit + invariants + JS/C4 parity)
#   2. JS parity vector drift check against pinned ProgressionCap.js (when git history + node exist)
#   3. Charon+Aeneas re-extraction drift checks against the checked-in Lean models
#   4. Lean 4 proof builds + no-sorry/admit scans + #print axioms audits
#
# This script is intentionally separate from cargo build/test: the Aeneas/Lean toolchain
# is never a Cargo dependency, and normal `cargo test --workspace` only runs step 1's
# crate tests without needing any verification toolchain.
#
# Portable overrides:
#   AENEAS_TOOLCHAIN_DIR, AENEAS_LEAN_DIR, CHARON, AENEAS, RUSTUP_TOOLCHAIN,
#   LEAN_BIN, LAKE_BIN, NODE_BIN, VERIFY_CARGO_TARGET_DIR, SKIP_JS=1
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO="$(cd "$HERE/.." && pwd)"
export VERIFY_CARGO_TARGET_DIR="${VERIFY_CARGO_TARGET_DIR:-$REPO/target/verify-aeneas}"
NODE_BIN="${NODE_BIN:-node}"
JS_REF_COMMIT="b7df731ac2c00d773611f4e354ed4615398aa414"

cd "$REPO"

echo "== 1/4 cargo tests: verified crates =="
CARGO_TARGET_DIR="$VERIFY_CARGO_TARGET_DIR" cargo test -p l2-progression-verified -p l2-c4-rules-verified -p l2-economy-verified --locked

echo "== 2/4 JS parity vector drift =="
if [ "${SKIP_JS:-0}" = "1" ]; then
  echo "skipped (SKIP_JS=1)"
elif command -v "$NODE_BIN" >/dev/null 2>&1 && git cat-file -e "$JS_REF_COMMIT^{commit}" 2>/dev/null; then
  "$NODE_BIN" "$HERE/gen-js-vectors.mjs" --check
else
  echo "warning: node or JS reference commit $JS_REF_COMMIT unavailable; skipping vector regeneration check" >&2
  echo "cargo JS parity tests still validate committed vectors against the Rust core" >&2
fi

echo "== 3/4 Aeneas extraction drift =="
for key in progression c4-rules economy; do
  "$HERE/extract-lean.sh" "$key" --check
done

echo "== 4/4 Lean proofs and axiom audit =="
"$HERE/check-proofs.sh" all

echo "ALL VERIFICATION CHECKS PASSED"
