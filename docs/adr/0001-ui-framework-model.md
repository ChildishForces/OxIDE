# ADR 0001: UI framework model

- **Status:** **accepted: Option B, AppKit-style retained widgets** (maintainer, 2026-11-21). See "Decision" at the end; it supersedes the recommendation below.
- **Date:** 2026-11-20 (proposed); 2026-11-21 (accepted)

## Context

Phase 0 built three UIs on `oxide-ui` with no framework: a render spike, a 108k-node tree, and an editor. Each view is a struct that receives raw winit events, lays itself out with hand-written rectangles, and repaints the whole scene every frame. The spikes showed:

- **Repainting everything is cheap.** It takes 0.05–0.6 ms of CPU per frame (render, UI and editor spikes), so the model doesn't need to cache layout or paint for performance. Partial redraw can come later.
- **The pain is plumbing, not performance:**
  - every view re-implements hit-testing, focus, hover, scroll and clipping;
  - accessibility nodes are built by hand, separately from what's painted;
  - popups and tooltips need manual layer management;
  - layout is done by hand.
- **An IDE needs:**
  - hundreds of compound widgets: trees, tables, tabs, tool-window docking, forms, popups, completion lists, diff views;
  - consistent keyboard focus and shortcut routing (IntelliJ's action system);
  - accessibility for all of it;
  - theming from `.theme.json`.

The decision is how widgets are structured, laid out, drawn and wired to input. Everything after Phase 0 is built on it, so it is expensive to change.

## Options

### A. GPUI-style: retained state entities + per-frame element trees *(recommended)*

State lives in long-lived **entities** (views, models) with stable IDs. Each frame, a view's `render()` returns a cheap **element tree**: plain data describing boxes, text and children with styles. The framework then:
1. lays the tree out with **taffy** (flexbox and grid);
2. paints it into our existing `Scene`;
3. records hitboxes, so input goes to whatever is under the cursor or has focus;
4. derives the AccessKit tree from elements that carry roles and IDs.

```rust
impl Render for ProjectView {
    fn render(&mut self, cx: &mut ViewCx<Self>) -> impl IntoElement {
        div().flex_col().size_full().bg(theme.panel)
            .child(search_field(&self.search))
            .child(virtual_list(self.rows.len(), ROW_H, |row, cx| {
                tree_row(&self.rows[row]).on_click(cx.listener(Self::select))
            }))
    }
}
```

- **Pros:**
  - matches what we already do, a full scene rebuild per frame, so it doesn't fight the renderer;
  - proven at IDE scale by Zed;
  - no widget-tree synchronization bugs;
  - virtualized lists are natural;
  - stable element IDs give accessibility and focus a consistent identity.
- **Cons:**
  - allocates an element tree every frame, which needs arena allocation to stay cheap;
  - stateful widgets (text fields, scroll positions) need explicit ID-keyed state storage;
  - we write the framework ourselves, roughly 6–10k lines to reach a usable core.

### B. Retained widget tree (Swing, Masonry, AppKit style)

Widgets are persistent objects in a tree. Each widget owns its state and has `layout()`, `paint()` and `on_event()` methods. Changes mark widgets dirty, and relayout or repaint happens incrementally.

- **Pros:**
  - closest to IntelliJ's Swing code, so porting UI logic from CE is more literal;
  - state lives in widgets, so you never re-derive it;
  - accessibility maps one-to-one to widgets.
- **Cons:**
  - the code that decides what changed is notoriously bug-prone in large apps;
  - Rust ownership makes parent and child back-references awkward (`Rc<RefCell>` or arena IDs);
  - incremental invalidation buys little, given the measured full-repaint costs.

### C. Declarative reactive (Xilem, Floem, Leptos style)

A view function builds a view tree from app state. The framework diffs it against the previous tree, or uses fine-grained signals, and updates a retained widget tree underneath.

- **Pros:**
  - concise application code;
  - fine-grained signals avoid re-rendering unaffected parts.
- **Cons:**
  - two trees plus a diffing or signal layer, which is the most machinery of the three;
  - both reference frameworks (Xilem, Floem) are still experimental;
  - debugging when something updates is harder;
  - the cost it saves (re-rendering) is already cheap for us.

## Recommendation

**Option A.** Our measurements show full rebuilds are well within budget, so the main thing a framework must provide is consistent plumbing (layout, hit-testing, focus, accessibility, layers). A gives that with the fewest moving parts, and it's the model already proven in a production Rust editor. Taffy (used by Zed, Dioxus and Bevy) handles layout. Borrowing GPUI's *design*, rather than depending on GPUI, keeps us off Zed's release schedule (PLAN §2.7).

## If accepted: first steps

1. Add an `oxide-ui` element core:
   - `Element` trait, `div` and text elements;
   - taffy layout;
   - a hitbox pass;
   - focus handles;
   - ID-keyed element state;
   - layers for popups;
   - AccessKit derivation.
2. Port the tree and editor spikes onto it as the acceptance test. Both must keep their current frame times.
3. Then add tabs, splitters, tool windows and an action/keymap system.

## Decision (2026-11-21)

**Option B, modelled on AppKit**, chosen by the maintainer. They know AppKit well, it gives a good developer experience, and it has the best performance and energy profile on macOS. The recommendation for A above is superseded.

**Why B is the energy-efficient choice.** The retained-versus-immediate question has two parts. How state is structured barely affects energy, and both models sleep at 0% when idle. **How much is redrawn when something changes** is what matters. Under A, our current full-window repaints cost about 0.7% CPU just to blink the caret. Under B, each widget knows it's dirty, so redrawing only dirty rectangles and caching widgets as textures come naturally, which is exactly where AppKit's efficiency comes from.

**The model:**
- **Retained widget tree in an arena.** Widgets are addressed by `WidgetId`, not `Rc<RefCell>`. Each has `needs_layout` / `needs_display` flags, like `NSView`.
- **Layout** with taffy (flexbox and grid). Leaf widgets provide intrinsic sizes through a measure callback.
- **`draw(&mut self, cx, bounds)`**, the equivalent of `drawRect`: immediate-mode drawing into our existing `Scene` primitives. The renderer is unchanged.
- **Responder chain:**
  - key and IME events go to the first responder, then its ancestors, then the window's action and keymap layer;
  - mouse events hit-test to the deepest widget, which captures the mouse during a drag;
  - hover is tracked with entered/exited events.
- **Dirty-rect redraw.** Changed regions are re-encoded into a persistent back buffer with a scissor rect, then copied to the swapchain image, and the rest of the frame is reused. A debug mode flashes repainted regions.
- **Layer-backed widgets** (second milestone): opted-in widgets cache their drawing in a texture, so scrolling and animating move textures instead of redrawing.
- **Accessibility** maps 1:1 from widgets, as `NSAccessibility` does. Virtualized widgets add their visible rows.
- **Later:** a SwiftUI-style declarative DSL for simple views (settings pages, dialogs) that builds and updates retained widgets underneath. Complex views such as the editor and trees stay hand-written widgets, as in AppKit.

**First milestone:**
1. The framework core.
2. Basic widgets: panel, label, button, text field, split view, virtualized list.
3. A demo window that proves dirty-rect redraw. Caret blink must redraw only the field.
4. Measured idle and blink costs against the editor demo's 0.7%.
