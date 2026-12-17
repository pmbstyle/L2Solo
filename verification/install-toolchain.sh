#!/usr/bin/env bash
# Install the pinned Aeneas toolchain (which bundles Charon) for Lean extraction
# on Linux x86_64.
#
# Defaults (override with env):
#   AENEAS_VERSION=nightly-2026.12.11-0a8562f
#   AENEAS_TOOLCHAIN_DIR=$HOME/.local/opt/aeneas-toolchain/aeneas
#   EXPECTED_CHARON_COMMIT=3f69bd9f4c823f77943875ae377a43b7e2c3117a
#
# The Aeneas release tarball bundles:
#   aeneas, charon, charon-driver, rust-toolchain and backends/lean (with prebuilt .lake/build).
# Charon is version 0.1.338 (commit 3f69bd9f4c823f77943875ae377a43b7e2c3117a), which is the
# exact commit pinned by Aeneas's charon-pin. Standalone Charon release binaries at the same
# date are newer and rejected by Aeneas with "Incompatible version of charon".
# A matching Rust nightly (rustup toolchain nightly-2026-11-25 with rustc-dev) is still
# required to run Charon; see verification/README.md.
#
# Pinning / integrity: the tarball is selected by the immutable Aeneas release tag plus the
# version string, and after extraction we assert both `aeneas -version` and the bundled Charon
# commit. The release does not publish a standalone SHA-256 file, so set AENEAS_TARBALL_SHA256
# to a reviewed digest if you want to additionally verify the downloaded archive.
set -euo pipefail

AENEAS_TOOLCHAIN_DIR="${AENEAS_TOOLCHAIN_DIR:-$HOME/.local/opt/aeneas-toolchain/aeneas}"
AENEAS_VERSION="${AENEAS_VERSION:-nightly-2026.12.11-0a8562f}"
AENEAS_BASE="https://github.com/AeneasVerif/aeneas/releases/download/$AENEAS_VERSION"
EXPECTED_CHARON_COMMIT="${EXPECTED_CHARON_COMMIT:-3f69bd9f4c823f77943875ae377a43b7e2c3117a}"

toolchain_matches_pins() {
  [ -x "$AENEAS_TOOLCHAIN_DIR/aeneas" ] || return 1
  [ -x "$AENEAS_TOOLCHAIN_DIR/charon" ] || return 1
  [ -d "$AENEAS_TOOLCHAIN_DIR/backends/lean/Aeneas" ] || return 1
  "$AENEAS_TOOLCHAIN_DIR/aeneas" -version 2>/dev/null | grep -q "$AENEAS_VERSION" || return 1
  "$AENEAS_TOOLCHAIN_DIR/charon" version 2>/dev/null | grep -q "$EXPECTED_CHARON_COMMIT" || return 1
}

if toolchain_matches_pins; then
  echo "toolchain already installed and matches pins at $AENEAS_TOOLCHAIN_DIR"
  exit 0
fi
if [ -e "$AENEAS_TOOLCHAIN_DIR/aeneas" ] || [ -e "$AENEAS_TOOLCHAIN_DIR/charon" ]; then
  echo "existing toolchain does not match pins; reinstalling into $AENEAS_TOOLCHAIN_DIR"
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

echo "downloading Aeneas $AENEAS_VERSION (bundles matching Charon) ..."
curl -fsSL -o "$TMP/aeneas.tar.gz" "$AENEAS_BASE/aeneas-linux-x86_64.tar.gz"
if [ -n "${AENEAS_TARBALL_SHA256:-}" ]; then
  echo "$AENEAS_TARBALL_SHA256  $TMP/aeneas.tar.gz" | sha256sum -c -
fi
tar -xzf "$TMP/aeneas.tar.gz" -C "$AENEAS_TOOLCHAIN_DIR"

chmod +x "$AENEAS_TOOLCHAIN_DIR/aeneas" "$AENEAS_TOOLCHAIN_DIR/charon" "$AENEAS_TOOLCHAIN_DIR/charon-driver" 2>/dev/null || true

test -x "$AENEAS_TOOLCHAIN_DIR/aeneas"
test -x "$AENEAS_TOOLCHAIN_DIR/charon"
test -d "$AENEAS_TOOLCHAIN_DIR/backends/lean/Aeneas"
CHARON_VERSION_LINE="$("$AENEAS_TOOLCHAIN_DIR/charon" version | head -1)"
echo "  charon: $CHARON_VERSION_LINE"
echo "  aeneas: $("$AENEAS_TOOLCHAIN_DIR/aeneas" -version | head -1)"
if ! printf '%s' "$CHARON_VERSION_LINE" | grep -q "$EXPECTED_CHARON_COMMIT"; then
  echo "error: bundled charon does not match Aeneas charon-pin commit $EXPECTED_CHARON_COMMIT" >&2
  exit 1
fi
echo "installed pinned toolchain at $AENEAS_TOOLCHAIN_DIR"
