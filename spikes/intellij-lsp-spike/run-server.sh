#!/bin/sh
# Starts the spike's server over stdio (D-461). Expects the platform and
# the plugin as the README sets them up, under SPIKE (~/.cache/oxide-spike).
SPIKE="${SPIKE:-$HOME/.cache/oxide-spike}"
JDK="${OXIDE_SPIKE_JDK:-/opt/homebrew/opt/openjdk/libexec/openjdk.jdk/Contents/Home}"
HERE="$(cd "$(dirname "$0")" && pwd)"
IDEA_JDK="$JDK" exec python3 -I "$HERE/tools/launch.py" "$SPIKE/ideaIC" "$SPIKE/home" \
  -Didea.trust.all.projects=true -Doxide.jdk="$JDK" \
  -Xmx1g -XX:ReservedCodeCacheSize=240m -XX:+UseSerialGC -- oxide-lsp
