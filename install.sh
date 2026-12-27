#!/bin/sh
set -e
data="${XDG_DATA_HOME:-$HOME/.local/share}"

cargo install --path . --root "$HOME/.local"
install -Dm644 packaging/linux/dev.bkmrk.bkmrk.desktop \
  "$data/applications/dev.bkmrk.bkmrk.desktop"
install -Dm644 packaging/linux/dev.bkmrk.bkmrk.svg \
  "$data/icons/hicolor/scalable/apps/dev.bkmrk.bkmrk.svg"
