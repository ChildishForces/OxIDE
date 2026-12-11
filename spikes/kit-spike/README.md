# kit-spike

Demo of `oxide_ui::kit`, the AppKit-style retained widget framework (ADR 0001). It shows a split view with a 100k-row list, a detail pane with a text field and buttons, and a status bar.

```sh
cargo run --release -p kit-spike                    # interactive; ⌘⌥⇧F flashes repainted regions
cargo run --release -p kit-spike -- --verify-partial # pixel-compare partial vs full redraw
cargo run --release -p kit-spike -- --bench          # 10 s idle with a blinking caret
```

- How the framework works: [`docs/ui-kit.md`](../../docs/ui-kit.md).
- Results: [`docs/contributing/`](../../docs/contributing/README.md) D-045 to D-047.
