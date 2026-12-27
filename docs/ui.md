# How `oxide-ui` works (Phase 0)

> **Note:** the tree, the editor and the kit demo now run as `kit` widgets in a `KitWindow`. See [`ui-kit.md`](ui-kit.md) for the framework. The host (§1) and `TextInput` (§2) sections below are still current. The tree (§3) keeps its model, search and accessibility as described, but its painting and events now follow the `kit` model (D-051).

This is the companion to [`rendering.md`](rendering.md), which covers how a `Scene` becomes pixels. This file covers what sits above that: the window host, views, input, IME, accessibility, and the tree widget. The decisions are D-020 to D-028, collated in [`contributing/`](contributing/README.md).

`oxide-ui` is deliberately **not a framework yet** (D-020). Treat everything here as a working prototype, and expect the APIs to change at the end-of-Phase-0 framework decision.

---

## 1. The host (`host.rs`)

`oxide_ui::run_app(app, view, HostOptions)` owns everything platform-related and drives a `View` per top-level window (ADR 0022, D-577); `oxide_ui::run(view, HostOptions)` is an app of one window (the spikes, the kitchen sink). `HostOptions::frame` opens a window at a `TopFrame` the host gave the app when it closed (`App::framed`, D-1798330733):

```text
EventLoop<UiEvent>
 └─ Host
     ├─ app: Box<dyn App>        makes the windows views ask for
     ├─ Gfx: GpuContext, Renderer, TextSystem          (shared by every window)
     └─ tops: Vec<Top>, each:
         ├─ view: Box<dyn View>
         ├─ Surface, SurfaceConfiguration, Scene, back buffer, accesskit_winit::Adapter
         ├─ Cx: window, logical size, scale, cursor, FrameTimer, refresh rate,
         │      + requests (redraw / exit / accessibility-dirty / open / close / focus)
         ├─ its own timing: title bar, live resize, zoom, timed redraw, occlusion, pacing
         └─ windows: its secondary windows (§1.4)
```

**Several windows (ADR 0022).** A view asks for another top-level window with `cx.open_window(args)`: a command line, as the app's own (a folder, `--welcome`). After the callback, `App::open(id, args)` answers with a new view and its options (`Opened::New`), a window already showing it to bring forward (`Opened::Focus`), or to bring forward and give files to open (`Opened::Show` with an `OpenRequest`, passed to `View::open_request`; D-900), or nothing. `cx.open_window_here(args)` opens one in the asking window's place (its position and size) and then closes the asking window, unless the app brought an open one forward instead. `cx.close_window()` closes the view's window: its view saves (`View::will_exit`), its secondary windows go, `App::closed(id)` is told, and when it was the last, `App::all_closed(id)` gives a window to show instead (the welcome screen) or `None` to quit. `cx.exit()` quits: every view saves. A window closed by its close button closes the same way. The window with the keys (a top-level window, or one of its secondary windows) gets the menu bar's choices; each `KitWindow` makes its own menu bar the app's when its window gains focus (`NativeMenu::activate`), so the menus' enabled states are its view's. A wake (`Waker::wake`) reaches every view. From outside the views, an `OpenSender` (given to `App::started`, and used for macOS's `application:openURLs:`, `platform::on_open_paths`) asks for a window from any thread (`UiEvent::Open`); `App::started` also gives the windows to open after the first (the projects open at the last quit), and `App::quitting` is told before the views save on quitting. `cx.relaunch(args)` quits, then starts the program again with `args` (`platform::open_instance_with`). `oxide_ui::instance` hands a launch's arguments to the running copy over a Unix socket (`forward`, `listen`, `stop`); a launch with `--wait` keeps its connection until the copy calls `release` with the token it passed on as `--wait-token=N`. The requests on `Cx` take `&self`, so a view can ask while drawing.

### 1.1 Startup

1. Create the window **invisible**. AccessKit's adapter must be attached before the window is first shown.
2. Create the AccessKit adapter. Its callbacks arrive as `UiEvent::Accessibility` user events through an `EventLoopProxy`.
3. Create the surface, device and renderer, as in rendering.md §6. The `TextSystem` (font discovery, ~26 ms) has been built on a `fonts` thread since `run` began, while macOS launched the app; `init` takes it (D-206).
4. In snapshot mode, settle the view's animations (up to 240 simulated 60 Hz steps), render one frame offscreen, write the PNG, and exit. Otherwise, show and focus the window and request the first frame.

`OXIDE_TRACE_STALLS` prints the startup's steps in ms since `main` began (`host::started`): host, event loop, window, GPU, renderer, first frame presented. On this Mac (D-206) the first frame is on screen at about 240 ms. About 85–100 ms of that is macOS launching the app before the event loop runs, and about 80 ms is macOS calling the new window visible after it's shown. Showing the window earlier didn't help, because showing it takes about 30 ms itself.

### 1.2 The `View` trait

| Method | Called | Contract |
|---|---|---|
| `update(cx, dt) -> bool` | At the start of every frame | Advance animations. Return true while anything moves; the host keeps producing frames until it returns false. |
| `paint(pcx, cx)` | Every frame, after `update` | Push primitives into `pcx.scene`, using `pcx.text` for text. Logical px. |
| `event(cx, &WindowEvent)` | For each winit window event except `RedrawRequested` | Handle input. Call `cx.request_redraw()` if something visible changed, and `cx.accessibility_changed()` if the accessibility tree changed (that also requests a redraw). |
| `accessibility(cx) -> TreeUpdate` | When assistive technology attaches, and after any frame where `accessibility_changed()` was called | Return the **full** current tree. |
| `accessibility_action(cx, request)` | When assistive technology asks for something (focus, click, expand…) | Apply it, then call `accessibility_changed()`. |

`Cx` is shared between event handling and frames. Requests made on it (`request_redraw`, `exit`, `accessibility_changed`) are applied by `Host::flush` after each callback.

### 1.3 Frame scheduling

- **Normal operation:**
  - `ControlFlow::Wait`; events wake the loop.
  - **One axis per trackpad gesture** (D-364): `WidgetTree::scroll` drops the minor axis of precise scrolls; the first 4 px of a gesture decide it, a 150 ms pause or a new gesture (`scroll_began`, from winit's `TouchPhase::Started`, unless within 40 ms of the last event: momentum) decides again. Verifiers and tests start each step's gesture with `new_scroll_gesture`. Scroll views inside scroll views (a code block in a chat message) don't both move.
  - **A trackpad's pinch** (D-542) is `Event::Magnify { pos, delta }` (winit's `PinchGesture`), sent by `WidgetTree::magnify` to the widget under the pointer and bubbled until one takes it; scale by `1 + delta`. A mouse's wheel is `Event::Scroll` with `precise: false` (lines, 40 px each); a trackpad's two-finger scroll, `precise: true`.
  - `Waker::wake` posts one `UiEvent::Wake` at a time: wakes sent before the view handles it merge into it (D-360), so `View::wake` must drain everything waiting.
  - After each callback, `flush` turns `cx.redraw` into `window.request_redraw()`.
  - `about_to_wait` requests another frame while the last `update` returned true. This is "redraw on demand", which gives 0% CPU at idle.
- **Occluded (D-022):**
  - `get_current_texture` returning `Occluded` sets `occluded`.
  - While it is set, `about_to_wait` switches to `WaitUntil(now + 100 ms)` and requests a frame, so the host *polls* visibility instead of waiting for an `Occluded(false)` event that may never arrive. The first successful frame clears it. In the first second after the window is shown it polls every 8 ms: the first frame is usually painted before macOS calls the window visible (D-206).
  - **Gotcha:** when the screen is locked, every window is occluded, so windowed benchmarks can't run. Use `--bench-headless` instead.
- **Live resize (macOS, D-048):** the layer's contents gravity is top-left, so frames are never stretched. On `Resized`, the host reconfigures the surface and draws a frame *synchronously*, with `presentsWithTransaction` on until resize events stop for 200 ms. The frame and the new window size then appear together.
- **Animating frames with nothing to show (D-060):** a frame whose damage is empty returns before presenting, so it never blocks on vsync. If the view is still animating, the host doesn't request the next frame at once, which would spin at 100% CPU with `dt ≈ 0`. It sets `WaitUntil(frame start + one refresh)`, and `new_events` requests the frame when that time comes.
- **Input lag tracing (D-066):** with `OXIDE_TRACE_STALLS=1` the host records when each key or mouse *press* arrives and how long until the next present (releases don't count: they usually draw nothing). `OXIDE_TRACE_FRAMES=1` logs each step of the loop. macOS delivers `RedrawRequested` aligned to the display refresh, so a request can wait up to one refresh (seen: 7.7 ms).
- **Stall tracing:** `OXIDE_TRACE_STALLS=1` prints any window event, user event or swapchain acquire that takes over 20 ms, with a timestamp. That's how the 1 s `nextDrawable` timeout at launch was found (D-060).
- **Timing:** CPU time is build + encode. The vsync wait inside `get_current_texture` is excluded. Present intervals are measured between presents, and `FrameTimer::pause()` stops idle gaps from counting as jank.

- **Files dropped from other apps** (D-277): winit's `DroppedFile` (one per file) goes to the view like any event, `KitWindow` hands it to `WindowDelegate::file_dropped` with where it dropped. A drag from another app moves no cursor events, so on `HoveredFile`/`DroppedFile` the host asks the platform where the mouse is (`platform::mouse_in_window`; AppKit's `mouseLocationOutsideOfEventStream` on macOS, the last cursor position elsewhere).
- **Dragged files find their widget first** (D-1797977211): `KitWindow` gathers a drag's files into a `FileDrag` and, while they're held over the window, sends `Event::FilesOver` each frame to the innermost widget there whose `Widget::takes_files` is true (`FilesLeft` when they go, `FilesDropped` when they're let go). Only a drop no such widget is under reaches `WindowDelegate::file_dropped`, a file at a time.
- **Files dragged out** (D-1797977211): a widget names what its drag carries with `EventCx::set_dragged_files`. Once a press where the mouse is would reach another window, the system takes the drag on (`platform::drag_files`, an `NSDraggingSession`; macOS only so far) and the widget gets `Event::DragTaken` in place of a `MouseUp`.
- **Pictures of the window** (D-696): `Cx::capture_to(path)` asks for one; after the next frame is presented, the host paints the whole window again into a scratch scene (`full: true`), renders it offscreen (`Renderer::snapshot`), writes the PNG and asks for another frame. Overlays in windows of their own aren't in it. Headless, nothing is written (the snapshot is the picture).

---

### 1.4 Secondary windows (ADR 0013)

Besides the main window, the host runs **secondary windows** for popups the user can move anywhere (Find and Replace in Files). They share the main window's GPU device, renderer and text system; each has its own surface, retained back buffer, scene and AccessKit adapter.

- **Requests:** the view asks for windows (`View::take_window_requests`, checked after every callback), and the host makes and drops the native windows.
- **Look:** as IntelliJ's popup windows (D-201): no system frame; a borderless, transparent window (a compositing alpha mode) exactly the popup's size, the view drawing it edge to edge with see-through rounded corners. On macOS the system's shadow is on and follows that shape (`platform::invalidate_shadow` after a frame at a new size); the window's shape is also given as a corner mask from its body's radius (`platform::set_corner_radius`, the opaque quad filling the window: D-443), so the outline and shadow round its corners smoothly instead of from its alpha cut at a threshold, so the window's frame (for snapping and placement) is the popup's real edges. Its frames are always drawn whole, cleared to transparent.
- **Stacking:** each is ordered just above the IDE's window when it opens, and again whenever the IDE's window comes forward (`platform::order_above`): above it, without moving with it.
- **Events and drawing:** a secondary window's events go to `View::window_event`, and its frames to `View::window_paint` (damage and blits as the main window's; the host repaints a titled window's damage only, and a borderless one whole each frame for its shadow, D-1797340777). Its timed redraws join the loop's scheduling. When one closes, the IDE's window takes focus back.
- **Overlays' windows (D-427):** every overlay of the main window's tree but window-filling ones (`Placement::Fill`: modal dialogs, the dock preview) is shown in a native window of its own, so a menu or popup can reach past the IDE window's edges. The overlay stays in the main tree (its widgets, callbacks and keys unchanged); `KitWindow` opens a `WindowStyle::Overlay` window per overlay after each main paint (`sync_overlay_windows`), moves and resizes it with the overlay, and closes it with it. Its frames paint the overlay's subtree at the window's origin (`WidgetTree::paint_overlay`, `Scene::set_origin`); the main window's paint skips such overlays and marks those its damage reaches to paint again (`overlay_dirty`, `View::window_dirty`). Its mouse events are moved into the main window's px and handled as the main window's (`overlay_window_event`). On macOS the window never becomes key or main (winit's class's `canBecomeKeyWindow`/`canBecomeMainWindow` answer no for windows listed as overlays: swapping the class instead trips AppKit's property cache), so the IDE's window keeps the keys, its input method and its active look; it's a child window of the IDE's (moving and hiding with it); a tracking area brings it mouse moves though it isn't key; tooltips' and expansions' windows let the mouse through (`set_cursor_hittest`). Placement keeps within the screen's visible area around the window (`platform::screen_around`) instead of the window. A new window reads as occluded for a moment: its frame is retried every 50 ms for up to a second. An overlay's `OverlayOptions::window` (D-917) can keep it in the window (`InWindow`: an undocked tool window) or give it a window that isn't the IDE window's child (`Detached`: a tool window in Window mode; ordered above the IDE's window once, then on its own, at the normal level, never key, and placed anywhere rather than within the screen). Headless (and with `OXIDE_OVERLAY_WINDOWS=0`) overlays stay in the window; `OXIDE_OVERLAY_WINDOWS=1` puts them in windows headless too (each drawn to its own `-window-<id>.png`). Secondary windows' own trees keep their overlays inside them.
- **Snapshots:** no native windows headless. Every top-level window's view is woken, updated and painted each step; script steps go to the newest (the one with the keys); each is written at the end, the first to the snapshot's path and the rest to `<name>-top-<id>.png` (ADR 0022). A window the view opens gets focus (an overlay's doesn't) (typed text goes to it, clicks inside its rect go to it in its own coordinates), and at the end each is drawn to `<name>-window-<id>.png` and onto the main image where it sits.

### Serving a window (`remote.rs`, ADR 0023's spike, D-893)

`OXIDE_SERVE=addr` (with `--snapshot`, so the app runs headless) makes the host wait for one TCP client after building the first window, then run that window for it (`Host::serve`). It turns the client's messages (`remote::Input`) into the `WindowEvent`s a window would get, plus `View::remote_key` for keys (winit's key events can't be made: the keymap is asked, else the text is typed). It paints as a live window does, partial damage and blits included, and sends each frame's `FrameHead`, glyph uploads and scene instead of rendering it. Input is numbered, and each frame says the last input it includes, so a client can time input to screen. Wakes from other threads are polled every 16 ms (the loop holds the event loop). `OXIDE_SERVE_DEBUG=1` prints each frame's damage and contents. The client is `spikes/remote-spike`.

## 2. Text input and IME (`text_input.rs`)

`TextInput` is a single-line field: `text`, a `caret` (byte offset, always on a char boundary), an optional `Preedit`, and the last painted `caret_rect`.

### 2.1 Where text comes from on macOS (winit 0.30)

| User action | Event received | `TextInput` does |
|---|---|---|
| Plain typing (`a`, `.`) | `KeyboardInput { text: Some("a") }` | Insert at caret |
| Composing (Kana, Pinyin, dead keys) | `Ime::Preedit(text, cursor)` (repeated) | Store as preedit; display it inline, underlined; don't touch `text` |
| Composition chosen | `Ime::Commit(text)` | Clear preedit, insert committed text |
| Composition cancelled | `Ime::Preedit("")` or `Ime::Disabled` | Clear preedit |
| Arrows / Backspace while composing | (handled by the input method) | Ignored, so the input method owns them |

winit sends one of these per keystroke, never both. That was verified in winit's `view.rs` `insert_text` and `key_down`. So inserting on both `KeyboardInput.text` and `Ime::Commit` never double-inserts.

### 2.2 Display and the candidate window

- `display()` splices the preedit into the committed text at the caret. It returns the display string, the preedit byte range (for the underline) and the caret position, which is inside the preedit if the input method gave one.
- `paint()` shapes that string and draws:
  - the text;
  - a 1 px underline under the preedit, located with `ShapedLine::x_for_byte`;
  - the caret.

  It records `caret_rect`.
- The owning view passes `caret_rect` to `window.set_ime_cursor_area` whenever it changes, so the input method's candidate window appears next to the caret.
- IME is enabled with `window.set_ime_allowed(true)` while a text-accepting widget has focus. In the spike that is the tree, because typing starts speed search.

---

## 3. The tree widget (`tree.rs`)

### 3.1 Data

```text
FileTree.nodes: Vec<Node>       Node { name, parent, children: Vec<u32>, is_dir, depth }
TreeView.expanded: Vec<bool>    per node
TreeView.rows: Vec<u32>         visible node ids in display order (the "flattened" tree)
```

- **Expand row r:** `rows.splice(r+1..r+1, visible_descendants(node))`. The insert includes descendants that were already expanded, so re-expanding a parent restores its open subdirectories.
- **Collapse row r:** find the first following row with `depth <= node.depth` and `drain` everything between. If the selection was inside the drained range, it moves to the collapsed row; if it was after the range, it shifts up.
- **Expand/collapse all:** rebuild `rows` with one depth-first walk. 108k rows take 0.4 ms.

### 3.2 Painting (virtualized)

The row range drawn is `scroll / ROW_HEIGHT` to the end of the viewport, plus two rows. Per row:
1. the selection background (active or inactive color, depending on focus);
2. a disclosure triangle for directories;
3. speed-search match backgrounds;
4. the label.

Labels are shaped once per node id and cached. The cache is pruned to rows near the viewport, and cleared when the scale changes. Painting therefore costs O(visible rows), whatever the tree size.

### 3.3 Speed search

- The first printable keystroke while the tree has focus opens the search field, a `TextInput` shown as "Search for: …" across the top of the tree. Later keystrokes and IME events go to it.
- **After each edit** (`search_edited`):
  1. Build a `Query` (lowercased once).
  2. Scan rows from the selection, wrapping, with the allocation-free `Query::matches`.
  3. Select the first hit and cache whether anything matched. The cached flag makes the field red without rescanning every frame.
- **Painting** calls `match_ranges` only for visible rows, to get byte ranges for the green highlight. It prefers a contiguous match, then falls back to a greedy subsequence.
- **Keys while open:**
  - Up/Down: previous/next match, wrapping;
  - Esc: close;
  - Enter: toggle the row and close;
  - Backspace to empty: close.

### 3.4 Accessibility

`TreeView::accessibility(scale)` returns nodes plus the focused node id. Node ids are:

| Id | Node |
|---|---|
| `1` | the tree |
| `2` | the search field |
| `2^32 + node id` | a row (stable while the tree is unchanged, so AccessKit can diff updates) |

The view wraps these under a `Window` root (id 0) and returns a `TreeUpdate`. Only rows within one page of the viewport are exposed (D-024). Bounds are physical px. Actions are routed back through `TreeView::accessibility_action`.

**Screen reader support (D-916):** `oxide_ui::accessibility` holds the switch the workbench sets from its setting (`set_screen_reader_support`); while it's on, `WidgetTree::track_tooltip` shows no hover tooltips. `screen_reader_running()` asks the platform (`NSWorkspace.isVoiceOverEnabled` on macOS; false elsewhere for now). `WidgetTree::accessibility_label(id)` gives what a widget tells assistive technology it's called, for a stand-in that takes the focus for it (the bars' focus ring, D-915).

---

### 3.5 Look (D-112)

IntelliJ's New UI: 24 px rows. Each row has a chevron icon for a folder with children, the item's icon 18 px after the row's indent, and the name 6 px after that. Selection is a rounded highlight inset 4 px (blue focused, grey otherwise). The root shows its name in bold and its path after it in secondary text (`~/…`). Text uses `theme::UI_TEXT`, neutral rather than the editor's colour. Icons come from `TreeView::icons(f)` (name, is folder → icon), falling back to `oxide_ui::icons`: folder, and generic file types by extension.

## 4. Running the spike

```sh
cargo run --release -p ui-spike                               # cargo registry (~108k nodes)
cargo run --release -p ui-spike -- ~/some/project             # any directory
cargo run --release -p ui-spike -- --bench                    # windowed scroll + search bench
cargo run --release -p ui-spike -- --bench-headless           # same, offscreen (works when locked)
cargo run --release -p ui-spike -- --snapshot t.png --expand-all --search mod.rs
```

Shortcuts:
- `Cmd+=`: expand everything;
- `Cmd+-`: collapse everything;
- typing: speed search;
- arrows, PgUp/PgDn, Home/End: navigation;
- Enter: toggle the row.
