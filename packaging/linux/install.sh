#!/bin/sh
set -eu
src=$(cd "$(dirname "$0")" && pwd)
bin="$HOME/.local/bin/bkmrk"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
desktop="$data/applications/dev.bkmrk.bkmrk.desktop"
icon="$data/icons/hicolor/scalable/apps/dev.bkmrk.bkmrk.svg"

if [ "${1:-}" = "--uninstall" ]; then
  rm -f "$bin" "$desktop" "$icon"
  echo "bkmrk removed. Your library was kept."
  exit 0
fi

install -Dm755 "$src/bkmrk" "$bin"
install -Dm644 "$src/dev.bkmrk.bkmrk.desktop" "$desktop"
# Full path, so the launcher works without ~/.local/bin in PATH
sed -i "s|^Exec=.*|Exec=\"$bin\"|" "$desktop"
install -Dm644 "$src/dev.bkmrk.bkmrk.svg" "$icon"
echo "Installed to $bin"
