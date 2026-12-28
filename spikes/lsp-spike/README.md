# lsp-spike: stock rust-analyzer over LSP (D-065)

Runs the `rust-analyzer` on PATH (rustup's) as an LSP server and replays the scenario of `ra-spike` (rust-analyzer in-process, since removed; in git history at `b3fcb7ed`) through it, to measure what the process boundary costs: time until the server is quiescent (loaded + primed), diagnostics for the open file (pull), completion (cold, warm), five edits (didChange, then completion and diagnostics), message sizes, and the server's resident memory.

```sh
cargo run --release -p lsp-spike                                   # fixtures/axum-service, src/routes/todos.rs, "state."
cargo run --release -p lsp-spike -- DIR FILE_IN_DIR COMPLETE_AFTER
```

Settings match `ra-spike`'s: cache priming on, `checkOnSave` off (no `cargo check`), experimental diagnostics off. The client is a minimal hand-written JSON-RPC loop over stdio (`serde_json` only); it answers `workspace/configuration` and ignores other server requests.
