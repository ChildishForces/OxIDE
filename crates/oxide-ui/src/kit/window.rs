//! `KitWindow`: runs a [`WidgetTree`] inside the host (`NSWindow`'s role).
//!
//! Translates winit events into kit events (click counting, drags, scroll),
//! runs the Tab key loop, keeps IME state in sync with the first responder,
//! and reports only the damaged region to the host for partial redraw.

use std::rc::Rc;
use std::time::{Duration, Instant};

use oxide_render::{Color, Quad, Rect};
use winit::event::{ElementState, MouseScrollDelta, WindowEvent};

use super::menu::NativeMenu;
use super::widgets::find_action::{self, FindActionEntry};
use super::widgets::search_popup::SearchScope;
use super::{
    Action, ActionRegistry, Event, FileDrag, Keymap, Keystroke, MenuBar, Resolved, WidgetId,
    WidgetTree,
};
use crate::host::{Cx, PaintCx, View};

/// App-level hooks: the window's delegate / controller.
pub trait WindowDelegate: 'static {
    /// An action nothing in the window handled (the end of the responder
    /// chain, ADR 0002).
    fn perform_action(&mut self, tree: &mut WidgetTree, cx: &mut Cx, action: &Action) -> bool {
        let _ = (tree, cx, action);
        false
    }

    /// Whether `perform_action` would handle `action`.
    fn validate_action(&self, action: &Action) -> bool {
        let _ = action;
        false
    }

    /// A key event no widget handled (menu shortcuts, actions).
    fn key_down(
        &mut self,
        tree: &mut WidgetTree,
        cx: &mut Cx,
        event: &winit::event::KeyEvent,
    ) -> bool {
        let _ = (tree, cx, event);
        false
    }

    /// Called every frame while anything animates. Return true to keep
    /// frames coming (e.g. a benchmark driving input).
    fn update(&mut self, tree: &mut WidgetTree, cx: &mut Cx, dt: f32) -> bool {
        let _ = (tree, cx, dt);
        false
    }

    /// The widget under the mouse changed (D-241): e.g. a tool window's
    /// header controls show while it's hovered.
    fn hover_changed(&mut self, tree: &mut WidgetTree) {
        let _ = tree;
    }

    /// Called once per frame before drawing (e.g. refresh a status bar).
    fn will_draw(&mut self, tree: &mut WidgetTree, cx: &Cx) {
        let _ = (tree, cx);
    }

    /// Called on the UI thread after a `Waker::wake`.
    fn wake(&mut self, tree: &mut WidgetTree, cx: &mut Cx) {
        let _ = (tree, cx);
    }

    /// The window gained or lost focus (e.g. the user switched apps).
    fn window_focus_changed(&mut self, tree: &mut WidgetTree, focused: bool) {
        let _ = (tree, focused);
    }

    /// The modifier keys changed (`tree.modifiers()` has them): whether to
    /// draw (a popup held open by a key, let go; S23's Switcher).
    fn modifiers_changed(&mut self, tree: &mut WidgetTree) -> bool {
        let _ = tree;
        false
    }

    /// Each frame, before [`keymap`](Self::keymap): add or remove the
    /// actions the app's own settings make (D-818: external tools), their
    /// titles and menu items. Return true if it did, so the menu is built
    /// again. Called every frame: compare a version, nothing more.
    fn actions(&mut self, registry: &mut ActionRegistry, menu: &mut Option<MenuBar>) -> bool {
        let _ = (registry, menu);
        false
    }

    /// Each frame: change `keymap` if the app's keymap settings changed
    /// (`registry` has every action's title). Return true if it did, so
    /// the menu's shortcuts are rebuilt (D-162).
    fn keymap(&mut self, keymap: &mut Keymap, registry: &ActionRegistry) -> bool {
        let _ = (keymap, registry);
        false
    }

    /// A file dropped at `pos` (logical px; `None` if unknown) that no
    /// widget there took. `own`: from OxIDE's own drag, not another app's.
    /// Called once per file. Return true if taken.
    fn file_dropped(
        &mut self,
        tree: &mut WidgetTree,
        path: std::path::PathBuf,
        pos: Option<(f32, f32)>,
        own: bool,
    ) -> bool {
        let _ = (tree, path, pos, own);
        false
    }

    /// Files are being dragged out of the window, to another app: last
    /// chance to write what they should hold.
    fn files_dragged_out(&mut self, tree: &mut WidgetTree, files: &[std::path::PathBuf]) {
        let _ = (tree, files);
    }

    /// A two-stroke shortcut's first stroke was pressed: what it waits for
    /// (`Some`, for the status bar), or nothing waits any more (`None`).
    fn key_hint(&mut self, tree: &mut WidgetTree, hint: Option<String>) {
        let _ = (tree, hint);
    }

    /// Another launch asked this window to open files
    /// ([`crate::OpenRequest`]).
    fn open_request(&mut self, tree: &mut WidgetTree, request: crate::OpenRequest) {
        let _ = (tree, request);
    }

    /// The app is about to exit: last chance to save.
    fn will_exit(&mut self, tree: &mut WidgetTree) {
        let _ = tree;
    }

    /// Open Search Everywhere on `scope`'s tab (⇧⇧, ⇧⌘O, ⌘O, ⌥⌘O, and
    /// ⇧⌘A for Actions; D-081). `actions` are Find Action's entries,
    /// validated before the popup takes focus; `restore_focus` is where
    /// focus goes back to. Return true if opened; otherwise ⇧⌘A shows the
    /// plain Find Action popup.
    fn search_everywhere(
        &mut self,
        tree: &mut WidgetTree,
        cx: &mut Cx,
        scope: SearchScope,
        actions: Vec<FindActionEntry>,
        restore_focus: Option<WidgetId>,
    ) -> bool {
        let _ = (tree, cx, scope, actions, restore_focus);
        false
    }
}

/// ⇧⇧: Shift pressed and released alone, twice within [`DoubleShift::GAP`]
/// (IntelliJ's Search Everywhere). Any other key or a click in between
/// cancels it.
#[derive(Default)]
pub(crate) struct DoubleShift {
    down_at: Option<Instant>,
    clean: bool,
    last_tap: Option<Instant>,
}

impl DoubleShift {
    const GAP: Duration = Duration::from_millis(400);

    /// Shift went down or up. True on the second tap.
    pub(crate) fn shift(&mut self, pressed: bool, now: Instant) -> bool {
        if pressed {
            self.down_at = Some(now);
            self.clean = true;
            return false;
        }
        let tap = self.clean && self.down_at.is_some_and(|d| now - d < Self::GAP);
        self.down_at = None;
        self.clean = false;
        if !tap {
            self.last_tap = None;
            return false;
        }
        match self.last_tap.take() {
            Some(t) if now - t < Self::GAP => true,
            _ => {
                self.last_tap = Some(now);
                false
            }
        }
    }

    /// Any other key or a click.
    pub(crate) fn other(&mut self) {
        self.clean = false;
        self.last_tap = None;
    }
}

/// ⌥⌥ held: ⌥ tapped alone, then pressed again within [`DoubleShift::GAP`]
/// and held. While held, ↑ and ↓ clone the caret above or below
/// (IntelliJ's Clone Caret gesture, D-213).
#[derive(Default)]
pub(crate) struct DoubleAlt {
    down_at: Option<Instant>,
    clean: bool,
    last_tap: Option<Instant>,
    armed: bool,
}

impl DoubleAlt {
    /// ⌥ went down or up.
    pub(crate) fn alt(&mut self, pressed: bool, now: Instant) {
        if pressed {
            self.armed = self.last_tap.is_some_and(|t| now - t < DoubleShift::GAP);
            self.down_at = Some(now);
            self.clean = true;
            return;
        }
        let tap =
            !self.armed && self.clean && self.down_at.is_some_and(|d| now - d < DoubleShift::GAP);
        self.last_tap = tap.then_some(now);
        self.armed = false;
        self.down_at = None;
        self.clean = false;
    }

    /// Any other key: it isn't a tap any more (arrows while armed are
    /// the gesture itself).
    pub(crate) fn other(&mut self) {
        self.clean = false;
        if !self.armed {
            self.last_tap = None;
        }
    }

    pub(crate) fn armed(&self) -> bool {
        self.armed
    }
}

impl WindowDelegate for () {}

pub struct KitWindow<D: WindowDelegate = ()> {
    pub tree: WidgetTree,
    pub delegate: D,
    title: String,
    /// Debug: tint every repainted region briefly (`debug.flashRepaints`,
    /// Cmd+Alt+Shift+F), like Quartz Debug's flash screen updates.
    pub flash_repaints: bool,
    /// Keystroke → actions (ADR 0002). Defaults to IntelliJ's macOS keymap.
    pub keymap: Keymap,
    /// Action titles for Find Action and menus.
    pub registry: ActionRegistry,
    /// The app's menu bar, installed when the window first runs (D-057).
    /// `None` keeps the OS default. Change it before `run`.
    pub menu_bar: Option<MenuBar>,
    native_menu: Option<NativeMenu>,
    /// Menu items whose key equivalent is bound to other actions ahead of
    /// theirs (D-851): what the keys run, in order, the item's own last.
    /// Made with the menu.
    menu_keys: std::collections::HashMap<Action, Vec<Action>>,
    /// `OXIDE_LOG_ACTIONS=1`: print every action performed, and its source.
    log_actions: bool,
    /// The first stroke of a two-stroke shortcut, waiting for the second;
    /// and whether the delegate's hint for it is out of date.
    chord: Option<Keystroke>,
    chord_hint_stale: bool,
    last_click: Option<(Instant, (f32, f32), u8)>,
    buttons_down: u8,
    /// Files dragged over the window, and those let go, for the next frame.
    files_over: Option<Rc<FileDrag>>,
    files_dropped: Vec<std::path::PathBuf>,
    ime_allowed: bool,
    ime_rect: Option<Rect>,
    /// `(when, rects)` of recent repaints (`None` = full), for stats.
    pub repaints: Vec<(Instant, Option<Vec<Rect>>)>,
    /// `OXIDE_BENCH_ACTIONS`: performs actions every frame and profiles.
    bench: Option<ActionBench>,
    double_shift: DoubleShift,
    /// ⌃⌃ (D-618): taps as ⇧⇧'s.
    double_ctrl: DoubleShift,
    double_alt: DoubleAlt,
    /// `OXIDE_START_ACTIONS=a,b`: actions performed once, shortly after
    /// the window shows (live checks without clicking), and when.
    start_actions: Vec<Action>,
    started: Option<Instant>,
    /// The native layers shown over the window (D-347), as last synced.
    native_layers: Vec<super::PlacedLayer>,
    /// The IDE's zoom they were placed at (D-1043): a change places them
    /// again, as the OS sees their rects differently.
    native_zoom: f32,
    /// Overlays' own windows (D-427), and window requests for them not yet
    /// taken by the host.
    overlay_wins: Vec<OverlayWin>,
    overlay_requests: Vec<super::WindowRequest>,
    /// Whether overlays in windows was decided (the first paint: not
    /// headless, not `OXIDE_OVERLAY_WINDOWS=0`).
    overlay_mode_set: bool,
}

/// An overlay shown in a native window of its own (D-427).
struct OverlayWin {
    /// The overlay (in the main tree) and its window.
    overlay: WidgetId,
    id: super::WinId,
    /// Its frame's top left (main window px, whole device pixels) and its
    /// size, as the window was last placed.
    origin: (f32, f32),
    size: (f32, f32),
    native: Option<std::sync::Arc<winit::window::Window>>,
    /// The mouse in it (main window px), for its clicks and scrolls.
    cursor: Option<(f32, f32)>,
    /// Whether it takes the mouse (not while fading out, D-1139).
    hit: bool,
    /// The alpha its window was last given, and whether it was scaling
    /// last paint (its shadow follows once more when it stops; D-1139).
    alpha: f32,
    scaling: bool,
}

/// `OXIDE_BENCH_ACTIONS=moveRight,moveLeft OXIDE_BENCH_SECS=5`: perform
/// the listed actions in turn, one per frame, through the same path as a
/// key press (`perform_action` + `after_event`), then print frame stats
/// and a per-phase breakdown and exit. For finding input lag without
/// injecting keys into the OS.
struct ActionBench {
    actions: Vec<Action>,
    next: usize,
    secs: f32,
    start: Option<Instant>,
    skip: usize,
    /// Per frame, ms: [action + after_event, will_draw, layout, paint].
    phases: Vec<[f32; 4]>,
    pending_action_ms: f32,
    /// `OXIDE_BENCH_DELAY`: seconds to wait before the first step (for
    /// start actions to fill the window first).
    delay: f32,
    first: Option<Instant>,
    /// `resize:<px>`: the width it started at and how far it's moved
    /// (1 px a frame, back and forth over `<px>`).
    resize: Option<(f32, f32, f32)>,
}

impl ActionBench {
    fn from_env() -> Option<Self> {
        let list = std::env::var("OXIDE_BENCH_ACTIONS").ok()?;
        let actions: Vec<Action> = list
            .split(',')
            .filter(|s| !s.is_empty())
            .map(|s| Action(s.trim().to_string().into()))
            .collect();
        let secs = std::env::var("OXIDE_BENCH_SECS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(5.0);
        let delay = std::env::var("OXIDE_BENCH_DELAY")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0.0);
        (!actions.is_empty()).then_some(Self {
            actions,
            next: 0,
            secs,
            start: None,
            skip: 0,
            phases: Vec::new(),
            pending_action_ms: 0.0,
            delay,
            first: None,
            resize: None,
        })
    }
}

impl<D: WindowDelegate> KitWindow<D> {
    pub fn new(title: impl Into<String>, tree: WidgetTree, delegate: D) -> Self {
        Self {
            tree,
            delegate,
            title: title.into(),
            flash_repaints: false,
            keymap: Keymap::default_macos(),
            registry: ActionRegistry::standard(),
            menu_bar: Some(MenuBar::standard("OxIDE")),
            native_menu: None,
            menu_keys: Default::default(),
            log_actions: std::env::var_os("OXIDE_LOG_ACTIONS").is_some(),
            chord: None,
            chord_hint_stale: false,
            last_click: None,
            buttons_down: 0,
            files_over: None,
            files_dropped: Vec::new(),
            ime_allowed: false,
            ime_rect: None,
            repaints: Vec::new(),
            bench: ActionBench::from_env(),
            double_shift: DoubleShift::default(),
            double_ctrl: DoubleShift::default(),
            double_alt: DoubleAlt::default(),
            start_actions: std::env::var("OXIDE_START_ACTIONS")
                .map(|l| {
                    l.split(',')
                        .filter(|s| !s.is_empty())
                        .map(|s| Action(s.trim().to_string().into()))
                        .collect()
                })
                .unwrap_or_default(),
            started: None,
            native_layers: Vec::new(),
            native_zoom: 1.0,
            overlay_wins: Vec::new(),
            overlay_requests: Vec::new(),
            overlay_mode_set: false,
        }
    }

    /// Files dropped since the last frame, and those held over the window
    /// (D-1797977211). A drag from another app moves no cursor events, so
    /// where it is is asked each frame while it's here; whether it is.
    fn run_file_drag(&mut self, cx: &mut Cx) -> bool {
        if !self.files_dropped.is_empty() {
            let own = match self.files_over.take() {
                Some(d) => d.own,
                None => crate::platform::own_file_drag(),
            };
            let files = std::mem::take(&mut self.files_dropped);
            let drag = Rc::new(FileDrag { files, own });
            let pos = cx.cursor;
            if !pos.is_some_and(|p| self.tree.files_dropped(p, &drag)) {
                for f in &drag.files {
                    self.delegate
                        .file_dropped(&mut self.tree, f.clone(), pos, own);
                }
            }
            return false;
        }
        let Some(drag) = self.files_over.clone() else {
            return false;
        };
        let live = !crate::host::headless();
        if live && let Some(pos) = crate::zoom::mouse_in_window(&cx.window) {
            cx.cursor = Some(pos);
        }
        self.tree.files_over(cx.cursor, &drag);
        // Followed while the button's down; let go, its drop or its going
        // is an event.
        live && crate::platform::file_drag_held()
    }

    /// A widget's drag of files whose mouse is over another window: the
    /// system's from here, so any app can take them.
    fn hand_drag_over(&mut self, cx: &mut Cx) {
        let Some(files) = &self.tree.dragged_files else {
            return;
        };
        if crate::host::headless() || crate::platform::pointer_over(&cx.window) {
            return;
        }
        let files = files.clone();
        self.delegate.files_dragged_out(&mut self.tree, &files);
        if crate::platform::drag_files(&cx.window, &files) {
            self.tree.drag_taken();
            // The system's drag takes the button's release.
            self.buttons_down = 0;
        }
    }

    /// Overlays in windows of their own (D-427): decided at the first
    /// paint (a headless run, or `OXIDE_OVERLAY_WINDOWS=0`, keeps them in
    /// the window), and the screen around the window given each paint.
    fn prepare_overlay_windows(&mut self, ui: &Cx) {
        if !self.overlay_mode_set {
            self.overlay_mode_set = true;
            // `=1` turns them on headless too (a snapshot draws each window).
            let on = match std::env::var("OXIDE_OVERLAY_WINDOWS").as_deref() {
                Ok("0") => false,
                Ok("1") => true,
                _ => !crate::host::headless(),
            };
            self.tree.set_overlay_windows(on);
        }
        // Only while there are overlays to place: it asks AppKit.
        if !self.tree.overlay_windows() || self.tree.overlays().is_empty() {
            return;
        }
        self.tree.set_screen(crate::zoom::screen_around(&ui.window));
    }

    /// Open, move and close overlays' windows to match the overlays shown
    /// (after a layout).
    fn sync_overlay_windows(&mut self, scale: f32) {
        if !self.tree.overlay_windows() {
            return;
        }
        let want = self.tree.windowed_overlays();
        let requests = &mut self.overlay_requests;
        self.overlay_wins.retain(|o| {
            let keep = want.iter().any(|w| w.0 == o.overlay);
            if !keep {
                requests.push(super::WindowRequest::Close(o.id));
            }
            keep
        });
        let screen = self.tree.screen_origin();
        let s = scale.max(0.5);
        for (overlay, frame, hit, detached) in want {
            if frame.w < 1.0 || frame.h < 1.0 {
                continue;
            }
            let origin = ((frame.x * s).round() / s, (frame.y * s).round() / s);
            let size = ((frame.w * s).ceil() / s, (frame.h * s).ceil() / s);
            let at = (screen.0 + origin.0, screen.1 + origin.1);
            if let Some(o) = self.overlay_wins.iter_mut().find(|o| o.overlay == overlay) {
                if let Some(w) = &o.native {
                    if o.hit != hit {
                        let _ = w.set_cursor_hittest(hit);
                    }
                    if o.origin != origin {
                        w.set_outer_position(winit::dpi::LogicalPosition::new(
                            crate::zoom::to_os(at.0),
                            crate::zoom::to_os(at.1),
                        ));
                    }
                    if o.size != size {
                        let _ = w.request_inner_size(winit::dpi::LogicalSize::new(
                            crate::zoom::to_os(size.0),
                            crate::zoom::to_os(size.1),
                        ));
                    }
                }
                o.origin = origin;
                o.size = size;
                o.hit = hit;
                continue;
            }
            let id = self.tree.next_window_id();
            self.overlay_requests.push(super::WindowRequest::Open(
                id,
                super::WindowSpec {
                    title: "Popup".into(),
                    frame: Rect::new(at.0, at.1, size.0, size.1),
                    min_size: (1.0, 1.0),
                    style: super::WindowStyle::Overlay {
                        hit_test: hit,
                        detached,
                    },
                },
            ));
            self.overlay_wins.push(OverlayWin {
                overlay,
                id,
                origin,
                size,
                native: None,
                cursor: None,
                hit,
                alpha: 1.0,
                scaling: false,
            });
        }
    }

    /// An event in an overlay's window (D-427): the mouse, moved into the
    /// main window's px, handled as the main window's.
    fn overlay_window_event(&mut self, i: usize, cx: &mut Cx, event: &WindowEvent) {
        let o = &mut self.overlay_wins[i];
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                let s = o
                    .native
                    .as_ref()
                    .map_or(cx.scale, |w| crate::zoom::ui_scale(w))
                    .max(0.5);
                let pos = (
                    o.origin.0 + position.x as f32 / s,
                    o.origin.1 + position.y as f32 / s,
                );
                o.cursor = Some(pos);
                cx.cursor = Some(pos);
            }
            WindowEvent::MouseInput { .. }
            | WindowEvent::MouseWheel { .. }
            | WindowEvent::PinchGesture { .. } => {
                if let Some(p) = o.cursor {
                    cx.cursor = Some(p);
                }
            }
            WindowEvent::CursorLeft { .. } => o.cursor = None,
            // Files dragged over it, or let go there.
            WindowEvent::HoveredFile(_) | WindowEvent::DroppedFile(_) => {
                if let Some(pos) = crate::zoom::mouse_in_window(&cx.window) {
                    cx.cursor = Some(pos);
                }
            }
            WindowEvent::HoveredFileCancelled => {}
            _ => return,
        }
        self.event(cx, event);
    }

    /// Send an action along the whole responder chain: key-taking overlays,
    /// the first responder and its ancestors, the window, then the
    /// delegate (ADR 0002). Menus and Find Action call this too.
    /// The action a double-modifier gesture is bound to in the keymap
    /// (S19: `double-shift`, `double-ctrl`), if any.
    fn double_modifier_action(&self, key: &str) -> Option<Action> {
        let k = super::Keystroke::parse(key)?;
        self.keymap.lookup(&k).first().cloned()
    }

    pub fn perform_action(&mut self, cx: &mut Cx, action: &Action) -> bool {
        let handled = self.perform_action_inner(cx, action);
        if self.log_actions {
            eprintln!("action {action} handled={handled}");
        }
        handled
    }

    fn perform_action_inner(&mut self, cx: &mut Cx, action: &Action) -> bool {
        if self.tree.perform_action(action).is_some() {
            return true;
        }
        // The window's own responders.
        let handled = match action.as_str() {
            // AppKit: insertTab: on a non-text view selects the next key view.
            "insertTab" => {
                self.tree.focus_next(false);
                true
            }
            "insertBacktab" => {
                self.tree.focus_next(true);
                true
            }
            "debug.flashRepaints" => {
                self.flash_repaints = !self.flash_repaints;
                true
            }
            // Zoom, animated by the host with the content (D-358).
            "window.zoom" => {
                if let Some(z) = crate::platform::zoom_frames(&cx.window) {
                    cx.zoom = Some(z);
                    cx.request_redraw();
                }
                true
            }
            // ⇧⌘A and Search Everywhere: entries are validated against the
            // current focus, before the popup takes it.
            "ide.findAction"
            | "ide.searchEverywhere"
            | "ide.gotoFile"
            | "ide.gotoClass"
            | "ide.gotoSymbol" => {
                let scope = match action.as_str() {
                    "ide.findAction" => SearchScope::Actions,
                    "ide.gotoFile" => SearchScope::Files,
                    "ide.gotoClass" => SearchScope::Classes,
                    "ide.gotoSymbol" => SearchScope::Symbols,
                    _ => SearchScope::All,
                };
                let restore = self.tree.focused();
                let entries =
                    find_action::entries(&self.registry, &self.keymap, |a| self.validate_action(a));
                if self.delegate.search_everywhere(
                    &mut self.tree,
                    cx,
                    scope,
                    entries.clone(),
                    restore,
                ) {
                    true
                } else if scope == SearchScope::Actions {
                    find_action::open(&mut self.tree, entries, cx.size.0, restore);
                    true
                } else {
                    false
                }
            }
            _ => false,
        };
        if handled || self.delegate.perform_action(&mut self.tree, cx, action) {
            return true;
        }
        // Quit, where the window doesn't ask first (S19).
        if *action == super::actions::QUIT {
            cx.exit();
            return true;
        }
        false
    }

    /// Would anything handle `action` right now? (Menu item enabled state.)
    pub fn validate_action(&self, action: &Action) -> bool {
        self.tree.validate_action(action).is_some()
            || matches!(
                action.as_str(),
                "insertTab"
                    | "insertBacktab"
                    | "debug.flashRepaints"
                    | "ide.findAction"
                    | "window.zoom"
                    | "app.quit"
            )
            || self.delegate.validate_action(action)
    }

    /// Enable menu items from `validate_action` (`validateMenuItem:`).
    /// Runs after every event, since key equivalents check the enabled
    /// state the moment a key is pressed; only changed items touch AppKit.
    fn validate_menu(&mut self) {
        if let Some(mut menu) = self.native_menu.take() {
            // An item is on while its own action applies, or one its key
            // equivalent is bound to ahead of it does (D-851): AppKit sends
            // an item's keys only while it's on.
            menu.validate(|a| match self.menu_keys.get(a) {
                Some(v) => v.iter().any(|a| self.validate_action(a)),
                None => self.validate_action(a),
            });
            self.native_menu = Some(menu);
        }
    }

    fn sync_ime(&mut self, cx: &mut Cx) {
        let allowed = self.tree.focus_accepts_text();
        if allowed != self.ime_allowed {
            self.ime_allowed = allowed;
            cx.window.set_ime_allowed(allowed);
        }
        let rect = self.tree.focus_ime_rect();
        if rect != self.ime_rect {
            self.ime_rect = rect;
            if let Some(r) = rect {
                cx.window.set_ime_cursor_area(
                    winit::dpi::LogicalPosition::new(
                        crate::zoom::to_os(r.x),
                        crate::zoom::to_os(r.y),
                    ),
                    winit::dpi::LogicalSize::new(crate::zoom::to_os(r.w), crate::zoom::to_os(r.h)),
                );
            }
        }
    }
}

/// `OXIDE_TRACE_STALLS`: a frame's update or paint slower than this is
/// broken down by phase.
const SLOW_PAINT_MS: f32 = 8.0;

impl<D: WindowDelegate> View for KitWindow<D> {
    fn retained_backbuffer(&self) -> bool {
        true
    }

    fn update(&mut self, cx: &mut Cx, dt: f32) -> bool {
        if self.tree.window.is_none() {
            self.tree.window = Some(cx.window.clone());
            self.tree.allow_native_caret();
        }
        // Actions the app's settings make, added or gone (D-818).
        if self
            .delegate
            .actions(&mut self.registry, &mut self.menu_bar)
        {
            self.native_menu = None;
        }
        // Keymap settings changed: the menu's shortcuts follow (D-162).
        if self.delegate.keymap(&mut self.keymap, &self.registry) {
            self.native_menu = None;
        }
        if self.native_menu.is_none()
            && let Some(bar) = &self.menu_bar
        {
            self.native_menu = Some(NativeMenu::install(
                bar,
                &self.keymap,
                &self.registry,
                &cx.window,
                self.tree.is_window_focused(),
                cx.menu_sender(),
            ));
            self.menu_keys = bar
                .actions()
                .into_iter()
                .map(|a| super::menu::key_equivalent_actions(&self.keymap, a))
                .filter(|v| v.len() > 1)
                .filter_map(|v| Some((v.last()?.clone(), v)))
                .collect();
            self.validate_menu();
        }
        // `OXIDE_START_ACTIONS`: once, a second after the first frame.
        if !self.start_actions.is_empty() {
            let started = *self.started.get_or_insert_with(Instant::now);
            if started.elapsed() >= Duration::from_secs(1) {
                for a in std::mem::take(&mut self.start_actions) {
                    self.perform_action(cx, &a);
                }
            } else {
                cx.request_redraw();
            }
        }
        let dragging = self.run_file_drag(cx);
        let t0 = Instant::now();
        let driving = self.delegate.update(&mut self.tree, cx, dt);
        let t1 = Instant::now();
        let benching = self.bench_step(cx);
        let mut animating = self.tree.update(dt) || driving || benching || dragging;
        if crate::host::trace_stalls() {
            let ms = |a: Instant, b: Instant| (b - a).as_secs_f32() * 1000.0;
            let t2 = Instant::now();
            if ms(t0, t2) > SLOW_PAINT_MS {
                eprintln!(
                    "slow update: {:.1} ms (delegate {:.1}, tree {:.1})",
                    ms(t0, t2),
                    ms(t0, t1),
                    ms(t1, t2)
                );
            }
        }
        super::view::flush(&mut self.tree);
        // Secondary windows' timers and animations (ADR 0013).
        for w in &mut self.tree.windows {
            animating |= w.tree.update(dt);
            super::view::flush(&mut w.tree);
        }
        self.sync_ime(cx);
        if self.tree.take_accessibility_dirty() {
            cx.accessibility_changed();
        }
        animating
    }

    fn paint(&mut self, cx: &mut PaintCx, ui: &Cx) {
        let t0 = Instant::now();
        self.delegate.will_draw(&mut self.tree, ui);
        let t1 = Instant::now();
        if cx.full {
            self.tree.invalidate_all();
        }
        self.prepare_overlay_windows(ui);
        self.tree.layout(cx.size, cx.scale, cx.text);
        let t2 = Instant::now();
        let regions = self.tree.paint(cx.scene, cx.text);
        self.tree.sync_native_caret();
        self.sync_overlay_windows(cx.scale);
        // Native layers follow the layout just made (D-347).
        if let Some(w) = self.tree.window.clone() {
            let layers = self.tree.native_layers();
            let zoom = crate::zoom::zoom();
            if layers != self.native_layers || zoom != self.native_zoom {
                crate::platform::sync_native_layers(&w, &layers);
                self.native_layers = layers;
                self.native_zoom = zoom;
            }
        }
        if crate::host::trace_stalls() {
            let ms = |a: Instant, b: Instant| (b - a).as_secs_f32() * 1000.0;
            let t3 = Instant::now();
            if ms(t0, t3) > SLOW_PAINT_MS {
                eprintln!(
                    "slow paint: {:.1} ms (will_draw {:.1}, layout {:.1}, draw {:.1})",
                    ms(t0, t3),
                    ms(t0, t1),
                    ms(t1, t2),
                    ms(t2, t3)
                );
            }
        }
        if let Some(b) = self.bench.as_mut()
            && b.start.is_some()
        {
            let ms = |a: Instant, b: Instant| (b - a).as_secs_f32() * 1000.0;
            let action = std::mem::take(&mut b.pending_action_ms);
            b.phases
                .push([action, ms(t0, t1), ms(t1, t2), ms(t2, Instant::now())]);
        }
        let drew = regions.as_ref().is_none_or(|r| !r.is_empty());
        if drew {
            self.repaints.push((Instant::now(), regions.clone()));
            if self.repaints.len() > 256 {
                self.repaints.drain(..128);
            }
        }
        if self.flash_repaints && drew {
            let rects = regions
                .clone()
                .unwrap_or_else(|| vec![Rect::new(0.0, 0.0, cx.size.0, cx.size.1)]);
            cx.scene.push_layer();
            for r in rects {
                cx.scene.quad(
                    Quad::fill(r, Color::rgba(1.0, 0.3, 0.6, 0.25))
                        .border(1.0, Color::rgba(1.0, 0.3, 0.6, 0.8)),
                );
                // Repaint the same region shortly to erase the tint.
                self.tree
                    .invalidate_at(r, Instant::now() + Duration::from_millis(150));
            }
        }
        cx.blits = self.tree.take_blits();
        cx.damage = regions;
        if let Some(at) = self.tree.next_timer() {
            cx.redraw_at(at);
        }
        // An animation started while painting (by the delegate's
        // `will_draw`: a hint clicked starting blame's slide) gets its next
        // frame now, not whenever something else draws (D-486): this
        // frame's update ran before it and said nothing moved.
        if self.tree.wants_frame() {
            cx.redraw_at(Instant::now());
        }
    }

    fn event(&mut self, cx: &mut Cx, event: &WindowEvent) {
        if self.log_actions {
            match event {
                WindowEvent::KeyboardInput {
                    event: k,
                    is_synthetic,
                    ..
                } => eprintln!(
                    "raw {:?} {:?} {:?} repeat={} text={:?} synthetic={is_synthetic}",
                    k.state, k.logical_key, k.physical_key, k.repeat, k.text
                ),
                WindowEvent::Ime(ime) => eprintln!("raw ime {ime:?}"),
                WindowEvent::ModifiersChanged(m) => eprintln!("raw modifiers {:?}", m.state()),
                _ => {}
            }
        }
        // ⌥⌥ held, then ↑ / ↓: clone the caret (D-213).
        if let WindowEvent::KeyboardInput { event: key, .. } = event {
            use winit::keyboard::{Key, NamedKey};
            let pressed = key.state == ElementState::Pressed;
            match &key.logical_key {
                Key::Named(NamedKey::Alt) if !key.repeat => {
                    self.double_alt.alt(pressed, Instant::now());
                }
                Key::Named(arrow @ (NamedKey::ArrowUp | NamedKey::ArrowDown))
                    if pressed && self.double_alt.armed() =>
                {
                    let action = if *arrow == NamedKey::ArrowUp {
                        super::actions::CLONE_CARET_ABOVE
                    } else {
                        super::actions::CLONE_CARET_BELOW
                    };
                    let handled = self.perform_action(cx, &action);
                    self.after_event(cx, handled);
                    return;
                }
                _ if pressed => self.double_alt.other(),
                _ => {}
            }
        }
        // ⇧⇧ (D-081).
        match event {
            WindowEvent::KeyboardInput { event: key, .. } if !key.repeat => {
                use winit::keyboard::{Key, NamedKey};
                if key.logical_key == Key::Named(NamedKey::Shift) {
                    let pressed = key.state == ElementState::Pressed;
                    if self.double_shift.shift(pressed, Instant::now())
                        && let Some(action) = self.double_modifier_action("double-shift")
                    {
                        let handled = self.perform_action(cx, &action);
                        self.after_event(cx, handled);
                        return;
                    }
                } else if key.state == ElementState::Pressed {
                    self.double_shift.other();
                }
                // ⌃⌃: Run Anything (D-618), IntelliJ's gesture.
                if key.logical_key == Key::Named(NamedKey::Control) {
                    let pressed = key.state == ElementState::Pressed;
                    if self.double_ctrl.shift(pressed, Instant::now())
                        && let Some(action) = self.double_modifier_action("double-ctrl")
                    {
                        let handled = self.perform_action(cx, &action);
                        self.after_event(cx, handled);
                        return;
                    }
                } else if key.state == ElementState::Pressed {
                    self.double_ctrl.other();
                }
            }
            WindowEvent::MouseInput { .. } => {
                self.double_shift.other();
                self.double_ctrl.other();
            }
            _ => {}
        }
        let handled = match event {
            WindowEvent::ModifiersChanged(m) => {
                self.tree.modifiers = m.state();
                let asked = self.delegate.modifiers_changed(&mut self.tree);
                // Hover that depends on modifiers (⌘ over a word shows a
                // link) updates without waiting for the mouse to move.
                let hover = match cx.cursor {
                    Some(pos) if self.buttons_down == 0 => self.tree.mouse_moved(pos),
                    _ => false,
                };
                asked || hover
            }
            WindowEvent::Focused(focused) => {
                if !*focused {
                    self.cancel_chord();
                }
                self.tree.set_window_focused(*focused);
                self.delegate.window_focus_changed(&mut self.tree, *focused);
                // Its menu bar is the app's while it has the keys (ADR 0022).
                if *focused && let Some(m) = &self.native_menu {
                    m.activate();
                }
                if let Some(f) = self.tree.focused() {
                    let frame = self.tree.frame(f);
                    self.tree.invalidate(frame);
                }
                true
            }
            WindowEvent::CursorMoved { .. } => {
                let Some(pos) = cx.cursor else { return };
                let before = self.tree.hovered();
                let handled = self.tree.mouse_moved(pos);
                self.hand_drag_over(cx);
                if self.tree.hovered() != before {
                    self.delegate.hover_changed(&mut self.tree);
                }
                handled
            }
            WindowEvent::CursorLeft { .. } => {
                self.tree.mouse_left_window();
                self.delegate.hover_changed(&mut self.tree);
                true
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let Some(pos) = cx.cursor else { return };
                match state {
                    ElementState::Pressed => {
                        self.cancel_chord();
                        self.buttons_down += 1;
                        let now = Instant::now();
                        let count = match self.last_click {
                            Some((t, p, n))
                                if now.duration_since(t) < Duration::from_millis(400)
                                    && (p.0 - pos.0).abs() < 4.0
                                    && (p.1 - pos.1).abs() < 4.0 =>
                            {
                                n % 3 + 1
                            }
                            _ => 1,
                        };
                        self.last_click = Some((now, pos, count));
                        // A mouse shortcut (S21): a click places the caret
                        // (as a plain click), then the action is performed.
                        if let Some(m) =
                            super::MouseShortcut::from_press(*button, self.tree.modifiers, count)
                            && let Some(action) = self.keymap.lookup_mouse(&m).first().cloned()
                        {
                            if m.is_click() {
                                let held = self.tree.modifiers;
                                self.tree.modifiers = winit::keyboard::ModifiersState::empty();
                                self.tree
                                    .mouse_down(pos, winit::event::MouseButton::Left, 1);
                                self.tree.mouse_up(pos, winit::event::MouseButton::Left);
                                self.tree.modifiers = held;
                            }
                            self.perform_action(cx, &action);
                            cx.request_redraw();
                            return;
                        }
                        let handled = self.tree.mouse_down(pos, *button, count);
                        // A press on the title bar that nothing in it took
                        // (D-560): the window's drag, from its empty space
                        // only (AppKit's own is off: it started from a
                        // press on a dropdown too).
                        if !handled
                            && count == 1
                            && *button == winit::event::MouseButton::Left
                            && pos.1 < cx.titlebar_height
                            && cx.window.fullscreen().is_none()
                        {
                            let _ = cx.window.drag_window();
                        }
                        // A double-click on the title bar that nothing in
                        // it took (D-351): the system's action (zoom, by
                        // default). Our view is over AppKit's title bar, so
                        // AppKit doesn't see it.
                        if !handled
                            && count == 2
                            && *button == winit::event::MouseButton::Left
                            && pos.1 < cx.titlebar_height
                            && cx.window.fullscreen().is_none()
                        {
                            use crate::platform::DoubleClick;
                            match crate::platform::title_bar_double_click() {
                                DoubleClick::Zoom => {
                                    // Animated here, frame by frame, so the
                                    // content keeps up (D-356).
                                    if let Some(z) = crate::platform::zoom_frames(&cx.window) {
                                        cx.zoom = Some(z);
                                        cx.request_redraw();
                                    }
                                }
                                DoubleClick::Minimize => crate::platform::minimize(&cx.window),
                                DoubleClick::Nothing => {}
                            }
                        }
                        handled
                    }
                    ElementState::Released => {
                        self.buttons_down = self.buttons_down.saturating_sub(1);
                        self.tree.mouse_up(pos, *button)
                    }
                }
            }
            WindowEvent::MouseWheel { delta, phase, .. } => {
                let Some(pos) = cx.cursor else { return };
                if *phase == winit::event::TouchPhase::Started {
                    self.tree.scroll_began();
                }
                let (dx, dy, precise) = match delta {
                    MouseScrollDelta::PixelDelta(p) => {
                        (-(p.x as f32) / cx.scale, -(p.y as f32) / cx.scale, true)
                    }
                    MouseScrollDelta::LineDelta(x, y) => (-x * 40.0, -y * 40.0, false),
                };
                self.tree.scroll(pos, dx, dy, precise)
            }
            WindowEvent::PinchGesture { delta, .. } => {
                let Some(pos) = cx.cursor else { return };
                self.tree.magnify(pos, *delta as f32)
            }
            WindowEvent::KeyboardInput { event: key, .. } if key.state == ElementState::Pressed => {
                // ADR 0002: a keystroke the keymap knows is a command;
                // anything else is delivered raw (text input).
                let mut handled = false;
                if let Some(ks) = Keystroke::from_event(key, self.tree.modifiers()) {
                    if self.log_actions {
                        eprintln!("key {ks}");
                    }
                    match self.resolve_key(&ks) {
                        Resolved::Actions(actions) => {
                            for action in actions {
                                if self.perform_action(cx, &action) {
                                    handled = true;
                                    break;
                                }
                            }
                        }
                        Resolved::Waiting | Resolved::Dropped => handled = true,
                    }
                }
                if !handled {
                    handled = self.tree.key_event(&Event::KeyDown(key.clone()));
                }
                if !handled {
                    handled = self.delegate.key_down(&mut self.tree, cx, key);
                }
                handled
            }
            WindowEvent::KeyboardInput { event: key, .. } => {
                self.tree.key_released(&key.logical_key)
            }
            WindowEvent::Ime(ime) => self.tree.key_event(&Event::Ime(ime.clone())),
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                self.tree.invalidate_all();
                true
            }
            WindowEvent::DroppedFile(path) => {
                if self.log_actions {
                    eprintln!("drop {} at {:?}", path.display(), cx.cursor);
                }
                // One event a file: all of them together at the next frame.
                self.files_dropped.push(path.clone());
                true
            }
            WindowEvent::HoveredFile(path) => {
                let drag = self.files_over.get_or_insert_with(|| {
                    Rc::new(FileDrag {
                        files: Vec::new(),
                        own: crate::platform::own_file_drag(),
                    })
                });
                Rc::make_mut(drag).files.push(path.clone());
                true
            }
            WindowEvent::HoveredFileCancelled => match self.files_over.take() {
                Some(drag) => {
                    self.tree.files_over(None, &drag);
                    true
                }
                None => false,
            },
            _ => false,
        };
        // Actions widgets asked the window to run (e.g. Find Action).
        for action in self.tree.take_pending_actions() {
            self.perform_action(cx, &action);
        }
        self.after_event(cx, handled);
    }

    /// A remote window's key (ADR 0023's spike): the keymap's actions,
    /// else its text typed. Raw keys (the terminal's, `key_down`) aren't
    /// reached: winit's key events can't be made.
    fn remote_key(&mut self, cx: &mut Cx, keystroke: &str, text: &str) {
        let mut handled = false;
        if let Some(ks) = Keystroke::parse(keystroke) {
            match self.resolve_key(&ks) {
                Resolved::Actions(actions) => {
                    for action in actions {
                        if self.perform_action(cx, &action) {
                            handled = true;
                            break;
                        }
                    }
                }
                Resolved::Waiting | Resolved::Dropped => handled = true,
            }
        }
        if !handled && !text.is_empty() {
            handled = self
                .tree
                .key_event(&Event::Ime(winit::event::Ime::Commit(text.to_string())));
        }
        for action in self.tree.take_pending_actions() {
            self.perform_action(cx, &action);
        }
        self.after_event(cx, handled);
    }

    fn menu_item(&mut self, cx: &mut Cx, id: &str, by_key: bool) {
        // Menu ids are action names. Same path as the item's shortcut: by
        // its key equivalent, what the keys are bound to ahead of the item
        // gets the first chance, as when the window gets the keys (D-851:
        // ⌘K clears a terminal before it's Commit).
        let action = Action(id.to_string().into());
        if self.log_actions {
            eprintln!("menu {id}{}", if by_key { " (key)" } else { "" });
        }
        // A widget recording a shortcut (the Keymap page) takes the keys
        // the menu bar took.
        if by_key && let Some(ks) = super::menu::menu_keystroke(&self.keymap, &action) {
            let taken = match self.key_window() {
                Some(win) => self
                    .tree
                    .window_mut(win)
                    .is_some_and(|w| w.tree.record_keystroke(&ks)),
                None => self.tree.record_keystroke(&ks),
            };
            if taken {
                cx.request_redraw();
                self.after_event(cx, true);
                return;
            }
        }
        // The second stroke of a two-stroke shortcut, taken by the menu
        // bar as its key equivalent: the shortcut's, not the item's.
        let pending = by_key && self.chord.is_some();
        let actions =
            if pending && let Some(ks) = super::menu::menu_keystroke(&self.keymap, &action) {
                match self.resolve_key(&ks) {
                    Resolved::Actions(a) => a,
                    Resolved::Waiting | Resolved::Dropped => Vec::new(),
                }
            } else {
                if !by_key {
                    self.cancel_chord();
                }
                match self.menu_keys.get(&action) {
                    Some(v) if by_key => v.clone(),
                    _ => vec![action],
                }
            };
        // A secondary window with focus takes it first (ADR 0013).
        if let Some(win) = self.key_window()
            && let Some(i) = self.tree.windows.iter().position(|w| w.id == win)
        {
            let handled = actions.iter().any(|a| self.perform_in_window(i, cx, a));
            if let Some(w) = self.tree.window_mut(win) {
                super::view::flush(&mut w.tree);
            }
            cx.request_redraw();
            self.after_event(cx, handled);
            return;
        }
        let handled = actions.iter().any(|a| self.perform_action(cx, a));
        for action in self.tree.take_pending_actions() {
            self.perform_action(cx, &action);
        }
        self.after_event(cx, handled);
    }

    fn wake(&mut self, cx: &mut Cx) {
        self.delegate.wake(&mut self.tree, cx);
        self.after_event(cx, false);
    }

    fn will_exit(&mut self) {
        self.delegate.will_exit(&mut self.tree);
    }

    fn open_request(&mut self, cx: &mut Cx, request: crate::OpenRequest) {
        self.delegate.open_request(&mut self.tree, request);
        self.after_event(cx, true);
    }

    fn accessibility(&mut self, _cx: &Cx) -> accesskit::TreeUpdate {
        self.tree.accessibility(&self.title)
    }

    fn accessibility_action(&mut self, cx: &mut Cx, request: accesskit::ActionRequest) {
        if self.tree.accessibility_action(&request) {
            cx.accessibility_changed();
        }
        self.after_event(cx, false);
    }

    // ── Secondary windows (ADR 0013) ────────────────────────────────────

    fn take_window_requests(&mut self) -> Vec<super::WindowRequest> {
        let mut out: Vec<super::WindowRequest> = std::mem::take(&mut self.tree.closed_windows)
            .into_iter()
            .map(super::WindowRequest::Close)
            .collect();
        out.append(&mut self.overlay_requests);
        for w in &mut self.tree.windows {
            if !w.requested {
                w.requested = true;
                out.push(super::WindowRequest::Open(w.id, w.spec.clone()));
            }
        }
        out
    }

    fn window_opened(&mut self, id: super::WinId, window: std::sync::Arc<winit::window::Window>) {
        if let Some(o) = self.overlay_wins.iter_mut().find(|o| o.id == id) {
            o.native = Some(window);
            return;
        }
        let Some(i) = self.tree.windows.iter().position(|w| w.id == id) else {
            return;
        };
        let w = &mut self.tree.windows[i];
        w.tree.window = Some(window.clone());
        w.tree.allow_native_caret();
        w.native = Some(window);
        self.sync_window_frame(i);
    }

    fn window_event(&mut self, id: super::WinId, cx: &mut Cx, event: &WindowEvent) {
        if let Some(i) = self.overlay_wins.iter().position(|o| o.id == id) {
            self.overlay_window_event(i, cx, event);
            return;
        }
        let Some(i) = self.tree.windows.iter().position(|w| w.id == id) else {
            return;
        };
        let mut actions = Vec::new();
        {
            let w = &mut self.tree.windows[i];
            match event {
                WindowEvent::CloseRequested => {
                    self.tree.close_window(id);
                    cx.request_redraw();
                    return;
                }
                WindowEvent::ModifiersChanged(m) => w.tree.modifiers = m.state(),
                WindowEvent::Focused(focused) => {
                    w.tree.window_focused = *focused;
                    w.was_focused |= *focused;
                    if let Some(f) = w.tree.focused() {
                        let frame = w.tree.frame(f);
                        w.tree.invalidate(frame);
                    }
                }
                WindowEvent::CursorMoved { position, .. } => {
                    // Its scale now: a zoom change (D-591) moves and
                    // resizes nothing, so `w.scale` may be the old one.
                    let s = w
                        .native
                        .as_ref()
                        .map_or(w.scale, |n| crate::zoom::ui_scale(n))
                        .max(0.5);
                    let pos = (position.x as f32 / s, position.y as f32 / s);
                    w.cursor = Some(pos);
                    w.tree.mouse_moved(pos);
                }
                WindowEvent::CursorLeft { .. } => {
                    w.cursor = None;
                    w.tree.mouse_left_window();
                }
                WindowEvent::MouseInput { state, button, .. } => {
                    let Some(pos) = w.cursor else { return };
                    match state {
                        ElementState::Pressed => {
                            w.input.buttons_down += 1;
                            let count = w.input.click(pos);
                            w.tree.mouse_down(pos, *button, count);
                        }
                        ElementState::Released => {
                            w.input.buttons_down = w.input.buttons_down.saturating_sub(1);
                            w.tree.mouse_up(pos, *button);
                        }
                    }
                }
                WindowEvent::MouseWheel { delta, phase, .. } => {
                    let Some(pos) = w.cursor else { return };
                    if *phase == winit::event::TouchPhase::Started {
                        w.tree.scroll_began();
                    }
                    // Its scale now: a zoom change (D-591) moves and
                    // resizes nothing, so `w.scale` may be the old one.
                    let s = w
                        .native
                        .as_ref()
                        .map_or(w.scale, |n| crate::zoom::ui_scale(n))
                        .max(0.5);
                    let (dx, dy, precise) = match delta {
                        MouseScrollDelta::PixelDelta(p) => {
                            (-(p.x as f32) / s, -(p.y as f32) / s, true)
                        }
                        MouseScrollDelta::LineDelta(x, y) => (-x * 40.0, -y * 40.0, false),
                    };
                    w.tree.scroll(pos, dx, dy, precise);
                }
                WindowEvent::KeyboardInput { event: key, .. }
                    if key.state == ElementState::Pressed =>
                {
                    // Keystrokes the keymap knows are actions (below);
                    // the rest are typing.
                    let ks = Keystroke::from_event(key, w.tree.modifiers());
                    let resolved = match &ks {
                        Some(k) => {
                            let was = self.chord.is_some();
                            let r = self.keymap.resolve(&mut self.chord, k);
                            self.chord_hint_stale |= was || r == Resolved::Waiting;
                            r
                        }
                        None => Resolved::Actions(Vec::new()),
                    };
                    match resolved {
                        Resolved::Actions(mapped) if mapped.is_empty() => {
                            w.tree.key_event(&Event::KeyDown(key.clone()));
                        }
                        Resolved::Actions(mapped)
                            if ks
                                .as_ref()
                                .is_some_and(|k| w.tree.focus_claims_keystroke(k, &mapped)) =>
                        {
                            w.tree.key_event(&Event::KeyDown(key.clone()));
                        }
                        Resolved::Actions(mapped) => actions.push((mapped, Some(key.clone()))),
                        Resolved::Waiting | Resolved::Dropped => {}
                    }
                }
                WindowEvent::KeyboardInput { event: key, .. } => {
                    w.tree.key_released(&key.logical_key);
                }
                WindowEvent::Ime(ime) => {
                    w.tree.key_event(&Event::Ime(ime.clone()));
                }
                WindowEvent::Moved(_) | WindowEvent::Resized(_) => {}
                WindowEvent::ScaleFactorChanged { .. } => w.tree.invalidate_all(),
                _ => {}
            }
        }
        if matches!(
            event,
            WindowEvent::Moved(_)
                | WindowEvent::Resized(_)
                | WindowEvent::ScaleFactorChanged { .. }
        ) {
            self.sync_window_frame(i);
            if matches!(event, WindowEvent::Resized(_)) {
                self.tree.windows[i].tree.invalidate_all();
            }
        }
        // An action may close the window (or another): find it by id
        // each time.
        let at = |t: &WidgetTree| t.windows.iter().position(|w| w.id == id);
        for (mapped, key) in actions {
            let mut handled = false;
            for a in mapped {
                let Some(i) = at(&self.tree) else { break };
                if self.perform_in_window(i, cx, &a) {
                    handled = true;
                    break;
                }
            }
            if !handled
                && let Some(key) = key
                && let Some(i) = at(&self.tree)
            {
                self.tree.windows[i].tree.key_event(&Event::KeyDown(key));
            }
        }
        // Actions its widgets asked for, through its chain.
        if let Some(i) = at(&self.tree) {
            let pending = self.tree.windows[i].tree.take_pending_actions();
            for a in pending {
                if let Some(i) = at(&self.tree) {
                    self.perform_in_window(i, cx, &a);
                }
            }
        }
        if let Some(i) = at(&self.tree) {
            let w = &mut self.tree.windows[i];
            super::view::flush(&mut w.tree);
            if w.tree.take_accessibility_dirty() {
                cx.accessibility_changed();
            }
            self.sync_window_ime(i);
        }
        // The app's per-frame work (the delegate's `will_draw`) answers
        // what changed here: a main frame (cheap when nothing in the main
        // window changed).
        self.show_chord_hint();
        cx.request_redraw();
        self.validate_menu();
    }

    fn window_paint(&mut self, id: super::WinId, cx: &mut PaintCx, _ui: &Cx) {
        // An overlay's window: the overlay, from the main tree (D-427).
        if let Some(o) = self.overlay_wins.iter_mut().find(|o| o.id == id) {
            let overlay = o.overlay;
            // Appearing or going (D-1139): the window faded as a whole
            // (its shadow too), the shadow following the popup's shape as
            // it scales.
            if let Some(w) = &o.native {
                let alpha = self.tree.overlay_alpha(overlay);
                if alpha != o.alpha {
                    o.alpha = alpha;
                    crate::platform::set_window_alpha(w, alpha);
                }
                let scaling = self.tree.overlay_scaling(overlay);
                if scaling || o.scaling {
                    crate::platform::invalidate_shadow(w);
                }
                o.scaling = scaling;
            }
            self.tree.paint_overlay(overlay, cx.scene, cx.text);
            return;
        }
        let Some(i) = self.tree.windows.iter().position(|w| w.id == id) else {
            return;
        };
        // The zoom changed (D-591, D-1053): its frame in UI units again.
        if self.tree.windows[i].scale != cx.scale {
            self.sync_window_frame(i);
        }
        let w = &mut self.tree.windows[i];
        // Its timers (a tooltip's delay, a caret's blink) fire when its
        // window wakes for them, not just on the main window's frames.
        w.tree.update(0.0);
        super::view::flush(&mut w.tree);
        if cx.full {
            w.tree.invalidate_all();
        }
        w.tree.layout(cx.size, cx.scale, cx.text);
        let regions = w.tree.paint(cx.scene, cx.text);
        w.tree.sync_native_caret();
        cx.blits = w.tree.take_blits();
        cx.damage = regions;
        if let Some(at) = w.tree.next_timer() {
            cx.redraw_at(at);
        }
    }

    fn frame_with_layers(&mut self, id: Option<super::WinId>) -> bool {
        match id {
            None => self.tree.caret_taken_back(),
            Some(id) => self
                .tree
                .window_tree(id)
                .is_some_and(|t| t.caret_taken_back()),
        }
    }

    fn key_window(&self) -> Option<super::WinId> {
        self.tree
            .windows
            .iter()
            .rev()
            .find(|w| w.tree.window_focused)
            .map(|w| w.id)
    }

    fn window_dirty(&self, id: super::WinId) -> bool {
        if let Some(o) = self.overlay_wins.iter().find(|o| o.id == id) {
            return self.tree.overlay_dirty(o.overlay);
        }
        self.tree.window(id).is_some_and(|w| w.tree.has_damage())
    }

    fn window_accessibility(&mut self, id: super::WinId) -> Option<accesskit::TreeUpdate> {
        let w = self.tree.window_mut(id)?;
        let title = w.spec.title.clone();
        Some(w.tree.accessibility(&title))
    }

    fn window_accessibility_action(
        &mut self,
        id: super::WinId,
        cx: &mut Cx,
        request: accesskit::ActionRequest,
    ) {
        if let Some(w) = self.tree.window_mut(id)
            && w.tree.accessibility_action(&request)
        {
            cx.accessibility_changed();
        }
        cx.request_redraw();
    }
}

impl<D: WindowDelegate> KitWindow<D> {
    /// An action from secondary window `i` (ADR 0013): its tree's responder
    /// chain, its window's own (Tab between fields), then the delegate,
    /// never the main window's widgets.
    fn perform_in_window(&mut self, i: usize, cx: &mut Cx, action: &Action) -> bool {
        let tree = &mut self.tree.windows[i].tree;
        let handled = tree.perform_action(action).is_some()
            || match action.as_str() {
                "insertTab" => {
                    tree.focus_next(false);
                    true
                }
                "insertBacktab" => {
                    tree.focus_next(true);
                    true
                }
                _ => false,
            }
            || self.delegate.perform_action(&mut self.tree, cx, action);
        if self.log_actions {
            eprintln!("action {action} (window) handled={handled}");
        }
        handled
    }

    /// Keep a secondary window's IME on its focused field.
    fn sync_window_ime(&mut self, i: usize) {
        let w = &mut self.tree.windows[i];
        let Some(native) = w.native.clone() else {
            return;
        };
        let allowed = w.tree.focus_accepts_text();
        if allowed != w.input.ime_allowed {
            w.input.ime_allowed = allowed;
            native.set_ime_allowed(allowed);
        }
        let rect = w.tree.focus_ime_rect();
        if rect != w.input.ime_rect {
            w.input.ime_rect = rect;
            if let Some(r) = rect {
                native.set_ime_cursor_area(
                    winit::dpi::LogicalPosition::new(
                        crate::zoom::to_os(r.x),
                        crate::zoom::to_os(r.y),
                    ),
                    winit::dpi::LogicalSize::new(crate::zoom::to_os(r.w), crate::zoom::to_os(r.h)),
                );
            }
        }
    }

    /// A secondary window's place and size on screen, from its native
    /// window (logical px).
    fn sync_window_frame(&mut self, i: usize) {
        let w = &mut self.tree.windows[i];
        let Some(native) = &w.native else { return };
        let s = native.scale_factor() * crate::zoom::zoom() as f64;
        w.scale = s as f32;
        let size = native.inner_size().to_logical::<f32>(s);
        let (x, y) = native
            .inner_position()
            .map(|p| {
                let p = p.to_logical::<f32>(s);
                (p.x, p.y)
            })
            .unwrap_or((w.frame.x, w.frame.y));
        w.frame = Rect::new(x, y, size.width, size.height);
    }

    /// One `OXIDE_BENCH_ACTIONS` step. Returns true while benching.
    fn bench_step(&mut self, cx: &mut Cx) -> bool {
        let Some(mut b) = self.bench.take() else {
            return false;
        };
        // Waiting out the delay: frames keep coming, nothing measured.
        if b.first
            .get_or_insert_with(Instant::now)
            .elapsed()
            .as_secs_f32()
            < b.delay
        {
            if b.first.is_some_and(|f| f.elapsed().as_millis() < 20) {
                cx.window.focus_window();
            }
            self.bench = Some(b);
            cx.request_redraw();
            return true;
        }
        let start = *b.start.get_or_insert_with(|| {
            // A window launched from a shell isn't visible until focused.
            cx.window.focus_window();
            Instant::now()
        });
        if b.skip == 0 {
            b.skip = cx.timer.intervals.len().max(1);
        }
        if start.elapsed().as_secs_f32() >= b.secs {
            let iv = &cx.timer.intervals[b.skip.min(cx.timer.intervals.len())..];
            let cpu = &cx.timer.cpu[b.skip.min(cx.timer.cpu.len())..];
            let (i, c) = (
                crate::stats::Summary::of(iv),
                crate::stats::Summary::of(cpu),
            );
            println!(
                "== action bench: {} for {:.0} s ==",
                b.actions
                    .iter()
                    .map(Action::as_str)
                    .collect::<Vec<_>>()
                    .join(", "),
                b.secs
            );
            println!(
                "frames {} · interval p50 {:.2} p99 {:.2} max {:.2} ms · dropped {} (refresh {:.2} ms)",
                i.count,
                i.p50,
                i.p99,
                i.max,
                crate::stats::dropped_frames(iv, cx.refresh_ms),
                cx.refresh_ms
            );
            println!(
                "frame CPU (build + encode): mean {:.2} p95 {:.2} p99 {:.2} max {:.2} ms",
                c.mean, c.p95, c.p99, c.max
            );
            for (k, name) in [
                "action + after_event",
                "delegate will_draw",
                "layout",
                "paint (scene)",
            ]
            .iter()
            .enumerate()
            {
                let v: Vec<f32> = b.phases.iter().map(|p| p[k]).collect();
                let s = crate::stats::Summary::of(&v);
                println!(
                    "  {name:<22} mean {:.3} p95 {:.3} max {:.3} ms",
                    s.mean, s.p95, s.max
                );
            }
            cx.exit();
            return false;
        }
        let action = b.actions[b.next % b.actions.len()].clone();
        b.next += 1;
        let t = Instant::now();
        // `scroll:<px>`: a trackpad's precise scroll at the window's
        // centre, through the event path, instead of an action.
        // `resize:<px>`: the window 1 px narrower each frame, then wider,
        // over `<px>` (a live resize's steps; the Resized event follows).
        let handled = if let Some(px) = action.as_str().strip_prefix("resize:") {
            let range: f32 = px.parse().unwrap_or(300.0);
            // The window `scroll:` goes to: a dialog's when one is open.
            let target = self
                .key_window()
                .or_else(|| self.tree.windows.last().map(|w| w.id))
                .and_then(|id| self.tree.window(id))
                .and_then(|w| Some((w.native.clone()?, (w.frame.w, w.frame.h))));
            let size = target.as_ref().map_or(cx.size, |t| t.1);
            let (base, off, dir) = *b.resize.get_or_insert((size.0, 0.0, 1.0));
            let (off, dir) = match off + dir {
                o if o > range => (range - 1.0, -1.0),
                o if o < 0.0 => (1.0, 1.0),
                o => (o, dir),
            };
            b.resize = Some((base, off, dir));
            let to = winit::dpi::LogicalSize::new(
                crate::zoom::to_os(base - off),
                crate::zoom::to_os(size.1),
            );
            let _ = match &target {
                Some((w, _)) => w.request_inner_size(to),
                None => cx.window.request_inner_size(to),
            };
            true
        } else {
            match action.as_str().strip_prefix("scroll:") {
                Some(px) => {
                    let dy = px.parse().unwrap_or(10.0);
                    // In the window with the keys (a dialog's, say), else
                    // the newest one open (the app launched from a shell
                    // may not have the keys), else the main one.
                    let key = self
                        .key_window()
                        .or_else(|| self.tree.windows.last().map(|w| w.id));
                    match key.and_then(|id| self.tree.window_mut(id)) {
                        Some(w) => {
                            let at = (w.frame.w / 2.0, w.frame.h / 2.0);
                            w.tree.scroll(at, 0.0, dy, true)
                        }
                        None => {
                            let at = (cx.size.0 / 2.0, cx.size.1 / 2.0);
                            self.tree.scroll(at, 0.0, dy, true)
                        }
                    }
                }
                None => self.perform_action(cx, &action),
            }
        };
        for a in self.tree.take_pending_actions() {
            self.perform_action(cx, &a);
        }
        self.after_event(cx, handled);
        b.pending_action_ms += t.elapsed().as_secs_f32() * 1000.0;
        self.bench = Some(b);
        true
    }

    /// Bookkeeping after anything that may have changed state.
    /// What the key `ks` means (the keymap's, with a two-stroke
    /// shortcut's first stroke kept between presses).
    fn resolve_key(&mut self, ks: &Keystroke) -> Resolved {
        let was = self.chord.is_some();
        let r = self.keymap.resolve(&mut self.chord, ks);
        self.chord_hint_stale |= was || r == Resolved::Waiting;
        if self.log_actions && r == Resolved::Waiting {
            eprintln!("key {ks}: waiting for the second stroke");
        }
        r
    }

    /// Stop waiting for a second stroke (a click, the window losing focus).
    fn cancel_chord(&mut self) {
        if self.chord.take().is_some() {
            self.chord_hint_stale = true;
        }
    }

    /// Tell the delegate what the first stroke waiting can finish
    /// (IntelliJ's status bar hint), or that nothing waits any more.
    fn show_chord_hint(&mut self) {
        if !std::mem::take(&mut self.chord_hint_stale) {
            return;
        }
        let hint = self.chord.as_ref().map(|first| {
            let next: Vec<String> = self
                .keymap
                .chords_after(first)
                .into_iter()
                .filter_map(|(k, actions)| {
                    let a = actions.first()?;
                    let title = super::menu::menu_title(&self.registry, a);
                    Some(format!(
                        "{} {}",
                        k.display_mac(),
                        title.trim_end_matches('…')
                    ))
                })
                .collect();
            format!(
                "{} pressed, waiting for the second stroke: {}",
                first.display_mac(),
                next.join(", ")
            )
        });
        self.delegate.key_hint(&mut self.tree, hint);
    }

    fn after_event(&mut self, cx: &mut Cx, handled: bool) {
        self.show_chord_hint();
        // Declarative views whose state changed re-render now (ADR 0003),
        // before menus validate against the result.
        super::view::flush(&mut self.tree);
        self.validate_menu();
        self.sync_ime(cx);
        if self.tree.take_accessibility_dirty() {
            cx.accessibility_changed();
        }
        if handled || self.tree.has_damage() {
            cx.request_redraw();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn double_alt_arms_on_a_quick_second_press() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut d = DoubleAlt::default();
        d.alt(true, ms(0));
        d.alt(false, ms(80));
        assert!(!d.armed());
        d.alt(true, ms(200));
        assert!(d.armed(), "tapped, then held");
        d.other(); // the arrow
        assert!(d.armed(), "still held");
        d.alt(false, ms(900));
        assert!(!d.armed());
        // Too slow a second press doesn't arm.
        d.alt(true, ms(1000));
        d.alt(false, ms(1050));
        d.alt(true, ms(1600));
        assert!(!d.armed());
    }

    #[test]
    fn double_shift_needs_two_clean_quick_taps() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut d = DoubleShift::default();
        assert!(!d.shift(true, ms(0)));
        assert!(!d.shift(false, ms(80)));
        assert!(!d.shift(true, ms(200)));
        assert!(d.shift(false, ms(260)), "second tap");

        // Too slow between taps.
        let mut d = DoubleShift::default();
        d.shift(true, ms(0));
        d.shift(false, ms(80));
        d.shift(true, ms(600));
        assert!(!d.shift(false, ms(650)));

        // Shift held for typing a capital: not a tap.
        let mut d = DoubleShift::default();
        d.shift(true, ms(0));
        d.other();
        d.shift(false, ms(100));
        d.shift(true, ms(150));
        assert!(!d.shift(false, ms(200)));

        // A key between the taps cancels.
        let mut d = DoubleShift::default();
        d.shift(true, ms(0));
        d.shift(false, ms(50));
        d.other();
        d.shift(true, ms(100));
        assert!(!d.shift(false, ms(150)));
    }
}
