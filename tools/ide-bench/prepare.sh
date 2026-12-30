#!/usr/bin/env bash
# Everything a run needs, in $IDE_BENCH_DIR (default /private/tmp/bench):
# the projects at the revisions the site's figures are of, OxIDE from its
# release, a state folder of its own for it, and the Swift helpers.
#
#   prepare.sh 0.3.16 ~/path/to/ossido ~/path/to/video-vault
#
# The last is a private project. Nothing is launched, and what's already
# there is kept: delete a folder to have it made again.
set -euo pipefail
version=$1 ossido=$2 video_vault=$3
here="$(cd "$(dirname "$0")" && pwd)"
B=${IDE_BENCH_DIR:-/private/tmp/bench}
mkdir -p "$B/src" "$B/results"

swiftc -O "$here/winwatch.swift" -o "$B/winwatch"
swiftc -O "$here/displays.swift" -o "$B/displays"

# A clone at `rev`, of what's needed to have it.
clone() { # name url rev [git clone's options…]
  local name=$1 url=$2 rev=$3
  shift 3
  [ -d "$B/src/$name" ] && return
  git clone -q "$@" "$url" "$B/src/$name"
  git -C "$B/src/$name" checkout -q "$rev"
}
clone ossido "$ossido" 96b44ff4 --no-hardlinks
clone video-vault "$video_vault" 240cac0 --no-hardlinks
clone vapor https://github.com/vapor/vapor.git 098aabf --shallow-since=2026-12-01
clone django https://github.com/django/django.git 5af01c5 --shallow-since=2026-12-05
clone vscode https://github.com/microsoft/vscode.git 1.120.0 --depth 1 --branch 1.120.0

cd "$B/src/vapor"
[ -d .build ] || swift package resolve
cd "$B/src/django"
if [ ! -d .venv ]; then
  uv venv -q --python 3.13 .venv
  VIRTUAL_ENV=$PWD/.venv uv pip install -q asgiref==3.13.0 sqlparse==0.6.1
fi
cd "$B/src/vscode"
# Its Git LFS files stay the pointers they were when the other IDEs were
# measured, before this Mac had Git LFS: with it, each `git status` writes
# hundreds of megabytes of temporary files.
if [ -z "$(git config --local filter.lfs.clean || true)" ]; then
  git config filter.lfs.process ""
  git config filter.lfs.clean cat
  git config filter.lfs.smudge cat
  git config filter.lfs.required false
  git ls-files -z ':(attr:filter=lfs)' | xargs -0 rm -f
  git checkout -q -- .
  rm -rf .git/lfs
  # (That checkout undid npm's changes to its lock file too.)
fi
[ -d node_modules ] || npm install --ignore-scripts --no-audit --no-fund

if [ ! -d "$B/OxIDE.app" ]; then
  mkdir -p "$B/dmg"
  gh release download "v$version" --repo ChildishForces/OxIDE -p '*.dmg' --dir "$B/dmg" --clobber
  mount=$(mktemp -d)
  hdiutil attach -quiet -nobrowse -readonly -mountpoint "$mount" "$B/dmg/OxIDE-$version.dmg"
  ditto "$mount/OxIDE.app" "$B/OxIDE.app"
  hdiutil detach -quiet "$mount"
fi

# This Mac's own settings, servers and consents, and no projects. Not the
# phone companion: its port is the everyday OxIDE's.
O="$HOME/Library/Application Support/OxIDE" S="$B/oxide-state"
if [ ! -d "$S" ]; then
  mkdir -p "$S"
  awk '/^\[/ { skip = ($0 == "[companion]") } !skip' "$O/settings.toml" >"$S/settings.toml"
  for f in consent.json shell-path; do [ -f "$O/$f" ] && cp "$O/$f" "$S/"; done
  for d in components downloads; do [ -d "$O/$d" ] && cp -cR "$O/$d" "$S/"; done
  printf '{\n  "version": 1,\n  "projects": []\n}\n' >"$S/trusted.json"
fi
echo "ready: OxIDE $(defaults read "$B/OxIDE.app/Contents/Info" CFBundleShortVersionString), $(du -sh "$B/OxIDE.app" | cut -f1) installed"
