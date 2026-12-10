# ADR 0013: Secondary windows (popups that leave the IDE window)

- **Status:** accepted (maintainer, 2026-11-23): option 1, owned stacking, remembered per project. Logged as D-197. The maintainer asked for Find and Replace in Files to be a window that can be dragged outside the IDE, as IntelliJ's is.
- **Builds on:** ADR 0001 (retained widgets), D-052 (overlays as kit layers), D-191 (the Find in Files popup).

## Context

Every popup today (Find in Files, Search Everywhere, completion, tooltips, dialogs) is an **overlay**: a layer in the window's one `WidgetTree`, drawn by its renderer into its one surface. So it can't go past the window's edges.

The host (`oxide-ui::host`) runs exactly one native window:
- one `View` (`KitWindow`), so one widget tree;
- one GPU surface and back buffer;
- one AccessKit adapter;
- one cursor and IME state.

IntelliJ's Find in Files is a real window. It's owned by the IDE frame, borderless with its own border and shadow, dragged by its header, resizable, and it remembers its place. It can sit anywhere, including another monitor.

## Options

1. **Secondary windows in the host and the kit (recommended).**
   - **The host** manages several native windows. They share one GPU device, the pipelines and the text system; each has its own surface, back buffer, AccessKit adapter, cursor and IME state.
   - **The kit:** each window has its own `WidgetTree`. `KitWindow` owns the main one, and opens and closes secondary ones on request. Events, keys and IME go to the tree of the window they arrive in. Actions a secondary window doesn't handle continue to the app delegate, so the keymap and menus work from it.
   - **The popup:** the workbench builds the Find in Files content into a secondary window's tree instead of an overlay; its state is already shared through `Rc`s, so the code barely changes. The window is borderless and transparent at the corners, with the border and corners drawn by us and the shadow by the OS. It's dragged by its header (`drag_window`) and resized at its edges.
   - **Cross-platform:** winit supports several windows, borderless windows and `drag_window` on macOS, Windows and Linux; only stacking needs platform code.
   - **Cost:** the biggest part is the host, which assumes one window throughout. Then the per-window state in the kit, snapshots and verifiers for a second window, and accessibility per window. Expect several sessions.
2. **Keep it an overlay, draggable inside the IDE window.** Cheap, but not what was asked: it can't leave the window.
3. **An overlay that turns into a window when dragged past the edge.** Everything in option 1, plus a handover between the two. No simpler.

**Recommendation:** option 1, starting with Find and Replace in Files. Search Everywhere (which IntelliJ also lets you move) and the Evaluate dialog can follow on the same mechanism; small transient popups (completion, tooltips) stay overlays.

## The maintainer's answers

- **Approach:** option 1, real secondary windows.
- **Stacking:** owned by the IDE window, as IntelliJ's: always above it, but it stays put when the IDE window moves. (Not attached as a macOS child window that moves with it.)
- **Dismissal:** as now and as IntelliJ: a click back in the IDE closes it, unless it's pinned (then it stays, above the IDE).
- **Memory:** its position and size are remembered between openings, per project, as IntelliJ does.

## Consequences

- **Overlays stay** for everything small and transient. Secondary windows are for what the user moves.
- **Focus:** one window has keyboard focus at a time (the OS's key window). The main window's first responder is kept while the popup has focus.
- **Verification:** snapshots render secondary windows too (headless, each to its own image, and composited onto the main one).
- **Built (D-197):**
  - `kit::secondary` (`WindowSpec`, `SecondaryWindow`, `WindowRequest`) and `WidgetTree::open_window` / `window_tree` / `close_window`;
  - `KitWindow`'s routing;
  - the host's secondary surfaces;
  - `platform::configure_popup` and `order_above`;
  - Find and Replace in Files moved into a window.

## Addendum: titled windows (D-324)

The maintainer asked for Settings as "a true window with traffic lights (maximise disabled)". `WindowSpec` gained a style: `Popup` (as above) or `Titled`, a window with the system's frame and buttons, its title bar transparent over the content, the zoom button optional. Settings is the first; it isn't dismissed by a click back in the IDE (it's an ordinary window beside it, as OpenIDEA's), but it stays owned by and above the IDE window like the popups.
