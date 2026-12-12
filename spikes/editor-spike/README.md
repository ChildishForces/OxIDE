# editor-spike

Phase 0 editor demo. Type in a real editor while salsa analysis runs on background threads and squiggles update live.

```sh
cargo run --release -p editor-spike                 # demo module in a generated 400-file workspace
cargo run --release -p editor-spike -- path/to.rs   # edit a real file (Cmd+S saves)
cargo run --release -p editor-spike -- fixtures/axum-service/src/routes/todos.rs   # rust-analyzer
```

**rust-analyzer mode (D-068):** a file inside a Cargo workspace, with `rust-analyzer` on PATH, is analysed by rust-analyzer over LSP (`oxide-lsp`):
- real diagnostics (pulled after each edit; only those for the version on screen are shown);
- completion after identifier characters, `.` and `::`, sorted by rust-analyzer's relevance, with signatures;
- indexing progress, readiness and latencies in the status bar;
- the Project tool window shows the workspace root.

`OXIDE_LOG_LSP=1` logs readiness, each diagnostics result and each completion; `OXIDE_LSP_TRACE=1` logs every LSP message.

**Demo mode** (no Cargo workspace): the toy salsa analysis flags any `name(...)` call that doesn't resolve to a function defined in the workspace. On real Rust files that means std calls such as `Some(...)` also get flagged.

Decisions: [`docs/contributing/`](../../docs/contributing/README.md) D-035 to D-038, D-068.
