//! The Terminal tool window (⌥F12, D-129), as IntelliJ's: a session per
//! tab ("Local", "Local (2)", …), each the user's login shell in the
//! project root. Opening the tool window with no session starts one; +
//! (or ⌘T in the terminal) adds a tab; ⌘W in the terminal or a tab's ×
//! closes one; a shell that exits closes its tab. When the last one
//! closes, the tool window hides, and showing it again starts a new one.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use oxide_render::{Quad, Rect};
use oxide_terminal::{Session, TerminalView};
use oxide_ui::Waker;
use oxide_ui::kit::taffy::{Dimension, FlexDirection, LengthPercentageAuto, Style};
use oxide_ui::kit::widgets::{Panel, TabBar, TabItem, ui_style};
use oxide_ui::kit::{AccessCx, Action, DrawCx, Event, EventCx, Widget, WidgetId, WidgetTree};
use oxide_ui::theme;

use crate::editors::TabRequest;
use crate::{Anchor, ToolWindow};

/// ⌘T in the terminal: a new session (IntelliJ's Terminal "New Session").
pub const NEW_SESSION: Action = Action::new("terminal.newSession");

/// The + after the tabs.
struct PlusButton {
    clicked: Rc<Cell<bool>>,
}

impl Widget for PlusButton {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::length(24.0),
                height: Dimension::length(24.0),
            },
            margin: oxide_ui::kit::taffy::Rect {
                left: LengthPercentageAuto::length(2.0),
                right: LengthPercentageAuto::length(0.0),
                top: LengthPercentageAuto::auto(),
                bottom: LengthPercentageAuto::auto(),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        if cx.is_hovered() {
            let r = Rect::new(b.x + 2.0, b.y + 2.0, b.w - 4.0, b.h - 4.0);
            cx.scene
                .quad(Quad::fill(r, oxide_ui::theme::FILL.get()).rounded(5.0));
        }
        let line = cx
            .text
            .shape_line("+", &[], theme::UI_TEXT_SECONDARY.get(), &ui_style(16.0), s);
        let x = b.x + (b.w - line.width / s) / 2.0;
        let y = b.y + (b.h - line.height / s) / 2.0;
        cx.text
            .paint_line(cx.scene, &line, ((x * s).round() / s, (y * s).round() / s));
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseEntered | Event::MouseExited => {
                cx.set_needs_display();
                true
            }
            Event::MouseDown { .. } => {
                self.clicked.set(true);
                cx.set_needs_display();
                true
            }
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Button);
        cx.node.set_label("New Terminal Session");
    }

    oxide_ui::impl_as_any!();
}

/// What `sync` asks of the workbench.
#[derive(Default)]
pub struct Outcome {
    /// Hide the tool window (its last session closed).
    pub hide: bool,
    /// Something to say (a shell that couldn't start).
    pub notice: Option<String>,
}

#[derive(Default)]
pub struct Terminal {
    /// The tab bar and the deck of sessions, once built.
    ids: Rc<Cell<Option<(WidgetId, WidgetId)>>>,
    requests: Rc<RefCell<Vec<TabRequest>>>,
    plus: Rc<Cell<bool>>,
    /// Each tab: its view and its number (for "Local (n)").
    sessions: Vec<(WidgetId, usize)>,
    /// Which tabs show a spinner (a command running in them, D-131).
    shown_busy: Vec<bool>,
    /// When the shells were last asked whether they run a command.
    busy_checked: Option<std::time::Instant>,
    selected: Option<usize>,
    /// The tool window was shown last time (to start a session on showing).
    was_shown: bool,
    /// Asked for (⌘T, a click on +).
    new_requested: bool,
    /// The next new session's folder (Open in Terminal, D-244).
    new_in: Option<std::path::PathBuf>,
    /// Opens files (the terminal's file links), once the tool window's
    /// content is built.
    handle: Rc<RefCell<Option<crate::WorkbenchHandle>>>,
}

impl Terminal {
    /// The Terminal tool window (bottom, ⌥F12).
    pub fn tool_window(&self) -> ToolWindow {
        let (ids, requests, plus) = (self.ids.clone(), self.requests.clone(), self.plus.clone());
        let bar_cell: Rc<Cell<Option<WidgetId>>> = Rc::default();
        let handle = self.handle.clone();
        let bar_for_content = bar_cell.clone();
        ToolWindow {
            controls: crate::Controls::default(),
            id: "terminal".into(),
            title: "Terminal".into(),
            anchor: Anchor::Bottom,
            icon: Some(oxide_ui::icons::tool_window_terminal().clone()),
            stripe_label: ">_".into(),
            keys: Some("alt+f12".into()),
            open: false,
            // The session tabs and + sit in the header, after the title,
            // as in IntelliJ (D-130).
            title_widget: None,
            title_accessory: Some(Box::new(move |tree: &mut WidgetTree, _| {
                let row = tree.add(Panel::new(Style {
                    flex_direction: FlexDirection::Row,
                    align_items: oxide_ui::kit::taffy::AlignItems::CENTER,
                    flex_grow: 1.0,
                    min_size: oxide_ui::kit::taffy::Size {
                        width: LengthPercentageAuto::length(0.0),
                        height: LengthPercentageAuto::auto(),
                    },
                    size: oxide_ui::kit::taffy::Size {
                        width: Dimension::auto(),
                        height: Dimension::percent(1.0),
                    },
                    ..Default::default()
                }));
                let (sel, close, moved) = (requests.clone(), requests.clone(), requests.clone());
                let bar = tree.add_child(
                    row,
                    TabBar::new()
                        .inline()
                        .small()
                        .on_select(move |_, i| sel.borrow_mut().push(TabRequest::Select(i)))
                        .on_close(move |_, i| close.borrow_mut().push(TabRequest::Close(i)))
                        .on_reorder(move |_, a, b| {
                            moved.borrow_mut().push(TabRequest::Reorder(a, b))
                        }),
                );
                tree.add_child(
                    row,
                    PlusButton {
                        clicked: plus.clone(),
                    },
                );
                bar_cell.set(Some(bar));
                row
            })),
            content: Box::new(move |tree: &mut WidgetTree, wb| {
                *handle.borrow_mut() = Some(wb.clone());
                // A hairline under the title, as the Run window's (D-186).
                let column = tree.add(Panel::new(Style {
                    flex_direction: FlexDirection::Column,
                    flex_grow: 1.0,
                    min_size: oxide_ui::kit::taffy::Size {
                        width: LengthPercentageAuto::length(0.0),
                        height: LengthPercentageAuto::length(0.0),
                    },
                    size: oxide_ui::kit::taffy::Size {
                        width: oxide_ui::kit::taffy::Dimension::percent(1.0),
                        height: oxide_ui::kit::taffy::Dimension::auto(),
                    },
                    ..Default::default()
                }));
                tree.add_child(
                    column,
                    Panel::new(Style {
                        flex_shrink: 0.0,
                        size: oxide_ui::kit::taffy::Size {
                            width: oxide_ui::kit::taffy::Dimension::percent(1.0),
                            height: oxide_ui::kit::taffy::Dimension::length(1.0),
                        },
                        ..Default::default()
                    })
                    .background(oxide_ui::theme::SHELL),
                );
                let deck = tree.add_child(
                    column,
                    Panel::new(Style {
                        flex_direction: FlexDirection::Column,
                        flex_grow: 1.0,
                        min_size: oxide_ui::kit::taffy::Size {
                            width: LengthPercentageAuto::length(0.0),
                            height: LengthPercentageAuto::length(0.0),
                        },
                        ..Default::default()
                    }),
                );
                if let Some(bar) = bar_for_content.get() {
                    ids.set(Some((bar, deck)));
                }
                column
            }),
        }
    }

    /// Is `id` in a session (the focus is in the terminal)?
    pub fn contains(&self, tree: &WidgetTree, id: WidgetId) -> bool {
        self.ids
            .get()
            .is_some_and(|(_, deck)| tree.is_descendant_or_self(id, deck))
    }

    /// A new session in `dir` on the next `sync` (Open in Terminal,
    /// D-244).
    pub fn request_new_in(&mut self, dir: std::path::PathBuf) {
        self.new_requested = true;
        self.new_in = Some(dir);
    }

    /// ⌘T: a new session on the next `sync`.
    pub fn request_new(&mut self) {
        self.new_requested = true;
    }

    /// ⌘W in the terminal: close the shown session.
    pub fn close_current(&mut self) {
        if let Some(i) = self.selected {
            self.requests.borrow_mut().push(TabRequest::Close(i));
        }
    }

    /// Each frame and wake: start a session when the tool window opens
    /// empty, handle tab clicks, take the shells' output (repainting only
    /// the rows that changed), and close the tabs of shells that exited.
    pub fn sync(
        &mut self,
        tree: &mut WidgetTree,
        shown: bool,
        cwd: &std::path::Path,
        waker: Option<&Waker>,
    ) -> Outcome {
        let mut out = Outcome::default();
        let Some((bar, deck)) = self.ids.get() else {
            return out;
        };
        let opened = shown && !self.was_shown;
        self.was_shown = shown;
        if self.plus.take() {
            self.new_requested = true;
        }
        if let Some(w) = waker
            && (std::mem::take(&mut self.new_requested) || (opened && self.sessions.is_empty()))
        {
            let w = w.clone();
            let dir = self.new_in.take();
            match Session::spawn(dir.as_deref().unwrap_or(cwd), Arc::new(move || w.wake())) {
                Ok(s) => {
                    // File links open in the editor (1-based positions).
                    let h = self.handle.borrow().clone();
                    let view = TerminalView::new(s).on_open_file(move |path, at| {
                        if let Some(h) = &h {
                            match at {
                                Some((l, c)) => {
                                    h.open_at(path, (l.saturating_sub(1), c.saturating_sub(1)))
                                }
                                None => h.open(path),
                            }
                        }
                    });
                    let view = tree.add_child(deck, view);
                    let n = (1..)
                        .find(|n| self.sessions.iter().all(|(_, m)| m != n))
                        .unwrap_or(1);
                    self.sessions.push((view, n));
                    self.select(tree, bar, self.sessions.len() - 1);
                    self.refresh(tree, bar);
                }
                Err(e) => out.notice = Some(format!("Can't start a terminal: {e}")),
            }
        }
        let requests: Vec<TabRequest> = self.requests.borrow_mut().drain(..).collect();
        let mut closing: Vec<usize> = Vec::new();
        for r in requests {
            match r {
                TabRequest::Select(i) => self.select(tree, bar, i),
                TabRequest::Close(i) => closing.push(i),
                TabRequest::Reorder(from, to) => {
                    self.selected =
                        crate::editors::move_tab(&mut self.sessions, self.selected, from, to);
                    self.refresh(tree, bar);
                }
                TabRequest::Menu(..) | TabRequest::CloseAll | TabRequest::Drag(_) => {}
            }
        }
        // Output, and shells that exited.
        let mut output = opened;
        for (i, (view, _)) in self.sessions.iter().enumerate() {
            if let Some(v) = tree.get_mut_quiet::<TerminalView>(*view) {
                let rects = v.poll();
                output |= !rects.is_empty() || v.session.exited;
                if v.session.exited {
                    closing.push(i);
                }
                for r in rects {
                    tree.invalidate(r);
                }
            }
        }
        // A command started or finished: spinners on or off. Checked when
        // a shell says something, and at most every 250 ms otherwise (a
        // command that prints nothing as it starts), not on every frame:
        // it asks the system about each shell's processes (D-367).
        let now = std::time::Instant::now();
        let due = self
            .busy_checked
            .is_none_or(|t| now.duration_since(t) >= std::time::Duration::from_millis(250));
        if (output || due || self.sessions.len() != self.shown_busy.len())
            && !self.sessions.is_empty()
        {
            self.busy_checked = Some(now);
            if self.busy(tree) != self.shown_busy {
                self.refresh(tree, bar);
            }
        }
        closing.sort_unstable();
        closing.dedup();
        for i in closing.into_iter().rev() {
            if i >= self.sessions.len() {
                continue;
            }
            let (view, _) = self.sessions.remove(i);
            tree.remove(view);
            let next = match self.selected {
                Some(s) if s > i => Some(s - 1),
                Some(s) if s == i => {
                    (!self.sessions.is_empty()).then(|| i.min(self.sessions.len() - 1))
                }
                s => s,
            };
            self.selected = None;
            self.refresh(tree, bar);
            match next {
                Some(n) => self.select(tree, bar, n),
                None => out.hide = true,
            }
        }
        out
    }

    fn select(&mut self, tree: &mut WidgetTree, bar: WidgetId, i: usize) {
        if i >= self.sessions.len() {
            return;
        }
        for (j, (v, _)) in self.sessions.iter().enumerate() {
            tree.set_hidden(*v, j != i);
        }
        self.selected = Some(i);
        if let Some(b) = tree.get_mut_quiet::<TabBar>(bar) {
            for r in b.set_selected(Some(i)) {
                tree.invalidate(r);
            }
        }
        tree.set_focus(Some(self.sessions[i].0));
    }

    /// Which sessions run a command (their tabs' spinners).
    fn busy(&self, tree: &mut WidgetTree) -> Vec<bool> {
        self.sessions
            .iter()
            .map(|(v, _)| {
                tree.get_mut_quiet::<TerminalView>(*v)
                    .is_some_and(|t| t.session.busy())
            })
            .collect()
    }

    fn refresh(&mut self, tree: &mut WidgetTree, bar: WidgetId) {
        let busy = self.busy(tree);
        let items: Vec<TabItem> = self
            .sessions
            .iter()
            .zip(&busy)
            .map(|((_, n), working)| TabItem {
                title: if *n == 1 {
                    "Local".into()
                } else {
                    format!("Local ({n})")
                },
                working: *working,
                ..Default::default()
            })
            .collect();
        self.shown_busy = busy;
        // Through `get_mut`: it's re-measured (as wide as its tabs).
        if let Some(b) = tree.get_mut::<TabBar>(bar) {
            b.set_tabs(items, self.selected);
        }
        tree.set_needs_layout();
    }
}
