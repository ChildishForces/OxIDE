# Input, windows and the platform layer

This guide covers how OxIDE talks to the operating system and to the user's hands: the host's event loop and energy rules, native windows (the main window's title bar, secondary windows, popup and overlay windows, several project windows in one process), the IDE zoom's coordinate rules, keys, actions, keymaps and menus, IME and pointer input, and the small native services (file panels, dropped files, opening URLs and files, the command line). The code lives mostly in `oxide-ui` (`host.rs`, `kit/`, `platform/`), with the keymaps other editors use in `oxide-keymaps` and the app's startup in `oxide-app`. The mechanics are in [`../ui.md`](../ui.md) (the host, IME and the tree) and [`../ui-kit.md`](../ui-kit.md) (widgets); the related ADRs are [ADR 0001](../adr/0001-ui-framework-model.md) (retained widgets), [ADR 0002](../adr/0002-keymap-actions-responder-chain.md) (keymap, actions and the responder chain), [ADR 0013](../adr/0013-secondary-windows.md) (secondary windows) and [ADR 0022](../adr/0022-one-app-many-project-windows.md) (one app, many project windows).

Platform code follows the repository's rule: macOS first, cross-platform by construction. Anything native sits behind `cfg` in a `platform` module, with no-ops elsewhere. After changing the host, rebuild every binary (`cargo build --release --workspace`): stale spikes keep old bugs (D-542, D-486, D-560).

## The host and its event loop

- **Windowing is winit 0.30** (stable). Revisit when 0.31 is stable or its IME and multi-window improvements are needed (D-006).
- **The host runs an `EventLoop<UiEvent>`** whose user events carry AccessKit requests and wakes. A window is created invisible (AccessKit's adapter must exist before it is first shown) and shown once the GPU is ready. The host owns the surface, renderer, text system and scene (D-021).
- **Redraw on demand:** `ControlFlow::Wait`, with frames requested only while something animates. Measured 0.0% idle CPU in spike 1 (D-015).
- **While the surface reports occluded, retry with `ControlFlow::WaitUntil(+100 ms)`,** and request the retry from `new_events` only when the cause is `ResumeTimeReached`. Never call `request_redraw()` from `about_to_wait` to wait for something: winit delivers it at once, ignoring `WaitUntil`, and a hidden window spun at 100% CPU. Waiting for `Occluded(false)` alone is wrong too, since wgpu can read "hidden" right after `set_visible(true)` and the event never comes. Measured with the screen locked: 0.06 s of CPU per 8 s (D-046, replacing D-022 and D-015's stop-on-occluded).
- **An animating frame with nothing to draw doesn't present,** so it doesn't wait for vsync. Such frames wait one refresh with the same `WaitUntil` + `new_events` pattern, or the host spins with `dt ≈ 0` (D-060).
- **Wakes merge.** A wake already on its way absorbs later ones (`WAKE_PENDING` in `host.rs`); the flag is cleared with `swap` just before the view handles the wake, so a wake sent meanwhile posts again and none is lost. Every `wake` drains its channels fully. Before this, bursts (file watchers, build output, preview frames) queued thousands of wakes and the UI thread stopped taking input for 15 s (D-360).
- **Lifecycle hooks:** `View::will_exit` (winit's `exiting`), `WindowDelegate::window_focus_changed` and `WindowDelegate::will_exit` exist so the app can autosave and end child processes (D-076, D-178).

### Several top-level windows in one process

`oxide_ui::host` runs any number of top-level windows (D-577, D-578, D-579; ADR 0022):

- Each `Top` has its own `View`, surface, back buffer, scene, accessibility adapter, `Cx`, title bar, live resize, zoom, timed redraws, occlusion, pacing and secondary windows. The GPU device, renderer and text system are shared.
- `run_app(app, view, options)` takes an `App`: `open(id, args)` answers a window request with a new view, a window to bring forward, or nothing; `closed(id)`; `all_closed(id)` returns a window to show when the last one closes, or `None` to quit. `run(view)` remains an app of one window (spikes, the kitchen sink).
- `Cx` has `open_window`, `close_window`, `focus_top`, `exit` (all `&self`, usable while drawing), plus `open_window_here` (the new window takes the asking one's frame) and `relaunch`.
- The window with the keys gets menu choices. Wakes reach every view. A window's close button closes that window only.
- Snapshots step every window and write the extra ones to `-top-<id>.png`.

## Energy and the UI thread

- **Use timed redraws, never polling.** The caret blinks every 500 ms (IntelliJ's default), solid while typing, stopped when the window loses focus. Hover delays, spinners, tooltips and indeterminate progress bars use timed rect redraws too (D-040, D-049, D-085, D-118, D-131, D-164). Spinners and progress bars repaint only their rect while shown and moving; idle costs nothing (D-404, D-406).
- **Draw a caret with `DrawCx::caret`,** never a quad and a timer. While the window is busy its phases repaint only the caret; once nothing else has been drawn for 2 s, macOS's compositor shows it as a layer and no frames are drawn, until anything changes (ADR 0030, D-1798675579).
- **An idle window draws nothing at all.** One frame, however small, makes macOS's GPU driver hold about 390 MB until a few seconds after the last one. Something that repaints on a timer, or invalidates or lays out again when nothing changed (a poll with the same answer), keeps it for good and takes the caret back. `OXIDE_TRACE_FRAMES=1` shows it: `caret: to us` in a window nobody is touching (ADR 0030, D-1798675579).
- **Idle stays near 0% CPU.** Measured 0.20% (D-060) and 0.30% (D-114) with a blinking caret after rust-analyzer settled; the budget is about 0.7%. A blink frame's cost is fixed overhead (wake-up, swapchain acquire, full back-buffer copy, present, compositor), not drawing (D-047, D-060, D-114).
- **Nothing in `will_draw` may ask the system anything per frame.** The terminal asks a shell whether it runs a command only on output, at most every 250 ms, and open tabs' paths are checked on disk only when the tabs change (D-367).
- **Work found for the first frame runs off the UI thread if it can be slow.** Run and preview gutter markers for all files are found on a worker (`runnables_found`) and shown once found; without a waker (tests) the work still runs inline. Why: the Swift grammar's queries caused a 280 ms first-frame stall (D-358).

## The main window on macOS

### Live resize

Resize without artifacts, as Zed's GPUI does: contents gravity top-left on the `CAMetalLayer` (a stale drawable is never scaled), draw synchronously inside `WindowEvent::Resized`, and set `presentsWithTransaction = true` during a live resize, switched off 200 ms after the last `Resized` because it adds latency. The layer is reached through `wgpu::Surface::as_hal::<Metal>()` in `crates/oxide-ui/src/platform/macos.rs`; other platforms get no-ops (D-048).

### The title bar and the traffic lights

- **The app opts into a transparent title bar** over a full-size content view (`HostOptions::transparent_titlebar`; spikes don't) (D-111, maintainer).
- **Traffic lights are laid out as the JetBrains Runtime does** (`AWTWindow.m`, `setUpCustomTitleBar`): no toolbar; the title bar container pinned to the top at the header's height (40, compact 32); each button centered vertically, the first `height / 2` from the left and each next one 20 px on. The host re-applies the layout on density or full-screen changes. Measured live: centers at x 20/40/60, y 20 (default) and x 16/36/56, y 16 (compact) (D-190, maintainer; replacing D-111's empty `NSToolbar` and D-188's toolbar switch for compact mode).
- **Full screen hands the layout back to AppKit,** as JBR's `resetCustomTitleBar` does: the title bar's container, the title bar and the traffic lights take their frames from AppKit again, and the host reports the header's own height (40, compact 32) since macOS slides its bar over the content; leaving full screen re-applies the custom layout. Leaving them out of both OxIDE's constraints and AppKit's autoresizing gave them no layout at all (a ~265 px header, lost traffic lights). Not verified live; the branch widget still starts 78 px in while in full screen (D-284, maintainer).
- **Elements in the title row are absolutely positioned** (the run widget at the right; the project widget, branch widget and profile picker in a group at the left past the traffic lights, with no centered project name since D-568). Without a transparent title bar (Windows, Linux) the row has no height. Revisit with the Windows port (D-171, D-184).
- **Double-clicking the title bar** is handled by `KitWindow`, since the title bar is transparent over OxIDE's view and its widgets take clicks: a left double-click above `titlebar_height`, not in full screen, that no widget took, calls `platform::title_bar_double_clicked`, which follows System Settings' "Double-click a window's title bar to" (`AppleActionOnDoubleClick`: Minimize minimizes, None/Do Nothing does nothing, Fill and Zoom/Maximize/unset zooms; the older `AppleMiniaturizeOnDoubleClick` too). A no-op elsewhere (D-356; D-351 first called AppKit's `performZoom:`, whose animation left the content behind).
- `WidgetTree::native_window` gives the native window, e.g. for the window's own full screen (D-327).

### Zoom (the window's green-button sense)

Zoom is OxIDE's own animation so the content moves with the window. `platform::zoom_frames` gives the frames (to the screen's visible frame; if already there, back to the remembered frame, else three quarters of the screen, centered), 0.28 s with in-out cubic. The host runs it (`Cx::zoom`): at the start of a frame it sets the window's frame (not displayed by AppKit), takes the new size, draws once and presents with the live resize's Core Animation transaction (D-048); the matching resize event is skipped; the next step comes a display frame later. Window ▸ Zoom is OxIDE's action (`window.zoom`). Measured: one frame per step, 4–8 ms apart. The green button still uses AppKit's zoom, and Minimize stays AppKit's (D-356, D-358).

### Dragging the window

Every window drag is OxIDE's own:

- With OxIDE's title bar up, the window isn't movable by AppKit (`setMovable(height <= 0)`); `KitWindow` starts a drag with winit's `drag_window` (`performWindowDragWithEvent`, documented to work on an unmovable window, which the JetBrains Runtime relies on) only from a left press in the title bar that no widget took. Why: AppKit dragged the window from presses on title-bar dropdowns (D-560, maintainer).
- winit's view class answers `mouseDownCanMoveWindow` with no (`platform::set_title_bar`, added once with `class_addMethod`; a failure is printed). AppKit asks the view under a press whether it may move the window, and with yes (any non-opaque view, as winit's is) the window server starts a drag before the press reaches OxIDE, `setMovable(false)` notwithstanding, so title-bar buttons dragged the window. Secondary windows drag from their headers. A real-mouse drag from a button and from empty space wasn't verified (D-569).

## Secondary, popup and overlay windows

### Secondary windows

Secondary windows (`kit::secondary`; options in ADR 0013) are kept by the main `WidgetTree`, each with its own tree (D-197, maintainer):

- `KitWindow` routes each window's mouse (with its own click counts), keys, IME and accessibility to its tree. Keymap actions go to that tree's responder chain, then its window's own, then the delegate, never the main window's widgets; menu choices go to the window with focus.
- The host gives each its own surface, scene and AccessKit adapter, sharing the GPU device, renderer and text system. Windows are made and dropped on request, timed redraws are scheduled per window, and the IDE window takes focus back when one closes.
- Stacking is owned (above the IDE's window, not moving with it), ordered above it on open and whenever the IDE window comes forward. Position and size are remembered per project, and frames are saved per key, so Find in Files' and Settings' don't overwrite each other (D-324).
- `WindowSpec::style` is `WindowStyle::Popup` or `Titled { title_bar, maximizable }`. A titled window keeps the system frame (macOS: transparent full-size-content title bar, title hidden), uses `with_enabled_buttons(CLOSE | MINIMIZE)` when not maximizable, an opaque surface, no shadow from its pixels and no `configure_popup`. Its traffic lights follow the main window's JBR layout (D-190) at its own title-bar height; `platform::title_bar` keeps constraints per `NSWindow`, dropped on close (`forget_title_bar`), so a second window doesn't undo the main one's. A secondary window's root takes ⌘W, so it doesn't reach the workbench and close an editor tab behind it (D-324, maintainer).
- A titled secondary window repaints like the main window: whole when its back buffer isn't valid (opened, resized, surface lost, an atlas overflow), else only its tree's damage, scissored, after its `scroll_rect` blits (through a scratch texture); nothing damaged, no present. Its root must fill its bounds with an opaque color, since a partial frame doesn't clear. A borderless one (a popup, an overlay's window) is drawn whole each frame, cleared to transparent, since partial repaints would blend over its see-through shadow (D-198, D-1797340777). A live resize draws it at once in its `Resized` event and presents inside Core Animation's transaction until resize events stop for 200 ms, as the main window does (D-048), or AppKit shows the old frame at the new size first and the content jumps (D-1797343534). A window's tree runs its timers when that window paints (`update` in `window_paint`), or its tooltips never fire (D-198).
- Per-frame syncing of a dialog (in the workbench's `will_draw`) touches its widgets only when what they show changed (`get_mut_quiet` to compare, `get_mut` to change): every event in a secondary window also runs a main frame, so a `get_mut` each frame repaints and lays out the dialog again on every step of a scroll (D-1797340777).

### Popup windows

Popup windows follow IntelliJ (D-201, maintainer; replacing D-197's titled windows with hidden chrome and D-198's drawn shadow in an 18 px `SHADOW_MARGIN`):

- On macOS a popup is a borderless, transparent window exactly the popup's size, drawn edge to edge with rounded corners, with the system shadow on (`has_shadow`), which macOS computes from the window's alpha. After a frame at a new size the host calls `invalidateShadow` (`platform::invalidate_shadow`) so the shadow follows the shape. Why: counting a drawn shadow as part of the window made snapping happen at the shadow's edge. On Windows and Linux a borderless window has no system shadow, so popup windows have none there for now.
- `draw_framed_popup` draws only a lighter 1 px edge (macOS already draws a dark outline around a borderless shadowed window, so a drawn dark edge doubled it), on 8 px corners (`FRAMED_RADIUS`, 2 px rounder than an in-window popup's), with content 1 px in. In-window popups keep their own look (`draw_popup`: shadow, 6 px corners, 1 px border) (D-202, D-199, maintainer). Frames saved before D-201 include D-199's old 28 px margin, so a popup may open 28 px larger once.
- Borderless windows lose macOS's resize edges, so `WindowFrame`, the window's root, resizes from a band just inside the popup's edges, with resize cursors, moving and sizing the native window as the mouse drags (its margin is 0 since D-201). The surface uses a compositing alpha mode (premultiplied, else post-multiplied; the renderer's output is premultiplied). Resizing on Windows and Linux would need `drag_resize_window` at the edges (not done) (D-198, D-199, D-201).
- **Smooth corners come from a corner mask.** macOS draws a borderless window's outline and shadow from its alpha cut at a threshold, which steps at antialiased corners, so OxIDE adds `-[NSWindow _cornerMask]` (private; Chromium and Electron use it) to winit's class once (`class_addMethod`), returning a stretchable rounded rect for windows given a radius and `NSWindow`'s own answer otherwise. The radius is found from what the window draws: after each paint the host looks for the opaque, unblurred quad filling the window (`host::body_radius`) and sets it when it changes (`platform::set_corner_radius`, `_cornerMaskChanged`, `invalidateShadow`), so no widget changes. A no-op off macOS. Revisit if macOS drops `_cornerMask` (corners go back to stepped; nothing breaks) or a popup's body isn't a single filling quad (D-443).

### Overlays in native windows

Every overlay of the main window's tree except window-filling ones (`Placement::Fill`: modal dialogs, the dock preview) shows in a borderless native window (`WindowStyle::Overlay`) placed within the screen's visible area, so menus and popovers can extend past the IDE window. The maintainer chose "always a native window" (D-427, maintainer).

- The overlay stays a widget of the main tree, so popup code doesn't change: `KitWindow` opens, moves and closes a window per overlay after each main paint, paints the subtree at its origin (`Scene::set_origin`, `WidgetTree::paint_overlay`), and routes its mouse events to the main window's handling in main-window px. The main paint skips overlays and marks those its damage reaches (`overlay_dirty`). Secondary windows' own overlays stay inside them.
- On macOS an overlay window must never become key or main (the IDE would lose keys, IME and its active title bar). winit's window class's `canBecomeKey` / `canBecomeMain` are replaced once with methods answering no for windows on an overlay list (a dynamic subclass tripped an AppKit assertion). It's a child window of the IDE's; a tracking area brings mouse moves; see-through overlays (tooltips, expansions) let the mouse through; closing gives no focus back.
- A newly shown window's surface reads as occluded for a moment, so an overlay window's first paint is retried every 50 ms for up to a second. Overlay windows paint only when marked, so idle stays idle. The cost, a native window and surface per popup opening, is accepted.
- Headless runs keep overlays in the window, as does `OXIDE_OVERLAY_WINDOWS=0`; `=1` puts them in windows headless too, each written to `-window-<id>.png`.

### Overlay ownership and dismissal

- **An overlay opened from inside another overlay is owned by it** (`EventCx::show_overlay` through `set_overlay_opener`, as `show_overlay_from` does for submenus, D-231): a click in it keeps the outer one open, and closing the outer one closes it. An explicitly given owner is kept. Why: every pop-up button, menu or popup opened inside a popover dismissed the popover on click; fixing it in the tree fixed them all (D-572).
- **A dropdown closes on its own button.** In `WidgetTree::mouse_down`, before overlays are dismissed, a press on the button of a dropdown it would dismiss closes the dropdown, and the press and its release are consumed (no widget gets them, focus stays). This applies only to `Placement::Below` / `Above` overlays; context menus at a point, completion lookups, in-place editors and dialogs let the click through to what's underneath, as IntelliJ does. The button is the widget whose frame is the anchor, the widget that opened it (`EventCx::show_overlay`'s opener, D-274), anything inside either, or, for widgets that draw their own buttons, wherever `Widget::is_dropdown_button(frame, anchor)` says (asked when the press is inside the anchor; `kit::same_rect` compares to half a pixel). It never counts inside a text field's text (a click there closes suggestions and places the caret), though a search field's history button counts. The status bar's segments, the run widget, breadcrumbs, the branch widget, `IconBar` and `SearchField` implement it. Revisit: a dropdown anchored to something larger than its button should anchor to the button (D-1132, D-1133, maintainer).

## The IDE zoom and coordinates

The IDE zoom scales the whole UI, so the host and kit convert at the OS boundary, exactly once:

- **Every size and place handed to winit or AppKit** (secondary windows' frames, overlay windows, the IME caret rect, live resize) is multiplied by the IDE zoom, and every one read back (window origin, screen visible area, mouse position, title-bar height) is divided by it. The host compares the zoom each frame (`sync_zoom`) and redraws everything when it changes. The host also records the system appearance (`theme::system_dark`) when a window opens and on winit's `ThemeChanged` (D-591).
- **Every path a window's frame takes is in UI units** and goes to the OS through `zoom::to_os` exactly once. `WidgetTree::screen_origin` returns UI units (the OS's points divided by the zoom), so overlay windows (D-427), Inspect, Documentation, Find in Files and Settings land in the right place at any zoom; secondary windows' edge resizing (`secondary.rs`, `screen_frame`) works in UI units too. Mixing points and UI units put a menu off by the window's screen position × (zoom − 1) (D-1050).
- **A split view's divider limit** (its window's size) is in UI units, so dividers drag the right distance at any zoom (D-1051).
- **Secondary windows convert pointer and scroll events with the window's current scale** (`zoom::ui_scale`), as overlay windows do, and a paint at a scale other than the window's re-reads its frame. A zoom change is not a move, resize or screen change, so a cached scale made clicks land short (Settings' foot buttons were unreachable at 80%). Headless runs have no native windows, so no test reaches this path (D-1053).
- **Native layers** (`CALayerHost`, used by live previews, D-347; see [`../ui-kit.md`](../ui-kit.md)) are placed in UI units. `platform::sync_native_layers` passes every rect (the layer's and each piece's) through `zoom::rect_to_os` first, and `KitWindow` re-places layers when the zoom changes even if their UI-unit rects didn't. The bug only shows away from 100% zoom, so test there (D-1043).

## Keys, actions and the responder chain

### Dispatch

- **Commands are actions** (ADR 0002). A `Keystroke` is built from the key without modifiers; `Keymap::default_macos()` mirrors IntelliJ's macOS keymap. A mapped keystroke becomes actions; anything else is delivered raw, for text input only. Dispatch order: key-taking overlays deepest-first, then the first responder and its ancestors (`Widget::perform` / `validate`), then the window's built-ins (`insertTab` / `insertBacktab` → the key-view loop), then the delegate (D-054).
- **Keys for a key-taking overlay go deepest-first inside the overlay,** then up to its root, before the first responder (`send_into`). Sending only to the overlay's root let arrows fall through to the editor (D-053).
- **Test key behavior by sending actions** (`tree.perform_action(..)`) and with unit tests using probe widgets: winit's `KeyEvent` can't be constructed, so pixel verifiers can't synthesize key presses (D-053, D-054).
- **Don't take IntelliJ's shortcuts for anything else** (⌘⇧F is Find in Path) (D-054).
- **Name every function key, F1–F12, in the key-name table.** A test requires every function key the default keymap binds to come from the real winit key. A gap at F7 made ⌥F7 work only from the menu, which headless runs (performing actions directly) couldn't catch (D-100).
- **`EventCx::dispatch_action` queues an action;** `KitWindow` runs queued actions after each event through its full `perform_action`. `ActionRegistry::standard()` holds titles in IntelliJ's wording; `register_owned` adds runtime titles; `Keystroke::display_mac()` renders `⌘D`, `⌥⇧←`. Find Action (⇧⌘A, `ide.findAction`) lists entries grayed by `validate_action` (D-055, D-074).
- **`widgets::Callback` is the button callback type,** so `Action` means only a command (D-055).

### One key, several actions

- **A key may be bound to several actions;** the keymap tries them in order and the first view that validates one takes it. Examples: F2 is Next Highlighted Error ahead of the debugger's Set Value (an editor with problems takes it, one without declines in `validate`, and in the Variables tree, with no editor in the responder chain, Set Value gets it); ⌘D is Duplicate Line in the editor and View Difference in the test tree, as in IntelliJ; ⇧⏎ tries Start New Line before Insert Newline, which a plain text box declines; Tab is `editor.expandLiveTemplateByTab` first, then `insertTab` (D-584, D-587, D-623, D-627).
- **`Keymap::bind_first`** binds an action ahead of an existing one on the same keys; its handler takes it only in its context (focus in a terminal session), otherwise it falls through: ⌘K Clear Terminal over Commit; ⌃↓ and ⌃Space over Method Down and Basic Completion (D-790).

### Gestures and particular keys

- **⇧⇧** is detected in `KitWindow`: two quick, clean Shift taps; a slow tap, a held Shift or a key between cancels (D-081). **⌃⌃** (Run Anything) is detected the same way (D-618).
- **The ⌥⌥ gesture** (IntelliJ's): ⌥ tapped alone, then pressed again within 400 ms and held; ↑/↓ clone the caret above/below, repeating while held (`DoubleAlt` in `KitWindow`, beside ⇧⇧) (D-213, maintainer).
- Double Shift and double Ctrl are keymap entries (`double-shift`, shown ⇧⇧) so users can remove or move them (D-923).
- **⌘-hover:** `KitWindow` re-sends hover on `ModifiersChanged`, so ⌘-hover underlines update when ⌘ is pressed or released without moving the mouse (`WidgetTree::set_modifiers` simulates it in tests) (D-082).
- **Modifier changes reach the delegate:** no widget hears them, so the kit calls `WindowDelegate::modifiers_changed(tree)` on `ModifiersChanged`, drawing if asked. Use it for "release the modifier to choose" UIs such as the Switcher (⌃⇥) (D-968).
- **Soft-wrapped text:** ⌘← / ⌘→ and Home / End go to the visual row's start or end (the end being before the next row's start), as macOS text views and IntelliJ's soft wraps do; a line's first row keeps smart Home (D-354).
- **A text field always validates and performs Undo/Redo,** so ⌘Z never reaches the editor behind it (D-380, D-413). Plugin actions get titles, keys (never a plain key) and a menu place (D-380).
- **Key choices that differ from a naive reading of IntelliJ:** Unwrap/Remove… is ⇧⌘⌦ (forward delete), not ⇧⌘⌫, which IntelliJ's macOS keymap uses for Last Edit Location; Surround With… is ⌥⌘T; Go to Super Method is ⌘U; Reload Changed Classes has no key, as in IntelliJ (D-482, D-507, D-480).
- **⌘Q is an `app.quit` action** rather than AppKit's Quit item, so a window can ask first (Confirm before exiting, on by default, with Do not ask again); a window that doesn't take it quits. Quitting from the Dock still quits without asking (D-921).

### Keymap overrides and recording

- **An override is an action's whole keystroke list** (`[keymap]` in `settings.toml`; an empty list unbinds). `WindowDelegate::keymap` returning true rebuilds the native menu; `Keymap::unbind_action` / `bind_keystroke` / `actions_for` (D-162).
- **Recording a shortcut reads a raw key event,** the one exception to "raw keys only for text". A recorded shortcut needs ⌘, ⌃, ⌥ or a function key (D-162). Recording on the Keymap page goes to the focused widget first (`Widget::record_keystroke`, `WidgetTree::record_keystroke`), so keys the menu bar would take can be recorded (D-901).
- **Assigning a shortcut others have** asks Remove, Leave or Cancel; a shortcut macOS uses itself is warned of (D-923).

### Two-stroke shortcuts

A shortcut may be two keystrokes in a row (IntelliJ's "second stroke") (D-901):

- `oxide_ui::kit::Shortcut`, written `"cmd+k, cmd+c"` in `settings.toml`'s keymap and in `Keymap::bind`, shown `⌘K, ⌘C`. A comma right after `+` is the key itself (`alt+shift+,`), not the separator; getting this wrong made every window panic at start.
- `Keymap::resolve(pending, keystroke)` returns the actions, `Waiting` (a first stroke) or `Dropped` (a second that finishes nothing, or Escape). A keystroke that starts any two-stroke shortcut always waits, even if it's also bound alone (as VS Code does: predictable), and the Keymap page warns of the clash (`shadowed`).
- The pending stroke lives in `KitWindow` (shared by its secondary windows and the remote path) and is canceled by a click or the window losing focus. While waiting, the status bar lists what can finish it through `WindowDelegate::key_hint`.
- On macOS the menu bar takes key equivalents before the window, so a keystroke that starts a two-stroke shortcut is never a menu item's key equivalent (`menu_keystroke`), and a second stroke the menu takes (⌘C) is resolved in `menu_item(by_key)` as the shortcut's.
- Add Two-Stroke Shortcut… records two presses; the first needs a modifier. Find Action and the docs' `{{keys:…}}` list two-stroke shortcuts (`Keymap::shortcuts_for`). Snapshot scripts press keys through the keymap with `key:cmd+k` (`View::remote_key`).
- OxIDE's default keymap has no two-stroke shortcuts; they're for users' and predefined keymaps.

### Predefined keymaps (other editors')

- **Settings ▸ Keymap has a chooser:** OxIDE's built-in macOS keymap or ten predefined ones (IntelliJ IDEA Classic, macOS System Shortcuts, VS Code, Sublime Text, Eclipse, Xcode, Visual Studio for Mac, Visual Studio, ReSharper, Qt Creator; all macOS variants). Plugins can add more (`keymaps = [...]` in the manifest) (D-902).
- **They are ported from IntelliJ Community's keymap XMLs** (Apache-2.0), vendored in `crates/oxide-keymaps/intellij/` with the license and NOTICE. `generate.py` resolves parents as IntelliJ does (a macOS keymap whose parent is `$default` gets Ctrl made Cmd) and maps IntelliJ action ids to OxIDE's through the hand-checked `intellij-ids.tsv` (about 200 actions). The result is one checked-in TOML per keymap. **When you add an action that has an IntelliJ id, add it to `intellij-ids.tsv` and regenerate the keymaps** (57 bindings came in for S19's actions; Recent Changes, CamelHumps modes and Diff Settings were added the same way) (D-902, D-919, D-961, D-986, D-998).
- **A predefined keymap gives an action shortcuts only where they differ from IntelliJ's macOS keymap** (the one OxIDE's defaults follow), so OxIDE's own binding choices survive wherever the other keymap agrees with IntelliJ's macOS keys (D-902).
- **Keymaps naming other editors are a contribution:** the `oxide-keymaps` crate, set by the app through `keymap_page::set_presets`. The platform knows only `KeymapPreset` and the setting `ide.keymap` (D-902).
- **`KeymapData` keeps `base` (built-in) and `defaults` (base plus preset).** A preset's keys go first on their keystrokes (`Keymap::bind_shortcut_first`). The user's overrides apply on top of whichever keymap is chosen and survive switches (simpler than IntelliJ's copy-to-edit); Reset returns to the chosen keymap's keys (D-902).
- **User keymaps** live in the data folder's `keymaps/` (the presets' TOML format, `user:` ids): Duplicate (the chosen keymap plus your changes merged, the changes then cleared), Rename, Delete, Export, Import. Changes still apply on top of whichever keymap is chosen (D-935).
- **Left out:** Emacs (no macOS variant in IntelliJ), Windows and Linux variants (OxIDE uses the macOS keymap everywhere for now), mouse shortcuts and numpad keys from the XMLs, and actions OxIDE lacks (D-902).

### Mouse shortcuts and abbreviations

- **`oxide_ui::kit::MouseShortcut` lives in the `Keymap`:** a click with modifiers (single or double), the middle button, back and forward. The main window checks a press against them before delivering it; a click-type shortcut first delivers a plain click (the caret moves) and then performs the action. Stored as `shortcut = action` entries (`ide.mouse_shortcuts`). Wheel gestures aren't offered (D-935).
- **Abbreviations** (`ide.abbreviations`): an action whose abbreviation starts what's typed comes first in Find Action (D-935).

### Shortcuts for intentions

Every ⌥⏎ row that is an intention (a server code action or OxIDE's own) has **Assign Shortcut…** last on its submenu. It registers an action `intention:<title>` ("Intention: <title>", in Find Action and the Keymap page), kept in `keymap.intention_actions`, and opens the Keymap page recording. Performed, the action asks for the caret's context actions as ⌥⏎ does and applies the row with that title (`CtxActions::wanted`), else notes "“…” isn't available here". Intentions are keyed by title because server code actions have no stable ids across servers; revisit if servers give stable ids (D-960; the gap was moved out of S19 by D-920).

## Menus

- **The menu bar is built from actions with `muda`:** a portable `kit::menu::MenuBar` of `Menu`s (`MenuItem::Action`, `Separator`, `Submenu`, `System`; `MenuRole::Window` / `Help`). Titles come from the `ActionRegistry`, shortcuts from the `Keymap` as logical-key accelerators; choosing an item calls `KitWindow::perform_action`; enabled state comes from `validate_action` (D-057, maintainer).
- **Only ⌘/⌃ shortcuts become menu key equivalents.** AppKit gives key equivalents to the menu before the view, so a plain or ⌥-only key there would bypass the editor and the input method (⌥↩ isn't shown in the menu; the keymap handles it) (D-057, D-095).
- **Menu validation runs after every event,** touching AppKit only for items whose state changed: 13 items cost 0.41 µs per event (D-057).
- **Actions and menu items can change at runtime** through `WindowDelegate::actions(registry, menu)`, called each frame before `keymap` and comparing a version so nothing else is done per frame (D-367). It refreshes the Keymap page's list and reapplies key overrides. External Tools' `Tool_<group>_<name>` actions use it (D-818).
- **A menu item fired by its key equivalent keeps the keymap's order:** actions bound ahead of the item's own (`Keymap::bind_first`) get the first chance, the first handled winning, as when the window gets the keys; a click runs only the item's action. `platform::current_event_is_key` (macOS: `NSApp.currentEvent` is a key down) is asked in the menu handler and travels with `UiEvent::Menu` to `View::menu_item(.., by_key)`; `KitWindow` keeps each item's action list (`menu::key_equivalent_actions`, built with the menu, so validation is a lookup) and enables an item while any of them validates. Snapshot scripts use `menukey:<action>` for this path. Why: the native menu otherwise took ⌘K, ⌃Space and ⌃↓ first as Commit, Code Completion and Method Down, and `perform_action` tests skip the menu. Not verified on Windows, where muda's accelerators aren't told apart from clicks (`current_event_is_key` is false there). Test: `key_equivalents_keep_the_keymaps_order` (D-851, D-790).
- **Each window has its own menu bar.** Each `KitWindow` makes its menu bar the app's on gaining focus (`NativeMenu::activate`), so enabled states are its own (D-577). `NativeMenu::install` makes a window's menu the app's only if that window has the keys; otherwise a background window rebuilding its menus (e.g. Recent Projects) would steal the menu bar. Menu choices already go to the key window (`Host`'s `key_index`) (D-1072, maintainer).
- **The Dock icon's menu:** `applicationDockMenu:` is added to winit's app delegate class beside `application:openURLs:` (`platform::set_dock_projects`, fed by `recent_menu::dock_projects`) and built each time it opens. Each item is a project's name (with where it is only when two share a name), its path as tooltip, opened through the same path as a Finder open. A no-op elsewhere. Native menus weren't verified live (no Accessibility access) (D-1072, maintainer).
- **The Window menu is tidied.** macOS (15+) adds its own items (Fill, Center, Move & Resize, Full Screen Tile) each time a menu is made the Window menu, and every window re-makes its own on activation. So after making it the Window menu, and when menus are validated, it is tidied (`tidy`, `repeats`): an item identical to one above it (title, action, submenu) is removed, as are doubled or trailing separators; open windows' entries (`makeKeyAndOrderFront:`) are kept, since two windows may share a title. It's re-checked only when the item count changes. macOS's items are kept once rather than opted out of (D-1073, maintainer).

## Keyboard access and focus

- **⌥PgUp / ⌥PgDn** (`ide.focusMainToolbar`, `ide.focusStatusBar`; OxIDE's own ids) put keyboard focus on the title bar's or status bar's first item; Tab/→ and Shift+Tab/← move (wrapping), Enter/Space activate, Esc returns focus, a click elsewhere ends it. A ring widget (`bar_focus.rs`) is placed absolutely over the item, isn't hit-testable, takes the focus and carries the item's accessibility label. Items come from widgets' frames and labels (`WidgetTree::accessibility_label`) and the parts of composite widgets (run widget, breadcrumbs, status segments: their `items()`), asked again on each move. Activation sends a mouse down/up at the item's center, so every widget does what its click does without a keyboard path of its own. Order: the title bar (project, branch, profile, Safe Mode, the run widget's parts, the gear), then the status bar (breadcrumbs, background tasks, language services, file segments that are buttons) (D-915).
- **The gutter is focusable:** Focus Gutter (`editor.focusGutter`, ⌥⇧6 F, two-stroke as in IntelliJ) focuses the gutter's icons (not breakpoint dots, which belong to line numbers); arrows move, Enter/Space click, Esc, typing or a click leave; the icon's tooltip becomes the editor's accessibility description meanwhile (D-934).
- **A new agent session focuses its prompt** (New Session, a preset, an agent's menu, Ask Agent, Add to Agent Chat with no chat open): `Agents::new_session_in` focuses the composer, and the workbench's `ShowTab` handler keeps any focus already inside the chat's container (selecting a tab used to focus the unfocusable container). Revisit if selecting a chat in the session list should also focus its prompt (D-1134, maintainer).
- **`WidgetTree::set_focus_in_place`** moves focus without revealing the widget, for widgets not yet laid out, whose empty frame would scroll the view (D-1160).
- **Screen readers:** support is in the UI framework; only the startup offer is platform-specific (macOS `NSWorkspace.isVoiceOverEnabled`; Windows' `SPI_GETSCREENREADER` needs a Windows API crate, not yet a dependency) (D-916).

## Text input and the pointer

- **IME is allowed while a text-accepting widget has focus.** Plain typing arrives as `KeyboardInput.text`, composed text as `Ime::Commit`, and `Ime::Preedit` shows inline at the caret, underlined; a keystroke takes one path or the other, never both (winit 0.30 on macOS). While composing, keys belong to the input method. `set_ime_cursor_area` follows the painted caret (multiplied by the IDE zoom, D-591). Not tried with a real input method when written (D-023).
- **Clicks and drags:** a click on macOS usually brings a drag at nearly the same spot, so text selection ignores movement under 3 px and extends by the press's unit (characters, words, all) (`TextInput::mouse_down` / `mouse_drag`) (D-413).
- **The mouse cursor is worked out by the widget tree, never set by a widget:** `Widget::mouse_cursor(frame, pos)` says which one it wants, asked of the widget under the mouse and then its ancestors, on every move and after every frame that painted; a drag keeps its press's. The I-beam goes over selectable text and inputs (not the buttons in them), the pointing hand over links and what looks like one, the arrow over proper buttons. On macOS it's also set on `NSCursor` directly, since overlays' windows are never key (D-1798054933).
- **Trackpad gestures lock to one axis:** the first 4 px decide; a new gesture starts on `TouchPhase::Started` unless within 40 ms of the last event, or after a 150 ms pause. Mouse wheels are unchanged (D-364).
- **`Scroll` events carry `precise`:** `false` for a wheel's line steps, `true` for pixel deltas. macOS can't tell a trackpad from a Magic Mouse or a driver-smoothed wheel (all send pixel deltas), so don't make a precise scroll mean "trackpad" by default; the editor's trackpad behavior is an opt-in setting (D-542, D-543).
- **Pinch:** `Event::Magnify { pos, delta }` comes from winit's `PinchGesture` (also forwarded from overlay windows); `WidgetTree::magnify` sends it to the widget under the pointer and bubbles it. Widgets that match every event (the terminal, the table) ignore it. The picture viewer's pinch to zoom uses it (D-542, maintainer).

## Native services

### Files dropped, open and save panels

- **Dropped files:** `KitWindow` gathers winit's `DroppedFile`s (one a file) into a `FileDrag` for the next frame. The innermost widget there whose `takes_files` is true gets `Event::FilesDropped` (and `FilesOver` each frame while they're held, then `FilesLeft`); otherwise each goes to `WindowDelegate::file_dropped(path, pos, own)` (D-1797977211). On macOS the position comes from AppKit (`NSWindow::mouseLocationOutsideOfEventStream`), since a drag from another app moves no cursor events; elsewhere the last cursor position stands. winit accepts only `NSFilenamesPboardType`, so a drag offering only a file promise isn't taken. The snapshot input `drop:x,y,path` sends a `DroppedFile` (D-277, D-285, maintainer), `hover:x,y,path` a `HoveredFile`, and `hover:` ends it.
- **Dragging files out:** a widget names its drag's files with `EventCx::set_dragged_files`. Once the mouse is over another window (`platform::pointer_over`), `platform::drag_files` begins an `NSDraggingSession` and the widget gets `Event::DragTaken`, not a `MouseUp`. Other apps may copy or link, never move. macOS only so far (D-1797977211).
- **`oxide_ui::choose_files`** opens the macOS open panel as a sheet, never a modal `runModal`, which would re-enter winit's event handler (it panics on re-entry); the completion handler queues results and wakes the app. Begin it from `will_draw`, where the window is. Other platforms are no-ops for now (D-285).
- **`oxide_ui::choose_save_file`** is an `NSSavePanel` sheet on macOS and a no-op elsewhere, like `choose_files`; panels open from the frame that has the window and their answers come back through a waker. Headless snapshots have no window for a sheet, so they can't check it (D-667).

### Opening URLs and files, and sound

- **`oxide_ui::open_url`** opens `http(s)` links (with `open`, `xdg-open` or `start`); other schemes are refused (D-086).
- **`open_with` with no program opens through `oxide_ui::open_file`,** never `open_url`, which takes only web pages (D-1137).
- **On Windows, opening web pages and files never goes through a shell:** `shell_open` (`ShellExecuteW`, the `open` verb; success is a return value over 32) (D-1162).
- **`oxide_ui::beep`** plays the system alert (`NSBeep` on macOS); the terminal's audible bell uses it (D-453).

### PATH for an app started from the Dock

An app started from the Dock gets `PATH=/usr/bin:/bin:/usr/sbin:/sbin`, so `oxide-app/src/shell_path.rs` builds `PATH` first thing in `main` (while single-threaded) from: the login shell's `PATH` saved at the last launch (`shell-path` in the data folder), `/etc/paths` and `/etc/paths.d`, the usual install folders (Homebrew, `~/.cargo/bin`, `~/.local/bin`, Bun, Deno, Volta, swiftly, pnpm), and the inherited `PATH`. A thread then asks `$SHELL -l -i` again (5 s limit) for next time; asking the shell at startup takes about 0.5 s, too long. Tools that install into home folders are also searched explicitly by languages (`LanguageServer::home_dirs`, `~/go/bin`, etc.) (D-375, D-330, maintainer).

### The command line and a single instance

- **`oxide --line N --column M file`** (IntelliJ's flags, 1-based; `-l`, `-c`) and `file:N[:M]` (only when the whole argument isn't itself a file) open with the caret there. Flags apply to the next file only; they're stored 0-based in `Start::positions` and resent as flags when forwarded (`Start::args`). A launch naming a file in an already-open project passes the files and positions to that window: the host's `Opened::Show(TopId, OpenRequest)` → `View::open_request` → `WindowDelegate::open_request` → `Workbench::open_request` (D-900).
- **`--wait`** (e.g. `git config core.editor "oxide --wait"`): the launch hands over and keeps its connection; the listening copy keeps the stream under a token and passes `--wait-token=N` (`oxide_ui::instance::{WAIT, WAIT_TOKEN, release}`). The workbench's `waits` release a token once none of its files is open in any group (checked after the open queues each frame, only while waits exist); a request with no files waits for its window (all released in `will_exit`); a welcome-screen request is released at once. The launch returns on the reply or when the socket closes. With no copy running, the launch starts one (`current_exe`, the same arguments without `--wait`, in its own process group so Ctrl-C doesn't reach it), then hands over once it listens (polled every 100 ms for up to 60 s); OxIDE stays open after. Tests: `command_lines_with_positions_and_waits`, `a_launch_hands_its_arguments_over`, `a_waiting_launch_is_let_go_when_its_files_close` (D-900).

## Superseded and historical decisions

- D-015: stopped the frame loop on `Occluded` until `Occluded(false)`; replaced by D-046 (the event may never come). Its redraw-on-demand rule stands.
- D-022: polled at 10 Hz while occluded by calling `request_redraw()` from `about_to_wait`; that spun at 100% CPU and was fixed by D-046.
- D-111: an empty `NSToolbar` (`UnifiedCompact`) inset the traffic lights for a 40 px title bar; replaced by D-190's JBR-style layout without a toolbar. The opt-in transparent title bar stands.
- D-188: a toolbar switch for the compact title bar; replaced by D-190.
- D-197, D-198, D-199: popup windows were first titled windows with hidden chrome, then drew their own shadow in a transparent margin with a double-line edge; replaced by D-201 and D-202. D-198's whole-frame redraws and resize band remain.
- D-351: the title-bar double-click called AppKit's `performZoom:`; replaced by D-356's animated zoom, drawn once per step by D-358.
