#!/bin/sh
# Build the component and put it where plugin.toml says.
set -e
cd "$(dirname "$0")"
CARGO_TARGET_DIR=target cargo build --release --target wasm32-wasip2
cp target/wasm32-wasip2/release/rainbow_brackets.wasm rainbow_brackets.wasm
ls -l rainbow_brackets.wasm
