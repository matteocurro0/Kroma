#!/usr/bin/env bash
# Moves Kroma to its next version, as CLAUDE.md says: raises one number and puts the ones after it
# back to 0, in every file that has the version. CHANGELOG.md must tell of it already.
#
# Usage: tools/nuova_versione.sh stabile|gruppo|funzione|correzione
set -euo pipefail
cd "$(dirname "$0")/.."

IFS=. read -r A B C D <<< "$(tools/versione.sh)"
case ${1:-} in
    stabile) A=$((A + 1)) B=0 C=0 D=0 ;;
    gruppo) B=$((B + 1)) C=0 D=0 ;;
    funzione) C=$((C + 1)) D=0 ;;
    correzione) D=$((D + 1)) ;;
    *) sed -n '2,5s/^# \{0,1\}//p' "$0" >&2; exit 1 ;;
esac
NUOVA=$A.$B.$C.$D
tools/note_versione.sh "$NUOVA" > /dev/null

CARGO=$A.$B.$C
[ "$D" = 0 ] || CARGO=$CARGO+$D
sed -i '/^\[workspace.package\]/,/^\[/s/^version = ".*"/version = "'"$CARGO"'"/' Cargo.toml
META=packaging/linux/io.github.matteocurro0.kroma.metainfo.xml
sed -i "s|^  <releases>|&\n    <release version=\"$NUOVA\" date=\"$(date +%F)\"/>|" "$META"
sed -i -E 's|versionCode="[0-9]+"|versionCode="'$((100000000 + A * 1000000 + B * 10000 + C * 100 + D))'"|; s|versionName="[^"]*"|versionName="'"$NUOVA"'"|' \
    app/android/AndroidManifest.xml
cargo update --workspace --offline --quiet
echo "Kroma $NUOVA"
