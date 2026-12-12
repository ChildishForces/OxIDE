# render-spike

Phase 0 spike for `oxide-render`. It renders a synthetic 100k-line file in a JetBrains-like shell and measures frame pacing. The findings are in [`docs/contributing/performance-verification.md`](../../docs/contributing/performance-verification.md) ("Spike 1 results") and [`docs/contributing/rendering.md`](../../docs/contributing/rendering.md).

```sh
cargo run --release -p render-spike                       # interactive
cargo run --release -p render-spike -- --bench 10         # 10 s benchmark, prints report
cargo run --release -p render-spike -- --snapshot out.png --popup   # headless PNG
```

Interactive keys:

| Key | Action |
|---|---|
| `Cmd+1` | toggle tool window |
| `P` | toggle popup |
| `↑` / `↓` | move the current line |
| `PgUp` / `PgDn` | fling |
| `Esc` | quit |
