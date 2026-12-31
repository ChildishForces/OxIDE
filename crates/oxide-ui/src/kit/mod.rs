//! `kit`: an AppKit-style retained widget framework (ADR 0001, D-044).
//!
//! - Widgets live in a [`WidgetTree`] arena, addressed by [`WidgetId`].
//! - Layout is flexbox/grid via taffy ([`Widget::style`], [`Widget::measure`]).
//! - [`Widget::draw`] is `drawRect`: immediate-mode drawing into the scene,
//!   called only for widgets that intersect the damaged region.
//! - Input follows AppKit's responder chain: keys and IME go to the first
//!   responder and bubble to ancestors; mouse events go to the widget under
//!   the cursor (bubbling until handled), which then captures the drag.
//! - `set_needs_display` marks a widget's frame dirty; only the union of
//!   dirty rects is redrawn into a persistent back buffer (docs/ui-kit.md).
//! - Accessibility nodes are derived from widgets, 1:1.

pub mod action;
pub mod caret;
pub mod focus;
pub mod glass;
pub mod menu;
pub mod native;
pub mod secondary;
mod tree;
pub mod view;
pub mod widgets;
mod window;

use std::any::Any;
use std::time::Instant;

pub use action::{
    Action, ActionInfo, ActionRegistry, Keymap, Keystroke, MouseShortcut, Resolved, Shortcut,
    actions,
};
pub use caret::Blink;
pub use menu::{Menu, MenuBar, MenuItem, MenuRole, SystemItem};
pub use native::{NativeLayer, PlacedLayer};
pub use secondary::{SecondaryWindow, WinId, WindowFrame, WindowRequest, WindowSpec, WindowStyle};
pub use taffy;
pub use tree::WidgetTree;
pub use window::{KitWindow, WindowDelegate};

use oxide_render::{Color, Quad, Rect, Scene, TextSystem};
use winit::event::{Ime, KeyEvent, MouseButton};
use winit::keyboard::ModifiersState;

/// Move the already-drawn pixels of `rect` (logical px) by `(dx, dy)`,
/// like `-[NSView scrollRect:by:]`. Executed on the back buffer before the
/// frame's damage is rendered.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blit {
    pub rect: Rect,
    pub dx: f32,
    pub dy: f32,
}

/// How far overlays keep from the window's edges (logical px).
pub const OVERLAY_INSET: f32 = 12.0;

/// Where an overlay sits relative to its anchor rect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    /// Below the anchor, left-aligned; flips above if there's no room.
    Below,
    /// Above the anchor, left-aligned; flips below if there's no room.
    Above,
    /// Beside another overlay, top-aligned with it: to its right, or to
    /// its left, else below or above it if neither side has room (a
    /// completion lookup's documentation). It's measured with the larger
    /// side's room as its width, so wrapping widgets can fit it.
    /// Follows it as it moves; the anchor rect is ignored.
    Beside(WidgetId),
    /// Exactly at the anchor's top left, over what's there (an in-place
    /// editor), kept inside the window.
    At,
    /// The whole window, whatever its size (a modal dialog and its scrim);
    /// the anchor is ignored.
    Fill,
    /// Beside the anchor, vertically centred on it: to its right, or to
    /// its left without room there (a stripe button's tooltip, D-240).
    Side,
    /// A submenu (D-289): top-aligned with the anchor (its parent menu at
    /// the row's height), to its right; to its left if there's no room on
    /// the right, as macOS's menus cascade; overlapping it by `-gap` when
    /// `gap` is negative. Kept inside the window.
    Cascade,
}

/// Options for [`WidgetTree::show_overlay`] (an `NSPanel`/`NSPopover`).
#[derive(Clone, Copy, Debug)]
pub struct OverlayOptions {
    pub placement: Placement,
    /// Gap between anchor and overlay, logical px.
    pub gap: f32,
    /// Key and IME events go to the overlay *before* the first responder
    /// (IntelliJ's completion lookup: arrows/Enter go to the list while
    /// the editor keeps focus). Unhandled keys continue to the focus.
    pub takes_keys_first: bool,
    /// Close when the user clicks outside it.
    pub dismiss_on_outside_click: bool,
    /// Where it's drawn when overlays have windows of their own (D-427,
    /// D-917).
    pub window: OverlayWindow,
}

/// Where an overlay is drawn (D-917).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OverlayWindow {
    /// In a window of its own when overlays have them (a child of the
    /// IDE's window, above it and moving with it), else in the window.
    #[default]
    Auto,
    /// Always in the window (a tool window undocked over the editors).
    InWindow,
    /// In a window of its own that isn't the IDE window's child: it stays
    /// where it's put, the IDE's window can come in front of it, and it
    /// may go to another screen (a tool window in Window mode). The keys
    /// still go to the IDE's window, and so to the focus inside it.
    Detached,
}

impl Default for OverlayOptions {
    fn default() -> Self {
        Self {
            placement: Placement::Below,
            gap: 2.0,
            takes_keys_first: false,
            dismiss_on_outside_click: true,
            window: OverlayWindow::Auto,
        }
    }
}

/// Stable handle to a widget. Generations make stale ids harmless.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WidgetId {
    pub(crate) index: u32,
    pub(crate) generation: u32,
}

impl WidgetId {
    pub(crate) fn node_id(self) -> accesskit::NodeId {
        accesskit::NodeId(((self.generation as u64) << 32) | self.index as u64)
    }

    /// Id for the `local`-th virtual accessibility child of this widget
    /// (e.g. a row of a virtualized list).
    pub(crate) fn virtual_node_id(self, local: u32) -> accesskit::NodeId {
        accesskit::NodeId((1 << 63) | ((self.index as u64) << 32) | local as u64)
    }
}

/// How a widget's drawing is composited ([`Widget::composite`], D-266):
/// its opacity (0 to 1) and how far it's moved (logical px).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Composite {
    pub opacity: f32,
    pub offset: (f32, f32),
}

/// Input delivered to widgets. Positions are window coordinates in logical
/// px; compare with `cx.bounds()`.
#[derive(Clone, Debug)]
pub enum Event {
    MouseDown {
        pos: (f32, f32),
        button: MouseButton,
        click_count: u8,
    },
    MouseUp {
        pos: (f32, f32),
        button: MouseButton,
    },
    /// Mouse moved with a button held; delivered to the widget that
    /// handled the `MouseDown`.
    MouseDragged {
        pos: (f32, f32),
    },
    MouseMoved {
        pos: (f32, f32),
    },
    MouseEntered,
    MouseExited,
    /// A trackpad's pinch (D-542), to the widget under `pos`: `delta` is
    /// how much it magnified since the last (positive: spreading, zoom in;
    /// scale by `1 + delta`).
    Magnify {
        pos: (f32, f32),
        delta: f32,
    },
    /// Logical px; positive `dy` scrolls content up (towards the end).
    Scroll {
        dx: f32,
        dy: f32,
        precise: bool,
    },
    /// Files being dragged are held over the widget (D-1797977211): sent
    /// each frame while they are, moved or not, so a view can scroll near
    /// its edges and open what's rested on. Only to a widget that
    /// [takes files](Widget::takes_files).
    FilesOver {
        pos: (f32, f32),
        drag: std::rc::Rc<FileDrag>,
    },
    /// The files last over the widget went elsewhere, or were let go.
    FilesLeft,
    /// Files let go over the widget, which takes them.
    FilesDropped {
        pos: (f32, f32),
        drag: std::rc::Rc<FileDrag>,
    },
    /// The system took over the drag this widget began (its files left
    /// the window): no `MouseUp` comes for it.
    DragTaken,
    KeyDown(KeyEvent),
    /// A key let go, to the first responder only ([`WidgetTree::key_released`]):
    /// for a control that acts on the release (a button's Space). None
    /// comes if the focus or the window's focus went meanwhile.
    KeyUp(winit::keyboard::Key),
    Ime(Ime),
    /// Became / stopped being first responder. Redraw whatever shows
    /// focus (focus ring, selection color); the tree doesn't do it for you.
    FocusGained,
    FocusLost,
}

/// Files dragged over a window.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileDrag {
    pub files: Vec<std::path::PathBuf>,
    /// OxIDE's own drag come back (from this window or another), rather
    /// than another app's.
    pub own: bool,
}

/// Everything a widget may need while handling an event or updating.
pub struct EventCx<'a> {
    pub(crate) tree: &'a mut WidgetTree,
    pub(crate) id: WidgetId,
    pub(crate) handled: bool,
}

impl EventCx<'_> {
    pub fn id(&self) -> WidgetId {
        self.id
    }

    pub fn bounds(&self) -> Rect {
        self.tree.frame(self.id)
    }

    pub fn scale(&self) -> f32 {
        self.tree.scale
    }

    /// This widget's children.
    pub fn children(&self) -> Vec<WidgetId> {
        self.tree.children(self.id).to_vec()
    }

    /// Another widget's frame (window px).
    pub fn frame_of(&self, id: WidgetId) -> Rect {
        self.tree.frame(id)
    }

    /// The part of `id`'s frame in sight ([`WidgetTree::visible_frame`]).
    pub fn visible_frame(&self, id: WidgetId) -> Option<Rect> {
        self.tree.visible_frame(id)
    }

    pub fn modifiers(&self) -> ModifiersState {
        self.tree.modifiers
    }

    pub fn is_focused(&self) -> bool {
        self.tree.focus == Some(self.id)
    }

    /// Redraw this widget's frame.
    pub fn set_needs_display(&mut self) {
        let f = self.bounds();
        self.tree.invalidate(f);
    }

    /// Redraw part of the window (logical px), e.g. just a caret.
    pub fn set_needs_display_in(&mut self, rect: Rect) {
        self.tree.invalidate(rect);
    }

    /// This widget's `content_offset` changed by `(dx, dy)`: move every
    /// descendant's frame by `(-dx, -dy)` without re-running layout. Pair
    /// it with `scroll_rect` so the pixels move too.
    pub fn content_scrolled(&mut self, dx: f32, dy: f32) {
        self.tree.shift_descendants(self.id, -dx, -dy);
    }

    /// Scroll the pixels already drawn in `rect` by `(dx, dy)` and mark only
    /// the newly exposed strip dirty, like `scrollRect:by:`. Offsets must be
    /// whole device pixels (snap scroll positions to `1 / scale`).
    pub fn scroll_rect(&mut self, rect: Rect, dx: f32, dy: f32) {
        self.tree.scroll_rect(rect, dx, dy);
    }

    pub fn set_needs_layout(&mut self) {
        self.tree.set_needs_layout();
    }

    /// This widget's size may have changed (its own state, not a setter
    /// through `tree.get_mut`): measure it again at the next layout, and
    /// only it and what it moves (D-366, D-407).
    pub fn set_needs_measure(&mut self) {
        self.tree.measure_again(self.id);
    }

    /// Become first responder (if this widget accepts focus).
    pub fn request_focus(&mut self) {
        self.tree.pending_focus = Some(Some(self.id));
    }

    /// Mark this widget's frame dirty at `at` (caret blink etc.).
    pub fn set_needs_display_at(&mut self, at: Instant) {
        self.tree.timers.push((at, self.id));
    }

    /// Mark just `rect` dirty at `at`: a cheap wake-up (e.g. the mouse has
    /// rested long enough to ask for hover docs).
    pub fn set_needs_display_in_at(&mut self, rect: Rect, at: Instant) {
        self.tree.invalidate_at(rect, at);
    }

    /// Call [`Widget::update`] every frame until it returns false.
    pub fn request_animation(&mut self) {
        self.tree.animating.insert(self.id);
    }

    /// The accessibility tree should be rebuilt after this frame.
    pub fn accessibility_changed(&mut self) {
        self.tree.a11y_dirty = true;
    }

    /// Perform `action` through the whole responder chain, including the
    /// window and its delegate, after this event (e.g. Find Action running
    /// what the user picked).
    pub fn dispatch_action(&mut self, action: Action) {
        self.tree.pending_actions.push(action);
    }

    /// Show or hide another widget (a view switch choosing which of its
    /// views shows, D-337), laid out again.
    pub fn set_hidden(&mut self, id: WidgetId, hidden: bool) {
        self.tree.set_hidden(id, hidden);
        self.tree.set_needs_layout();
    }

    /// The first responder (it may be this widget or a descendant).
    pub fn focused_widget(&self) -> Option<WidgetId> {
        self.tree.focused()
    }

    /// Make another widget first responder (e.g. restore focus when a popup
    /// that took it closes).
    pub fn focus(&mut self, id: WidgetId) {
        self.tree.pending_focus = Some(Some(id));
    }

    /// Scroll `rect` (window px, part of this widget, e.g. a selected row)
    /// into view, through the scroll containers above it.
    pub fn reveal_rect(&mut self, rect: Rect) {
        let id = self.id();
        self.tree.pending_reveal.push((id, rect));
    }

    /// Scroll `rect` (window px, part of widget `id`, e.g. a row of a
    /// list this widget works for it, D-449) into view, through the
    /// scroll containers above `id`.
    pub fn reveal_rect_in(&mut self, id: WidgetId, rect: Rect) {
        self.tree.pending_reveal.push((id, rect));
    }

    /// Open an overlay from an event (e.g. a pop-up button's list), as
    /// `WidgetTree::show_overlay`; add its content with `add_child`.
    pub fn show_overlay<W: Widget>(
        &mut self,
        widget: W,
        anchor: Rect,
        options: OverlayOptions,
    ) -> WidgetId {
        let id = self.tree.show_overlay(widget, anchor, options);
        // This widget opened it: it hears when it closes (D-274).
        self.tree.set_overlay_opener(id, self.id);
        id
    }

    /// Have overlay `id` scale and fade in and out
    /// (`WidgetTree::animate_overlay`, D-1139): a dropdown.
    pub fn animate_overlay(&mut self, id: WidgetId) {
        self.tree.animate_overlay(id);
    }

    /// Open an overlay owned by another (a submenu by its menu, D-231): a
    /// click in it doesn't dismiss the owner; closing the owner closes it.
    pub fn show_overlay_from<W: Widget>(
        &mut self,
        owner: WidgetId,
        widget: W,
        anchor: Rect,
        options: OverlayOptions,
    ) -> WidgetId {
        self.tree.show_overlay_from(owner, widget, anchor, options)
    }

    /// Add a child to a widget made from this event (an overlay's content).
    pub fn add_child<W: Widget>(&mut self, parent: WidgetId, widget: W) -> WidgetId {
        self.tree.add_child(parent, widget)
    }

    /// Another widget's frame (window px), e.g. to repaint it.
    pub fn widget_frame(&self, id: WidgetId) -> Option<Rect> {
        self.tree.contains(id).then(|| self.tree.frame(id))
    }

    /// Whether an overlay is still open.
    pub fn is_overlay(&self, id: WidgetId) -> bool {
        self.tree.is_overlay(id)
    }

    /// Close an overlay (e.g. a popup closing itself on Escape).
    /// Move overlay `id` to `anchor` (a carried tab following the
    /// pointer, D-354).
    pub fn move_overlay(&mut self, id: WidgetId, anchor: Rect) {
        let before = self.tree.drawn_area(id);
        self.tree.move_overlay(id, anchor);
        self.tree.invalidate(before);
    }

    pub fn close_overlay(&mut self, id: WidgetId) {
        self.tree.pending_close.push(id);
    }

    /// Another widget without marking it dirty (it should invalidate what
    /// it changes itself).
    pub fn widget_mut_quiet<T: Widget>(&mut self, id: WidgetId) -> Option<&mut T> {
        self.tree.get_mut_quiet::<T>(id)
    }

    /// Mark a rect dirty on behalf of another widget.
    pub fn invalidate(&mut self, rect: Rect) {
        self.tree.invalidate(rect);
    }

    /// Another widget, for target/action style wiring (the widget currently
    /// handling the event is not reachable this way).
    pub fn widget_mut<T: Widget>(&mut self, id: WidgetId) -> Option<&mut T> {
        let w = self.tree.widget_mut(id)?;
        if w.as_any_mut().is::<T>() {
            // Mark the target dirty: it's about to change.
            let f = self.tree.frame(id);
            self.tree.invalidate(f);
            self.tree.widget_mut(id)?.as_any_mut().downcast_mut::<T>()
        } else {
            None
        }
    }

    /// Stop the event bubbling further up the responder chain.
    pub fn set_handled(&mut self) {
        self.handled = true;
    }

    /// The drag under way carries these files: once the mouse is over
    /// another app the system drags them on, and the widget gets
    /// [`Event::DragTaken`]. Forgotten when the button goes up.
    pub fn set_dragged_files(&mut self, files: Vec<std::path::PathBuf>) {
        self.tree.dragged_files = Some(files);
    }

    pub fn window(&self) -> Option<&winit::window::Window> {
        self.tree.window.as_deref()
    }

    /// Ask for a folder with the system's panel, a sheet on this widget's
    /// window (D-782). `done` runs with this widget once it's answered, at
    /// the start of the next frame (the window is redrawn for it): `None`
    /// when cancelled, or when there's no window to show it on (tests,
    /// headless snapshots).
    pub fn choose_folder<W: Widget>(
        &mut self,
        prompt: &str,
        done: impl FnOnce(&mut W, &mut EventCx, Option<std::path::PathBuf>) + 'static,
    ) {
        let (id, answers, window) = (self.id, self.tree.answers.clone(), self.tree.window.clone());
        let redraw = window.clone();
        let deliver = move |path: Option<std::path::PathBuf>| {
            let answer: tree::Answer = Box::new(move |w: &mut dyn Widget, cx: &mut EventCx| {
                if let Some(w) = w.as_any_mut().downcast_mut::<W>() {
                    done(w, cx, path);
                }
            });
            answers.borrow_mut().push((id, answer));
            if let Some(w) = &redraw {
                w.request_redraw();
            }
        };
        match &window {
            Some(w) => crate::choose_folder(w, prompt, deliver),
            None => deliver(FOLDER_ANSWER.with_borrow_mut(Option::take)),
        }
    }
}

thread_local! {
    static FOLDER_ANSWER: std::cell::RefCell<Option<std::path::PathBuf>> =
        const { std::cell::RefCell::new(None) };
}

/// The answer the next [`EventCx::choose_folder`] without a window gets
/// (tests and verifiers stand in for the panel; else `None`).
/// Whether two rects (logical px) are the same, to half a pixel: a
/// dropdown's anchor and the button it hangs from (D-1132).
pub fn same_rect(a: Rect, b: Rect) -> bool {
    (a.x - b.x).abs() < 0.5
        && (a.y - b.y).abs() < 0.5
        && (a.w - b.w).abs() < 0.5
        && (a.h - b.h).abs() < 0.5
}

pub fn answer_next_folder_choice(path: Option<std::path::PathBuf>) {
    FOLDER_ANSWER.with_borrow_mut(|a| *a = path);
}

/// Drawing context: `drawRect`'s graphics context.
pub struct DrawCx<'a> {
    pub scene: &'a mut Scene,
    pub text: &'a mut TextSystem,
    pub scale: f32,
    pub(crate) bounds: Rect,
    pub(crate) focused: bool,
    pub(crate) hovered: bool,
    pub(crate) window_focused: bool,
    pub(crate) id: WidgetId,
    pub(crate) timers: &'a mut Vec<(Instant, WidgetId)>,
    pub(crate) rect_timers: &'a mut Vec<(Instant, Rect)>,
    pub(crate) carets: &'a mut Vec<caret::Caret>,
    pub(crate) child_frames: Vec<Rect>,
    /// Asked to be measured again (`set_needs_measure`).
    pub(crate) remeasure: bool,
}

impl DrawCx<'_> {
    pub fn bounds(&self) -> Rect {
        self.bounds
    }

    /// Its size changed as it drew (an animation a widget steps in `draw`,
    /// e.g. a tab revealing its close button, D-437): measured again at
    /// the next layout, which the next frame runs. Ask for that frame too
    /// (`set_needs_display_in_at`).
    pub fn set_needs_measure(&mut self) {
        self.remeasure = true;
    }

    /// This widget is the first responder.
    pub fn is_focused(&self) -> bool {
        self.focused
    }

    pub fn is_hovered(&self) -> bool {
        self.hovered
    }

    pub fn is_window_focused(&self) -> bool {
        self.window_focused
    }

    /// The children's frames (window px), e.g. for a scroll view's
    /// document size.
    pub fn child_frames(&self) -> &[Rect] {
        &self.child_frames
    }

    /// Redraw this widget at `at` (e.g. the next caret blink phase).
    pub fn set_needs_display_at(&mut self, at: Instant) {
        if !self.timers.contains(&(at, self.id)) {
            self.timers.push((at, self.id));
        }
    }

    /// Draw a caret: a bar of `color` at `rect` (logical px, put on whole
    /// device pixels), blinking if `blink` says so. Its phases repaint only
    /// it, and once the window is at rest the compositor shows it instead
    /// (ADR 0030), so call this whenever it's drawn, in either phase.
    /// Draw a frame around it before it, not after: what's drawn over a
    /// caret keeps it from the compositor.
    ///
    /// It's above the text drawn so far, as the compositor's is, so draw it
    /// after all the text beside it: quads drawn later cover that text.
    pub fn caret(&mut self, rect: Rect, color: Color, blink: Option<Blink>) {
        let bar = caret::snap(rect, self.scale);
        self.scene.above_text();
        let Some(blink) = blink else {
            self.scene.quad(Quad::fill(bar, color));
            return;
        };
        let now = Instant::now();
        let on = blink.on(now);
        if on {
            self.scene.quad(Quad::fill(bar, color));
        }
        let shown = self.scene.current_clip().intersect(&bar);
        // A popup drawn in a window of its own has an origin.
        let here = self.scene.origin() == (0.0, 0.0);
        self.carets.retain(|c| c.rect != bar);
        self.carets.push(caret::Caret {
            rect: bar,
            shown,
            color,
            blink,
            next: blink.next(now),
            on,
            mark: self.scene.mark().filter(|_| here),
            fresh: true,
        });
    }

    /// Redraw just `rect` (logical px) at `at`.
    pub fn set_needs_display_in_at(&mut self, rect: Rect, at: Instant) {
        if !self.rect_timers.contains(&(at, rect)) {
            self.rect_timers.push((at, rect));
        }
    }
}

/// Context for intrinsic-size measurement.
pub struct MeasureCx<'a> {
    pub text: &'a mut TextSystem,
    pub scale: f32,
}

/// Accessibility node construction.
pub struct AccessCx<'a> {
    pub node: &'a mut accesskit::Node,
    pub scale: f32,
    /// The widget's frame (logical px).
    pub bounds: Rect,
    pub(crate) id: WidgetId,
    pub(crate) virtual_children: Vec<(u32, accesskit::Node)>,
    pub(crate) focus_virtual: Option<u32>,
}

impl AccessCx<'_> {
    /// Physical-px accesskit rect for a logical rect.
    pub fn rect(&self, r: Rect) -> accesskit::Rect {
        accesskit::Rect {
            x0: (r.x * self.scale) as f64,
            y0: (r.y * self.scale) as f64,
            x1: ((r.x + r.w) * self.scale) as f64,
            y1: ((r.y + r.h) * self.scale) as f64,
        }
    }

    /// Expose a child that isn't a widget (a list row, a tree item).
    /// `local` must be stable for the same logical item.
    pub fn add_virtual_child(&mut self, local: u32, node: accesskit::Node) {
        self.virtual_children.push((local, node));
    }

    /// When this widget is focused, report this virtual child as focused.
    pub fn set_virtual_focus(&mut self, local: u32) {
        self.focus_virtual = Some(local);
    }

    pub fn virtual_node_id(&self, local: u32) -> accesskit::NodeId {
        self.id.virtual_node_id(local)
    }
}

/// An AppKit-style view. Only `draw` is required.
pub trait Widget: Any {
    /// Layout style (size, flex, padding…). Called when layout is needed.
    fn style(&self) -> taffy::Style {
        taffy::Style::default()
    }

    /// Intrinsic content size for leaf widgets (logical px). `width` is the
    /// available width, if known.
    fn measure(&mut self, cx: &mut MeasureCx, width: Option<f32>) -> (f32, f32) {
        let _ = (cx, width);
        (0.0, 0.0)
    }

    /// Draw within `cx.bounds()`. Called only when the widget intersects the
    /// region being redrawn; everything outside that region is clipped.
    fn draw(&mut self, cx: &mut DrawCx);

    /// Perform a command (ADR 0002); return true if handled. Actions travel
    /// the responder chain like key events: key-taking overlays, the first
    /// responder and its ancestors, then the window and its delegate.
    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        let _ = (cx, action);
        false
    }

    /// Would `perform` handle `action` right now? (For menus, toolbars and
    /// Find Action: `validateMenuItem:`.) Defaults to "no".
    fn validate(&self, action: &Action) -> bool {
        let _ = action;
        false
    }

    /// Return false to refuse losing focus (`resignFirstResponder` → NO),
    /// e.g. while a field holds invalid input.
    fn can_resign_focus(&self) -> bool {
        true
    }

    /// Handle an event; return true if handled (stops bubbling).
    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        let _ = (cx, event);
        false
    }

    /// Advance animations; called each frame after `cx.request_animation()`
    /// until it returns false.
    fn update(&mut self, cx: &mut EventCx, dt: f32) -> bool {
        let _ = (cx, dt);
        false
    }

    /// A tooltip for the mouse at `pos` (window px), shown after it rests
    /// there a moment (D-164).
    fn tooltip(&self, pos: (f32, f32)) -> Option<String> {
        let _ = pos;
        None
    }

    /// Its tooltip is a rail's (D-240): larger, beside the widget, the
    /// shortcut (after two spaces) muted.
    fn rail_tooltip(&self) -> bool {
        false
    }

    /// The item at `pos` (window px) in full, when it's clipped by the
    /// view's edge (D-230): the tree shows it over the item, past the
    /// edge, after the mouse rests there a second.
    fn expansion(&self, pos: (f32, f32)) -> Option<widgets::Expansion> {
        let _ = pos;
        None
    }

    /// The mouse cursor over it at `pos` (window px; `frame` is its own),
    /// asked of the widget under the mouse and then its ancestors until one
    /// answers; `None` all the way up is the arrow (D-1798054933). The
    /// I-beam (`Text`) over text that can be selected or typed in, the
    /// pointing hand (`Pointer`) over links and what looks like one, never
    /// over a button that looks like a button. The tree asks as the mouse
    /// moves and as things change under it, so a widget never sets the
    /// window's cursor itself. While a button's held, it's asked with where
    /// it was pressed.
    fn mouse_cursor(&self, frame: Rect, pos: (f32, f32)) -> Option<winit::window::CursorIcon> {
        let _ = (frame, pos);
        None
    }

    /// Whether the mouse can hit it: an overlay that's only a picture of
    /// what's under it (an expansion, D-230) lets the mouse through; in
    /// the tree, the mouse goes through it but can hit its children
    /// (`Panel::pass_through`, D-468).
    fn hit_testable(&self) -> bool {
        true
    }

    /// Can become first responder (keyboard focus, Tab loop).
    fn accepts_focus(&self) -> bool {
        false
    }

    /// A keystroke the menu bar took as an item's key equivalent, offered
    /// first to the focused widget (one recording a shortcut takes it: on
    /// macOS such keys never arrive as key events). Return true if taken.
    fn record_keystroke(&mut self, cx: &mut EventCx, keystroke: &Keystroke) -> bool {
        let _ = (cx, keystroke);
        false
    }

    /// A keystroke the keymap maps to `actions`, offered first while it's
    /// focused: true takes it as a key event instead (a terminal sending
    /// the IDE's shortcuts to its shell; S21).
    fn claims_keystroke(&self, keystroke: &Keystroke, actions: &[Action]) -> bool {
        let _ = (keystroke, actions);
        false
    }

    /// Whether files dragged over it go to it ([`Event::FilesOver`],
    /// [`Event::FilesDropped`]) rather than to the window's delegate.
    fn takes_files(&self) -> bool {
        false
    }

    /// Accepts text input while focused (enables IME).
    fn accepts_text_input(&self) -> bool {
        false
    }

    /// Where the IME candidate window should go (logical px).
    fn ime_cursor_rect(&self) -> Option<Rect> {
        None
    }

    /// A layer another process draws, shown here by the platform's
    /// compositor (D-347), given this widget's frame (window px) and the
    /// display's scale. `None` (the default): nothing.
    fn native_layer(&self, frame: Rect, scale: f32) -> Option<native::NativeLayer> {
        let _ = (frame, scale);
        None
    }

    /// Clip children (and this widget's drawing) to the frame grown by
    /// [`Widget::overdraw`]. Widgets that aren't culled with it (it's false)
    /// are always visited when painting, and their children cull
    /// themselves.
    fn clips_to_bounds(&self) -> bool {
        true
    }

    /// Extra px around the frame that still hit-tests to this widget, and
    /// takes priority over siblings (e.g. a 1 px split divider).
    fn hit_slop(&self) -> f32 {
        0.0
    }

    /// Whether this widget takes a point over its children (window px): a
    /// scroll view's scrollbars, drawn over its content (D-187).
    fn claims(&self, pos: (f32, f32)) -> bool {
        let _ = pos;
        false
    }

    /// How far this widget's children are scrolled (`NSClipView`
    /// bounds origin): children are placed at their layout position minus
    /// this offset. Only scroll containers return non-zero.
    fn content_offset(&self) -> (f32, f32) {
        (0.0, 0.0)
    }

    /// Layout placed this widget: its size, and its first child's (a
    /// scroll container's document), just before `content_offset` is read
    /// to place the children (D-260: a chat following its end as it
    /// grows).
    fn content_laid_out(&mut self, size: (f32, f32), content: (f32, f32)) {
        let _ = (size, content);
    }

    /// Draw *above* the children (e.g. a scroll view's overlay scrollbars).
    fn draw_over(&mut self, cx: &mut DrawCx) {
        let _ = cx;
    }

    /// Scroll so that `rect` (window px, a descendant's frame) is visible,
    /// like `scrollRectToVisible:`. Called on ancestors of a widget that
    /// gains focus. Return true if this widget scrolled.
    fn scroll_to_reveal(&mut self, cx: &mut EventCx, rect: Rect) -> bool {
        let _ = (cx, rect);
        false
    }

    /// The radius of the rounded corners this widget draws over its
    /// children (an island, D-108), or 0. A scroll blit that touches one
    /// of those corners repaints it, so blits never carry corners.
    fn island_radius(&self) -> f32 {
        0.0
    }

    /// It blurs what's under its frame (a backdrop, D-138), so the tree
    /// repaints the whole frame whenever anything under it changes, and
    /// keeps scroll blits from carrying its blurred pixels.
    fn backdrop(&self) -> bool {
        false
    }

    /// The part of its frame it blurs (D-224): all of it when
    /// [`Widget::backdrop`], else none. A widget that blurs a strip of
    /// itself (a tree's foot) returns that strip while it shows. While its
    /// own event or update runs it's borrowed out of the tree, so a blit
    /// it makes then can't see its strip: it must repaint the strip and
    /// the band the blit carries it into itself (D-225).
    fn backdrop_area(&self, frame: Rect) -> Option<Rect> {
        self.backdrop().then_some(frame)
    }

    /// A row or column that drops its lowest-weight children when they
    /// don't fit (`WidgetTree::set_drop_weight`, D-422). Its weighted
    /// children are shown whole (they don't shrink) or not at all; an
    /// unweighted one that can shrink gives up its room first (D-423).
    fn drops_by_weight(&self) -> bool {
        false
    }

    /// Px this widget draws *outside* its frame (a focus ring, a popup's
    /// shadow): it's clipped and culled to that area, and moving it
    /// repaints that area too.
    fn overdraw(&self) -> f32 {
        0.0
    }

    /// Whether the part of it at `anchor` (window px; `frame` is its own)
    /// is a button a dropdown hangs from (D-1132): a click there while
    /// the dropdown is open only closes it. For a widget drawing buttons
    /// itself (a status bar's segments, an icon bar's icons, a search
    /// field's history); a dropdown anchored to a widget's whole frame, or
    /// opened by it, needs none.
    fn is_dropdown_button(&self, frame: Rect, anchor: Rect) -> bool {
        let _ = (frame, anchor);
        false
    }

    /// An overlay this widget opened (from one of its events) closed, by
    /// any means: chosen from, Escape, a click elsewhere (D-274). It's
    /// repainted after.
    fn overlay_closed(&mut self, overlay: WidgetId) {
        let _ = overlay;
    }

    /// The theme changed (D-339): drop anything kept in its colours (text
    /// shaped in them, colours worked out from them). The tree repaints
    /// everything after. Colours kept as a `theme::Paint` follow by
    /// themselves; caches keyed by the colours they used do too.
    fn theme_changed(&mut self) {}

    /// Draw this widget and its children as one image, at an opacity and
    /// moved by an offset (D-266): rendered into a texture of its own and
    /// composited, so its parts fade together. `None` (the default): drawn
    /// straight into the frame, at no cost.
    fn composite(&self) -> Option<Composite> {
        None
    }

    /// The selected row or item, from its frame's top left (logical px),
    /// for a widget that moves a selection with the keys (a tree, a list;
    /// D-1141). After an action or key it handled moves it, the scroll
    /// views above it scroll to show it, as `reveal_rect` would. `None`:
    /// nothing selected, or no selection (the default).
    fn selection_rect(&self) -> Option<Rect> {
        None
    }

    /// Shown as an overlay, scale in from the corner it opens from as it
    /// fades in, and out again as it closes (menus, D-1139;
    /// `WidgetTree::animate_overlay` does it for any overlay).
    fn animates_as_overlay(&self) -> bool {
        false
    }

    /// Fill in this widget's accessibility node (role defaults to
    /// `GenericContainer`; bounds and children are filled in for you).
    fn accessibility(&mut self, cx: &mut AccessCx) {
        let _ = cx;
    }

    /// An assistive-technology action on this widget, or on one of its
    /// virtual children (`virtual_child = Some(local)`).
    fn accessibility_action(
        &mut self,
        cx: &mut EventCx,
        action: accesskit::Action,
        virtual_child: Option<u32>,
    ) -> bool {
        let _ = (cx, action, virtual_child);
        false
    }

    fn as_any_mut(&mut self) -> &mut dyn Any;

    /// Its type's name, for traces (`OXIDE_TRACE_STALLS` names a slow
    /// widget's `draw`).
    fn type_name(&self) -> &'static str {
        std::any::type_name::<Self>()
    }
}

/// Implements `as_any_mut` for a widget type.
#[macro_export]
macro_rules! impl_as_any {
    () => {
        fn as_any_mut(&mut self) -> &mut dyn ::std::any::Any {
            self
        }
    };
}
