#!/usr/bin/env bash
# Makes the files the desktop build embeds from the artwork that draw.py
# draws: icon.png, a window split into three panes on a squircle, at
# 1024 px, and icon-small.png, a plainer drawing of it that 32 px and
# under are made from, so that a small icon stays sharp.
#
#   icon-256.png  the window, taskbar and dock icon, and the one installed
#                 for Linux desktops
#   icon.ico      the icon of ffss-app.exe, in the sizes Windows asks for
#   icon.icns     the icon of ffss.app, in the sizes macOS asks for
#
# Run it after draw.py and commit what both wrote. It needs ImageMagick
# and Python 3 (`nix shell nixpkgs#imagemagick nixpkgs#python3` brings them).
set -euo pipefail
cd "$(dirname "$0")"

# ImageMagick 7 is one program, `magick`; version 6 has `convert` and `identify`.
magick=(magick) identify=(magick identify)
command -v magick >/dev/null || { magick=(convert) identify=(identify); }

size=$("${identify[@]}" -format '%w %h' icon.png)
read -r w h <<< "$size"
[[ "$w" == "$h" ]] || { echo "icon.png is ${w}x${h}; it has to be square." >&2; exit 1; }
(( w >= 256 )) || { echo "icon.png is only ${w} px; it has to be 256 px or larger." >&2; exit 1; }

# Each size as a PNG: the small drawing for 32 px and under.
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
for px in 16 24 32 48 64 128 256 512 1024; do
  art=icon.png
  (( px <= 32 )) && art=icon-small.png
  "${magick[@]}" "$art" -filter Lanczos -resize "${px}x${px}" -depth 8 -strip -define png:color-type=6 "$work/$px.png"
done

cp "$work/256.png" icon-256.png
"${magick[@]}" "$work"/{256,64,48,32,24,16}.png icon.ico

# An .icns file is a list of PNGs, each under a four-letter name for its
# size: 16 to 512 points, each also at twice the pixels. Written here and
# not with a Mac's iconutil, so that this runs on Linux too.
python3 - "$work" icon.icns <<'PY'
import struct, sys
work, out = sys.argv[1:]
# name, pixels: icp4 16pt, ic11 16pt@2x, icp5 32pt, ic12 32pt@2x, ic07 128pt,
# ic13 128pt@2x, ic08 256pt, ic14 256pt@2x, ic09 512pt, ic10 512pt@2x.
entries = [(b"icp4", 16), (b"ic11", 32), (b"icp5", 32), (b"ic12", 64), (b"ic07", 128),
           (b"ic13", 256), (b"ic08", 256), (b"ic14", 512), (b"ic09", 512), (b"ic10", 1024)]
body = b""
for name, px in entries:
    png = open(f"{work}/{px}.png", "rb").read()
    body += name + struct.pack(">I", len(png) + 8) + png
open(out, "wb").write(b"icns" + struct.pack(">I", len(body) + 8) + body)
PY
ls -l icon-256.png icon.ico icon.icns
