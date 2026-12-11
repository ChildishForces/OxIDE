# plugin-spike

Phase 0 spike for WebAssembly component plugins on wasmtime. It loads `plugins/todo-inspection` through the Phase 0 draft interface, kept here in `wit/oxide-plugin.wit` (the product's v1 is the repository's `wit/`, ADR 0018) and measures startup time, call overhead, throughput, runaway-plugin interruption and memory.

```sh
rustup target add wasm32-wasip2   # once
cargo build --release --target wasm32-wasip2 --manifest-path plugins/todo-inspection/Cargo.toml
cargo run --release -p plugin-spike
```

Results and decisions: [`docs/contributing/`](../../docs/contributing/README.md) D-043.
