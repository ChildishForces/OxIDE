#!/usr/bin/env bash
# The home page's feature art (scripts/art/*.toml): colour fields.
# Run by `npm run brand`; on its own, `npm run art`.
#
# The images are the colour fields alone, with their specs' halftone turned
# off: a smooth field scales cleanly to any size. The site tones them (the
# halftone's colour, as a curve), and draws a fine grain and a drafting grid
# over them, in the browser (src/lib/art-grid.ts) on the screen's own
# pixels, since lines a pixel wide baked into an image blur or break into
# moiré when it's scaled (a Retina screen scales every image).
set -euo pipefail

site="$(cd "$(dirname "$0")/.." && pwd)"
brand="${OXIDE_BRAND:-$site/../../oxide-brand}"

tmp="$(mktemp -d)"
trap 'rm -r -- "$tmp"' EXIT

for art in "$site"/scripts/art/*.toml; do
  name="$(basename "$art" .toml)"
  # Wide panels at 3:2, cards at 4:3: twice the size they're shown.
  if grep -q 'preset = "3:2"' "$art"; then size=1160; else size=600; fi

  # The spec without its halftone.
  awk '
    /^\[\[effects\]\]/ { inblock = 1; ht = 0 }
    inblock && /type = "halftone"/ { ht = 1 }
    inblock && ht && /^enabled/ { $0 = "enabled = false" }
    { print }' "$art" >"$tmp/$name.toml"

  (cd "$brand" && cargo run --release -q -p oxide-brand -- render "$tmp/$name.toml" --size "$size" -o "$tmp/$name.png")
  avifenc -q 70 -s 6 "$tmp/$name.png" "$site/public/art/$name.avif" >/dev/null
done

ls -l "$site/public/art"
