#!/usr/bin/env bash
# Creates Kroma's Android release key, once. Every APK must be signed with this same key, or
# Android refuses to install an update over the installed app: keep the file and the password
# safe, in two places (a password manager and an offline copy). Never commit it.
#
# Usage: tools/crea_chiave_android.sh [output file]   (default: ~/kroma-release.keystore)
# Needs keytool (comes with any Java JDK). Then put the two printed values in the repository's
# secrets: GitHub > Settings > Secrets and variables > Actions.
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
echo "Repository secrets to add:"
echo "  ANDROID_KEYSTORE_PASSWORD = the password you just typed"
echo "  ANDROID_KEYSTORE_BASE64   = the output of:  base64 -w0 \"$OUT\""
