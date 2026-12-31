#!/usr/bin/env bash
# OxIDE alone, on every project: a warm-up, two fresh copies, one reopened.
# Leave the Mac alone while it runs, its display on.
#   oxide.sh [PROJECT…]
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
log=${IDE_BENCH_DIR:-/private/tmp/bench}/results/schedule.log
step() {
  echo "== $(date +%H:%M:%S) $*" | tee -a "$log"
  "$here/run.sh" "$@" 2>&1 | tee -a "$log"
  sleep 5
}
[ $# -gt 0 ] || set -- ossido video-vault django vscode vapor
for project; do
  step oxide "$project" warmup fresh
  step oxide "$project" 1 fresh
  step oxide "$project" 2 fresh
  step oxide "$project" 2 reopen
done
echo "== $(date +%H:%M:%S) done" | tee -a "$log"
