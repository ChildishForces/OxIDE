#!/bin/sh
# Build the HTTP Client's script engine (D-830) into dist/http_scripts.wasm
# and record what it was built from (dist/SOURCES.sha256; oxide-lang-http's
# tests fail if the sources changed since). Needs the wasm32-wasip2 target.
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
cd "$HERE"
CARGO_TARGET_DIR="$HERE/target" cargo build --release --target wasm32-wasip2
cp target/wasm32-wasip2/release/oxide_http_scripts.wasm dist/http_scripts.wasm
cat Cargo.toml Cargo.lock wit/scripts.wit src/*.rs src/*.js | shasum -a 256 | cut -d' ' -f1 > dist/SOURCES.sha256
ls -l dist/http_scripts.wasm
echo "sources $(cat dist/SOURCES.sha256)"
