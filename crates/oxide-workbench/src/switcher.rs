//! The Switcher (S23), IntelliJ's ⌃⇥: held open while ⌃ is down, the
//! tool windows in one column and the open and recent files in the other,
//! most recent first. ⌃⇥ moves down the files (⌃⇧⇥ up), the arrows move
//! anywhere, and letting go of ⌃ (or Enter, or a click) opens what's
//! selected; Backspace closes the selected file's tab; Escape cancels.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use oxide_render::{Icon, Quad, Rect};
use oxide_ui::kit::taffy::{Dimension, Size, Style};
use oxide_ui::kit::{AccessCx, Action, DrawCx, Event, EventCx, Widget, WidgetTree, actions};
use oxide_ui::theme;

use crate::Workbench;

/// ⌃⇥ and ⌃⇧⇥.
pub const SWITCHER: Action = Action::new("ide.switcher");
pub const SWITCHER_BACK: Action = Action::new("ide.switcherBackward");

const ROW: f32 = 26.0;
const COL_W: f32 = 260.0;
const HEAD: f32 = 34.0;
const PAD: f32 = 8.0;

/// A row: a tool window (its toggle action) or a file.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Tool(Action),
    File(PathBuf),
}

/// What the Switcher was asked.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Open(Item),
    Close(PathBuf),
    Cancel,
}

pub struct Row {
    pub item: Item,
    pub title: String,
    pub detail: String,
    pub icon: Option<Icon>,
}

pub(crate) struct SwitcherView {
    tools: Vec<Row>,
    files: Vec<Row>,
    /// (column: 0 tools, 1 files; row).
    selected: (usize, usize),
    out: Rc<RefCell<Vec<Outcome>>>,
}

impl SwitcherView {
    fn rows(&self, col: usize) -> &[Row] {
        if col == 0 { &self.tools } else { &self.files }
    }

    fn height(&self) -> f32 {
        HEAD + self.tools.len().max(self.files.len()).max(1) as f32 * ROW + PAD
    }

    fn row_rect(&self, b: Rect, col: usize, row: usize) -> Rect {
        Rect::new(
            b.x + PAD + col as f32 * COL_W,
            b.y + HEAD + row as f32 * ROW,
            COL_W - PAD,
            ROW,
        )
    }

    /// Down (or up) the files, wrapping: ⌃⇥ and ⌃⇧⇥.
    pub fn step(&mut self, forward: bool) {
        let col = if self.files.is_empty() { 0 } else { 1 };
        let n = self.rows(col).len().max(1);
        let row = if self.selected.0 == col {
            self.selected.1
        } else {
            0
        };
        self.selected = (
            col,
            if forward {
                (row + 1) % n
            } else {
                (row + n - 1) % n
            },
        );
    }

    pub fn chosen(&self) -> Option<Item> {
        self.rows(self.selected.0)
            .get(self.selected.1)
            .map(|r| r.item.clone())
    }

    /// The files after the one at `row` went (closed from here).
    pub fn remove_file(&mut self, path: &std::path::Path) {
        self.files
            .retain(|r| r.item != Item::File(path.to_path_buf()));
        if self.selected.0 == 1 {
            self.selected.1 = self.selected.1.min(self.files.len().saturating_sub(1));
        }
    }
}

impl Widget for SwitcherView {
    fn style(&self) -> Style {
        Style {
            size: Size {
                width: Dimension::length(2.0 * COL_W + PAD),
                height: Dimension::length(self.height()),
            },
            ..Default::default()
        }
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        cx.scene.quad(
            Quad::fill(b, theme::POPUP.get())
                .rounded(8.0)
                .border(1.0, theme::POPUP_BORDER.get()),
        );
        let head = oxide_render::TextStyle {
            weight: 600.0,
            ..oxide_ui::kit::widgets::ui_style(12.0)
        };
        let style = oxide_ui::kit::widgets::ui_style(13.0);
        let small = oxide_ui::kit::widgets::ui_style(11.0);
        for (col, title) in ["Tool Windows", "Recent Files"].iter().enumerate() {
            let l = cx
                .text
                .shape_line(title, &[], theme::TEXT_MUTED.get(), &head, s);
            let x = b.x + PAD + 8.0 + col as f32 * COL_W;
            cx.text.paint_line(cx.scene, &l, (x, b.y + 10.0));
            for (i, r) in self.rows(col).iter().enumerate() {
                let rr = self.row_rect(b, col, i);
                if self.selected == (col, i) {
                    cx.scene
                        .quad(Quad::fill(rr, theme::SELECTION.get()).rounded(4.0));
                }
                let mut x = rr.x + 6.0;
                if let Some(icon) = &r.icon {
                    let at = (
                        (x * s).round() / s,
                        ((rr.y + (ROW - 16.0) / 2.0) * s).round() / s,
                    );
                    cx.text.paint_icon(cx.scene, icon, at, 16.0, 1.0);
                    x += 22.0;
                }
                cx.scene.push_clip(rr);
                let l = cx
                    .text
                    .shape_line(&r.title, &[], theme::UI_TEXT.get(), &style, s);
                let y = ((rr.y + (ROW - l.height / s) / 2.0) * s).round() / s;
                cx.text.paint_line(cx.scene, &l, ((x * s).round() / s, y));
                if !r.detail.is_empty() {
                    let d = cx
                        .text
                        .shape_line(&r.detail, &[], theme::TEXT_MUTED.get(), &small, s);
                    let dx = (rr.x + rr.w - d.width / s - 6.0).max(x + l.width / s + 10.0);
                    let dy = ((rr.y + (ROW - d.height / s) / 2.0) * s).round() / s;
                    cx.text.paint_line(cx.scene, &d, ((dx * s).round() / s, dy));
                }
                cx.scene.pop_clip();
            }
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        if let Event::MouseDown { pos, .. } = event {
            let b = cx.bounds();
            for col in 0..2 {
                for i in 0..self.rows(col).len() {
                    let r = self.row_rect(b, col, i);
                    if pos.0 >= r.x && pos.0 < r.x + r.w && pos.1 >= r.y && pos.1 < r.y + r.h {
                        self.selected = (col, i);
                        if let Some(item) = self.chosen() {
                            self.out.borrow_mut().push(Outcome::Open(item));
                        }
                        cx.set_needs_display();
                        return true;
                    }
                }
            }
            return true;
        }
        false
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        let (col, row) = self.selected;
        let n = self.rows(col).len();
        if *action == actions::MOVE_DOWN && n > 0 {
            self.selected.1 = (row + 1) % n;
        } else if *action == actions::MOVE_UP && n > 0 {
            self.selected.1 = (row + n - 1) % n;
        } else if (*action == actions::MOVE_LEFT || *action == actions::MOVE_RIGHT)
            && !self.rows(1 - col).is_empty()
        {
            let other = 1 - col;
            self.selected = (other, row.min(self.rows(other).len() - 1));
        } else if *action == actions::INSERT_NEWLINE {
            if let Some(item) = self.chosen() {
                self.out.borrow_mut().push(Outcome::Open(item));
            }
        } else if *action == actions::DELETE_BACKWARD || *action == actions::DELETE_FORWARD {
            if let Some(Item::File(p)) = self.chosen() {
                self.out.borrow_mut().push(Outcome::Close(p));
            }
        } else if *action == actions::CANCEL {
            self.out.borrow_mut().push(Outcome::Cancel);
        } else if *action == SWITCHER || *action == SWITCHER_BACK {
            self.step(*action == SWITCHER);
        } else {
            return false;
        }
        cx.set_needs_display();
        true
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Dialog);
        cx.node.set_label("Switcher");
        if let Some(r) = self.rows(self.selected.0).get(self.selected.1) {
            cx.node.set_value(r.title.as_str());
        }
    }

    oxide_ui::impl_as_any!();
}

/// The Switcher while it's open.
pub(crate) struct Switcher {
    pub overlay: oxide_ui::kit::WidgetId,
    out: Rc<RefCell<Vec<Outcome>>>,
}

impl Workbench {
    /// ⌃⇥ (⌃⇧⇥): open the Switcher at the next (previous) file, or move
    /// on in it.
    pub(crate) fn switcher(&mut self, tree: &mut WidgetTree, forward: bool) -> bool {
        if let Some(sw) = &self.switcher {
            if let Some(v) = tree.get_mut::<SwitcherView>(sw.overlay) {
                v.step(forward);
            }
            let f = tree.frame(sw.overlay);
            tree.invalidate(f);
            return true;
        }
        // Tool windows, as their stripes show them.
        let mut tools = Vec::new();
        for area in &self.areas {
            for (action, _, button) in &area.windows {
                if tree.is_hidden(*button) {
                    continue;
                }
                if let Some(b) = tree.get_mut_quiet::<crate::stripe::StripeButton>(*button) {
                    tools.push(Row {
                        item: Item::Tool(action.clone()),
                        title: b.title().to_string(),
                        detail: b.shortcut().unwrap_or_default().to_string(),
                        icon: b.icon_shown().cloned(),
                    });
                }
            }
        }
        // Files: the current one, then the most recently shown open tabs,
        // then other recent files.
        for (_, p) in self.all_docs() {
            if !self.recent_files.contains(&p) {
                self.recent_files.push(p);
            }
        }
        let current = self.editors.active().map(|d| d.path.clone());
        let mut paths: Vec<PathBuf> = current.iter().cloned().collect();
        for p in &self.recent_files {
            if !paths.contains(p) {
                paths.push(p.clone());
            }
        }
        let files: Vec<Row> = paths
            .iter()
            .take(30)
            .map(|p| Row {
                item: Item::File(p.clone()),
                title: p
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
                detail: p
                    .parent()
                    .map(|d| d.strip_prefix(&self.root_dir).unwrap_or(d))
                    .map_or_else(String::new, |d| d.display().to_string()),
                icon: Some(self.file_icon(p)),
            })
            .collect();
        if tools.is_empty() && files.is_empty() {
            return false;
        }
        let out: Rc<RefCell<Vec<Outcome>>> = Rc::default();
        let mut view = SwitcherView {
            tools,
            files,
            selected: (1, 0),
            out: out.clone(),
        };
        // ⌃⇥ starts at the file before the current one (⌃⇧⇥ at the last).
        view.step(forward);
        let (w, h) = (2.0 * COL_W + PAD, view.height());
        let main = tree
            .root()
            .map_or(Rect::new(0.0, 0.0, 1200.0, 800.0), |r| tree.frame(r));
        let at = Rect::new(
            (main.x + (main.w - w) / 2.0).round(),
            (main.y + ((main.h - h) / 3.0).max(40.0)).round(),
            0.0,
            0.0,
        );
        let overlay = tree.show_overlay(
            view,
            at,
            oxide_ui::kit::OverlayOptions {
                placement: oxide_ui::kit::Placement::At,
                gap: 0.0,
                takes_keys_first: true,
                dismiss_on_outside_click: true,
                ..Default::default()
            },
        );
        tree.set_focus(Some(overlay));
        self.switcher = Some(Switcher { overlay, out });
        true
    }

    /// ⌃ let go with the Switcher open: what's selected opens.
    pub(crate) fn switcher_modifiers(&mut self, tree: &mut WidgetTree) -> bool {
        let Some(sw) = &self.switcher else {
            return false;
        };
        if tree.modifiers().control_key() {
            return false;
        }
        let chosen = tree
            .get_mut_quiet::<SwitcherView>(sw.overlay)
            .and_then(|v| v.chosen());
        if let Some(item) = chosen {
            sw.out.borrow_mut().push(Outcome::Open(item));
        }
        self.sync_switcher(tree);
        true
    }

    /// Each frame with the Switcher open: what it was asked.
    pub(crate) fn sync_switcher(&mut self, tree: &mut WidgetTree) {
        let Some(sw) = &self.switcher else {
            return;
        };
        let overlay = sw.overlay;
        // Closed from outside (a click elsewhere).
        if !tree.overlays().contains(&overlay) {
            self.switcher = None;
            return;
        }
        let asked: Vec<Outcome> = sw.out.borrow_mut().drain(..).collect();
        for o in asked {
            match o {
                Outcome::Close(p) => {
                    self.close_file_tabs(tree, &p);
                    if let Some(v) = tree.get_mut::<SwitcherView>(overlay) {
                        v.remove_file(&p);
                    }
                    let f = tree.frame(overlay);
                    tree.invalidate(f);
                    tree.set_needs_layout();
                }
                Outcome::Cancel => {
                    tree.close_overlay(overlay);
                    self.switcher = None;
                    self.focus_editor(tree);
                    return;
                }
                Outcome::Open(item) => {
                    tree.close_overlay(overlay);
                    self.switcher = None;
                    match item {
                        Item::Tool(a) => {
                            self.perform_action_without_cx(tree, &a);
                        }
                        Item::File(p) => {
                            if let Err(e) = self.open(tree, &p) {
                                self.notice = Some(format!("Can't open {}: {e}", p.display()));
                            }
                            self.focus_editor(tree);
                        }
                    }
                    return;
                }
            }
        }
    }

    /// Close every tab of `path`, in whichever groups show it.
    fn close_file_tabs(&mut self, tree: &mut WidgetTree, path: &std::path::Path) {
        let editors: Vec<oxide_ui::kit::WidgetId> = self
            .all_docs()
            .into_iter()
            .filter(|(_, p)| p == path)
            .map(|(e, _)| e)
            .collect();
        for e in editors {
            self.close_tab(tree, e);
        }
        self.recent_files.retain(|p| p != path);
    }
}
