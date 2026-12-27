#!/bin/sh
set -eu

if [ "$#" -ne 3 ]; then
  echo "usage: $0 <binary> <version> <output-dir>" >&2
  exit 2
fi

binary=$1
version=$2
out=$3
script_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
app="$out/bkmrk.app"

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
install -m 755 "$binary" "$app/Contents/MacOS/bkmrk"
sed "s/__VERSION__/$version/g" "$script_dir/Info.plist" > "$app/Contents/Info.plist"

iconset=$(mktemp -d "${TMPDIR:-/tmp}/bkmrk.iconset.XXXXXX")
trap 'rm -rf "$iconset"' EXIT
for size in 16 32 128 256 512; do
  sips -z "$size" "$size" "$script_dir/icon.png" \
    --out "$iconset/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  sips -z "$double" "$double" "$script_dir/icon.png" \
    --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/AppIcon.icns"

codesign --force --deep --sign - "$app"
