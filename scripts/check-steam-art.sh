#!/usr/bin/env bash
# The Steam artwork drift check (run by scripts/check.sh): the five committed pictures in
# crates/pgl-app/assets/steam must be exactly what scripts/make-steam-art.sh makes from their
# sources, and the test build's five in assets/steam-test what it makes from the test mark
# (scripts/make-test-art.sh), whose brand-test/logo-mark.svg must be the brand mark with only its red replaced. The
# same bytes come out only with the tool versions recorded in each folder's README ("Tool versions"), so without a
# tool, or with another version, that set's check is skipped with a note: it never fails for a machine's tools, only
# for pictures that drifted.
set -euo pipefail
cd "$(dirname "$0")/.."

a=crates/pgl-app/assets
# The test mark is derived text: checked with no tools at all.
want=$(sed 's/fill="#EF4444"/fill="#9368F8"/g' "$a/brand/logo-mark.svg")
[ "$want" = "$(cat "$a/brand-test/logo-mark.svg")" ] || { echo "steam art: $a/brand-test/logo-mark.svg is not the brand mark in the test violet: run scripts/make-test-art.sh" >&2; exit 1; }

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fail=0
check_set() {  # FOLDER MARK
  local art=$1 mark=$2 readme=$1/README.md tool v versions=()
  for tool in rsvg-convert magick oxipng; do
    command -v "$tool" >/dev/null || { echo "steam art: $art: drift check skipped: $tool is not installed"; return 0; }
    case $tool in
      rsvg-convert) v=$(rsvg-convert --version | awk '{print $3}') ;;
      magick) v=$(magick --version | awk 'NR == 1 {print $3}') ;;
      oxipng) v=$(oxipng --version | awk '{print $2}') ;;
    esac
    grep -qxF -- "- \`$tool\` $v" "$readme" || { echo "steam art: $art: drift check skipped: $tool $v is not the version the pictures were made with ($readme)"; return 0; }
    versions+=("$tool $v")
  done
  local out=$tmp/$(basename "$art") drift=0 f
  scripts/make-steam-art.sh "$out" "$mark" >/dev/null
  for f in portrait wide hero logo icon; do
    cmp -s "$out/$f.png" "$art/$f.png" || { echo "steam art: $art/$f.png differs from what make-steam-art.sh makes" >&2; drift=1; }
  done
  if [ "$drift" != 0 ]; then
    echo "steam art: run scripts/make-steam-art.sh (or make-test-art.sh), look at the pictures, commit them" >&2; fail=1
  else
    echo "steam art: $art: the five pictures match their sources (${versions[*]})"
  fi
}
check_set "$a/steam" "$a/brand/logo-mark.svg"
check_set "$a/steam-test" "$a/brand-test/logo-mark.svg"
exit "$fail"
