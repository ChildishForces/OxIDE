#!/usr/bin/env bash
# The home page's screenshot: OxIDE headless (`--snapshot`) on a copy of its
# axum-service fixture (never the fixture itself: the workbench saves files),
# with a data folder of its own, waiting for rust-analyzer's hints; then the
# window's traffic lights drawn on, and saved as public/screenshots/editor.jpg.
# At 2x whatever this Mac's screen (OXIDE_SNAPSHOT_SCALE), as the lights are
# drawn for.
#
#   npm run screenshot                 # OxIDE built first, with
#                                      # `cargo build --release -p oxide-app`
set -euo pipefail

site="$(cd "$(dirname "$0")/.." && pwd)"
repo="$(cd "$site/.." && pwd)"
oxide="$repo/target/release/oxide"
[[ -n "${CARGO_TARGET_DIR:-}" && -x "$CARGO_TARGET_DIR/release/oxide" ]] && oxide="$CARGO_TARGET_DIR/release/oxide"
if [[ ! -x "$oxide" ]]; then
  echo "screenshot: no $oxide (cargo build --release -p oxide-app in $repo)" >&2
  exit 2
fi

# Its real path (/private/var/…), so OxIDE, which shows paths under the home
# folder as `~`, shows the project as `~/code/todo-service` with HOME there.
work="$(cd "$(mktemp -d)" && pwd -P)"
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/state" "$work/home/code"
project="$work/home/code/todo-service"
rsync -a --exclude target "$repo/fixtures/axum-service/" "$project/"
# In English (US), and Rust analyzed by rust-analyzer, installed with Rust,
# as OxIDE's own documentation screenshots have it: Rust Glancer, the
# default, would first ask to download.
printf '[appearance]\nlanguage = "en-US"\n[rust]\nserver = "rust-analyzer"\n' >"$work/state/settings.toml"

# The real toolchains, wherever HOME points for the snapshot.
cargo_home="${CARGO_HOME:-$HOME/.cargo}"
rustup_home="${RUSTUP_HOME:-$HOME/.rustup}"
# Builds (rust-analyzer's) outside the project, so no target/ shows in it.
HOME="$work/home" CARGO_HOME="$cargo_home" RUSTUP_HOME="$rustup_home" CARGO_TARGET_DIR="$work/cargo-target" \
  OXIDE_STATE_DIR="$work/state" OXIDE_SNAPSHOT_SCALE=2 OXIDE_SNAPSHOT_SIZE=1400x900 OXIDE_SNAPSHOT_WAIT="${WAIT:-16}" \
  "$oxide" --snapshot "$work/shot.png" "$project" "$project/src/routes/todos.rs"
swift "$site/scripts/traffic-lights.swift" "$work/shot.png" "$work/lights.png" 2
mkdir -p "$site/public/screenshots"
sips -s format jpeg -s formatOptions 84 -Z 2400 "$work/lights.png" --out "$site/public/screenshots/editor.jpg" >/dev/null
echo "public/screenshots/editor.jpg: $(sips -g pixelWidth -g pixelHeight "$site/public/screenshots/editor.jpg" | tail -2 | awk '{print $2}' | paste -sd x -)"
