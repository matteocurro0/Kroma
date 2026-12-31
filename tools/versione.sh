#!/usr/bin/env bash
# Prints Kroma's version with its four numbers (see CLAUDE.md). Cargo has room for three, so
# Cargo.toml has the fourth after a "+": 0.3.0+2 is 0.3.0.2, and 0.3.0 is 0.3.0.0.
set -euo pipefail
V=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' "$(dirname "$0")/../Cargo.toml")
case $V in
    *+*) echo "${V/+/.}" ;;
    *) echo "$V.0" ;;
esac
