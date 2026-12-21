#!/usr/bin/env bash
# Composes the five Steam library images of the launcher's shortcut from the brand files in
# crates/pgl-app/assets/brand (logo mark, wordmark, the site's pixel-art night scene) and the
# embedded font. The results are committed; run this again only when a source or the design
# changes, then look at every picture at full size (scripts/steam-art-sheet.sh).
#
#   scripts/make-steam-art.sh [output folder] [mark svg]
#       default: crates/pgl-app/assets/steam and the brand's logo-mark.svg; scripts/make-test-art.sh passes the test
#       build's violet mark (only the mark changes: the strip, the wordmark and the scene stay as they are)
#
# Needs rsvg-convert (librsvg), magick (ImageMagick 7) and oxipng. What each picture shows and
# where the sizes come from: crates/pgl-app/assets/steam/README.md.
set -euo pipefail
cd "$(dirname "$0")/.."

assets=crates/pgl-app/assets
out=${1:-$assets/steam}
mark_svg=${2:-$assets/brand/logo-mark.svg}
text_svg=$assets/brand/logo-text.svg
scene_png=$assets/brand/hero-wide.png
font=$assets/fonts/BricolageGrotesque-SemiBold.ttf

# theme.rs: BG, BRAND, MUTED.
bg='#0d0f19'
brand='#ef4444'
muted='#a9acbd'
# The red strip along the top edge, as on the community's Discord profile card.
bar=12

for tool in rsvg-convert magick oxipng; do
  command -v "$tool" >/dev/null || { echo "make-steam-art: $tool is not installed" >&2; exit 1; }
done

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$out"

# The logo mark, $1 pixels high.
mark() { rsvg-convert -h "$1" "$mark_svg" -o "$2"; }
# The PLAYERGENCY wordmark, $1 pixels wide.
wordmark() { rsvg-convert -w "$1" "$text_svg" -o "$2"; }
# The word LAUNCHER in the app's font, widely spaced, with capitals $1 pixels high. Drawn at
# four times the size and scaled down, so the spacing does not snap to whole pixels.
launcher() {
  magick -background none -fill "$muted" -font "$font" -pointsize 400 -kerning 170 \
    label:LAUNCHER -trim +repage -filter Lanczos -resize "x$(($1 * 4))" -resize 25% "$2"
}
# The night scene enlarged $1 times with whole pixels (it is pixel art: never smoothed).
scene() { magick "$scene_png" -filter point -resize "$(($1 * 100))%" "$2"; }
# Writes $1 as a plain 8-bit PNG without dates, so the same sources give the same bytes.
# $2 is PNG24 (opaque pictures) or PNG32 (logo and icon, which must keep their alpha channel).
save() {
  magick "$1" -strip -depth 8 -define png:exclude-chunks=date,time "$2:$3"
  oxipng -q -o 4 --strip safe --nc "$3"
}

# The lockup: mark, wordmark and LAUNCHER stacked. $1 = wordmark width, $2 = gravity (center
# or west: how the three lines are aligned).
lockup() {
  local w=$1 align=$2 file=$3
  mark $((w * 38 / 100)) "$tmp/l-mark.png"
  wordmark "$w" "$tmp/l-text.png"
  launcher $((w * 58 / 1000)) "$tmp/l-sub.png"
  magick -background none "$tmp/l-mark.png" \
    \( -size "1x$((w * 70 / 1000))" xc:none \) "$tmp/l-text.png" \
    \( -size "1x$((w * 56 / 1000))" xc:none \) "$tmp/l-sub.png" \
    -gravity "$align" -append +repage "$file"
}

scene 2 "$tmp/scene2.png"

# Portrait capsule 600×900: the lockup under the red strip, the whole castle below it.
lockup 440 center "$tmp/p-lockup.png"
magick -size 600x900 "xc:$bg" \
  \( "$tmp/scene2.png" -gravity east -crop 600x512+0+0 +repage \) -gravity south -composite \
  "$tmp/p-lockup.png" -gravity north -geometry +0+72 -composite \
  -fill "$brand" -draw "rectangle 0,0 599,$((bar - 1))" "$tmp/portrait.png"
save "$tmp/portrait.png" PNG24 "$out/portrait.png"

# Wide capsule 920×430: the lockup at the left, the castle running off the right edge; the
# scene fades into the background where the two meet.
lockup 376 west "$tmp/w-lockup.png"
magick -size 430x260 "gradient:${bg}ff-${bg}00" -rotate -90 "$tmp/w-fade.png"
magick -size 920x430 "xc:$bg" \
  \( "$tmp/scene2.png" -gravity northeast -crop 480x430+120+72 +repage \) -gravity east -composite \
  "$tmp/w-fade.png" -gravity northwest -geometry +420+0 -composite \
  "$tmp/w-lockup.png" -gravity west -geometry +56+6 -composite \
  -fill "$brand" -draw "rectangle 0,0 919,$((bar - 1))" "$tmp/wide.png"
save "$tmp/wide.png" PNG24 "$out/wide.png"

# Hero 3840×1240: the scene alone (Steam draws the logo over it), five times its size.
# 256 × 5 = 1280: the extra 40 rows of empty sky are cut from the top. The picture ends at the
# castle's right wall, so at the right edge the castle would stand outside the middle that
# Steam keeps in a narrow window. It is moved 480 px to the left instead, and its last 400 px
# fade into the night.
scene 5 "$tmp/scene5.png"
magick -size 1240x400 "gradient:${bg}00-${bg}ff" -rotate -90 "$tmp/h-fade.png"
magick -size 3840x1240 "xc:$bg" \
  \( "$tmp/scene5.png" -gravity southeast -crop 3360x1240+0+0 +repage \) -gravity west -composite \
  "$tmp/h-fade.png" -gravity northwest -geometry +2960+0 -composite "$tmp/hero.png"
save "$tmp/hero.png" PNG24 "$out/hero.png"

# Logo 1280×720, transparent: the centred lockup, as large as fits 1200×640.
lockup 1040 center "$tmp/g-lockup.png"
magick -size 1280x720 xc:none \( "$tmp/g-lockup.png" -resize '1200x640>' \) \
  -gravity center -composite "$tmp/logo.png"
save "$tmp/logo.png" PNG32 "$out/logo.png"

# Icon 256×256, transparent: the mark with 16 px of air.
mark 224 "$tmp/i-mark.png"
magick -size 256x256 xc:none "$tmp/i-mark.png" -gravity center -composite "$tmp/icon.png"
save "$tmp/icon.png" PNG32 "$out/icon.png"

for f in portrait wide hero logo icon; do
  magick identify -format '%f %wx%h %[channels] %B bytes\n' "$out/$f.png"
done
