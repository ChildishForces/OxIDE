#!/bin/sh
# Builds OxIDE's Java language server plugin (ADR 0019, D-463) into
# dist/oxide-lsp.jar, against the IntelliJ Community platform OxIDE
# downloads (its build is pinned below and checked), with kotlinc 2.4+ and
# a JDK 25+ on PATH:
#
#   servers/intellij-lsp/build.sh <unpacked ideaIC 2026.3.0.1>
#
# The jar is committed (D-463, the maintainer's choice): OxIDE's own build doesn't
# need the platform or kotlinc. dist/SOURCES.sha256 records what it was
# built from; oxide-lang-java's tests fail if the sources changed since.
set -eu
IDE="$1"
BUILD="IC-263.7307.353"
HERE="$(cd "$(dirname "$0")" && pwd)"
got=$(python3 -c "import json,sys; d=json.load(open(sys.argv[1])); print(d['productCode']+'-'+d['buildNumber'])" "$IDE/product-info.json")
if [ "$got" != "$BUILD" ]; then
  echo "expected the platform $BUILD, got $got" >&2
  exit 1
fi
OUT="$HERE/build"
rm -rf "$OUT" && mkdir -p "$OUT/classes" "$HERE/dist"
CP=$(find "$IDE/lib" "$IDE/plugins/java/lib" "$IDE/plugins/maven-plugin/lib" \
  "$IDE/plugins/gradle-plugin/lib" "$IDE/plugins/gradle-java-plugin/lib" -name '*.jar' | tr '\n' ':')
kotlinc -jvm-target 25 -api-version 2.2 -language-version 2.2 -no-stdlib -no-reflect \
  -nowarn -cp "$CP" -d "$OUT/classes" "$HERE"/src/main/kotlin/oxide/lsp/*.kt
cp -R "$HERE/src/main/resources/META-INF" "$OUT/classes/"
(cd "$OUT/classes" && jar cf "$HERE/dist/oxide-lsp.jar" .)
python3 "$HERE/sources-hash.py" "$HERE" > "$HERE/dist/SOURCES.sha256"
rm -rf "$OUT"
echo "built dist/oxide-lsp.jar ($(cat "$HERE/dist/SOURCES.sha256"))"
