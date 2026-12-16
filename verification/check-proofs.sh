#!/usr/bin/env bash
# Build the Lean 4 projects for the Aeneas-verified cores, check that no proof uses
# sorry/admit, and audit #print axioms for every public theorem.
#
#   verification/check-proofs.sh [progression|c4-rules|economy|c4-spec|c4-refinement|c4|all]   (default: progression)
#
#   all            = progression c4-rules economy (the original verified cores)
#   c4             = c4-spec c4-refinement (clean-room C4 spec + Aeneas bridge)
#
# Portable overrides:
#   LEAN_BIN / LAKE_BIN   Lean 4.36.0 / Lake binaries (default: elan shims on PATH)
#   AENEAS_LEAN_DIR       Aeneas Lean backend (default: $AENEAS_TOOLCHAIN_DIR/backends/lean)
#   AENEAS_TOOLCHAIN_DIR  directory holding backends/lean (default: ~/.local/opt/aeneas-toolchain/aeneas)
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO="$(cd "$HERE/.." && pwd)"
TARGET="${1:-progression}"
case "$TARGET" in
  all) TARGETS="progression c4-rules economy" ;;
  c4)  TARGETS="c4-spec c4-refinement" ;;
  *)   TARGETS="$TARGET" ;;
esac

AENEAS_TOOLCHAIN_DIR="${AENEAS_TOOLCHAIN_DIR:-$HOME/.local/opt/aeneas-toolchain/aeneas}"
AENEAS_LEAN_DIR="${AENEAS_LEAN_DIR:-$AENEAS_TOOLCHAIN_DIR/backends/lean}"
export PATH="$HOME/.elan/bin:$PATH"
LAKE_BIN="${LAKE_BIN:-lake}"
LEAN_BIN="${LEAN_BIN:-lean}"

if ! command -v "$LAKE_BIN" >/dev/null 2>&1; then
  echo "error: lake not found; install Lean 4.36.0 via elan (leanprover/lean4:v4.36.0)" >&2
  exit 2
fi
for key in $TARGETS; do
  AENEAS_NEEDED=1
  DYNAMIC_REQUIRED=0
  PROOFS_DIR=""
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
    c4-spec)
      LEAN_DIR="$REPO/crates/l2-c4-spec-lean"
      MODULE="C4Spec"
      ROOT="C4Spec.lean"
      NAMESPACE="C4Spec.Proofs"
      REQUIRED=""
      AENEAS_NEEDED=0
      DYNAMIC_REQUIRED=1
      PROOFS_DIR="$LEAN_DIR/C4Spec/Proofs"
      ;;
    c4-refinement)
      LEAN_DIR="$REPO/crates/l2-c4-refinement-lean"
      MODULE="C4Refinement"
      ROOT="C4Refinement.lean"
      NAMESPACE="C4Refinement"
      REQUIRED=""
      AENEAS_NEEDED=1
      DYNAMIC_REQUIRED=1
      PROOFS_DIR="$LEAN_DIR/C4Refinement"
      ;;
    *)
      echo "usage: $0 [progression|c4-rules|economy|c4-spec|c4-refinement|c4|all]" >&2
      exit 2
      ;;
  esac

  if [ "$AENEAS_NEEDED" = "1" ] && [ ! -d "$AENEAS_LEAN_DIR/Aeneas" ]; then
    echo "error: Aeneas Lean backend not found at $AENEAS_LEAN_DIR" >&2
    exit 2
  fi

  LAKE_CONFIG_ARGS=()
  if [ "$AENEAS_NEEDED" = "1" ]; then
    LAKE_CONFIG_ARGS+=(-KaeneasDir="$AENEAS_LEAN_DIR")
  fi

  if [ "$DYNAMIC_REQUIRED" = "1" ]; then
    # Derive the required list from the checked-in CheckAxioms file and make
    # sure every theorem declared in the proof modules is audited there.
    AXIOMS_FILE="$LEAN_DIR/$MODULE/CheckAxioms.lean"
    REQUIRED_FULL=""
    for proof_file in "$PROOFS_DIR"/*.lean; do
      [ -f "$proof_file" ] || continue
      base="$(basename "$proof_file" .lean)"
      if [ "$key" = "c4-spec" ]; then
        ns="C4Spec.Proofs.$base"
      else
        ns="C4Refinement.$base"
      fi
      while read -r name; do
        [ -n "$name" ] || continue
        full="$ns.$name"
        if ! grep -Fqx "#print axioms $full" "$AXIOMS_FILE"; then
          echo "error: theorem $full is not listed in $AXIOMS_FILE" >&2
          exit 1
        fi
        REQUIRED_FULL="$REQUIRED_FULL $full"
      done < <(sed -nE 's/^theorem ([A-Za-z0-9_]+).*/\1/p' "$proof_file")
    done
    if [ -z "$REQUIRED_FULL" ]; then
      echo "error: no theorems found for $key" >&2
      exit 1
    fi
    while read -r full; do
      [ -n "$full" ] || continue
      case " $REQUIRED_FULL " in
        *" $full "*) ;;
        *)
          echo "error: $AXIOMS_FILE prints axioms for undeclared theorem $full" >&2
          exit 1
          ;;
      esac
    done < <(sed -nE 's/^#print axioms ([A-Za-z0-9_.]+).*/\1/p' "$AXIOMS_FILE")
  fi

  echo "== [$key] static sorry/admit check =="
  if grep -rnE '\b(sorry|admit)\b' "$LEAN_DIR/$MODULE" "$LEAN_DIR/$ROOT" "$LEAN_DIR/lakefile.lean" 2>/dev/null; then
    echo "error: sorry/admit found in Lean sources for $key" >&2
    exit 1
  fi
  echo "OK: no sorry/admit tokens"

  echo "== [$key] lake build (Lean 4.36.0) =="
  "$LAKE_BIN" -d "$LEAN_DIR" "${LAKE_CONFIG_ARGS[@]}" build

  echo "== [$key] #print axioms audit =="
  LOG="$(mktemp "${TMPDIR:-/tmp}/l2-$key-axioms.XXXXXX")"
  trap 'rm -f "$LOG"' EXIT
  (
    cd "$LEAN_DIR"
    "$LAKE_BIN" "${LAKE_CONFIG_ARGS[@]}" env "$LEAN_BIN" "$MODULE/CheckAxioms.lean"
  ) | tee "$LOG"

  if [ "$DYNAMIC_REQUIRED" = "1" ]; then
    for full in $REQUIRED_FULL; do
      if ! grep -q "'$full' " "$LOG"; then
        echo "error: missing axiom report for $full" >&2
        exit 1
      fi
    done
  else
    for thm in $REQUIRED; do
      if ! grep -q "'$NAMESPACE.$thm' " "$LOG"; then
        echo "error: missing axiom report for $thm" >&2
        exit 1
      fi
    done
  fi
  # Lean wraps long #print axioms lists across lines; flatten them before the
  # standard-axiom check.
  FLAT="$(mktemp "${TMPDIR:-/tmp}/l2-$key-axioms-flat.XXXXXX")"
  awk '
    /depends on axioms: \[[^]]*$/ {
      pending = $0
      while ((getline line) > 0) {
        gsub(/^[ \t]+/, "", line)
        pending = pending " " line
        if (line ~ /\]/) break
      }
      print pending
      next
    }
    { print }
  ' "$LOG" > "$FLAT"
  # Accept only Lean's standard axioms; reject sorryAx or any unexpected axiom.
  if grep -E "depends on axioms:" "$FLAT" | grep -vE "depends on axioms: \[(propext|Classical\.choice|Quot\.sound)(, (propext|Classical\.choice|Quot\.sound))*\]" >/dev/null 2>&1; then
    echo "error: proof depends on unexpected axioms for $key:" >&2
    grep -E "depends on axioms:" "$FLAT" | grep -vE "depends on axioms: \[(propext|Classical\.choice|Quot\.sound)(, (propext|Classical\.choice|Quot\.sound))*\]" >&2
    rm -f "$FLAT"
    exit 1
  fi
  if grep -qE "sorryAx|admit" "$FLAT"; then
    echo "error: sorryAx/admit found in axiom report for $key" >&2
    rm -f "$FLAT"
    exit 1
  fi
  rm -f "$FLAT"
  if [ "$DYNAMIC_REQUIRED" = "1" ]; then
    echo "OK: all $(echo $REQUIRED_FULL | wc -w | tr -d ' ') $key theorems reported; only standard axioms used"
  else
    echo "OK: all $(echo $REQUIRED | wc -w | tr -d ' ') $key theorems reported; only standard axioms used"
  fi
done
