# core-spike

Phase 0 spike for the threading and incremental-computation model, built on salsa over a generated workspace of about 1.3M lines.

```sh
cargo run --release -p core-spike                 # benchmark report
cargo run --release -p core-spike -- --files 500  # smaller workspace
cargo test -p core-spike                          # incrementality tests
```

- Walkthrough: [`docs/core.md`](../../docs/core.md).
- Decisions and results: [`docs/contributing/`](../../docs/contributing/README.md), D-029 to D-034 and "Spike 3 results".
