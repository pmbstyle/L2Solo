#!/usr/bin/env bash
# Re-extract the Lean 4 model from the real Rust crate via Charon + Aeneas.
#
#   verification/extract-progression.sh            # regenerate checked-in Lean model
#   verification/extract-progression.sh --check    # drift check: fail if checked-in model differs
#
# Portable overrides (no paths are hard-coded):
#   AENEAS_TOOLCHAIN_DIR  directory holding charon, aeneas and backends/lean
#   CHARON / AENEAS       explicit binary paths
#   AENEAS_LEAN_DIR       Aeneas Lean backend (default: $AENEAS_TOOLCHAIN_DIR/backends/lean)
#   RUSTUP_TOOLCHAIN      nightly toolchain required by Charon (default: nightly-2026-11-25)
#   VERIFY_CARGO_TARGET_DIR  scratch target dir (default: <repo>/target/verify-aeneas)
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO="$(cd "$HERE/.." && pwd)"

AENEAS_TOOLCHAIN_DIR="${AENEAS_TOOLCHAIN_DIR:-$HOME/.local/opt/aeneas-toolchain/aeneas}"
CHARON="${CHARON:-$AENEAS_TOOLCHAIN_DIR/charon}"
AENEAS="${AENEAS:-$AENEAS_TOOLCHAIN_DIR/aeneas}"
AENEAS_LEAN_DIR="${AENEAS_LEAN_DIR:-$AENEAS_TOOLCHAIN_DIR/backends/lean}"
RUSTUP_TOOLCHAIN="${RUSTUP_TOOLCHAIN:-nightly-2026-11-25}"
export RUSTUP_TOOLCHAIN
export CARGO_TARGET_DIR="${VERIFY_CARGO_TARGET_DIR:-$REPO/target/verify-aeneas}"
export PATH="$HOME/.cargo/bin:$PATH"

LLBC_NAME="L2ProgressionVerified"
CRATE_DIR="$REPO/crates/l2-progression-verified"
OUT_DIR="$REPO/crates/l2-progression-lean/ProgressionLean"
MODE="${1:-extract}"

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

TMP="$(mktemp -d "${TMPDIR:-/tmp}/l2-progression-extract.XXXXXX")"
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
    echo "wrote crates/l2-progression-lean/ProgressionLean/$LLBC_NAME.lean"
    ;;
  --check|check)
    if ! diff -u "$OUT_DIR/$LLBC_NAME.lean" "$GEN"; then
      echo "DRIFT: checked-in Lean model differs from Aeneas extraction of the Rust crate." >&2
      echo "Run verification/extract-progression.sh and commit the regenerated file." >&2
      exit 1
    fi
    echo "OK: checked-in Lean model matches Aeneas extraction byte-for-byte"
    ;;
  *)
    echo "usage: $0 [extract|--check]" >&2
    exit 2
    ;;
esac
