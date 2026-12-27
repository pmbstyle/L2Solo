#!/usr/bin/env bash
# Build the Lean 4 projects for the Aeneas-verified cores, check that no proof uses
# sorry/admit or kernel-bypass/unverified-decision anti-cheat tokens, and audit
# #print axioms for every public theorem.
#
# The build step also enforces a zero-warning gate on source-located Lean linter
# warnings (`warning: <path>.lean:<line>:<col>:`); non-source Lake notices such as
# "ignoring missing manifest" are not counted. This keeps proof files warning-free
# without adding global linter suppressions.
#
#   verification/check-proofs.sh [<key>|all|all-promoted|c4-spec|c4-refinement|c4|--selftest]   (default: progression)
#
#   <key>        = progression | c4-rules | economy | combat | stat | geodata | planner | wish
#   all          = progression c4-rules economy (the original canonical cores)
#   all-promoted = all 8 promoted Aeneas-verified cores (canonical + prototype)
#   c4-spec      = clean-room C4 spec (no Aeneas/Mathlib); callable on its own
#   c4-refinement = Aeneas bridge over C4Spec + generated models; callable on its own
#   c4           = c4-spec c4-refinement (clean-room C4 spec + Aeneas bridge)
#
# Portable overrides:
#   LEAN_BIN / LAKE_BIN   Lean 4.36.0 / Lake binaries (default: elan shims on PATH)
#   AENEAS_LEAN_DIR       Aeneas Lean backend (default: $AENEAS_TOOLCHAIN_DIR/backends/lean)
#   AENEAS_TOOLCHAIN_DIR  directory holding backends/lean (default: ~/.local/opt/aeneas-toolchain/aeneas)
#   LAKE_SHARED_PACKAGES_DIR  optional shared .lake/packages dir for Aeneas projects (excl. c4-refinement)
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO="$(cd "$HERE/.." && pwd)"
# Static Lean soundness anti-cheat scan: rejects incomplete-proof tokens,
# kernel-bypass options/API calls, and compiler-trusting decision tactics before
# Lake builds.
ANTICHEAT_TOKENS_RE='\b(sorry|admit|debug\.skipKernelTC|addDeclWithoutChecking|native_decide|bv_decide)\b'

scan_anticheat_tokens() {
  local label="$1"
  shift
  local matches=""
  local rc=0
  matches="$(grep -rnE --exclude-dir=.lake "$ANTICHEAT_TOKENS_RE" "$@")" || rc=$?
  if [ "$rc" -eq 0 ]; then
    printf '%s\n' "$matches" >&2
    echo "error: forbidden Lean soundness token found in Lean sources for $label" >&2
    return 1
  elif [ "$rc" -gt 1 ]; then
    echo "error: static soundness scan failed (grep exit $rc) for $label" >&2
    return "$rc"
  fi
  return 0
}

run_selftest() {
  (
    set -euo pipefail
    local tmp
    tmp="$(mktemp -d "${TMPDIR:-/tmp}/l2-check-proofs-selftest.XXXXXX")"
    trap 'rm -rf "$tmp"' EXIT

    # Positive control: clean Lean source + non-matching identifier substrings + .lake dir.
    local clean_dir="$tmp/clean"
    mkdir -p "$clean_dir/Demo" "$clean_dir/Demo/.lake/packages/mathlib"
    cat > "$clean_dir/Demo/Proof.lean" <<'EOF'
theorem sorry_helper : True := trivial
theorem my_native_decide_note : 1 + 1 = 2 := by decide
theorem bv_decided : True := trivial
EOF
    printf 'import Demo.Proof\n' > "$clean_dir/Demo.lean"
    printf 'import Lake\n' > "$clean_dir/lakefile.lean"
    printf 'example : 1 = 1 := by native_decide\n' > "$clean_dir/Demo/.lake/packages/mathlib/Ignore.lean"
    scan_anticheat_tokens "selftest-clean" "$clean_dir/Demo" "$clean_dir/Demo.lean" "$clean_dir/lakefile.lean"

    # Negative controls: every blocked token and common qualified/option forms.
    local i=0
    local snippet
    for snippet in \
      "theorem t : True := by sorry" \
      "theorem t : True := by admit" \
      "set_option debug.skipKernelTC true" \
      "def x := addDeclWithoutChecking" \
      "def x := Lean.Environment.addDeclWithoutChecking" \
      "theorem t : 1 + 1 = 2 := by native_decide" \
      "theorem t : true = true := by bv_decide"; do
      i=$((i + 1))
      local bad_dir="$tmp/bad-$i"
      mkdir -p "$bad_dir/Demo"
      printf '%s\n' "$snippet" > "$bad_dir/Demo/Bad.lean"
      local rc=0
      scan_anticheat_tokens "selftest-bad-$i" "$bad_dir/Demo" >/dev/null 2>&1 || rc=$?
      if [ "$rc" -ne 1 ]; then
        echo "selftest FAIL: expected exit 1 for snippet '$snippet', got $rc" >&2
        exit 1
      fi
    done

    # Negative control: missing path must surface grep error (rc > 1), not pass silently.
    local missing_rc=0
    scan_anticheat_tokens "selftest-missing" "$tmp/does-not-exist" >/dev/null 2>&1 || missing_rc=$?
    if [ "$missing_rc" -le 1 ]; then
      echo "selftest FAIL: expected exit > 1 for missing path, got $missing_rc" >&2
      exit 1
    fi

    # Positive control: all 10 Lean projects under formal/ have zero forbidden tokens.
    local spec key dir module root
    for spec in \
      "progression:$REPO/formal/aeneas/progression:ProgressionLean:ProgressionLean.lean" \
      "c4-rules:$REPO/formal/aeneas/c4-rules:C4Lean:C4Lean.lean" \
      "economy:$REPO/formal/aeneas/economy:EconomyLean:EconomyLean.lean" \
      "combat:$REPO/formal/aeneas/combat:CombatLean:CombatLean.lean" \
      "stat:$REPO/formal/aeneas/stat:StatLean:StatLean.lean" \
      "geodata:$REPO/formal/aeneas/geodata:GeodataLean:GeodataLean.lean" \
      "planner:$REPO/formal/aeneas/planner:PlannerLean:PlannerLean.lean" \
      "wish:$REPO/formal/aeneas/wish:WishLean:WishLean.lean" \
      "c4-spec:$REPO/formal/c4-spec:C4Spec:C4Spec.lean" \
      "c4-refinement:$REPO/formal/c4-refinement:C4Refinement:C4Refinement.lean"; do
      IFS=: read -r key dir module root <<< "$spec"
      scan_anticheat_tokens "$key" "$dir/$module" "$dir/$root" "$dir/lakefile.lean"
    done

    echo "OK: check-proofs.sh --selftest passed (1 clean + $i blocked-token + 1 missing-path + 10 formal/ projects)"
  )
}

TARGET="${1:-progression}"
if [ "$TARGET" = "--selftest" ]; then
  run_selftest
  exit 0
fi
case "$TARGET" in
  all) TARGETS="progression c4-rules economy" ;;
  all-promoted) TARGETS="progression c4-rules economy combat stat geodata planner wish" ;;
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
      LEAN_DIR="$REPO/formal/aeneas/progression"
      MODULE="ProgressionLean"
      ROOT="ProgressionLean.lean"
      NAMESPACE="ProgressionLean.Proofs"
      REQUIRED="effective_level_cap_spec effective_level_cap_c4 clamp_level_spec maximum_allowed_experience_spec clamp_total_experience_spec apply_exp_award_spec level_for_experience_loop_spec level_for_experience_spec level_for_experience_monotone resolve_exp_progression_spec thresholds_getElem!_eq cast_u32_usize_val u32_le_usize_rMax"
      ;;
    c4-rules)
      LEAN_DIR="$REPO/formal/aeneas/c4-rules"
      MODULE="C4Lean"
      ROOT="C4Lean.lean"
      NAMESPACE="C4Lean.Proofs"
      REQUIRED="clamp_crit_rate_spec clamp_patk_spd_spec clamp_cast_spd_spec clamp_run_spd_spec clamp_base_stat_index_spec death_exp_loss_bps_spec death_exp_loss_spec weight_penalty_grade_spec weight_penalty_grade_thresholds weight_penalty_run_spd_pct_spec weight_penalty_regen_pct_spec weight_penalty_blocks_combat_spec weight_penalty_blocks_move_spec default_weapon_enchant_chance_spec servitor_exp_penalty_spec henna_slots_spec henna_cancel_fee_spec raid_curse_applies_spec npc_buy_price_spec npc_buy_price_exact i32_saturating_add_eq"
      ;;
    economy)
      LEAN_DIR="$REPO/formal/aeneas/economy"
      MODULE="EconomyLean"
      ROOT="EconomyLean.lean"
      NAMESPACE="EconomyLean.Proofs"
      REQUIRED="transfer_adena_spec split_stack_spec merge_stacks_spec warehouse_deposit_fee_spec warehouse_deposit_spec warehouse_withdraw_spec apply_enchant_spec deposit_then_withdraw_spec siege_mass_teleporter_delay_spec"
      ;;
    combat)
      LEAN_DIR="$REPO/formal/aeneas/combat"
      MODULE="CombatLean"
      ROOT="CombatLean.lean"
      NAMESPACE="CombatLean.Proofs"
      REQUIRED="whole_pull_spec clamp_hit_chance_spec clamp_magic_success_spec melee_reflection_split_spec owner_hate_cap_spec pack_factor_2000_spec spot_penalty_score_spec"
      ;;
    stat)
      LEAN_DIR="$REPO/formal/aeneas/stat"
      MODULE="StatLean"
      ROOT="StatLean.lean"
      NAMESPACE="StatLean.Proofs"
      REQUIRED="clamp_effective_base_stat_spec clamp_vital_index_spec clamp_magic_crit_permille_spec clamp_positive_stat_spec clamp_nonneg_stat_spec requirements_bitmask_unconditional requirements_bitmask_shield_required"
      ;;
    geodata)
      LEAN_DIR="$REPO/formal/aeneas/geodata"
      MODULE="GeodataLean"
      ROOT="GeodataLean.lean"
      NAMESPACE="GeodataLean.Proofs"
      REQUIRED="decode_cell_z_spec decode_cell_nswe_spec cell_step_allowed_spec cell_step_closed_or_steep_rejected block_index_in_region_spec cell_in_block_spec vertical_heuristic_units_spec vertical_heuristic_symmetric see_over_clear_spec"
      ;;
    planner)
      LEAN_DIR="$REPO/formal/aeneas/planner"
      MODULE="PlannerLean"
      ROOT="PlannerLean.lean"
      NAMESPACE="PlannerLean.Proofs"
      REQUIRED="deep_blue_penalty_capped_spec deep_blue_penalty_monotone voluntary_hunt_band_ok_spec voluntary_hunt_band_economic_superset solo_safe_level_ok_spec max_source_level_ok_spec spot_suitable_density_ok_spec spot_habit_fnv_step_total mulberry_mix_total"
      ;;
    wish)
      LEAN_DIR="$REPO/formal/aeneas/wish"
      MODULE="WishLean"
      ROOT="WishLean.lean"
      NAMESPACE="WishLean.Proofs"
      REQUIRED="remaining_quantity_spec cash_charge_spec allocate_item_stock_spec merge_used_bound_spec ceil_batches_spec command_draws_spec is_better_rank_irrefl is_better_rank_asymm is_better_rank_trans merged_branches_base_spec scale_until_success_spec"
      ;;
    c4-spec)
      LEAN_DIR="$REPO/formal/c4-spec"
      MODULE="C4Spec"
      ROOT="C4Spec.lean"
      NAMESPACE="C4Spec.Proofs"
      REQUIRED=""
      AENEAS_NEEDED=0
      DYNAMIC_REQUIRED=1
      PROOFS_DIR="$LEAN_DIR/C4Spec/Proofs"
      ;;
    c4-refinement)
      LEAN_DIR="$REPO/formal/c4-refinement"
      MODULE="C4Refinement"
      ROOT="C4Refinement.lean"
      NAMESPACE="C4Refinement"
      REQUIRED=""
      AENEAS_NEEDED=1
      DYNAMIC_REQUIRED=1
      PROOFS_DIR="$LEAN_DIR/C4Refinement"
      ;;
    *)
      echo "usage: $0 [progression|c4-rules|economy|combat|stat|geodata|planner|wish|c4-spec|c4-refinement|c4|all|all-promoted|--selftest]" >&2
      exit 2
      ;;
  esac

  if [ "$AENEAS_NEEDED" = "1" ] && [ ! -d "$AENEAS_LEAN_DIR/Aeneas" ]; then
    echo "error: Aeneas Lean backend not found at $AENEAS_LEAN_DIR" >&2
    exit 2
  fi

  if [ -n "${LAKE_SHARED_PACKAGES_DIR:-}" ] && [ "$AENEAS_NEEDED" = "1" ] && [ "$key" != "c4-refinement" ]; then
    mkdir -p "$LAKE_SHARED_PACKAGES_DIR" "$LEAN_DIR/.lake"
    SHARED_PACKAGES_DIR="$(cd "$LAKE_SHARED_PACKAGES_DIR" && pwd)"
    if [ -L "$LEAN_DIR/.lake/packages" ]; then
      ln -sfn "$SHARED_PACKAGES_DIR" "$LEAN_DIR/.lake/packages"
    elif [ ! -e "$LEAN_DIR/.lake/packages" ]; then
      ln -s "$SHARED_PACKAGES_DIR" "$LEAN_DIR/.lake/packages"
    fi
  fi

  LAKE_CONFIG_ARGS=()
  if [ "$AENEAS_NEEDED" = "1" ]; then
    LAKE_CONFIG_ARGS+=(-KaeneasDir="$AENEAS_LEAN_DIR")
  fi

  if [ "$DYNAMIC_REQUIRED" = "1" ]; then
    # Derive the required list from declared theorem/lemma names (robust Lean
    # parser: comments/strings/attributes/private/section/multi-open aware) and
    # make sure every declared theorem is audited in CheckAxioms.lean.
    AXIOMS_FILE="$LEAN_DIR/$MODULE/CheckAxioms.lean"
    REQUIRED_FULL=""
    # Dynamic projects (c4-spec, c4-refinement) are expected to use fully
    # qualified "#print axioms" entries; static projects may use open-qualified
    # short names (the static checker resolves both).
    if ! DECL_LIST="$(python3 "$HERE/c4/check-theorem-audits.py" --list-declared "$key")"; then
      echo "error: cannot enumerate declared theorems for $key" >&2
      exit 1
    fi
    while read -r full; do
      [ -n "$full" ] || continue
      if ! grep -Fqx "#print axioms $full" "$AXIOMS_FILE"; then
        echo "error: theorem $full is not listed in $AXIOMS_FILE" >&2
        exit 1
      fi
      REQUIRED_FULL="$REQUIRED_FULL $full"
    done <<< "$DECL_LIST"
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
    done < <(sed -nE "s/^#print axioms ([A-Za-z0-9_.!?']+).*/\1/p" "$AXIOMS_FILE")
  fi

  echo "== [$key] static soundness token check =="
  if ! scan_anticheat_tokens "$key" "$LEAN_DIR/$MODULE" "$LEAN_DIR/$ROOT" "$LEAN_DIR/lakefile.lean"; then
    exit 1
  fi
  echo "OK: no forbidden soundness tokens (sorry/admit/debug.skipKernelTC/addDeclWithoutChecking/native_decide/bv_decide)"

  echo "== [$key] lake build (Lean 4.36.0) =="
  BUILD_LOG="$(mktemp "${TMPDIR:-/tmp}/l2-$key-build.XXXXXX")"
  LOG=""
  trap 'rm -f "${BUILD_LOG:-}" "${LOG:-}"' EXIT
  MAX_BUILD_ATTEMPTS="${LAKE_BUILD_ATTEMPTS:-3}"
  if ! [[ "$MAX_BUILD_ATTEMPTS" =~ ^[1-9][0-9]*$ ]]; then
    echo "error: LAKE_BUILD_ATTEMPTS must be a positive integer (got '$MAX_BUILD_ATTEMPTS')" >&2
    exit 2
  fi
  TRANSIENT_FETCH_RE='Connection timed out|unable to access|could not fetch|Could not resolve host|Recv failure|TLS handshake timeout|RPC failed|Failed to connect'
  attempt=1
  while true; do
    : > "$BUILD_LOG"
    set +e
    "$LAKE_BIN" -d "$LEAN_DIR" "${LAKE_CONFIG_ARGS[@]}" build 2>&1 | tee "$BUILD_LOG"
    build_rc="${PIPESTATUS[0]}"
    set -e
    if [ "$build_rc" -eq 0 ]; then
      break
    fi
    if [ "$attempt" -lt "$MAX_BUILD_ATTEMPTS" ] && grep -qE "$TRANSIENT_FETCH_RE" "$BUILD_LOG"; then
      delay=$((attempt * 5))
      echo "warning: [$key] transient lake fetch failure (attempt $attempt/$MAX_BUILD_ATTEMPTS); retrying in ${delay}s" >&2
      sleep "$delay"
      attempt=$((attempt + 1))
      continue
    fi
    rm -f "$BUILD_LOG"
    exit "$build_rc"
  done

  # Fail on source-located Lean linter warnings (proof-code warnings). Non-source
  # Lake notices such as "ignoring missing manifest" are intentionally excluded.
  WARN_PATTERN='^warning: [^[:space:]]+\.lean:[0-9]+:[0-9]+:'
  WARN_COUNT="$(grep -cE "$WARN_PATTERN" "$BUILD_LOG" || true)"
  if [ "${WARN_COUNT:-0}" -gt 0 ]; then
    echo "error: $WARN_COUNT Lean linter warning(s) in $key build (warning gate requires 0):" >&2
    grep -E "$WARN_PATTERN" "$BUILD_LOG" >&2
    rm -f "$BUILD_LOG"
    exit 1
  fi
  echo "OK: 0 Lean linter warnings"
  rm -f "$BUILD_LOG"

  echo "== [$key] #print axioms audit =="
  LOG="$(mktemp "${TMPDIR:-/tmp}/l2-$key-axioms.XXXXXX")"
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
