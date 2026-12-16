#!/usr/bin/env bash
# Build the Lean 4 projects for the Aeneas-verified cores, check that no proof uses
# sorry/admit, and audit #print axioms for every public theorem.
#
#   verification/check-proofs.sh [progression|c4-rules|economy|all]   (default: progression)
#
# Portable overrides:
#   LEAN_BIN / LAKE_BIN   Lean 4.36.0 / Lake binaries (default: elan shims on PATH)
#   AENEAS_LEAN_DIR       Aeneas Lean backend (default: $AENEAS_TOOLCHAIN_DIR/backends/lean)
#   AENEAS_TOOLCHAIN_DIR  directory holding backends/lean (default: ~/.local/opt/aeneas-toolchain/aeneas)
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO="$(cd "$HERE/.." && pwd)"
TARGET="${1:-progression}"
if [ "$TARGET" = "all" ]; then
  TARGETS="progression c4-rules economy"
else
  TARGETS="$TARGET"
fi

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

for key in $TARGETS; do
  case "$key" in
    progression)
      LEAN_DIR="$REPO/crates/l2-progression-lean"
      MODULE="ProgressionLean"
      ROOT="ProgressionLean.lean"
      NAMESPACE="ProgressionLean.Proofs"
      REQUIRED="effective_level_cap_spec effective_level_cap_c4 clamp_level_spec maximum_allowed_experience_spec clamp_total_experience_spec apply_exp_award_spec level_for_experience_loop_spec level_for_experience_spec level_for_experience_monotone resolve_exp_progression_spec"
      ;;
    c4-rules)
      LEAN_DIR="$REPO/crates/l2-c4-rules-lean"
      MODULE="C4Lean"
      ROOT="C4Lean.lean"
      NAMESPACE="C4Lean.Proofs"
      REQUIRED="clamp_crit_rate_spec clamp_patk_spd_spec clamp_cast_spd_spec clamp_run_spd_spec clamp_base_stat_index_spec death_exp_loss_bps_spec death_exp_loss_spec weight_penalty_grade_spec weight_penalty_grade_thresholds weight_penalty_run_spd_pct_spec weight_penalty_regen_pct_spec weight_penalty_blocks_combat_spec weight_penalty_blocks_move_spec default_weapon_enchant_chance_spec servitor_exp_penalty_spec henna_slots_spec henna_cancel_fee_spec raid_curse_applies_spec npc_buy_price_spec"
      ;;
    economy)
      LEAN_DIR="$REPO/crates/l2-economy-lean"
      MODULE="EconomyLean"
      ROOT="EconomyLean.lean"
      NAMESPACE="EconomyLean.Proofs"
      REQUIRED="transfer_adena_spec split_stack_spec merge_stacks_spec warehouse_deposit_fee_spec warehouse_deposit_spec warehouse_withdraw_spec apply_enchant_spec deposit_then_withdraw_spec siege_mass_teleporter_delay_spec"
      ;;
    *)
      echo "usage: $0 [progression|c4-rules|economy|all]" >&2
      exit 2
      ;;
  esac

  echo "== [$key] static sorry/admit check =="
  if grep -rnE '\b(sorry|admit)\b' "$LEAN_DIR/$MODULE" "$LEAN_DIR/$ROOT" "$LEAN_DIR/lakefile.lean" 2>/dev/null; then
    echo "error: sorry/admit found in Lean sources for $key" >&2
    exit 1
  fi
  echo "OK: no sorry/admit tokens"

  echo "== [$key] lake build (Lean 4.36.0) =="
  "$LAKE_BIN" -d "$LEAN_DIR" -KaeneasDir="$AENEAS_LEAN_DIR" build

  echo "== [$key] #print axioms audit =="
  LOG="$(mktemp "${TMPDIR:-/tmp}/l2-$key-axioms.XXXXXX")"
  trap 'rm -f "$LOG"' EXIT
  (
    cd "$LEAN_DIR"
    "$LAKE_BIN" -KaeneasDir="$AENEAS_LEAN_DIR" env "$LEAN_BIN" "$MODULE/CheckAxioms.lean"
  ) | tee "$LOG"

  for thm in $REQUIRED; do
    if ! grep -q "'$NAMESPACE.$thm' " "$LOG"; then
      echo "error: missing axiom report for $thm" >&2
      exit 1
    fi
  done
  # Accept only Lean's standard axioms; reject sorryAx or any unexpected axiom.
  if grep -E "depends on axioms:" "$LOG" | grep -vE "depends on axioms: \[(propext|Classical\.choice|Quot\.sound)(, (propext|Classical\.choice|Quot\.sound))*\]" >/dev/null 2>&1; then
    echo "error: proof depends on unexpected axioms for $key:" >&2
    grep -E "depends on axioms:" "$LOG" | grep -vE "depends on axioms: \[(propext|Classical\.choice|Quot\.sound)(, (propext|Classical\.choice|Quot\.sound))*\]" >&2
    exit 1
  fi
  if grep -qE "sorryAx|admit" "$LOG"; then
    echo "error: sorryAx/admit found in axiom report for $key" >&2
    exit 1
  fi
  echo "OK: all $(echo $REQUIRED | wc -w | tr -d ' ') $key theorems reported; only standard axioms used"
done
