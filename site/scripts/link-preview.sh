#!/usr/bin/env bash
# The picture a link to the site shows in other apps: scripts/link-preview.html,
# drawn by a headless Chromium, as public/brand/link-preview.jpg.
#
#   npm run link-preview               # Google Chrome
#   CHROME=/path/to/chromium npm run link-preview
set -euo pipefail

site="$(cd "$(dirname "$0")/.." && pwd)"
chrome="${CHROME:-/Applications/Google Chrome.app/Contents/MacOS/Google Chrome}"
if [[ ! -x "$chrome" ]]; then
  echo "link-preview: no browser at $chrome (set CHROME)" >&2
  exit 2
fi

tmp="$(mktemp -d)"
trap 'rm -r -- "$tmp"' EXIT

"$chrome" --headless --use-mock-keychain --user-data-dir="$tmp/profile" --allow-file-access-from-files \
  --hide-scrollbars --force-device-scale-factor=1 --window-size=1200,630 --virtual-time-budget=5000 \
  --screenshot="$tmp/shot.png" "file://$site/scripts/link-preview.html" 2>/dev/null
sips -s format jpeg -s formatOptions 88 "$tmp/shot.png" --out "$site/public/brand/link-preview.jpg" >/dev/null
echo "public/brand/link-preview.jpg: $(sips -g pixelWidth -g pixelHeight "$site/public/brand/link-preview.jpg" | tail -2 | awk '{print $2}' | paste -sd x -)"
