#!/usr/bin/env bash
# Build the Lean 4 project for the extracted progression model, check that no proof
# uses sorry/admit, and audit `#print axioms` for every public theorem.
#
# Portable overrides:
#   LEAN_BIN / LAKE_BIN   Lean 4.36.0 / Lake binaries (default: elan shims on PATH)
#   AENEAS_LEAN_DIR       Aeneas Lean backend (default: $AENEAS_TOOLCHAIN_DIR/backends/lean)
#   AENEAS_TOOLCHAIN_DIR  directory holding backends/lean (default: ~/.local/opt/aeneas-toolchain/aeneas)
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO="$(cd "$HERE/.." && pwd)"
LEAN_DIR="$REPO/crates/l2-progression-lean"

AENEAS_TOOLCHAIN_DIR="${AENEAS_TOOLCHAIN_DIR:-$HOME/.local/opt/aeneas-toolchain/aeneas}"
AENEAS_LEAN_DIR="${AENEAS_LEAN_DIR:-$AENEAS_TOOLCHAIN_DIR/backends/lean}"
export PATH="$HOME/.elan/bin:$PATH"
LAKE_BIN="${LAKE_BIN:-lake}"
LEAN_BIN="${LEAN_BIN:-lean}"

if ! command -v "$LAKE_BIN" >/dev/null 2>&1; then
  echo "error: lake not found; install Lean 4.36.0 via elan (leanprover/lean4:v4.36.0)" >&2
  exit 2
fi
if [ ! -d "$AENEAS_LEAN_DIR/Aeneas" ]; then
  echo "error: Aeneas Lean backend not found at $AENEAS_LEAN_DIR" >&2
  exit 2
fi

echo "== static sorry/admit check =="
if grep -rnE '\b(sorry|admit)\b' "$LEAN_DIR/ProgressionLean" "$LEAN_DIR/ProgressionLean.lean" "$LEAN_DIR/lakefile.lean" 2>/dev/null; then
  echo "error: sorry/admit found in Lean sources" >&2
  exit 1
fi
echo "OK: no sorry/admit tokens"

echo "== lake build (Lean 4.36.0) =="
"$LAKE_BIN" -d "$LEAN_DIR" -KaeneasDir="$AENEAS_LEAN_DIR" build

echo "== #print axioms audit =="
LOG="$(mktemp "${TMPDIR:-/tmp}/l2-progression-axioms.XXXXXX")"
trap 'rm -f "$LOG"' EXIT
(
  cd "$LEAN_DIR"
  "$LAKE_BIN" -KaeneasDir="$AENEAS_LEAN_DIR" env "$LEAN_BIN" ProgressionLean/CheckAxioms.lean
) | tee "$LOG"

REQUIRED="effective_level_cap_spec effective_level_cap_c4 clamp_level_spec maximum_allowed_experience_spec clamp_total_experience_spec apply_exp_award_spec level_for_experience_loop_spec level_for_experience_spec level_for_experience_monotone resolve_exp_progression_spec"
for thm in $REQUIRED; do
  if ! grep -q "'ProgressionLean.Proofs.$thm' " "$LOG"; then
    echo "error: missing axiom report for $thm" >&2
    exit 1
  fi
done
# Accept only Lean's standard axioms; reject sorryAx or any unexpected axiom.
if grep -E "depends on axioms:" "$LOG" | grep -vE "depends on axioms: \[(propext|Classical\.choice|Quot\.sound)(, (propext|Classical\.choice|Quot\.sound))*\]" >/dev/null 2>&1; then
  echo "error: proof depends on unexpected axioms:" >&2
  grep -E "depends on axioms:" "$LOG" | grep -vE "depends on axioms: \[(propext|Classical\.choice|Quot\.sound)(, (propext|Classical\.choice|Quot\.sound))*\]" >&2
  exit 1
fi
if grep -qE "sorryAx|admit" "$LOG"; then
  echo "error: sorryAx/admit found in axiom report" >&2
  exit 1
fi
echo "OK: all $(echo $REQUIRED | wc -w | tr -d ' ') theorems reported; only standard axioms used"
