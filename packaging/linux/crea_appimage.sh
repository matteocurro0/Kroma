#!/usr/bin/env bash
# Builds Kroma's AppImage from an already built binary.
# Usage: packaging/linux/crea_appimage.sh <kroma binary> <output .AppImage> <libraries> [x86_64|aarch64]
# The libraries are the folder tools/librerie_reti.py filled.
# Needs appimagetool on PATH, or downloads it into $APPIMAGETOOL_DIR (default: a temp folder).
#
# The binary and the libraries of the neural networks go in. The first links fontconfig and freetype, which every desktop has, and loads
# Vulkan, OpenGL, X11 and Wayland at run time from the system, as it must (they come with the
# graphics driver). It runs on distributions with a glibc at least as new as the build machine's.
set -euo pipefail

BIN=$1
OUT=$2
LIBRERIE=$3
ARCH=${4:-$(uname -m)}
QUI=$(cd "$(dirname "$0")" && pwd)
RADICE=$(cd "$QUI/../.." && pwd)
ID=io.github.matteocurro0.kroma

APPDIR=$(mktemp -d)/Kroma.AppDir
mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/share/applications" "$APPDIR/usr/share/metainfo"
install -m 755 "$BIN" "$APPDIR/usr/bin/kroma"
mkdir -p "$APPDIR/usr/lib/kroma" "$APPDIR/usr/share/doc/kroma"
install -m 644 "$LIBRERIE"/*.so "$APPDIR/usr/lib/kroma/"
install -m 644 "$LIBRERIE"/*.txt "$RADICE/NOTICE" "$APPDIR/usr/share/doc/kroma/"
install -m 644 "$QUI/$ID.desktop" "$APPDIR/usr/share/applications/$ID.desktop"
install -m 644 "$QUI/$ID.metainfo.xml" "$APPDIR/usr/share/metainfo/$ID.metainfo.xml"
for n in 16 24 32 48 64 128 256 512; do
    d="$APPDIR/usr/share/icons/hicolor/${n}x${n}/apps"
    mkdir -p "$d"
    install -m 644 "$RADICE/app/icons/kroma-$n.png" "$d/$ID.png"
done
# The AppImage root needs the .desktop file, the icon and AppRun.
cp "$QUI/$ID.desktop" "$APPDIR/$ID.desktop"
cp "$RADICE/app/icons/kroma-256.png" "$APPDIR/$ID.png"
ln -s "$ID.png" "$APPDIR/.DirIcon"
cat > "$APPDIR/AppRun" <<'EOF'
#!/bin/sh
QUI=$(dirname "$(readlink -f "$0")")
exec "$QUI/usr/bin/kroma" "$@"
EOF
chmod 755 "$APPDIR/AppRun"

TOOL=$(command -v appimagetool || true)
if [ -z "$TOOL" ]; then
    DIR=${APPIMAGETOOL_DIR:-$(mktemp -d)}
    TOOL="$DIR/appimagetool-$ARCH.AppImage"
    if [ ! -x "$TOOL" ]; then
        curl -fsSL -o "$TOOL" \
            "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-$ARCH.AppImage"
        chmod 755 "$TOOL"
    fi
fi
# --appimage-extract-and-run: works where FUSE is missing (containers, CI).
ARCH=$ARCH "$TOOL" --appimage-extract-and-run --no-appstream "$APPDIR" "$OUT"
echo "AppImage: $OUT"
