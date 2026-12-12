#!/usr/bin/env bash
# Regenerate the raster icons from assets/icon.svg and assets/tray.svg. Run from the repo root after changing the icon.
# Needs: rsvg-convert (librsvg2-bin), ImageMagick, png2icns (icnsutils).
set -euo pipefail
tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' EXIT
for s in 16 24 32 48 64 128 256 512 1024; do rsvg-convert -w "$s" -h "$s" assets/icon.svg -o "$tmp/$s.png"; done
# 128 px: a 256 px window icon exceeds the X11 request size limit and is silently dropped.
cp "$tmp/128.png" assets/icon-128.png
rsvg-convert -w 128 -h 128 assets/tray.svg -o assets/tray-128.png
magick "$tmp"/{16,24,32,48,64,256}.png packaging/windows/icon.ico
png2icns packaging/macos/icon.icns "$tmp"/{16,32,128,256,512,1024}.png >/dev/null
