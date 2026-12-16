#!/usr/bin/env bash
# Install the pinned Charon + Aeneas toolchain for Lean extraction (Linux x86_64).
#
# Defaults (override with env):
#   AENEAS_VERSION=nightly-2026.12.11-0a8562f
#   CHARON_VERSION=nightly-2026.12.11
#   AENEAS_TOOLCHAIN_DIR=$HOME/.local/opt/aeneas-toolchain/aeneas
#
# The Aeneas release tarball bundles the aeneas binary, the Lean backend under
# backends/lean (with prebuilt .lake/build), and the toolchain's Rust nightly pin.
# The Charon release tarball provides charon, charon-driver and its rust-toolchain file.
# A matching Rust nightly (with rustc-dev) is still required to run Charon; see
# verification/README.md.
set -euo pipefail

AENEAS_TOOLCHAIN_DIR="${AENEAS_TOOLCHAIN_DIR:-$HOME/.local/opt/aeneas-toolchain/aeneas}"
AENEAS_VERSION="${AENEAS_VERSION:-nightly-2026.12.11-0a8562f}"
CHARON_VERSION="${CHARON_VERSION:-nightly-2026.12.11}"
AENEAS_BASE="https://github.com/AeneasVerif/aeneas/releases/download/$AENEAS_VERSION"
CHARON_BASE="https://github.com/AeneasVerif/charon/releases/download/$CHARON_VERSION"

if [ -x "$AENEAS_TOOLCHAIN_DIR/aeneas" ] && [ -x "$AENEAS_TOOLCHAIN_DIR/charon" ] && [ -d "$AENEAS_TOOLCHAIN_DIR/backends/lean/Aeneas" ]; then
  echo "toolchain already installed at $AENEAS_TOOLCHAIN_DIR"
  exit 0
fi

case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) ;;
  *) echo "error: install-toolchain.sh supports Linux x86_64 only; set AENEAS_TOOLCHAIN_DIR manually" >&2; exit 2 ;;
esac

if ! command -v curl >/dev/null 2>&1 || ! command -v tar >/dev/null 2>&1; then
  echo "error: curl and tar are required" >&2
  exit 2
fi

mkdir -p "$AENEAS_TOOLCHAIN_DIR"
TMP="$(mktemp -d "${TMPDIR:-/tmp}/l2-verify-toolchain.XXXXXX")"
trap 'rm -rf "$TMP"' EXIT

echo "downloading Aeneas $AENEAS_VERSION ..."
curl -fsSL -o "$TMP/aeneas.tar.gz" "$AENEAS_BASE/aeneas-linux-x86_64.tar.gz"
tar -xzf "$TMP/aeneas.tar.gz" -C "$AENEAS_TOOLCHAIN_DIR"

echo "downloading Charon $CHARON_VERSION ..."
curl -fsSL -o "$TMP/charon.tar.gz" "$CHARON_BASE/charon-linux-x86_64.tar.gz"
tar -xzf "$TMP/charon.tar.gz" -C "$AENEAS_TOOLCHAIN_DIR"

chmod +x "$AENEAS_TOOLCHAIN_DIR/aeneas" "$AENEAS_TOOLCHAIN_DIR/charon" "$AENEAS_TOOLCHAIN_DIR/charon-driver" 2>/dev/null || true

test -x "$AENEAS_TOOLCHAIN_DIR/aeneas"
test -x "$AENEAS_TOOLCHAIN_DIR/charon"
test -d "$AENEAS_TOOLCHAIN_DIR/backends/lean/Aeneas"
echo "installed pinned toolchain at $AENEAS_TOOLCHAIN_DIR"
echo "  charon: $("$AENEAS_TOOLCHAIN_DIR/charon" version | head -1)"
echo "  aeneas: $("$AENEAS_TOOLCHAIN_DIR/aeneas" -version | head -1)"
