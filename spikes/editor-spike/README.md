# editor-spike

Phase 0 editor demo. Type in a real editor while salsa analysis runs on background threads and squiggles update live.

```sh
cargo run --release -p editor-spike                 # demo module in a generated 400-file workspace
cargo run --release -p editor-spike -- path/to.rs   # edit a real file (Cmd+S saves)
```

The toy analysis flags any `name(...)` call that doesn't resolve to a function defined in the workspace. On real Rust files that means std calls such as `Some(...)` also get flagged.

Decisions: [`docs/DECISIONS.md`](../../docs/DECISIONS.md) D-035 to D-038.
