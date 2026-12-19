#!/usr/bin/env bash
# The Steam artwork drift check (run by scripts/check.sh): the five committed pictures in
# crates/pgl-app/assets/steam must be exactly what scripts/make-steam-art.sh makes from their
# sources. The same bytes come out only with the tool versions recorded in that folder's
# README ("Tool versions"), so without a tool, or with another version, the check is skipped
# with a note: it never fails for a machine's tools, only for pictures that drifted.
set -euo pipefail
cd "$(dirname "$0")/.."

art=crates/pgl-app/assets/steam
readme=$art/README.md

skip() { echo "steam art: drift check skipped: $*"; exit 0; }

versions=()
for tool in rsvg-convert magick oxipng; do
  command -v "$tool" >/dev/null || skip "$tool is not installed"
  case $tool in
    rsvg-convert) v=$(rsvg-convert --version | awk '{print $3}') ;;
    magick) v=$(magick --version | awk 'NR == 1 {print $3}') ;;
    oxipng) v=$(oxipng --version | awk '{print $2}') ;;
  esac
  grep -qxF -- "- \`$tool\` $v" "$readme" || skip "$tool $v is not the version the pictures were made with ($readme)"
  versions+=("$tool $v")
done

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
scripts/make-steam-art.sh "$tmp" >/dev/null
drift=0
for f in portrait wide hero logo icon; do
  cmp -s "$tmp/$f.png" "$art/$f.png" || { echo "steam art: $art/$f.png differs from what make-steam-art.sh makes" >&2; drift=1; }
done
[ "$drift" = 0 ] || { echo "steam art: run scripts/make-steam-art.sh, look at the pictures, commit them" >&2; exit 1; }
echo "steam art: the five pictures match their sources (${versions[*]})"
