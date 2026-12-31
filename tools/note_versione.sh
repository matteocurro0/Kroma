#!/usr/bin/env bash
# Prints what CHANGELOG.md says of a version, for its release page; fails when it says nothing.
# Usage: tools/note_versione.sh 0.3.0.1
set -euo pipefail
awk -v v="$1" '
    /^## / { dentro = ($2 == v); next }
    dentro { print; if (NF) scritto = 1 }
    END { exit !scritto }
' "$(dirname "$0")/../CHANGELOG.md" || { echo "CHANGELOG.md has nothing on $1" >&2; exit 1; }
