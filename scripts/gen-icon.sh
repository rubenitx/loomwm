#!/usr/bin/env bash
# Regenerates crates/loomwm/resources/loomwm.ico from assets/logo.svg.
# Needs rsvg-convert and ImageMagick.
set -euo pipefail
cd "$(dirname "$0")/.."
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
for size in 16 24 32 48 64 128 256; do
  rsvg-convert -w "$size" -h "$size" assets/logo.svg -o "$tmp/$size.png"
done
convert "$tmp"/{16,24,32,48,64,128,256}.png crates/loomwm/resources/loomwm.ico
rsvg-convert -w 512 -h 512 assets/logo.svg -o assets/logo.png
