//! Editor tabs in windows of their own (S23), IntelliJ's Open in New
//! Window (⇧F4), Move Tab to New Window and a tab dragged out of the IDE's
//! window.
//!
//! A window holds an editor group of its own (tabs, splits' commands, the
//! lot), one of `Workbench::other_groups`, so everything that walks the
//! groups (saving, the language servers, Find, closing) sees its files.
//! As a floating tool window (D-917), it's an overlay in the main window's
//! tree in a window of its own (`OverlayWindow::Detached`): its widgets
//! keep their ids. A header over the group shows the file and moves the
//! window; its × closes the window's tabs (saving them first) and the
//! window with them. The frame's edges resize it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use oxide_editor::EditorView;
use oxide_render::{Quad, Rect};
use oxide_ui::kit::taffy::{Dimension, Style};
use oxide_ui::kit::{AccessCx, DrawCx, Event, EventCx, WidgetId, WidgetTree};
use oxide_ui::theme;

use crate::{Workbench, tool_modes};

/// ⇧F4: the current file in a window of its own, as another view of it.
pub const OPEN_IN_NEW_WINDOW: oxide_ui::kit::Action =
    oxide_ui::kit::Action::new("editor.openInNewWindow");
/// Its tab moved into a window of its own.
pub const MOVE_TO_NEW_WINDOW: oxide_ui::kit::Action =
    oxide_ui::kit::Action::new("editor.moveTabToNewWindow");

/// The header's height.
const HEADER_H: f32 = 28.0;
/// A new window's size.
const NEW_SIZE: (f32, f32) = (720.0, 520.0);

/// What the header was asked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum HeaderEvent {
    /// Dragged to (window points); `true` when let go.
    Drag((f32, f32), bool),
    Close,
}

/// An editor window.
pub(crate) struct EditorWindow {
    pub overlay: WidgetId,
    /// Its group's island.
    pub container: WidgetId,
    header: WidgetId,
    pub rect: Rc<Cell<Rect>>,
    changed: Rc<Cell<bool>>,
    events: Rc<RefCell<Vec<HeaderEvent>>>,
    /// Where the header was grabbed, from the window's corner.
    grab: Option<(f32, f32)>,
}

impl EditorWindow {
    /// The header's events, to push to (tests).
    #[cfg(test)]
    pub fn events_for_tests(&self) -> Rc<RefCell<Vec<HeaderEvent>>> {
        self.events.clone()
    }
}

/// The header over a window's group: the file's name, × at the right;
/// dragged, it moves the window.
struct WindowHeader {
    title: String,
    events: Rc<RefCell<Vec<HeaderEvent>>>,
    dragging: bool,
    close_hover: bool,
}

impl WindowHeader {
    fn close_rect(b: Rect) -> Rect {
        Rect::new(b.x + b.w - 26.0, b.y + (b.h - 20.0) / 2.0, 20.0, 20.0)
    }
}

fn inside(r: Rect, p: (f32, f32)) -> bool {
    p.0 >= r.x && p.0 < r.x + r.w && p.1 >= r.y && p.1 < r.y + r.h
}

impl oxide_ui::kit::Widget for WindowHeader {
    fn style(&self) -> Style {
        Style {
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::auto(),
                height: Dimension::length(HEADER_H),
            },
            flex_shrink: 0.0,
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let style = oxide_render::TextStyle {
            weight: 600.0,
            ..oxide_ui::kit::widgets::ui_style(12.0)
        };
        let l = cx
            .text
            .shape_line(&self.title, &[], theme::UI_TEXT.get(), &style, s);
        let x = ((b.x + (b.w - l.width / s) / 2.0).max(b.x + 10.0) * s).round() / s;
        let y = ((b.y + (b.h - l.height / s) / 2.0) * s).round() / s;
        cx.scene
            .push_clip(Rect::new(b.x, b.y, (b.w - 32.0).max(0.0), b.h));
        cx.text.paint_line(cx.scene, &l, (x, y));
        cx.scene.pop_clip();
        let c = Self::close_rect(b);
        if self.close_hover {
            cx.scene
                .quad(Quad::fill(c, theme::HOVER.get()).rounded(4.0));
        }
        let icon = if self.close_hover {
            oxide_ui::icons::close_small_hovered()
        } else {
            oxide_ui::icons::close_small()
        };
        let at = (((c.x + 2.0) * s).round() / s, ((c.y + 2.0) * s).round() / s);
        cx.text.paint_icon(cx.scene, icon, at, 16.0, 1.0);
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        let b = cx.bounds();
        match event {
            Event::MouseMoved { pos } => {
                let over = inside(Self::close_rect(b), *pos);
                if over != self.close_hover {
                    self.close_hover = over;
                    cx.set_needs_display_in(Self::close_rect(b));
                }
                true
            }
            Event::MouseExited => {
                if self.close_hover {
                    self.close_hover = false;
                    cx.set_needs_display_in(Self::close_rect(b));
                }
                true
            }
            Event::MouseDown { pos, .. } => {
                if inside(Self::close_rect(b), *pos) {
                    self.events.borrow_mut().push(HeaderEvent::Close);
                    cx.set_needs_display();
                } else {
                    self.dragging = true;
                }
                true
            }
            Event::MouseDragged { pos } if self.dragging => {
                self.events
                    .borrow_mut()
                    .push(HeaderEvent::Drag(*pos, false));
                cx.set_needs_display();
                true
            }
            Event::MouseUp { pos, .. } if self.dragging => {
                self.dragging = false;
                self.events.borrow_mut().push(HeaderEvent::Drag(*pos, true));
                cx.set_needs_display();
                true
            }
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::TitleBar);
        cx.node.set_label(self.title.as_str());
    }

    oxide_ui::impl_as_any!();
}

impl Workbench {
    /// The current group's file in a new window (⇧F4), as another view of
    /// it; with `move_tab`, its tab leaves the group it was in. The new
    /// window's group is current. `at`: where its top left goes (a tab
    /// dragged out), else near the middle of the IDE's window.
    pub(crate) fn open_in_new_window(
        &mut self,
        tree: &mut WidgetTree,
        move_tab: bool,
        at: Option<(f32, f32)>,
    ) -> bool {
        let Some(i) = self
            .editors
            .selected
            .filter(|&i| i < self.editors.docs.len())
        else {
            return false;
        };
        let (path, editor) = {
            let d = &self.editors.docs[i];
            (d.path.clone(), d.editor)
        };
        let h = (self.highlighter_for)(&path);
        let view = tree.get_mut_quiet::<EditorView>(editor).map(|e| {
            let mut v = e.share(h);
            v.scroll_y = e.scroll_y;
            v
        });
        // The window: a frame with a header over a new group, near the
        // middle of the IDE's window (or where a tab was let go).
        let main = tree
            .root()
            .map_or(Rect::new(0.0, 0.0, 1200.0, 800.0), |r| tree.frame(r));
        let (x, y) = at.unwrap_or((
            main.x + ((main.w - NEW_SIZE.0) / 2.0).max(0.0) + 40.0,
            main.y + ((main.h - NEW_SIZE.1) / 2.0).max(0.0) + 30.0,
        ));
        let rect = Rect::new(x.round(), y.round(), NEW_SIZE.0, NEW_SIZE.1);
        self.new_window_group(tree, rect);
        // The group it came from: the last of the others now.
        let from = self.other_groups.len() - 1;
        let mut shared = None;
        match view {
            Some(view) => shared = Some(self.editors.add_view(tree, &path, view)),
            None => {
                let icon = self.other_groups[from].docs[i].icon.clone();
                if let Some(doc) = self.other_groups[from].take(tree, i) {
                    let j = self.editors.put(tree, doc);
                    self.editors.docs[j].icon = icon;
                    self.editors.refresh_tabs(tree);
                }
            }
        }
        if let Some(j) = shared {
            self.set_up_editor(tree, j, &path);
        }
        // Moved: out of the group it was in (the last of the others now).
        if move_tab
            && let Some(old) = self.other_groups.last_mut()
            && let Some(j) = old.docs.iter().position(|d| d.editor == editor)
        {
            old.close(tree, j);
            self.drop_empty_split_group(tree);
        }
        if let Some(d) = self.editors.active() {
            tree.set_focus(Some(d.editor));
        }
        tree.set_needs_layout();
        true
    }

    /// A new editor window at `rect` with an empty group, current; the
    /// group that was current joins the others (last).
    pub(crate) fn new_window_group(&mut self, tree: &mut WidgetTree, rect: Rect) {
        let mut group = self.make_group(tree);
        let cell = Rc::new(Cell::new(rect));
        let changed: Rc<Cell<bool>> = Rc::default();
        let overlay = tree.show_overlay(
            tool_modes::FloatFrame::new(cell.clone(), changed.clone(), "Editor".into()),
            Rect::new(rect.x, rect.y, 0.0, 0.0),
            oxide_ui::kit::OverlayOptions {
                placement: oxide_ui::kit::Placement::At,
                gap: 0.0,
                takes_keys_first: false,
                dismiss_on_outside_click: false,
                window: oxide_ui::kit::OverlayWindow::Detached,
            },
        );
        let events: Rc<RefCell<Vec<HeaderEvent>>> = Rc::default();
        let header = tree.add_child(
            overlay,
            WindowHeader {
                title: String::new(),
                events: events.clone(),
                dragging: false,
                close_hover: false,
            },
        );
        tree.append(overlay, group.container);
        self.editor_windows.push(EditorWindow {
            overlay,
            container: group.container,
            header,
            rect: cell,
            changed,
            events,
            grab: None,
        });
        std::mem::swap(&mut self.editors, &mut group);
        self.other_groups.push(group);
        tree.set_needs_layout();
    }

    /// The group left empty by a tab moved away, if it's one of several
    /// splits or another window's (never the IDE window's last docked
    /// group): it goes.
    fn drop_empty_split_group(&mut self, tree: &mut WidgetTree) {
        let Some(k) = self.other_groups.len().checked_sub(1) else {
            return;
        };
        let container = self.other_groups[k].container;
        if self.other_groups[k].docs.is_empty() && self.group_can_go(tree, container) {
            let g = self.other_groups.remove(k);
            self.drop_group(tree, g);
        }
    }

    /// Whether `container` is a window's group.
    pub(crate) fn is_window_group(&self, container: WidgetId) -> bool {
        self.editor_windows.iter().any(|w| w.container == container)
    }

    /// A window's group taken away (its last tab closed, or the window
    /// closed): the window goes. Whether `container` was a window's.
    pub(crate) fn close_editor_window(
        &mut self,
        tree: &mut WidgetTree,
        container: WidgetId,
    ) -> bool {
        let Some(k) = self
            .editor_windows
            .iter()
            .position(|w| w.container == container)
        else {
            return false;
        };
        let w = self.editor_windows.remove(k);
        tree.close_overlay(w.overlay);
        tree.set_needs_layout();
        true
    }

    /// Each frame with editor windows: their headers' drags and ×, a
    /// resized one moved to its frame, and each header's title the file
    /// its group shows.
    pub(crate) fn sync_editor_windows(&mut self, tree: &mut WidgetTree) {
        let mut k = 0;
        while k < self.editor_windows.len() {
            let events: Vec<HeaderEvent> = self.editor_windows[k]
                .events
                .borrow_mut()
                .drain(..)
                .collect();
            let mut closed = false;
            for e in events {
                match e {
                    HeaderEvent::Drag(pos, drop) => {
                        let w = &mut self.editor_windows[k];
                        let mut r = w.rect.get();
                        let grab = *w.grab.get_or_insert((pos.0 - r.x, pos.1 - r.y));
                        r.x = (pos.0 - grab.0).round();
                        r.y = (pos.1 - grab.1).round();
                        w.rect.set(r);
                        tree.move_overlay(w.overlay, Rect::new(r.x, r.y, 0.0, 0.0));
                        if drop {
                            w.grab = None;
                        }
                    }
                    HeaderEvent::Close => {
                        let container = self.editor_windows[k].container;
                        self.close_group_of(tree, container);
                        closed = true;
                        break;
                    }
                }
            }
            if closed {
                continue;
            }
            let w = &self.editor_windows[k];
            if w.changed.take() {
                let r = w.rect.get();
                let _ = tree.get_mut::<tool_modes::FloatFrame>(w.overlay);
                tree.move_overlay(w.overlay, Rect::new(r.x, r.y, 0.0, 0.0));
            }
            // The title: the group's file.
            let group = std::iter::once(&self.editors)
                .chain(&self.other_groups)
                .find(|g| g.container == w.container);
            let title = group
                .and_then(|g| g.active())
                .and_then(|d| d.path.file_name())
                .map(|n| n.to_string_lossy().to_string());
            if let Some(t) = title
                && let Some(h) = tree.get_mut_quiet::<WindowHeader>(w.header)
                && h.title != t
            {
                h.title = t;
                let f = tree.frame(w.header);
                tree.invalidate(f);
            }
            k += 1;
        }
    }

    /// Close every tab of the group whose island is `container` (saving
    /// first, as closing a tab does) and the group with them.
    pub(crate) fn close_group_of(&mut self, tree: &mut WidgetTree, container: WidgetId) {
        if self.editors.container != container {
            match self
                .other_groups
                .iter()
                .position(|g| g.container == container)
            {
                Some(g) => self.switch_group(g),
                None => return,
            }
        }
        self.unsplit(tree);
    }
}
