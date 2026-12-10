# ADR 0003: A SwiftUI-style declarative layer over `kit`

- **Status:** accepted (maintainer, 2026-11-21): option **A** (SwiftUI model, with observation tracking) and **`macro_rules!` syntax** (`vstack![..]`, `hstack![..]`). Implemented in D-058.
- **Builds on:** ADR 0001 (AppKit-style retained widgets, "a declarative layer for simple views may come later"), ADR 0002 (actions)

## Context

`kit` is imperative, like AppKit: you create widgets, wire `on_click` closures that reach other widgets by `WidgetId`, and call setters (`Label::set_text`) when state changes. That's right for the editor, the project tree and other big, hand-tuned widgets, and it's what keeps damage precise.

It's laborious for the many simple views an IDE has: settings pages, dialogs, the run-configuration editor, tool-window toolbars, the welcome screen, notification balloons. IntelliJ solved the same problem with its Kotlin UI DSL (and now Jewel/Compose). We want SwiftUI's shape for these: **the view is a function of state**.

**Constraints:**
1. **It sits on top of `kit`, not beside it.** Declarative views produce ordinary widgets, so the renderer, damage tracking, blits, accessibility, focus and actions work unchanged, and a declarative settings page can sit inside an imperative split view (and vice versa: an `EditorView` inside a declarative layout).
2. **Damage stays minimal.** Changing one toggle must repaint that toggle (and anything bound to it), not the page. `--verify-partial` must stay pixel-exact.
3. **Idle stays at 0% CPU.** Nothing re-evaluates unless state changed.
4. **Rust-friendly:** no hidden global mutable state, works with rust-analyzer, reasonable compile times.

## Options

### A. SwiftUI model: `body` re-runs, the result is diffed against the last one

Views are values. A view's `body` reads state and returns a description; when state it read changes, the framework re-runs that body and **diffs** the new description against the previous one, applying only the differences as widget setter calls (`set_text`, `set_enabled`), which invalidate only what changed. Structure can change freely (`if`, `ForEach` with ids); the diff inserts and removes widgets.

```rust
struct EditorSettings;

impl View for EditorSettings {
    fn body(&self, cx: &mut ViewCx) -> impl View {
        let font_size = cx.state(|| 13.0_f32);   // @State
        let wrap = cx.state(|| false);
        vstack((
            section("Font", (
                hstack((label("Size"), stepper(font_size, 8.0..=32.0))),
                label(format!("Preview at {} pt", font_size.get())),
            )),
            toggle("Soft-wrap", wrap),
            wrap.get().then(|| label("Wraps at the right margin")),
        ))
        .padding(16.0)
    }
}
```

- **Prior art:** SwiftUI; Xilem (Linebender): a statically typed view tree whose `rebuild(prev, new)` compares fields, with no virtual DOM allocation.
- **Pros:** the SwiftUI mental model exactly; structure is just Rust control flow; easy to reason about ("what you return is what you get").
- **Cons:** each change re-runs a whole `body` (fine for settings-sized views, wasteful for big ones; split into child views, as in SwiftUI); deeply generic types mean slower compiles and long type errors.

### B. Fine-grained signals: build once, bindings update properties

The view function runs **once** and builds widgets. State lives in `Signal<T>`s; any widget property given a closure instead of a value (`label(move || format!(...))`) subscribes to the signals it reads, and when one changes only that closure re-runs and calls the setter. No diff. Dynamic structure needs explicit primitives (`dyn_view`, `for_each(keyed)`).

```rust
fn editor_settings(cx: &mut ViewCx) -> impl View {
    let font_size = cx.signal(13.0_f32);
    let wrap = cx.signal(false);
    vstack((
        section("Font", (
            hstack((label("Size"), stepper(font_size, 8.0..=32.0))),
            label(move || format!("Preview at {} pt", font_size.get())),
        )),
        toggle("Soft-wrap", wrap),
        show_if(wrap, || label("Wraps at the right margin")),
    ))
    .padding(16.0)
}
```

- **Prior art:** Floem (Lapce), Leptos, SolidJS; SwiftUI's newer `@Observable` tracking is a step in this direction.
- **Pros:** the minimum possible work per change, which maps 1:1 onto `kit`'s precise invalidation; no diffing; cheap for big views too.
- **Cons:** less like SwiftUI: you must remember which arguments are live (`move ||`) and which are fixed; conditional and list structure goes through special primitives; signal lifetimes need an owner (a reactive scope) to avoid leaks.

### C. Builder DSL only, no state model

Sugar over `WidgetTree` construction (`vstack((label("x"), button("OK").on_click(…)))`) that returns `WidgetId`s; state changes stay imperative through setters.

- **Pros:** tiny, no new concepts, ready in a day.
- **Cons:** not declarative: the hard part (keeping UI in sync with state) is still manual. Doesn't meet the goal.

## Recommendation: A, with observation tracking

SwiftUI's model (A) is what was asked for, and it's the better developer experience: structure is ordinary Rust (`if`, `match`, iterators), with no "is this argument live?" rule. Its cost (re-running a body) is bounded by doing what modern SwiftUI does:

- **Observation decides *which* bodies re-run:** reading `state.get()` during `body` records a dependency; changing that state re-runs only the bodies that read it, not the whole tree. Idle: nothing runs.
- **A typed diff decides *what* changes:** `rebuild` compares old and new values per field and calls only the setters that differ, which then invalidate only their own rects. Changing one label's text repaints that label.
- **Identity** is structural position, plus `.id(key)` for list items (`ForEach`), as in SwiftUI. State lives with the identity, so it survives re-renders and is dropped when the view goes away.
- **Escape hatches both ways:** `widget(EditorView::new(..))` embeds any imperative widget; `kit::hosting(tree, parent, view)` (`NSHostingView`) embeds a declarative view in an imperative tree.
- **Actions:** `button("Save").action(actions::SAVE_ALL)` sends an action along the responder chain (ADR 0002), as SwiftUI's commands and AppKit's target/action do; closures are also allowed.

## Second question: syntax

1. **Plain functions and tuples (recommended):** `vstack((label("a"), toggle("b", x)))`, with modifiers as methods (`.padding(16.0)`). No macros: rust-analyzer completes everything and errors point at real code. Tuples up to ~12 children; more via `vec`/iterators.
2. **A `macro_rules!` sugar:** `vstack![label("a"), toggle("b", x)]`. Slightly lighter, worse tooling inside the macro.
3. **A proc-macro DSL** (`view! { VStack { Label("a") } }`, like Dioxus' `rsx!`): closest to SwiftUI's look, but a custom language: poor rust-analyzer support inside, slower builds, harder errors.

## Decision

Option A as recommended, with the maintainer choosing `macro_rules!` sugar for the syntax. The macros expand to plain functions over tuples (`vstack![a, b]` is `vstack((a, b))`), so the functions stay available and the macro layer stays thin. Leaf views are plain functions with modifier methods (`label("x").secondary()`, `.padding(16.0)`).

## Consequences

- New module `oxide_ui::kit::view` (the `View` trait, state, observation, diff, hosting) plus declarative wrappers for the existing widgets (`label`, `button`, `text_field`, `toggle`, `vstack`/`hstack`/`spacer`/`divider`, `embed`), with a new kit `Toggle` widget. Lists and scroll views come next.
- Widgets gain the fine-grained setters the diff needs, each invalidating only its own rect.
- Verified with `kit-spike --verify-partial` (a declarative settings page in the demo) and unit tests asserting that one state change produces exactly the expected setter calls and damage rects.
