#!/usr/bin/env bash
# One measured launch: run.sh IDE PROJECT RUN [fresh|reopen]
#   fresh: a new copy of the project at a new path (nothing of it cached).
#   reopen: run 2's copy, opened again (its caches and builds kept).
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
export IDE_BENCH_DIR=${IDE_BENCH_DIR:-/private/tmp/bench}
B=$IDE_BENCH_DIR
ide=$1 project=$2 run=$3 mode=${4:-fresh}
# A new path for every fresh run, so nothing an IDE keeps by path (Xcode's
# DerivedData, a JetBrains IDE's project caches) carries over.
if [ "$mode" = fresh ]; then
  dir=$B/proj/$project-$ide-$run
  rm -rf "$B/proj/$project-$ide-"*
  rm -rf "$HOME/Library/Developer/Xcode/DerivedData/$project-$ide-"*
  mkdir -p "$B/proj"
  cp -cR "$B/src/$project" "$dir" # an APFS clone: quick, and node_modules too
else
  dir=$B/proj/$project-$ide-2
fi
out=$B/results/$ide-$project-$run-$mode.json
case $project in
  ossido) file=$dir/crates/ossido/src/lib.rs ;;
  video-vault) file=$dir/crates/vault-core/src/lib.rs ;;
  vapor) file=$dir/Sources/Vapor/Application.swift ;;
  django) file=$dir/django/db/models/query.py ;;
  vscode) file=$dir/src/vs/editor/common/model/textModel.ts ;;
esac
jetbrains() { # the project and the file in one launch: a second command can take the first's lock
  python3 -I "$here/sample.py" "$ide" "$HOME/Applications/$1.app" "$out" -- "$dir" --line 1 "$file"
}
case $ide in
  oxide)
    python3 -I - "$B/oxide-state/trusted.json" "$dir" <<'EOF'
import json, sys
p, project = sys.argv[1:]
d = json.load(open(p))
if project not in d['projects']:
    d['projects'].append(project)
json.dump(d, open(p, 'w'), indent=2)
EOF
    BENCH_OPEN="[\"env\", \"OXIDE_STATE_DIR=$B/oxide-state\", \"$B/OxIDE.app/Contents/MacOS/oxide\", \"--line\", \"1\", \"$file\"]" \
      python3 -I "$here/sample.py" "$ide" "$B/OxIDE.app" "$out" --env "OXIDE_STATE_DIR=$B/oxide-state" -- "$dir"
    ;;
  rustrover) jetbrains RustRover ;;
  pycharm) jetbrains PyCharm ;;
  webstorm) jetbrains WebStorm ;;
  openidea)
    BENCH_OPEN="[\"$B/OpenIDEA.app/Contents/MacOS/openidea\", \"--line\", \"1\", \"$file\"]" \
      python3 -I "$here/sample.py" "$ide" "$B/OpenIDEA.app" "$out" -- "$dir"
    ;;
  xcode)
    # Xcode opens the package's folder as a document; xed then opens the file in it.
    BENCH_DOC=1 BENCH_SAME=1 BENCH_OPEN="[\"/usr/bin/xed\", \"--line\", \"1\", \"$file\"]" \
      python3 -I "$here/sample.py" "$ide" "${XCODE_APP:-/Applications/Xcode.app}" "$out" -- "$dir"
    ;;
esac
