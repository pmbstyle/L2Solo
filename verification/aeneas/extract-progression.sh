#!/usr/bin/env bash
# Thin wrapper around verification/aeneas/extract-lean.sh (kept as a stable documented entry point).
# See verification/aeneas/extract-lean.sh for env overrides and --check drift mode.
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
exec "$HERE/extract-lean.sh" progression "$@"
