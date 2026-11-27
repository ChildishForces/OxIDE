#!/bin/sh
# Builds the spike's IntelliJ plugin with kotlinc against an IntelliJ
# Community platform (D-461): build.sh <ideaIC dir> <plugins dir>.
set -eu
IDE="$1"; PLUGINS="$2"
HERE="$(cd "$(dirname "$0")" && pwd)"
OUT="$HERE/build"
rm -rf "$OUT" && mkdir -p "$OUT/classes"
CP=$(find "$IDE/lib" "$IDE/plugins/java/lib" "$IDE/plugins/maven-plugin/lib" "$IDE/plugins/gradle-plugin/lib" "$IDE/plugins/gradle-java-plugin/lib" -name '*.jar' | tr '\n' ':')
kotlinc -jvm-target 25 -api-version 2.2 -language-version 2.2 -no-stdlib -no-reflect \
  -cp "$CP" -d "$OUT/classes" "$HERE"/src/main/kotlin/oxide/lsp/*.kt
cp -R "$HERE/src/main/resources/META-INF" "$OUT/classes/"
(cd "$OUT/classes" && jar cf "$OUT/oxide-lsp.jar" .)
rm -rf "$PLUGINS/oxide-lsp" && mkdir -p "$PLUGINS/oxide-lsp/lib"
cp "$OUT/oxide-lsp.jar" "$PLUGINS/oxide-lsp/lib/"
echo "built $OUT/oxide-lsp.jar"
