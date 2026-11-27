# `kit`: OxIDE's AppKit-style widget framework

`oxide_ui::kit` is the retained widget framework chosen in [ADR 0001](adr/0001-ui-framework-model.md) (D-044). If you know AppKit, you already know its shape:

| AppKit | kit |
|---|---|
| `NSView` | a type implementing [`Widget`] |
| view hierarchy | [`WidgetTree`]: an arena of widgets addressed by `WidgetId` |
| `drawRect:` | `Widget::draw(&mut self, cx: &mut DrawCx)` |
| `setNeedsDisplay:` / `setNeedsDisplayInRect:` | `cx.set_needs_display()` / `cx.set_needs_display_in(rect)` |
| `scrollRect:by:` | `cx.scroll_rect(rect, dx, dy)`: move drawn pixels, repaint only the exposed strip (D-050) |
| SwiftUI `View` / `@State` / `NSHostingView` | `kit::view`: `Component::body`, `cx.state(..)`, `hosting(..)`; see §7 (ADR 0003) |
| `NSView.isHidden` | `tree.set_hidden(id, true)`: no space in layout, not drawn, hit, focusable or in accessibility; gives up focus (D-073) |
| (dropping by priority, as a toolbar's overflow) | `Panel::weighted_row(gap)` / `weighted_column(gap)`, or any panel's `.drops_by_weight()`, with `tree.set_drop_weight(child, Some(w))`: when the children don't fit along it, the lowest weights (the last first among equals) are dropped until the rest do, and come back when there's room (D-422). Dropped is hidden by the layout (`tree.is_dropped`), separate from `set_hidden`; weighted children don't shrink there (whole or gone); one with no weight always stays and keeps its own style, so if it can shrink it gives up its room before anything's dropped (D-423) |
| `NSScrollView` + document view | `widgets::scroll_view(tree, parent, style)` → `(ScrollView, Document)`; see §6.1 (D-056) |
| `setNeedsLayout:` + Auto Layout | `cx.set_needs_layout()` + taffy flexbox/grid via `Widget::style()` |
| `intrinsicContentSize` | `Widget::measure()` |
| first responder, responder chain | `accepts_focus()`; actions and raw keys bubble from the focused widget to its ancestors, then the window and its `WindowDelegate`. A click focuses the nearest focusable widget under it; a click on nothing focusable that no widget handles (the background, plain text) resigns focus, while one a widget acts on (a non-focusable button) or inside a popup leaves it (D-282) |
| key equivalents, `interpretKeyEvents:`, action messages | `Keymap` → `Action`s → `Widget::perform` along the chain (ADR 0002) |
| `validateMenuItem:` | `Widget::validate`, `WidgetTree::validate_action` |
| `NSApp.mainMenu` | `KitWindow::menu_bar: Option<MenuBar>`, installed natively with muda; see §3.1 (D-057) |
| `resignFirstResponder` → NO | `Widget::can_resign_focus` |
| `mouseDown:` / `mouseDragged:` / `mouseUp:` | `Event::MouseDown` / `MouseDragged` / `MouseUp` (the widget that handles the down event receives the drag) |
| tracking areas | `Event::MouseEntered` / `MouseExited` / `MouseMoved` |
| key view loop | Tab / Shift-Tab (`WidgetTree::focus_next`) |
| target/action | closures (`Button::on_click`) that reach other widgets via `cx.widget_mut::<T>(id)` |
| `NSAccessibility` | `Widget::accessibility()`; nodes are derived 1:1, plus virtual children for list rows |
| `NSWindow` + delegate | `KitWindow<D: WindowDelegate>` (files dragged in from other apps: `WindowDelegate::file_dropped`, with where they dropped, D-277) |
| `NSPanel` / `NSPopover` | `tree.show_overlay(widget, anchor, OverlayOptions)`: drawn above everything, placed (and flipped) at the anchor, kept `OVERLAY_INSET` (12 px) from the window's edges (from the screen's, for one in its own native window: every overlay but window-filling ones, D-427; see `ui.md`), `Placement::At` (exactly on the anchor, for in-place editors), or `Placement::Beside(other)`: next to another overlay, following it, measured with the room beside it as its width; optionally takes keys before the first responder (completion lookup); dismissed by an outside click (D-052). Shown from an event (`EventCx::show_overlay`), the widget that opened it is told when it closes, however it closes (`Widget::overlay_closed`), and repainted (D-274) |
| Quartz Debug "flash screen updates" | the `debug.flashRepaints` action, Cmd+Alt+Shift+F |

## 1. Writing a widget

```rust
struct Swatch { color: Color, hovered: bool }

impl Widget for Swatch {
    fn style(&self) -> taffy::Style {                     // layout
        Style { size: Size { width: length(40.0), height: length(40.0) }, ..Default::default() }
    }
    fn draw(&mut self, cx: &mut DrawCx) {                 // drawRect
        let c = if cx.is_hovered() { self.color.with_alpha(0.8) } else { self.color };
        cx.scene.quad(Quad::fill(cx.bounds(), c).rounded(6.0));
    }
    fn event(&mut self, cx: &mut EventCx, e: &Event) -> bool {
        match e {
            Event::MouseEntered | Event::MouseExited => { cx.set_needs_display(); true }
            _ => false,                                   // let it bubble
        }
    }
    oxide_ui::impl_as_any!();
}
```

**Rules:**
- **Only draw inside `cx.bounds()`,** plus the `overdraw()` margin you declare (a shadow outside the frame declares how far it reaches). The widget is clipped and culled to that area, and moving it repaints that area.
- **Containers don't clip** (`Panel`, like `NSView`, unless `.clipping()`), so children's shadows aren't cut off at a container's edge.
- **Focus is a border, the rule for every focusable control** (`kit::focus`, D-276): 1 px of the control's grey at rest, 2 px of `theme::FOCUS_RING` (`#3771e1`) focused, eased out over 120 ms, inside the bounds (no overdraw; nothing moves). A control keeps a `FocusBorder` and calls `draw(cx, rect, radius, rest)`, which follows its focus and repaints only its rect on timed redraws while the border changes. A frame around a field (the agent prompt's box) is a `Panel::focus_frame()` that its owner shows focused with `set_focus_shown`. `focus::set_instant(true)` makes changes immediate; the verifiers set it, since a step's partial frame and the full frame it's compared with must not depend on the clock. `TextField`, `SearchField` (red while it has no match), `Button`, `PopUpButton` (flat ones aren't focusable) and `Toggle` use it. Scroll views, lists and popups clip their content.
- **Return `true` from `event` to stop bubbling.**
- **Redraw your own focus indication** on `FocusGained`/`FocusLost`, using the smallest rect that changed. The tree deliberately doesn't invalidate whole frames on focus changes, which is what keeps a focus change in a 100k-row list to one row.
- **Invalidate the minimum.** Changing a list selection invalidates two row rects, not the list. Caret blink uses `cx.set_needs_display_at(next_phase)` from `draw`.

## 2. Building a window

```rust
let mut tree = WidgetTree::new();
let root = tree.add(Panel::new(column()).background(theme::BG));
tree.set_root(root);
let list = tree.add(ListView::new(n, move |row| names[row].clone()));
let detail = tree.add(Panel::new(column_with_padding()));
let label = tree.add_child(detail, Label::new("Nothing selected"));
split_view(&mut tree, root, list, detail, 380.0, 160.0);
tree.get_mut::<ListView>(list).unwrap()
    .set_on_select(move |cx, row| cx.widget_mut::<Label>(label).unwrap().set_text(names[row].clone()));
oxide_ui::run(KitWindow::new("Title", tree, ()), HostOptions { .. });
```

**Ownership.** During a callback, the widget handling the event is temporarily *taken out* of the arena, so `cx.widget_mut` can safely reach any *other* widget. This is the Rust equivalent of target/action without `Rc<RefCell>`.

## 3. Keys, actions and the responder chain (ADR 0002)

A key press goes through two stages, AppKit's `performKeyEquivalent:` and `interpretKeyEvents:` folded into one rule: **a keystroke the keymap knows is a command; anything else is text.**

```text
KeyDown ─► Keystroke (base key + modifiers, e.g. "cmd+shift+z")
        ─► Keymap lookup ─► [Action, …]          (KitWindow::keymap, IntelliJ macOS defaults)
             each action, until handled:
               1. key-taking overlays, deepest-first (a completion popup takes moveDown)
               2. the first responder, then its ancestors        (Widget::perform)
               3. the window: insertTab → next key view, debug.flashRepaints
               4. the window delegate                            (WindowDelegate::perform_action)
        ─► not mapped / not handled: raw Event::KeyDown along the same chain (text input)
```

**Writing widgets:**
- **Implement `perform(cx, action)` for commands** (`moveDown`, `insertNewline`, `copy`, …) and `validate(action)` for "would I handle this?". Menus and Find Action will use `validate`.
- **Use raw `Event::KeyDown` only to insert `key.text`.**
- **Names:** action names follow AppKit's selectors (`kit::actions::*`); IDE commands are namespaced (`editor.duplicateLine`).
- **Refusing focus:** `can_resign_focus() = false` refuses losing focus.

**Find Action (⇧⌘A):**
- **Opening:** `KitWindow` handles `ide.findAction` itself.
  1. It builds entries from `ActionRegistry` (titles in IntelliJ's wording), the keymap (shortcuts in Mac notation, `Keystroke::display_mac`) and `validate_action` (enabled state), all taken against the *current* focus.
  2. It shows `widgets::FindAction` as an overlay that takes focus.
- **Accepting:** Enter closes the popup, restores focus, and calls `EventCx::dispatch_action`, so the window runs the action through the **whole** chain, including the window's built-ins and the delegate.

**Testing:** actions are plain values, so drive widgets in tests with `tree.perform_action(&actions::MOVE_DOWN)`. winit's `KeyEvent` can't be constructed in tests; actions can.

### 3.1 The menu bar

`KitWindow::menu_bar` defaults to `MenuBar::standard("OxIDE")`, IntelliJ's main menu for the actions implemented so far. Set it (or `None`) before `run`.

- **Items are actions.** A menu item's title comes from the `ActionRegistry` and its shortcut from the `Keymap`. Choosing it calls `KitWindow::perform_action`, the same path as pressing its keys. To add a command to a menu, register its title, bind its keys and list it in the `MenuBar`.
- **Enabled state** comes from `validate_action`, re-checked after every event (0.41 µs for 13 items). Only changed items are updated natively.
- **Only Cmd/Ctrl shortcuts are key equivalents.** The OS gives key equivalents to the menu before the window, so plain keys stay in the keymap, where the editor and the input method see them first.
- **A shortcut runs once.** If the item is enabled the menu takes the key; if it's disabled the key reaches the keymap as usual.
- **Platforms:** `NSMenu` on macOS (with the Window and Help menus registered with AppKit) and a window menu on Windows. Linux (GTK/KDE) comes with the Linux port.
- **Debugging:** `OXIDE_LOG_ACTIONS=1` prints each keystroke, menu choice and action.

## 4. How a frame works

```text
event ─► WidgetTree dispatch (hit test / responder chain)
           widgets call set_needs_display[_in] ─► damage: Vec<Rect>
                                                   (merged when overlapping, ≤ 8 rects)
frame ─► tree.update(): fire timers (caret blink), animate
      ─► tree.layout(): only if asked or resized; incremental (D-366): styles are set only where they changed, and only widgets
                        changed through get_mut are measured again (set_needs_layout: everything); moved widgets repaint old + new frames
      ─► tree.paint(): draw only widgets intersecting a damage rect ─► Scene, which drops what's outside the rects (rendering.md §2.4)
      ─► host: render the Scene into the persistent back buffer:
              LoadOp::Load (keep last frame) + one scissor pass per damage rect
      ─► copy the back buffer to the swapchain image, present
blits ─► before the damage: move pixels in the back buffer (scrollRect:by:)
no damage ─► no render, no present: zero GPU work
```

- **Back buffer.** `View::retained_backbuffer() = true`, which `KitWindow` sets, makes the host keep a persistent texture the size of the window.
  - The first frame, resizes and scale changes are full redraws (`PaintCx::full`).
  - Otherwise only the damage rects are re-rendered, each pass clipped to its rect with a GPU scissor, and the whole buffer is then copied into the swapchain image.
- **Why copy?** Swapchain images rotate (double or triple buffering), so you can't draw incrementally into them directly. One GPU copy per presented frame is cheap.
- **Correctness check.** `kit-spike --verify-partial` renders a frame, interacts through the real event paths (select a row, hover another, type into a field), re-renders only the damage over the old frame, and compares it with a full redraw. **Result: 0 differing pixels** for every step: select/hover/type (4.5% repainted), list scroll (blit + 5.3%), scroll view scroll (blit + 21.3%), reveal a far field, type in it, scroll back, and four declarative steps (font size + 0.9%, typing into a binding 1.6%, a toggle inserting/removing a row 68.2%).

## 5. Accessibility

Every widget becomes an AccessKit node, with bounds and children filled in automatically. Widgets set their role, label and value in `accessibility()`. Virtualized widgets call `cx.add_virtual_child(local, node)` for rows near the viewport and `set_virtual_focus` for the selected one. Actions from assistive technology are routed back through `accessibility_action`, with the virtual child index when relevant.

## 6. Widgets so far

| Widget | Notes |
|---|---|
| `Panel` | Container with background, border, radius and optional accessibility label `.island(radius, outside)` makes it an island (D-108): rounded, its children clipped to that shape by corners drawn over them (`draw_over`) in the outside colour; `scroll_rect` repaints any island corner a blit touches (`Widget::island_radius`). `.on_drag(|d|)` (D-395) makes it a handle: a press on it or on anything in it that doesn't take the mouse is held, and past 4 px each move is a `PanelDrag::Move(pos)`, then `Drop(pos)` (a tool window's header). `weighted_row`/`weighted_column` and `.drops_by_weight()` drop the lowest-weight children that don't fit (D-422) |
| `Panel::backdrop_blur(radius, tint)` | Opt-in progressive backdrop blur instead of a background (D-138; `.backdrop_overlay(color)` adds a linear colour gradient over it, D-139; `.backdrop_from_bottom()` makes it strongest at the bottom edge, D-223; a widget that blurs only a strip of itself reports it with `Widget::backdrop_area`, as the tree view's foot does, D-224; `.over_content()` draws an opaque panel on a new layer, so content laid under it can't draw its text over it, D-227), as macOS 26's scroll edge effect: lay the panel over content (`Position::Absolute` in a parent with `Position::Relative`, since taffy follows CSS containing blocks), and its children draw sharply over the blurred content. The tree repaints the whole strip whenever damage touches it, and `scroll_rect` repaints the strip and wherever a blit lays its blurred pixels (`Widget::backdrop`), so partial redraws match full ones |
| `ProgressBar` | A linear progress bar (D-406): `determinate(v)` or `indeterminate()` (two segments sweeping across), flat (4 px) or `.wavy()` (Material 3's expressive bar: the filled part a travelling sine wave, 3 px stroke, flat at its ends); the fill `CHECKED`, a `FILL_STRONG` track after a 4 px gap, and no stop dot at the end on either (D-414, D-425). `set_value` (through `get_mut`) eases the fill over 300 ms. It redraws only itself, 60 times a second, while indeterminate, wavy and under way, or easing; a flat bar at rest costs nothing. `.width(w)` when nothing stretches it; a progress indicator with its value to accessibility |
| `RadioGroup` | One of a few options with round marks (D-403), stacked or `horizontal()`: one focus stop whose chosen mark shows the focus border (D-276); a click picks, the arrows move the choice (Up/Left back, Down/Right on); a change repaints only the two marks; `on_change`, `set_selected`, `labeled`; a radio group to accessibility |
| `SegmentedControl` | Air's segmented control (D-302): an outlined, rounded track the width it's given, equal segments, the chosen one on a lighter fill that slides to a new choice (150 ms, timed redraws); `on_change`, `set_selected`; a tab list to accessibility |
| `Label` | Text with cached shaping and intrinsic size; `.elide()` lets it shrink and cuts it with "…" only when it gets less room than its text needs (D-295) |
| `Button` | Hover, pressed and focus border; Space/Enter; `on_click`. Its measured width is the outer width (side padding and ▾ included; the layout takes a measured size as the outer size). `.icon(..)` puts a 16 px icon before the title (`set_icon` changes it); `set_enabled(false)` dims it and ignores clicks, keys and focus (D-173); `not_focusable()` takes it out of the Tab order (a toolbar's). Variants combine freely (D-421): plain or `default_button`; `.outlined()`, a 1 px `POPUP_BORDER` outline rounded 5 px, `UI_TEXT`, no fill, unchanged by hover, press or default (D-420); `.size(ButtonSize::Regular)` (14 px sides, at least 72 px wide; the default) or `Compact` (8 px sides, as wide as its content), both 28 px tall; and split, `.menu(|cx| ..)`: a 24 px ▾ part past a 1 device px divider, called on the press (the owner shows the menu under the frame) or on ↓, while the action fires on release; `menu_titled` names it; to accessibility a group of two buttons, the ▾ with a menu popup. On the default's blue the ▾ is drawn in the text colour (icons can't be tinted). The Agents panel's New Session is outlined, Compact and split (D-392) |
| `Dialog` | A modal dialog (D-126): `Dialog::show(tree, title, message_lines, buttons, default, cancel)` returns the overlay and a cell for the choice. It's a `Placement::Fill` overlay (the whole window, resized with it) that dims everything and centres a `Popup` with the title, message and buttons. The default button is focused (Enter presses it), Escape picks the cancel button, Tab/⇧Tab cycle the buttons; every other action is swallowed and clicks outside land on the scrim, so nothing behind it acts. The owner closes it |
| `TextField` | `TextInput` with IME preedit and a selection (⌘A, ⇧ and ⌥ caret moves, click, ⇧-click, drag, double-click a word, triple-click all; typing, deleting and ⌘V replace it; ⌘C and ⌘X copy it; D-194); ⌘Z and ⇧⌘Z undo and redo, a run of typing or of deleting one step (`TextInput::history`, D-413); a drag after a double-click extends by words, after a triple-click keeps everything, and a click's jitter (under 3 px) changes nothing (`TextInput::mouse_down`/`mouse_drag`, shared with the search field, inline edits and the table's cell editor; D-413); the caret blink repaints only the field. **Longer than the field** (D-407): one line scrolls sideways to keep the caret in view (a trackpad scrolls it too; unfocused, it shows its start); `.multiline()` / `.max_lines(n)` wraps instead, grows a row at a time up to `n` (6 by default; measured again on each edit through `EventCx::set_needs_measure`), then scrolls up and down, Up and Down moving between rows. The text stays one paragraph. `.small()` is 24 px a line instead of 28; `.dark()` draws on `field.dark_background` with `field.dark_border` (D-432) |
| `SearchField` | A `TextInput` in a bordered box with buttons inside it, as IntelliJ's find fields: a magnifying glass at the start (not a control: no hover, tooltip or click; D-417), or in its place a leading button (`leading(icon, f)`: recent searches), Clear while there's text (the tabs' round close button), and icon toggles (on: a blue square; each with a tooltip); `error` turns the border red (D-191); `.small()` is 26 px tall instead of 30, `.dark()` draws on `field.dark_background` with `field.dark_border` (D-432) A small field's toggles' on and hover fills are 1 px in on every side (20 px; D-438) |
| `ListView` | Virtualized; selection, hover and keyboard navigation repaint single rows |
| `split` / `split_view` | Horizontal or vertical (`Axis`); one side (`Side::Leading`/`Trailing`) has a size and collapses: `set_pane_visible(tree, split, visible, animated)` slides it in or out on a critically damped spring (about 0.3 s, retargetable mid-way; D-108), in whole device px. While sliding, the pane's content stays laid out at its open size and aligned to the pane's start (a bottom pane's top); the moving edge reveals or clips it, so nothing re-lays out (or resizes a terminal) mid-animation (D-140). Draggable 1 px divider (`SplitOptions::line`, a `Paint`: `theme::SHELL` by default, the Build window's, D-433) with a grab strip (`grab`, 6 px by default; D-236), or `SplitOptions::gap` for an empty gap between islands. The other pane can hide too (`set_flex_visible`, D-220): the sized one then fills the split, growing to it (or shrinking back to its size) on the same spring, the gap closing as the other pane reaches nothing and opening as it starts back (D-263); its size is kept for when the other returns |
| `ListView` styled rows | `ListView::styled(rows, f)`: each row's text with spans (their own font and colour) and an indent; `on_activate` for Enter and double-click. Find Usages' results |
| `InlineEdit` | A one-line editor laid over text in place (in-place rename): the owner's font and row height, as wide as its text (at least `min_width`, covering what's under it), opening with all its text selected; Enter or Escape reports through `on_done`. Shown with `Placement::At` |
| `Popup` + `PopupList` | Overlay panel with a shadow (`overdraw`) and a keyboard-driven list; used for code completion. `.hover_selects()` makes the selection follow the mouse, as a menu's (D-409); off by default, so a resting mouse doesn't take completion's selection from the keyboard. A row's muted label detail is cut off short of its right-aligned detail. Rows may have a badge or a 16 px icon; `ui_font()` sets labels in the UI font (navigation popups), `max_rows(n)` the rows shown before it scrolls. A row's `hint` (a command's arguments) sits in muted italics between its label and label detail; `max_width(w)` caps its width, and a hint (at most 60 % of the row) and the label detail past the row's end are cut with "…" (re-cut only when the width changes); `colors(label, muted)` sets its text colours (D-275). The wheel and trackpad scroll its rows, and a thin thumb at the right shows where they are once there are more than `max_rows` (D-448). `.filterable()` lets its owner filter it (D-449; a `SearchField` above it): `set_query` keeps the rows whose label contains the query (any case, matches lit, the first selected; "No matches" when none), the list keeps its width, and `on_accept` and `selected_item` still give the row's index among every item. `navigate(action)` moves the selection for an owner passing on ↑↓ and Page Up/Down from a field; `select_none`, `selected_row` and `selected_rect` let an owner move the selection between two lists and reveal it. A list showing every row (`max_rows` past its length) lets scroll events through to a `ScrollView` around it, which scrolls it by the pixel. The run configurations' popup is `status::Choices::show_searchable` (D-450): a box (`ChoicesBox`) with the kit's bordered `SearchField`, focused; the choices in a `ScrollView` (ten rows high at most, its top hairline in the border's colour once scrolled); a hairline; and the footer's rows (Edit Configurations…) in a list of their own, not scrolling. The field passes ↑↓, Page Up/Down, Enter and Escape up to the box, which moves the selection through the list and on to the footer and back, reveals it, chooses or closes; the focus goes back when it closes |
| `FindAction` | ⇧⌘A popup: fuzzy search over the action registry, shortcuts, greyed unavailable entries (D-055). Used when the window's delegate has no Search Everywhere |
| `DocPopup` | Documentation popup (D-085): Markdown via pulldown-cmark as wrapped paragraphs (`TextSystem::shape_block`), headings, lists (D-391: each item's bullet drawn apart, `Block::Text::marker`, and all of its text hanging beside it; levels 16 px apart; numbers measured as zeros and right-aligned, so items line up), rules, code blocks and tables (D-269: a bold header on a tint, 1 px borders, cells padded 4 × 8 px and aligned as the table says; columns as wide as their widest cell, else at least 60 px each with the rest shared out and cells wrapping; in fixed rows, `render_rows`, columns padded to line up in the code font); inline code in monospace (`SpanStyle::family`); links styled; code blocks highlighted by an owner-supplied `CodeStyler`. At most 560 × 340, scrolling beyond: the padding scrolls with the content, which clips at the border; a scroll blits the part clear of the rounded corners and repaints the strips level with them. Wide code blocks clip inside their background and scroll sideways on their own (trackpad or ⇧-wheel over them), blitting only where their text is drawn. Escape or a click elsewhere closes it; `doc_popup::show(tree, markdown, styler, anchor, placement)`. `show_passive(tree, markdown, styler, beside)` shows one beside another overlay that never takes keys (completion docs), wrapped to the width it's given. Each paragraph is shaped once (`TextSystem::prepare_block`) and only re-wrapped when the width changes (`wrap_block`), code blocks' lines are kept, and in place it remembers its size at the last few widths measured and lays out at its frame's width when drawn (D-268). Each paragraph keeps its last wrap and the widths it holds at, and is wrapped again only outside them; a table that fit at its natural column widths keeps its layout at any width as wide; laid-out lines are shared, not copied (D-286). **Selecting** (D-359): a drag selects its text across paragraphs and code (a `Spot`: laid block, code line, byte), a double-click a word, a triple-click a paragraph or code line; it takes focus when clicked, so ⌘C copies the selection (paragraphs apart by a blank line, code lines by a newline) and ⌘A selects all; the selection is drawn under the text, row by row (`ShapedLine::spans`), grey when it isn't focused. **A code block's copy button** (D-359): hovered, a copy icon 4 px in from its top right copies the block (hidden lines too), then shows a tick for 1.5 s; it's drawn on a layer of its own over the text (`Scene::push_layer`), on a fade of the block's colour from the block's top right corner (a blurred circle centred on the corner, solid over the button, gone 24 px past it; D-364), masked to the block and kept off its rounded corner by two clips; a sideways scroll repaints the area round it after its blit. **Long code blocks fold** (D-362): over 12 lines, the first 12 show, the last fading out, over a bar "⌄ Show all N lines" ("⌃ Show less" unfolded) (just text and its chevron, lighter when hovered; no rule, D-364) that toggles it and lays the view out again; which blocks are unfolded is kept by block index, so a chat message streaming in keeps it |
| `SearchPopup` | Search Everywhere's popup (D-081): tabs, a query field and a virtualized list in titled sections, with badges, match highlights, details and right-aligned hints. Data-agnostic: the owner reads `SearchEvent`s from an outbox (query/tab changed, accepted, closed) and answers with `set_results(generation, sections)` whenever results arrive; stale generations are dropped. The best result stays selected as slower results arrive, until the user moves. Arrows skip section headers and wrap; scrolling blits by whole rows; the list is inset so blits never carry the panel's rounded corners |
| `Toggle` | Checkbox; click/Space; only the box repaints (D-058) |
| `Spinner` | The spinner on its own (D-355, D-404): 12 px, a Material-style arc that turns while growing and shrinking (head and tail eased in turn), built from overlapping round quads; it repaints only its rect, 60 times a second, while it shows (as a working tab's) |
| `TabBar` | IntelliJ New UI tabs (D-131): each tab an icon (`TabItem::icon`), its title, a spinner while `working` (the `Spinner`'s arc, redrawing only its rect while shown), then a close button (selected or hovered tab; IntelliJ's `closeSmall` icon, and on hover `closeSmallHovered`, the same × on a 13 % circle) or a modified dot. The selected tab is a 28 px outlined pill: grey (#26282c, border #40434a), or blue (#233558, border #2e4d89) after `set_focused(true)`; hover is a faint fill. `on_select`/`on_close` (without `on_close` there are no close buttons: tabs that are views, not documents; D-167); selection and focus repaint just the tabs involved; horizontal scroll, and a plain border below the bar. `.small()` is IntelliJ's small variant (22 px pills, 10 px before the title, the same font; D-137), used in tool window titles. `.inline()` puts it in a shared row (a tool window's title accessory): as tall as the row, as wide as its tabs (shrinking and scrolling when short of room), no background or border; update it through `get_mut` so it's re-measured. **Dragging tabs** (D-344): a press on a tab becomes a drag after 4 px; with `on_reorder(from, to)` the bar handles it itself (over the bar, within 24 px above or below, the others make room where it would land and a shell-coloured slot as wide as the tab shows there; the carried tab leaves its place; the owner reorders its model and sets the tabs again); with `on_drag` it reports `TabDrag::Move`/`Drop` (window px) and the owner places the slot with `set_drop_slot(Some((slot, width)))` on any bar (`over`, `slot_at`, `dragged_width`), the carried tab drawn at 40 % until its own bar shows the slot. **The carried tab** (D-354) also follows the pointer the whole way, held where it was pressed: an overlay (`TabGhost`, `Placement::At`, not hit-testable) drawn as a focused tab with a shadow, moved with `EventCx::move_overlay`, closed on release. Tabs and the slot move by an exponential approach (about 120 ms), a timed redraw 8 ms apart while moving; a slot appearing opens in place (only its width grows), and slides only from one slot to another. A tab gives way once the pointer is a quarter of the way into it, from the side it comes from (D-358). The scrolled tabs end with the same 6 px pad they start with. `on_close_all` plus `set_close_all(true)`: a close-all button (24 px, `closeSmall`) at the bar's right, tabs scrolling clear of it. `TabItem::fixed` (D-428): a tab with no close button in a bar whose others close (the Git window's Log) `.always_show_close()` (D-437) shows every closable tab's ×; without it a tab has room for its × only while it shows one (selected, hovered) or something in its place (the modified dot; a working tab's spinner has room of its own after the title, D-440), growing to reveal it on hover and shrinking after, over `motion::TAB_REVEAL` on `EASE_TRAVEL` (D-441: symmetric, so one tab shrinking as the next grows keeps their sum, and edges rounded rather than widths, so the tabs after them hold still; `step_reveal` in `draw`; D-442: a new target anywhere restarts every tab still on its way from where it is, on one clock, so moving on mid-reveal keeps the sum too, and each tab's hit area takes half the gap on either side, so hover never passes over no tab), the × coming out from behind the title as it fades in; an inline bar asks to be measured again as it grows (`DrawCx::set_needs_measure`, new: a size an animation in `draw` changes, laid out by the next frame); a bar scrolled to within that room of its end stays at its end as tabs grow and shrink (D-439) |
| `PopUpButton` | IntelliJ's combo box (D-173): the chosen option and a chevron in a field-like box; a click, Space, Enter or ↓ opens the options below it in a `PopupList` overlay (opened from the event with `EventCx::show_overlay`); `on_change` gets the index. In the open list the row under the mouse is highlighted, one highlight for mouse and keys (`PopupList::hover_selects`, D-409). `.flat()` draws only the title, tinted when hovered (Air's pickers under a prompt, D-262); flat, `.chevron()` adds a ▾ and `set_icon` an icon before the title (D-272). Flat ones are muted at rest and bright on a rounded tint when hovered or while their list is open, and aren't focusable (no ring; D-274). Declaratively: `picker(options, State<String>)`. `.heading(size)` (D-423) is a flat one as a title: the chosen option bold at `size` in the text colour, a ▾, its text at its frame's left edge; with one option just a title (no ▾, no tint, nothing to open; a heading to accessibility). `.text_hover()` (D-436): flat, lit by its text alone (no tint; IntelliJ's Git log filters). `.on_open(f)`: a click or the keys call `f(cx, rect)` to open the owner's own menu (a `ContextMenu` with submenus) instead of the list; the overlay it returns keeps the button lit |
| `ContextMenu` | IntelliJ's popup menus (D-231): `MenuEntry::Item(MenuRow)` (title, icon in a 16 px column, right-aligned keys, enabled, an `id`, or a submenu) and `MenuEntry::Separator`. `ContextMenu::show(tree, entries, at, chosen)` opens it at a point; a click or Enter on a row sets `chosen` to its id for the owner, who closes the menu. The mouse or ↑↓ move the highlight (past separators and disabled rows), hovering or → opens a submenu beside its row, to the menu's right or, without room there, its left (`Placement::Cascade`, D-289; an overlay owned by the menu: `show_overlay_from`, so a click in it isn't an outside click, and closing the menu closes it), Escape closes one menu and ← a submenu. `ContextMenu::new(..).searchable(placeholder)` and `show_menu` (D-426): a search line at the top (IntelliJ's New: "Search file type"); typed keys or an input method's text filter the rows to titles containing it (any case; separators dropped), the first lit, the menu shorter, Backspace taking a character back (`set_query`, `query`). `.footer(text)` (D-436): a muted hint under the rows ("Press ⌫ to clear the filter"); `.on_delete(id)`: ⌫ or ⌦ chooses `id`. `ContextMenu::overlay_options()` for showing one from an event (`EventCx::show_overlay`) |
| `ScrollView::follows_end` | Keeps to the end as the content grows while it's scrolled there (a chat, D-260); scrolled up, it stays put. Driven by `Widget::content_laid_out`, which layout calls with the widget's size and its first child's before reading its content offset. |
| `DocPopup::embedded` | Markdown shown in place (a chat message, D-259): no frame, padding or height limit; wraps to the width it's given; `set_markdown` replaces the text as it streams; blocks that parse the same as before keep their shaping and wraps, so a chunk re-shapes only the block it grew (D-307). `fit()`: as wide as its widest line, up to what it's given (a bubble, D-277). `document()`: a file's preview (D-316), headings sized by their level (H1 11 px larger than body text, down to H6 at body size) rather than all a size up. |
| `ExpansionView` | A clipped item shown in full (D-230): a widget answers `Widget::expansion(pos)` with the item's rect (past its view's edge), icon and styled text; the tree shows it after the mouse rests a second (`EXPANSION_DELAY`), as an overlay at the rect that isn't hit-testable (`Widget::hit_testable`), so the hover and clicks stay with the item underneath; moving to another item, a click, a key or a scroll closes it. `TabBar` items take a `tooltip`, and `on_menu` gets right-clicks; so does the file `TreeView`'s `on_menu` (the row selected first, its file's path; D-244), and its `on_drop` lets rows be dragged onto folders (after 4 px; the folder outlined in the accent; not into itself or where it is; D-248), all the selected rows when `multi_select` is on (⌘-click, ⇧-click, ⇧↑/⇧↓; `selected_paths`; D-251); `on_select` hears the node input selects (a click, keys, assistive technology; not `select`/`set_tree`; D-433); `set_node_details` puts right-aligned muted columns at rows' right ends (D-253), coloured per column with `set_detail_colors` (D-264); a row with some clips its label short of them, and counts their width in how far the rows scroll sideways, so a long name scrolls out from under them (D-368); a detail with a tab in it (`"↗\t13"`) draws its lead 2 px before the rest (D-437); `.checkable()` (D-436) puts a checkbox (`draw_check_box`, `Toggle`'s) before each row's icon, a click on it or Space checking the row (`checked_paths`, `set_checked`); `FileTree::scan_shallow` reads one level, the rest as folders open, for a whole repository's tree shown at once |
| `ScrollView` extras (D-265) | `is_at_end`, `jump_to_end` (Jump to Latest), `keep_position_from_end` (content added above keeps what's shown in place through the next layout). `set_top_hairline(true)` (D-433): a `theme::SHELL` hairline along its top while it's scrolled down (a toolbar or header above set off from what scrolls under it); its device pixel's row is left out of blits and repainted with each scroll; `set_top_hairline_color` gives it another colour where the shell's doesn't show (a popup's border, D-450). An embedded `DocPopup` lets right-clicks through to its holder (a message's menu) |
| `FadeIn` (D-266) | A container whose content fades in as it rises 4 px into place over 360 ms (D-415), eased out (OpenIDEA's `entryIn`), starting when first drawn; `hold(progress)` pins it for verifiers. Built on `Widget::composite`: a widget that returns a `Composite { opacity, offset }` is drawn with its children as one image (a scene group, rendering.md §2.1); `None`, the default, costs nothing. Its redraws go by widget id, so a fade scrolled mid-way finishes where the row is; widget timers and `get_mut` now invalidate a widget's `overdraw` margin too |
| `Fade` | A container fading its content in and out (D-426): `set_shown(bool)` eases its opacity (smoothstep) toward 1 or 0 over 150 ms from where it is, so a fade reversed midway turns back; drawn as one image while it fades (`composite`); `.hidden()` to start out, `is_faded_out()` for the owner to hide it (`tree.set_hidden`) when its room should go too; `.drops_by_weight()`, `.labeled()`. A tool window's header controls |
| `Shimmer` / `ShimmerText` | Text whose glow sweeps across it while something runs (D-264, OpenIDEA's `.shimmer`): a band 0.6× the text wide, peaking at `GLOW` over `BASE`, crossing every 2 s. Drawn as 12 clipped strips of the line in eased colours between the two (shaped once per scale), so no new primitive; while active it redraws only its bounds about 30 times a second, still otherwise. `ShimmerText::paint` lets any widget shimmer part of its text |
| `Link` | Link-blue text with an optional icon before it, a pointing hand over it, and `on_click` (D-239): IntelliJ's hyperlinks in empty states |
| `RailTooltip` | A tool window stripe's tooltip (D-240): larger, beside its widget (`Placement::Side`), the shortcut after two spaces muted; a widget asks for it with `Widget::rail_tooltip` |
| `IconBar` | A toolbar of 16 px icons on 26 px buttons (D-173): hover fill, each button's name as its tooltip, `set_enabled(i, ..)` dims one; `.groups(&[3, 3, 1])` splits the buttons into groups with a short line between (D-177); `on_click` gets the index; `.vertical()` stacks them (a tool window's side toolbar, D-232). `menu_mark(i)` (D-426): button `i` opens a menu, IntelliJ's small triangle in its bottom-right corner. `set_icon(i, icon, name)` changes a button (a toggle's two states: the Git window's Hide/Show Branches). `.small_hover()` (D-434): the hover and pressed fills are 20 px squares centred on the icon instead of the whole 26 px button; the buttons keep their size and spacing (the Git window's side toolbar) |
| `Tooltip` | Shown by the tree (D-164): a widget's `tooltip(pos)` answers, the mouse rests on it 600 ms (a timer brings the frame), and a small label appears below the pointer; moving to where the answer differs, pressing a button or a key, or leaving the window closes it. It comes back only after the mouse moves. Tooltips aren't hit-testable (D-278): the mouse goes through one to its trigger, so it stays where it is while the mouse moves over the trigger, even onto the tooltip. Within 250 ms of leaving a showing tooltip's trigger, the next trigger shows its tooltip at once, with no wait (D-169); a click or key ends that grace |
| `TableView` | `NSTableView` with editable cells (D-386): windowed rows and columns over a `TableModel` (`MemoryTable` in memory), a sticky header and row numbers (the model's rows); scrolling blits rows with their numbers and columns with their header. Range selection (click, ⇧-click, ⇧-arrows, drag; row numbers select rows), in-place editing with `TextInput` (Enter/double-click/typing; Enter, Tab, Escape), ⌘C/⌘X/⌘V as tab-separated text, ⌫ clears; sort by clicking a header and `set_filter`, both views over the model's order; column widths measured, then resized by dragging a header edge; rows and columns inserted and deleted through the owner (`on_menu`) Its overlay scrollbars wake when the mouse nears the right or bottom edge and hide on a timed repaint, as a scroll view's; a press on a bar (thumb or track) is the bar's, never the cells' (D-411) |
| `SurfaceView` | A surface's latest frame (D-333; rendering.md §2.1): `set_surface(id)`, `frame_arrived(w, h, scale)` through `get_mut` when the producer says a frame is in (that's what redraws it: no polling), `set_dimmed` while it's out of date, `set_corner_radius` for a device's rounded screen (D-393: points, scaled with the frame; also given to its native layer, rounded on a continuous curve). The frame shows at its own size in points (pixels ÷ its scale), centred, smaller to fit (never larger), whole device pixels, a 1 px border round it. Its input goes to `on_input` as `SurfaceInput` in the frame's points: mouse down, drag, up, moves, scrolls (at the pointer's last position), keys (their names, text and modifiers; not ⌘ ones, which stay the IDE's shortcuts) and input-method text; a click focuses it. Or a **native layer** instead (`set_layer(Some((id, w, h)))`, D-347): the producer's own layer, w×h points, shown where the frame would go by the platform's compositor (below); frames are then not drawn. An image to accessibility |
| `ScrollView` + `Document` | Scrolls an ordinary widget subtree with blits and an overlay scrollbar; reveals focused children (§6.1, D-056): a child bigger than the view that already shows stays put, one out of sight brings its start in (D-162); `EventCx::reveal_rect` reveals part of a widget |

**Native layers** (`kit::native`, D-347): content another process draws, shown by the platform's compositor over the window's own drawing rather than copied into it frame by frame. A widget returns one from `Widget::native_layer(frame, scale)` (an id, the rect its content goes in, its size in points, an opacity); after each paint `KitWindow` asks the tree (`WidgetTree::native_layers`) for every visible one, clipped by its clipping ancestors and with the popups above it cut out (`native::pieces`: up to four rects around each), and hands the list to the platform when it changed. On macOS (`platform::sync_native_layers`) each piece is a clipping `CALayer` holding a `CALayerHost` (Core Animation's private class, as Xcode's previews use) for the other process's context, scaled to the rect; they sit in one container layer above the wgpu layer, updated in a transaction without animation. Nothing we draw can go over them, hence the holes; popups in their own windows are above anyway. `native::supported()` is false elsewhere and in headless snapshots (which hold only what we draw), and producers send frames there instead.

**Fuzzy matching** (`oxide_ui::fuzzy`, D-081): `fuzzy_match(text, query)` gives a score and the matched byte ranges. In the spirit of IntelliJ's `MinusculeMatcher`: in-order, case-insensitive, with word starts (separators, camel humps, letter/digit changes) scoring most, then runs; skipped characters cost a little; shorter texts win ties. An allocation-free in-order check rejects most texts before the alignment (dynamic programming over text × query).

**⇧⇧** is detected by the window (`DoubleShift`): Shift pressed and released alone, twice within 400 ms; any other key or a click cancels. It performs `ide.searchEverywhere`. That action and `ide.gotoFile` (⇧⌘O), `ide.gotoClass` (⌘O), `ide.gotoSymbol` (⌥⌘O) and `ide.findAction` (⇧⌘A) go to `WindowDelegate::search_everywhere(scope, actions, restore_focus)`, with Find Action's entries already built and validated. If the delegate declines, ⇧⌘A shows the plain Find Action popup. The Navigate menu lists Class…, File…, Symbol… and Search Everywhere.

### 6.1 Scroll views

`scroll_view(tree, parent, document_style)` adds a `ScrollView` with a `Document` column inside it. Put content in the document; it keeps its natural height and the scroll view clips it.

- **Content offset.** `Widget::content_offset()` returns the scroll position. The tree subtracts it when it places children, in layout and in `place_subtree`, so frames, hit testing and accessibility bounds are all in window coordinates.
- **Scrolling doesn't re-run layout.** `scroll_to` calls `cx.content_scrolled(dx, dy)`, which shifts the descendants' frames, then `cx.scroll_rect(content_rect, -dx, -dy)` to blit the pixels. Only the exposed strip and the scrollbar column are repainted.
- **Motion tokens** (D-430) are `theme::motion`: semantic durations (transitions `FOCUS`, `FADE`, `SLIDE`, `GUTTER`, `GUTTER_DOT`, `PROGRESS`, `ENTER`, `ZOOM`, `TAB_SETTLE`; delays and lingers `TOOLTIP_DELAY`, `TOOLTIP_GRACE`, `HOVER_DELAY`, `HOVER_GRACE`, `CARET_BLINK`, `TERMINAL_BLINK`, `STATUS_LINGER`, `SCROLLBAR_LINGER`; loops `SPINNER_CYCLE`, `SPINNER_TURN`, `PROGRESS_CYCLE`, `STATUS_SWEEP`, `SHIMMER_PERIOD`, with `WAVE_SPEED`, `SHIMMER_SPEED`), frame intervals (`FRAME` 120 Hz, `FRAME_60`, `FRAME_30`), `Easing` (`Linear`, `OutCubic`, `InOutCubic`, `Smooth`; `at(t)`) with roles `EASE_RESPOND`, `EASE_TRAVEL`, `EASE_FADE`, `SpringConfig` (`SPRING_SLIDE`, critically damped: `damping`, `settle`, `spring(value)`) and `MomentumConfig` (`MOMENTUM_WHEEL`, `MOMENTUM_FLICK`). `set_instant`/`instant` (what `focus::set_instant` sets) make every change immediate; `duration(d)` is `d` or zero then. Widgets keep local names for readability but take their values from here.
- **Scrollbars** (D-187) are `widgets::scrollbars::Scrollbars`, shared with the editor, the project tree and the terminal: a vertical bar when the document is taller than the view, a horizontal one when it's wider, each draggable, and a press on the track pages. `ScrollView::bars(x, y)` turns an axis off; `scrollbars::set_shown(false)` (the Appearance setting) hides every widget's bars. The horizontal bar hides itself (D-192): `wake_h` shows it for `H_LINGER` (2 s; owners call it when the view scrolls sideways, the editor also when the mouse nears the bottom), and owners repaint its row at `h_hides_at`. Each bar fades in over 150 ms when it appears and out over 150 ms after its linger (D-429): `opacity()`, and `v_hides_at`/`h_hides_at` give the next frame while one fades (the owners' timed repaints of the bar's strip), then nothing; fades are instant under `focus::set_instant` (verifiers).
- **The scrollbar column** (10 px on the right), and the bottom row while the horizontal bar shows, are excluded from the blit and repainted on their own, so they never merge with content repaints.
- **Wide content.** The document is at least the view's width and as wide as its content, so a child whose `measure` is wider than the view (e.g. a list reporting its widest row) scrolls sideways.
- **`Widget::claims(pos)`** lets a widget take a press before its children are hit-tested: the bars work over the content.
- **`Widget::draw_over`** draws after the children: the overlay thumb sits above the content.
- **Document size.** `DrawCx::child_frames()` gives the document's frame from layout, so the thumb is right from the very first frame, not only after an event.
- **Reveal on focus.** On `FocusGained` the tree calls `scroll_to_reveal(rect)` on each ancestor (`WidgetTree::reveal`), so Tab into an off-screen field scrolls it into view, as `NSScrollView` does.
- **Offsets are snapped** to whole device pixels, or blits wouldn't match a fresh render.
- **Bubbling.** If there's nothing to scroll, the scroll event bubbles to an ancestor.

## 7. Declarative views (ADR 0003)

For simple views (settings pages, dialogs, forms), `kit::view` adds SwiftUI's model on top of the widgets: **the view is a function of state**.

```rust
use oxide_ui::kit::view::{Component, View, ViewCx, ViewExt, button, label, toggle};
use oxide_ui::{hstack, vstack};

#[derive(Clone, PartialEq)]
struct Appearance;                                  // fields are props

impl Component for Appearance {
    fn body(&self, cx: &mut ViewCx) -> impl View {
        let size = cx.state(|| 13u32);              // @State
        let wrap = cx.state(|| false);
        vstack![
            hstack![
                button("+").on_click(move || size.update(|s| *s += 1)),
                label(format!("{} pt", size.get())),
            ],
            toggle("Soft-wrap", wrap),              // a binding
            wrap.get().then(|| label("Wraps at 120 columns").secondary()),
        ]
        .padding(16.0)
    }
}

let host = hosting(&mut tree, parent, Appearance); // NSHostingView
```

- **When state changes,** only the components whose body read it run again (`State::get` subscribes). Their new view tree is **diffed** against the last one: unchanged values do nothing, changed ones call one widget setter, which repaints only that widget. Clicking `+` above repaints the "13 pt" label and the button, nothing else.
- **Structure is plain Rust:** `cond.then(|| view)` for optional views, a `Vec` for repeated ones (matched by position), `.boxed()` when `if`/`else` arms have different types.
- **State** lives with the component instance. It's dropped when the component goes away and starts fresh if it comes back. **Call `cx.state` unconditionally and in the same order every time** (hooks rule).
- **Children re-run only when their props change** (`Component: PartialEq`) or their own state does.
- **Actions:** `button("Save").action(actions::SAVE_ALL)` sends an action along the responder chain.
- **Both directions:** `embed(|| EditorView::new(..))` puts an imperative widget in a declarative view; `hosting` puts a declarative view in an imperative tree.
- **When it runs:** `KitWindow` calls `view::flush(&mut tree)` after every event. Tests call it after simulating input.
- **Use it for** forms and dialogs. Big, hand-tuned widgets (the editor, the project tree, lists with 100k rows) stay imperative.

Views so far: `label`, `button`, `toggle`, `text_field`, `vstack!`/`hstack!` (leading-aligned by default), `spacer`, `divider`, `embed`; modifiers `.padding`, `.frame`, `.grow`, `.background`, `.boxed`. A `label` takes `.width(w)` to line up a form's labels (D-172), `.bold()` for a heading and `.mono()` for code or a command line (D-173); `picker` is a pop-up button.

## 8. Density

`theme::metrics()` gives the frame's sizes for the current density, IntelliJ's default or compact (`theme::set_compact`, the UI thread's; D-188): header height, stripe buttons, toolbar buttons and icons, the run widget, island gap and corners, tree rows. Size from it in `style`, `measure` and `draw`, not from constants, so a density change takes effect on the next layout. `widgets::set_split_gap` changes an island split's gap.

### 8.1 Colours and themes (ADR 0017, D-339)

Colours come from the current theme, a TOML file (`oxide-ui/themes/dark.toml` and `light.toml` are built in; `theme/file.rs` documents the format). Each colour a widget draws is a **token**: `theme::UI_TEXT` is the key `ui.text`, and `tokens.rs` lists them all.

- **When drawing, read it:** `theme::UI_TEXT.get()`, or `.with_alpha(a)`. Syntax colours: `theme::syntax_fg("keyword")`. Don't write `Color::hex` in UI code. A colour with no token gets one: a key in `tokens.rs` and a value in both built-in files (a test fails if one is missing).
- **When keeping it, keep a `Paint`:** `Paint::Theme(token)` (what a `Token` converts into), `Paint::Faded(token, alpha)`, or `Paint::Fixed(color)` for colours that aren't the theme's. Builders take `impl Into<Paint>`, so `Label::new(..).color(theme::UI_TEXT)` and `.background(theme::POPUP)` follow a theme switch. `Paint` has no `From<Color>`, so `.color(theme::UI_TEXT.get())` doesn't compile: that would freeze the colour.
- **Caches of themed drawing:** key them by the colour used (`Label` does), or clear them in `Widget::theme_changed`. `WidgetTree::theme_changed()` (after `theme::set_current`) calls it on every widget, overlays and secondary windows included, sets the windows' light/dark appearance and repaints everything.
- **Icons** follow the theme's `[icons]` colour swaps (`oxide_render::set_icon_palette`, set by `theme::set_current`).

## 9. Secondary windows (ADR 0013)

`tree.open_window(WindowSpec { title, frame, min_size }, root)` opens a native window with a widget tree of its own (`frame` is on screen, logical px; `tree.screen_origin()` is where the main window's content starts). The main tree keeps them, so app code that has the main tree reaches theirs: `tree.window_tree(id)`, `tree.window(id)` (its `frame` as the user moved or resized it, and `was_focused`), `tree.close_window(id)`.

- **Routing:** `KitWindow` routes each window's mouse, keys and IME to its tree. A keystroke the keymap knows goes to that tree's responder chain, then its window's own (Tab between fields), then the delegate, **never the main window's widgets**: ⌘A in the popup doesn't select all in the editor. Menu choices go to the window with focus (`View::key_window`).
- **Moving it:** a widget moves its window by calling `cx.window().drag_window()` on a mouse-down (a header).
- **Styles (D-324):** `WindowSpec::style` is `WindowStyle::Popup` (the default: below) or `WindowStyle::Titled { title_bar, maximizable }`, a window with the system's frame and buttons (OpenIDEA's Settings): its title bar transparent over the content and `title_bar` tall, the macOS traffic lights centred in it as the main window's (`platform::set_title_bar`, its layout constraints now kept per window, `forget_title_bar` on close), the zoom button off unless `maximizable` (winit's `with_enabled_buttons`), opaque (no shadow worked out from its pixels). The content draws its own header there, clear of the buttons (`title_bar_leading_inset`), and moves the window by it (`drag_window`). Headless snapshots composite it as any secondary window, without the native buttons.
- **Declarative views in a window:** a component re-renders only in the tree it was built in (`WidgetTree::uid`; D-324): before, the main tree's `view::flush` took a window's dirty components and dropped them, or rendered them into the wrong tree.
- **Looking like IntelliJ's popup windows (D-201):** make the root a `WindowFrame::new(0.0, min)`. It's transparent and resizes the window from a band just inside its edges, with resize cursors (a margin can inset the content, but a margin is part of the window's frame). The content draws `draw_framed_popup`: a lighter 1 px edge on 8 px corners (content 1 px in); macOS draws the dark outline and the shadow from that shape (D-202), smoothed by a corner mask of the body quad's radius that the host gives the window (D-443). A secondary window's timers (tooltips, caret blink) fire when it paints.
- **The app's per-frame work:** it runs on the main window's frames, so input in a secondary window asks for a main frame too.

## 10. Not yet

- **The SwiftUI-style declarative layer.**
- **Context menus.**
- **Declarative:** keyed `ForEach`, list/scroll/split wrappers, environment values, animated state changes.

## The kitchen sink and style guide (D-369, D-399)

`crates/oxide-ui/examples/kitchen_sink/` (`cargo run --release -p oxide-ui --example kitchen-sink`) is the kit's style guide: a window laid out as OxIDE's own (two islands on the shell), with a sidebar of pages by group (filtered by its field), a Dark/Light switch that changes the theme live, and a console of what the widgets report (clicks, toggles, selections, tab reorders). `--story NAME` opens on a page, `--light` starts in the Light theme, `--snapshot out.png` renders one frame.

- **Pages.** An Overview (principles, every page by group); **Foundations**: Colour (the main tokens by role, with their keys and current values), Typography (the type scale, code, the text colours), Iconography, Spacing and shape, Motion (every `theme::motion` token by group with what it's for, transitions and loops played on hover; the easings plotted; the slide spring and momentum configs, D-430) (the 4 px steps, corner radii, the frame's metrics); then every reusable widget, under Actions, Inputs, Navigation, Collections, Layout, Content, Feedback and Overlays.
- **A component's page** is a `Story` (`main.rs`): a lead (what it's for), its type and the decisions behind it as chips, a **playground**, its **variants** (`gallery`), and **guidelines** (do's and don'ts).
- **The playground**: a dotted stage with the preview, its options beside it, and the Rust that makes it under them, coloured as code. Options are `Knob`s (`Toggle`, `Choice` as a segmented control or a pop-up past four, `Radio` for longer titles, `Text`); `play(tree, stage, &knobs, ctx)` builds the preview from their values and `code(&knobs)` writes its code. A change rebuilds only the stage and the code; Reset puts the defaults back; a theme switch keeps the values.
- **Files:** `main.rs` (stories, knobs, the window), `chrome.rs` (layout helpers and the playground's `Stage`), `foundations.rs`, `components.rs`. Its wrapping prose (`Prose`, text with `code` spans) and sidebar items (`NavItem`) are the library's since the Documentation window, laid out the same way, uses them too (D-431); each has a page.
- **The sidebar** shows a hairline under its filter while its pages are scrolled (the scroll view's offset, read each frame). **Dialogs** shown from a page close when a button or Escape answers them.
- **Adding a widget:** a `Story` in `components::stories()` with its group, lead, knobs, `play`, `code`, gallery and guidelines. Widgets that need the tree (a dialog, a context menu, reordering tabs) ask through `Request`s handled in `will_draw`.
- **Not yet in it:** `InlineEdit`, `SurfaceView`, `ExpansionView`, the search popups and Find Action, and the declarative `kit::view` layer.
