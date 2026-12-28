# axum-service (fixture)

A small, realistic Axum service (a todo API over an in-memory store: routes, extractors, error type, shared state) used to measure rust-analyzer inside OxIDE on a typical project rather than on OxIDE itself. See `spikes/lsp-spike` and D-064 in `docs/contributing/`.

```sh
cargo run --release -p lsp-spike -- fixtures/axum-service src/routes/todos.rs "state."
```

It's its own Cargo workspace (excluded from OxIDE's). `cargo run` starts it on 127.0.0.1:3000.
