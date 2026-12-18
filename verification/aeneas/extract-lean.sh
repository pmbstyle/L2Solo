#!/usr/bin/env bash
# Re-extract an Aeneas/Lean 4 model from a verified Rust crate via Charon + Aeneas.
#
#   verification/aeneas/extract-lean.sh <key>            # regenerate model
#   verification/aeneas/extract-lean.sh <key> --check    # drift check
#   verification/aeneas/extract-lean.sh --help           # list supported keys
#
# Supported keys (all 8 promoted verified/Lean pairs):
#   progression   l2-progression-verified -> formal/aeneas/progression/ProgressionLean
#   c4-rules      l2-c4-rules-verified    -> formal/aeneas/c4-rules/C4Lean
#   economy       l2-economy-verified     -> formal/aeneas/economy/EconomyLean
#   combat        l2-combat-verified      -> formal/aeneas/combat/CombatLean
#   stat          l2-stat-verified        -> formal/aeneas/stat/StatLean
#   geodata       l2-geodata-verified     -> formal/aeneas/geodata/GeodataLean
#   planner       l2-planner-verified     -> formal/aeneas/planner/PlannerLean
#   wish          l2-wish-verified        -> formal/aeneas/wish/WishLean
#
# Portable overrides (no paths are hard-coded):
#   AENEAS_TOOLCHAIN_DIR  directory holding charon, aeneas and backends/lean
#   CHARON / AENEAS       explicit binary paths
#   AENEAS_LEAN_DIR       Aeneas Lean backend (default: $AENEAS_TOOLCHAIN_DIR/backends/lean)
#   RUSTUP_TOOLCHAIN      nightly toolchain required by Charon (default: nightly-2026-11-25)
#   VERIFY_CARGO_TARGET_DIR  scratch target dir (default: <repo>/target/verify-aeneas)
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO="$(cd "$HERE/../.." && pwd)"

usage() {
  cat <<'EOF'
usage: verification/aeneas/extract-lean.sh <key> [extract|--check]

Keys (8 promoted verified/Lean pairs):
  progression  c4-rules  economy  combat  stat  geodata  planner  wish

  extract (default)  regenerate the checked-in Aeneas Lean model
  --check            fail if the checked-in model differs from a fresh extraction

Environment overrides:
  AENEAS_TOOLCHAIN_DIR, CHARON, AENEAS, AENEAS_LEAN_DIR, RUSTUP_TOOLCHAIN,
  VERIFY_CARGO_TARGET_DIR
EOF
}

KEY="${1:-}"
MODE="${2:-extract}"
case "$KEY" in
  -h|--help)
    usage
    exit 0
    ;;
  progression)
    LLBC_NAME="L2ProgressionVerified"
    CRATE_DIR="$REPO/crates/l2-progression-verified"
    OUT_DIR="$REPO/formal/aeneas/progression/ProgressionLean"
    ;;
  c4-rules)
    LLBC_NAME="L2C4RulesVerified"
    CRATE_DIR="$REPO/crates/l2-c4-rules-verified"
    OUT_DIR="$REPO/formal/aeneas/c4-rules/C4Lean"
    ;;
  economy)
    LLBC_NAME="L2EconomyVerified"
    CRATE_DIR="$REPO/crates/l2-economy-verified"
    OUT_DIR="$REPO/formal/aeneas/economy/EconomyLean"
    ;;
  combat)
    LLBC_NAME="L2CombatVerified"
    CRATE_DIR="$REPO/crates/l2-combat-verified"
    OUT_DIR="$REPO/formal/aeneas/combat/CombatLean"
    ;;
  stat)
    LLBC_NAME="L2StatVerified"
    CRATE_DIR="$REPO/crates/l2-stat-verified"
    OUT_DIR="$REPO/formal/aeneas/stat/StatLean"
    ;;
  geodata)
    LLBC_NAME="L2GeodataVerified"
    CRATE_DIR="$REPO/crates/l2-geodata-verified"
    OUT_DIR="$REPO/formal/aeneas/geodata/GeodataLean"
    ;;
  planner)
    LLBC_NAME="L2PlannerVerified"
    CRATE_DIR="$REPO/crates/l2-planner-verified"
    OUT_DIR="$REPO/formal/aeneas/planner/PlannerLean"
    ;;
  wish)
    LLBC_NAME="L2WishVerified"
    CRATE_DIR="$REPO/crates/l2-wish-verified"
    OUT_DIR="$REPO/formal/aeneas/wish/WishLean"
    ;;
  *)
    usage >&2
    exit 2
    ;;
esac

AENEAS_TOOLCHAIN_DIR="${AENEAS_TOOLCHAIN_DIR:-$HOME/.local/opt/aeneas-toolchain/aeneas}"
CHARON="${CHARON:-$AENEAS_TOOLCHAIN_DIR/charon}"
AENEAS="${AENEAS:-$AENEAS_TOOLCHAIN_DIR/aeneas}"
AENEAS_LEAN_DIR="${AENEAS_LEAN_DIR:-$AENEAS_TOOLCHAIN_DIR/backends/lean}"
RUSTUP_TOOLCHAIN="${RUSTUP_TOOLCHAIN:-nightly-2026-11-25}"
export RUSTUP_TOOLCHAIN
export CARGO_TARGET_DIR="${VERIFY_CARGO_TARGET_DIR:-$REPO/target/verify-aeneas}"
export PATH="$HOME/.cargo/bin:$PATH"

for tool in "$CHARON" "$AENEAS"; do
  if [ ! -x "$tool" ]; then
    echo "error: toolchain binary not found or not executable: $tool" >&2
    echo "set AENEAS_TOOLCHAIN_DIR (or CHARON/AENEAS) to the pinned Aeneas toolchain" >&2
    exit 2
  fi
done
if ! command -v cargo >/dev/null 2>&1; then
  echo "error: cargo not found on PATH" >&2
  exit 2
fi

TMP="$(mktemp -d "${TMPDIR:-/tmp}/l2-verify-extract.XXXXXX")"
trap 'rm -rf "$TMP"' EXIT
mkdir -p "$TMP/lean"

echo "charon: $("$CHARON" version)"
echo "aeneas: $("$AENEAS" -version)"
echo "rust:   $(rustc --version)"

# Run Charon from the crate (workspace member) so source spans stay repo-relative.
(
  cd "$CRATE_DIR"
  "$CHARON" cargo --preset=aeneas --dest-file "$TMP/$LLBC_NAME.llbc"
)
"$AENEAS" -backend lean -dest "$TMP/lean" "$TMP/$LLBC_NAME.llbc"

GEN="$TMP/lean/$LLBC_NAME.lean"
if [ ! -f "$GEN" ]; then
  echo "error: Aeneas did not produce $GEN" >&2
  find "$TMP/lean" -type f >&2 || true
  exit 1
fi
if grep -qE '/home/|/Users/|/tmp/' "$GEN"; then
  echo "error: extracted Lean contains absolute local paths" >&2
  exit 1
fi

case "$MODE" in
  extract)
    cp "$GEN" "$OUT_DIR/$LLBC_NAME.lean"
    echo "wrote ${OUT_DIR#$REPO/}/$LLBC_NAME.lean"
    ;;
  --check|check)
    if ! diff -u "$OUT_DIR/$LLBC_NAME.lean" "$GEN"; then
      echo "DRIFT: checked-in Lean model differs from Aeneas extraction of the Rust crate." >&2
      echo "Run verification/aeneas/extract-lean.sh $KEY and commit the regenerated file." >&2
      exit 1
    fi
    echo "OK: checked-in $LLBC_NAME Lean model matches Aeneas extraction byte-for-byte"
    ;;
  *)
    usage >&2
    exit 2
    ;;
esac
