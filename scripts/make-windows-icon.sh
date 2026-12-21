#!/usr/bin/env bash
# The Windows icon: the Playergency logo mark at every size Windows asks for (16 to 256), one .ico, embedded
# as icon 1 in playergency-launcher.exe (crates/pgl-app/build.rs; GPUI's window and the taskbar take icon 1, the
# shortcuts and "Installed apps" name the exe). Generated, never edited by hand; the result is committed, so a build
# needs neither tool. Needs rsvg-convert and ImageMagick 7 (`magick`), as scripts/make-steam-art.sh.
set -euo pipefail
cd "$(dirname "$0")/.."
# scripts/make-windows-icon.sh [mark svg] [out .ico] (scripts/make-test-art.sh: the test build's violet mark)
src=${1:-crates/pgl-app/assets/brand/logo-mark.svg}
out=${2:-crates/pgl-app/assets/windows/playergency.ico}
d=$(mktemp -d)
trap 'rm -rf "$d"' EXIT
pngs=()
for s in 16 20 24 32 40 48 64 128 256; do
  # A small margin so the mark does not touch the edges at 16 px.
  inner=$(( s * 15 / 16 ))
  rsvg-convert -w "$inner" -h "$inner" "$src" -o "$d/m$s.png"
  magick "$d/m$s.png" -background none -gravity center -extent "${s}x${s}" -strip "$d/$s.png"
  pngs+=("$d/$s.png")
done
magick "${pngs[@]}" -strip "$out"
echo "$out: $(stat -c %s "$out") bytes"
