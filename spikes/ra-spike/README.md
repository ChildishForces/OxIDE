# ra-spike: rust-analyzer in-process (ADR 0004, D-063)

Loads a Cargo workspace through the `ra_ap_*` crates (rust-analyzer 0.0.358) and measures what an editor needs: workspace load, cache priming, diagnostics, completion, and the cost of typing (apply an edit, then diagnostics and completion). It also runs one of our own salsa queries (`core-spike`) in the same process.

```sh
cargo run --release -p ra-spike                       # this repo, crates/oxide-editor/src/lib.rs
cargo run --release -p ra-spike -- fixtures/axum-service src/routes/todos.rs "state."   # a typical service (D-064)
cargo run --release -p ra-spike -- DIR FILE_IN_DIR [COMPLETE_AFTER]                      # any workspace
RA_SPIKE_VERBOSE=1       # load/priming progress and the diagnostics found
RA_SPIKE_NO_PRIME=1      # skip priming (queries compute on demand)
RA_SPIKE_EXPERIMENTAL=1  # enable rust-analyzer's experimental diagnostics (off by default, as in rust-analyzer)
```

- Needs Rust **1.98** (`ra_ap_*` track the latest stable), so this crate declares its own `rust-version`.
- All `ra_ap_*` crates are pinned to `=0.0.358`. Upstream publishes weekly with breaking changes.
- `unicode-properties` is held at 0.1.4 in `Cargo.lock`: `ra_ap_hir_def` pins `unicode-ident = 1.0.24` (Unicode 17), and `ra-ap-rustc_lexer` fails to compile if the two crates disagree.
- **Drop every `Analysis` snapshot before `apply_change`**: a write waits for all snapshots, so holding one deadlocks.
