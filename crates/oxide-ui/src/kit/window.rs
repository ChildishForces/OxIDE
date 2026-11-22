//! `KitWindow`: runs a [`WidgetTree`] inside the host (`NSWindow`'s role).
//!
//! Translates winit events into kit events (click counting, drags, scroll),
//! runs the Tab key loop, keeps IME state in sync with the first responder,
//! and reports only the damaged region to the host for partial redraw.

use std::time::{Duration, Instant};

use oxide_render::{Color, Quad, Rect};
use winit::event::{ElementState, MouseScrollDelta, WindowEvent};

use super::menu::NativeMenu;
use super::widgets::find_action::{self, FindActionEntry};
use super::widgets::search_popup::SearchScope;
use super::{Action, ActionRegistry, Event, Keymap, Keystroke, MenuBar, WidgetId, WidgetTree};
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

    /// Each frame: change `keymap` if the app's keymap settings changed
    /// (`registry` has every action's title). Return true if it did, so
    /// the menu's shortcuts are rebuilt (D-162).
    fn keymap(&mut self, keymap: &mut Keymap, registry: &ActionRegistry) -> bool {
        let _ = (keymap, registry);
        false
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
    /// `OXIDE_LOG_ACTIONS=1`: print every action performed, and its source.
    log_actions: bool,
    last_click: Option<(Instant, (f32, f32), u8)>,
    buttons_down: u8,
    ime_allowed: bool,
    ime_rect: Option<Rect>,
    /// `(when, rects)` of recent repaints (`None` = full), for stats.
    pub repaints: Vec<(Instant, Option<Vec<Rect>>)>,
    /// `OXIDE_BENCH_ACTIONS`: performs actions every frame and profiles.
    bench: Option<ActionBench>,
    double_shift: DoubleShift,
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
        (!actions.is_empty()).then_some(Self {
            actions,
            next: 0,
            secs,
            start: None,
            skip: 0,
            phases: Vec::new(),
            pending_action_ms: 0.0,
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
            log_actions: std::env::var_os("OXIDE_LOG_ACTIONS").is_some(),
            last_click: None,
            buttons_down: 0,
            ime_allowed: false,
            ime_rect: None,
            repaints: Vec::new(),
            bench: ActionBench::from_env(),
            double_shift: DoubleShift::default(),
        }
    }

    /// Send an action along the whole responder chain: key-taking overlays,
    /// the first responder and its ancestors, the window, then the
    /// delegate (ADR 0002). Menus and Find Action call this too.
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
        handled || self.delegate.perform_action(&mut self.tree, cx, action)
    }

    /// Would anything handle `action` right now? (Menu item enabled state.)
    pub fn validate_action(&self, action: &Action) -> bool {
        self.tree.validate_action(action).is_some()
            || matches!(
                action.as_str(),
                "insertTab" | "insertBacktab" | "debug.flashRepaints" | "ide.findAction"
            )
            || self.delegate.validate_action(action)
    }

    /// Enable menu items from `validate_action` (`validateMenuItem:`).
    /// Runs after every event, since key equivalents check the enabled
    /// state the moment a key is pressed; only changed items touch AppKit.
    fn validate_menu(&mut self) {
        if let Some(mut menu) = self.native_menu.take() {
            menu.validate(|a| self.validate_action(a));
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
                    winit::dpi::LogicalPosition::new(r.x as f64, r.y as f64),
                    winit::dpi::LogicalSize::new(r.w as f64, r.h as f64),
                );
            }
        }
    }
}

impl<D: WindowDelegate> View for KitWindow<D> {
    fn retained_backbuffer(&self) -> bool {
        true
    }

    fn update(&mut self, cx: &mut Cx, dt: f32) -> bool {
        if self.tree.window.is_none() {
            self.tree.window = Some(cx.window.clone());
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
                cx.menu_sender(),
            ));
            self.validate_menu();
        }
        let driving = self.delegate.update(&mut self.tree, cx, dt);
        let benching = self.bench_step(cx);
        let animating = self.tree.update(dt) || driving || benching;
        super::view::flush(&mut self.tree);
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
        self.tree.layout(cx.size, cx.scale, cx.text);
        let t2 = Instant::now();
        let regions = self.tree.paint(cx.scene, cx.text);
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
        // ⇧⇧ (D-081).
        match event {
            WindowEvent::KeyboardInput { event: key, .. } if !key.repeat => {
                use winit::keyboard::{Key, NamedKey};
                if key.logical_key == Key::Named(NamedKey::Shift) {
                    let pressed = key.state == ElementState::Pressed;
                    if self.double_shift.shift(pressed, Instant::now()) {
                        let action = super::actions::SEARCH_EVERYWHERE;
                        let handled = self.perform_action(cx, &action);
                        self.after_event(cx, handled);
                        return;
                    }
                } else if key.state == ElementState::Pressed {
                    self.double_shift.other();
                }
            }
            WindowEvent::MouseInput { .. } => self.double_shift.other(),
            _ => {}
        }
        let handled = match event {
            WindowEvent::ModifiersChanged(m) => {
                self.tree.modifiers = m.state();
                // Hover that depends on modifiers (⌘ over a word shows a
                // link) updates without waiting for the mouse to move.
                match cx.cursor {
                    Some(pos) if self.buttons_down == 0 => self.tree.mouse_moved(pos),
                    _ => false,
                }
            }
            WindowEvent::Focused(focused) => {
                self.tree.window_focused = *focused;
                self.delegate.window_focus_changed(&mut self.tree, *focused);
                if let Some(f) = self.tree.focused() {
                    let frame = self.tree.frame(f);
                    self.tree.invalidate(frame);
                }
                true
            }
            WindowEvent::CursorMoved { .. } => {
                let Some(pos) = cx.cursor else { return };
                self.tree.mouse_moved(pos)
            }
            WindowEvent::CursorLeft { .. } => {
                self.tree.mouse_left_window();
                true
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let Some(pos) = cx.cursor else { return };
                match state {
                    ElementState::Pressed => {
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
                        self.tree.mouse_down(pos, *button, count)
                    }
                    ElementState::Released => {
                        self.buttons_down = self.buttons_down.saturating_sub(1);
                        self.tree.mouse_up(pos, *button)
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let Some(pos) = cx.cursor else { return };
                let (dx, dy, precise) = match delta {
                    MouseScrollDelta::PixelDelta(p) => {
                        (-(p.x as f32) / cx.scale, -(p.y as f32) / cx.scale, true)
                    }
                    MouseScrollDelta::LineDelta(x, y) => (-x * 40.0, -y * 40.0, false),
                };
                self.tree.scroll(pos, dx, dy, precise)
            }
            WindowEvent::KeyboardInput { event: key, .. } if key.state == ElementState::Pressed => {
                // ADR 0002: a keystroke the keymap knows is a command;
                // anything else is delivered raw (text input).
                let mut handled = false;
                if let Some(ks) = Keystroke::from_event(key, self.tree.modifiers()) {
                    if self.log_actions {
                        eprintln!("key {ks}");
                    }
                    for action in self.keymap.lookup(&ks).to_vec() {
                        if self.perform_action(cx, &action) {
                            handled = true;
                            break;
                        }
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
            WindowEvent::Ime(ime) => self.tree.key_event(&Event::Ime(ime.clone())),
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                self.tree.invalidate_all();
                true
            }
            _ => false,
        };
        // Actions widgets asked the window to run (e.g. Find Action).
        for action in self.tree.take_pending_actions() {
            self.perform_action(cx, &action);
        }
        self.after_event(cx, handled);
    }

    fn menu_item(&mut self, cx: &mut Cx, id: &str) {
        // Menu ids are action names. Same path as the item's shortcut.
        let action = Action(id.to_string().into());
        if self.log_actions {
            eprintln!("menu {id}");
        }
        let handled = self.perform_action(cx, &action);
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

    fn accessibility(&mut self, _cx: &Cx) -> accesskit::TreeUpdate {
        self.tree.accessibility(&self.title)
    }

    fn accessibility_action(&mut self, cx: &mut Cx, request: accesskit::ActionRequest) {
        if self.tree.accessibility_action(&request) {
            cx.accessibility_changed();
        }
        self.after_event(cx, false);
    }
}

impl<D: WindowDelegate> KitWindow<D> {
    /// One `OXIDE_BENCH_ACTIONS` step. Returns true while benching.
    fn bench_step(&mut self, cx: &mut Cx) -> bool {
        let Some(mut b) = self.bench.take() else {
            return false;
        };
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
        let handled = self.perform_action(cx, &action);
        for a in self.tree.take_pending_actions() {
            self.perform_action(cx, &a);
        }
        self.after_event(cx, handled);
        b.pending_action_ms += t.elapsed().as_secs_f32() * 1000.0;
        self.bench = Some(b);
        true
    }

    /// Bookkeeping after anything that may have changed state.
    fn after_event(&mut self, cx: &mut Cx, handled: bool) {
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
