#!/usr/bin/env bash
# The home page's pictures of OxIDE, from the documentation's own (which
# `npm run content` brings): smaller, and kept apart, as that replaces its
# folder. Run it after fetching it to bring them up to date. Needs ffmpeg.
set -euo pipefail

site="$(cd "$(dirname "$0")/.." && pwd)"
docs="$site/public/screenshots/docs"
out="$site/public/screenshots/home"
mkdir -p "$out"

for name in swiftui-preview shader-preview; do
  ffmpeg -y -loglevel error -i "$docs/$name.dark.mp4" -vf "scale=1720:-2" -an -c:v libx264 -crf 25 -preset slow -pix_fmt yuv420p -movflags +faststart "$out/$name.mp4"
  # Its first frame, shown until it plays.
  ffmpeg -y -loglevel error -i "$out/$name.mp4" -frames:v 1 -q:v 3 "$out/$name.jpg"
done
# (Without the tool window bar at its right edge.)
ffmpeg -y -loglevel error -i "$docs/pull-request-page.dark.png" -vf "crop=2104:1290:0:0" -q:v 2 "$out/pull-request.jpg"
ls -l "$out"
