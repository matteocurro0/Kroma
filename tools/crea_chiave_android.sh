#!/usr/bin/env bash
# Creates an Android signing key, for who gives out a version of their own: Kroma's is public, in
# packaging/android (docs/RILASCIO.md). Every APK must be signed with the same key, or Android
# refuses to install an update over the installed app: keep the file and the password.
#
# Usage: tools/crea_chiave_android.sh [output file]   (default: ~/kroma-release.keystore)
# Needs keytool (comes with any Java JDK).
set -euo pipefail

OUT=${1:-$HOME/kroma-release.keystore}
if [ -e "$OUT" ]; then
    echo "$OUT already exists: refusing to overwrite a release key." >&2
    exit 1
fi
read -rsp "Password for the key (at least 12 characters): " PW; echo
read -rsp "Again: " PW2; echo
[ "$PW" = "$PW2" ] || { echo "The passwords differ." >&2; exit 1; }
[ ${#PW} -ge 12 ] || { echo "Too short." >&2; exit 1; }

# PKCS12 with one key whose password is the store's: what apksigner (used by cargo-apk2) expects.
keytool -genkeypair -storetype PKCS12 -keystore "$OUT" -storepass "$PW" -keypass "$PW" \
    -alias kroma -keyalg RSA -keysize 4096 -validity 10950 -dname "CN=Kroma" >/dev/null
chmod 600 "$OUT"

echo
echo "Key created: $OUT"
echo "To build with it:"
echo "  export CARGO_APK_RELEASE_KEYSTORE=$OUT"
echo "  export CARGO_APK_RELEASE_KEYSTORE_PASSWORD=<the password you just typed>"
