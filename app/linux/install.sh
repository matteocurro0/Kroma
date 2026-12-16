#!/bin/sh
# Installs Kroma for the current user: binary in ~/.local/bin, launcher entry and icons.
set -e
here=$(cd "$(dirname "$0")" && pwd)
bin="${XDG_BIN_HOME:-$HOME/.local/bin}"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
mkdir -p "$bin" "$data/applications"
install -m 755 "$here/kroma" "$bin/kroma"
install -m 644 "$here/io.github.matteocurro0.kroma.desktop" "$data/applications/"
for size in 16 24 32 48 64 128 256 512; do
  dir="$data/icons/hicolor/${size}x${size}/apps"
  mkdir -p "$dir"
  install -m 644 "$here/icons/kroma-$size.png" "$dir/io.github.matteocurro0.kroma.png"
done
command -v update-desktop-database >/dev/null && update-desktop-database "$data/applications" || true
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q "$data/icons/hicolor" 2>/dev/null || true
echo "Kroma installed: $bin/kroma (make sure $bin is in your PATH)."
