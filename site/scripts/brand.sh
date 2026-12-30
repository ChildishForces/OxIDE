#!/usr/bin/env bash
# OxIDE's icon on the site: public/brand/, the favicon and the touch icon.
# The shaped icons are compiled from the app's own Icon Composer bundle
# (../packaging/macos/OxideLogo.icon) by actool, as the app's are; the
# square artwork (the home page's hero, the share image) is rendered from
# the release's gradient spec in oxide-brand, checked out beside this repository, with the bundle's mark,
# unshaped. The home page's feature art is rendered from scripts/art/.
#
#   npm run brand                                  # the newest spec in
#                                                  # ../../oxide-brand/releases/
#   npm run brand -- ../../oxide-brand/releases/0.2.toml
set -euo pipefail

site="$(cd "$(dirname "$0")/.." && pwd)"
repo="$(cd "$site/.." && pwd)"
brand="${OXIDE_BRAND:-$site/../../oxide-brand}"
spec="${1:-$(ls "$brand"/releases/*.toml | sort -V | tail -1)}"
spec="$(cd "$(dirname "$spec")" && pwd)/$(basename "$spec")"
echo "icon: $repo/packaging/macos/OxideLogo.icon"
echo "art:  $spec"

tmp="$(mktemp -d)"
trap 'rm -r -- "$tmp"' EXIT

# The shaped icon, as macOS draws it (glass, shadow, margins).
xcrun actool "$repo/packaging/macos/OxideLogo.icon" --compile "$tmp" \
  --platform macosx --minimum-deployment-target 14.0 --app-icon OxideLogo \
  --output-partial-info-plist "$tmp/partial.plist" >/dev/null
iconutil -c iconset "$tmp/OxideLogo.icns" -o "$tmp/icon.iconset"
cp "$tmp/icon.iconset/icon_128x128@2x.png" "$site/public/brand/oxide-256.png"
cp "$tmp/icon.iconset/icon_16x16@2x.png" "$site/public/favicon-32.png"
sips -Z 64 "$tmp/icon.iconset/icon_128x128@2x.png" --out "$site/public/brand/oxide-64.png" >/dev/null
sips -Z 180 "$tmp/icon.iconset/icon_128x128@2x.png" --out "$site/public/apple-touch-icon.png" >/dev/null

# The square artwork: the page rounds and shadows it itself.
(cd "$brand" && cargo run --release -q -p oxide-brand -- preview "$spec" --square --mark "$repo/packaging/macos/OxideLogo.icon/Assets/mark.svg" --size 1024 -o "$tmp/art.png")
sips -s format jpeg -s formatOptions 88 "$tmp/art.png" --out "$site/public/brand/oxide-og.jpg" >/dev/null
sips -Z 640 -s format jpeg -s formatOptions 88 "$tmp/art.png" --out "$site/public/brand/oxide-art-640.jpg" >/dev/null

# The home page's feature art: its own script (npm run art).
OXIDE_BRAND="$brand" "$site/scripts/art.sh"

ls -l "$site/public/brand" "$site/public/favicon-32.png" "$site/public/apple-touch-icon.png"
