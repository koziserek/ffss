#!/usr/bin/env bash
# Makes the pictures of the MSIX package (Assets/) from the icon's artwork
# in crates/ffss-app/assets/icon: the Start menu's tile, the taskbar's and
# the list's icon, and the Store's logo, each at the sizes Windows picks
# from. The plainer drawing, icon-small.png, is used for 32 px and under,
# as for icon.ico. Run it after the artwork changes and commit what it
# writes. It needs ImageMagick.
set -euo pipefail
cd "$(dirname "$0")"
art=../../crates/ffss-app/assets/icon

magick=(magick)
command -v magick >/dev/null || magick=(convert)

rm -rf Assets
mkdir Assets
one() { # name pixels
  local src=$art/icon.png
  (( $2 <= 32 )) && src=$art/icon-small.png
  "${magick[@]}" "$src" -filter Lanczos -resize "$2x$2" -depth 8 -strip -define png:color-type=6 "Assets/$1"
}

# Scaled for the screen's zoom: 100 % and 200 %.
one Square44x44Logo.scale-100.png 44
one Square44x44Logo.scale-200.png 88
one Square150x150Logo.scale-100.png 150
one Square150x150Logo.scale-200.png 300
one StoreLogo.scale-100.png 50
one StoreLogo.scale-200.png 100
# The taskbar, the Start menu's list and Explorer ask for exact sizes; the
# "unplated" ones are drawn without a coloured plate behind them.
for px in 16 24 32 48 256; do
  one "Square44x44Logo.targetsize-$px.png" "$px"
  cp "Assets/Square44x44Logo.targetsize-$px.png" "Assets/Square44x44Logo.targetsize-${px}_altform-unplated.png"
done
ls Assets
