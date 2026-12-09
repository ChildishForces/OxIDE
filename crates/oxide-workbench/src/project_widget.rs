//! The title bar's project widget (D-568), as RustRover's: first in the
//! left group, the project's initials on its colour (the welcome screen's
//! icon, D-376), its name and a chevron. A click opens the projects popup
//! under it: a search field, New Project…, Open…, Clone Repository…, and
//! the recent projects (the welcome screen's list, this one left out).

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use oxide_render::{Icon, Quad, Rect, ShapedLine};
use oxide_ui::kit::taffy::{AlignItems, Dimension, FlexDirection, LengthPercentage, Size, Style};
use oxide_ui::kit::widgets::{Hairline, Panel, SearchField, ui_style};
use oxide_ui::kit::{
    AccessCx, Action, DrawCx, Event, EventCx, MeasureCx, OverlayOptions, Placement, Widget,
    WidgetId, WidgetTree, actions,
};
use oxide_ui::theme;

use crate::welcome::recent::{self, Entry, RecentList, Requests, RowChoice, RowMenu, RowRequest};

/// As the branch widget's (OpenIDEA's `.widget`).
const PAD: f32 = 8.0;
const GAP: f32 = 6.0;
const MAX_W: f32 = 280.0;
const BADGE: f32 = 20.0;
const CHEVRON: f32 = 14.0;
const FAINT: f32 = 0.32;

fn font() -> f32 {
    if theme::compact() { 12.0 } else { 13.0 }
}

pub(crate) fn height() -> f32 {
    if theme::compact() { 26.0 } else { 30.0 }
}

pub struct ProjectWidget {
    name: String,
    hover: bool,
    pressed: bool,
    /// The popup is open: it looks hovered.
    open: bool,
    /// (scale, font size), the initials and the name.
    shaped: Option<((f32, f32), ShapedLine, ShapedLine)>,
    clicked: Rc<Cell<Option<Rect>>>,
}

impl ProjectWidget {
    pub fn new(name: impl Into<String>, clicked: Rc<Cell<Option<Rect>>>) -> Self {
        Self {
            name: name.into(),
            hover: false,
            pressed: false,
            open: false,
            shaped: None,
            clicked,
        }
    }

    /// The popup opened or closed; true if that changed (repaint it).
    pub fn set_open(&mut self, open: bool) -> bool {
        std::mem::replace(&mut self.open, open) != open
    }

    fn name_style() -> oxide_render::TextStyle {
        let mut s = ui_style(font());
        s.weight = 600.0;
        s
    }
}

impl Widget for ProjectWidget {
    fn theme_changed(&mut self) {
        self.shaped = None;
    }

    fn style(&self) -> Style {
        Style::default()
    }

    fn measure(&mut self, cx: &mut MeasureCx, _w: Option<f32>) -> (f32, f32) {
        let line = cx.text.shape_line(
            &self.name,
            &[],
            theme::UI_TEXT.get(),
            &Self::name_style(),
            cx.scale,
        );
        let w = PAD + BADGE + GAP + line.width / cx.scale + GAP + CHEVRON + PAD;
        (w.min(MAX_W).round(), height())
    }

    fn tooltip(&self, _pos: (f32, f32)) -> Option<String> {
        Some("Recent projects, new project, open, clone".into())
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let h = height();
        let r = Rect::new(b.x, b.y + ((b.h - h) / 2.0).round(), b.w, h);
        if self
            .shaped
            .as_ref()
            .is_none_or(|(key, ..)| *key != (s, font()))
        {
            let mut bold = ui_style(if theme::compact() { 9.0 } else { 9.5 });
            bold.weight = 700.0;
            let ini = cx.text.shape_line(
                &recent::initials(&self.name),
                &[],
                theme::PROJECT_ICON_TEXT.get(),
                &bold,
                s,
            );
            let name = cx.text.shape_line(
                &self.name,
                &[],
                theme::UI_TEXT.get(),
                &Self::name_style(),
                s,
            );
            self.shaped = Some(((s, font()), ini, name));
        }
        let fill = if self.pressed {
            Some(theme::PRESSED)
        } else if self.hover || self.open {
            Some(theme::HOVER_STRONG)
        } else {
            None
        };
        if let Some(c) = fill {
            cx.scene
                .quad(Quad::fill(r, c.get()).rounded(theme::metrics().toolbar_radius));
        }
        let mid = |size: f32| r.y + ((r.h - size) / 2.0 * s).round() / s;
        let mut x = r.x + PAD;
        let badge = Rect::new(x, mid(BADGE), BADGE, BADGE);
        let colour = theme::PROJECT_ICONS[recent::colour_index(&self.name)].get();
        cx.scene.quad(Quad::fill(badge, colour).rounded(5.0));
        x += BADGE + GAP;
        let room = (r.x + r.w - GAP - CHEVRON - PAD - x).max(0.0);
        if let Some((_, ini, name)) = &self.shaped {
            cx.text.paint_line(
                cx.scene,
                ini,
                (
                    badge.x + ((badge.w - ini.width / s) / 2.0 * s).round() / s,
                    mid(ini.height / s),
                ),
            );
            cx.scene.push_clip(Rect::new(x, r.y, room, r.h));
            cx.text
                .paint_line(cx.scene, name, (x, mid(name.height / s)));
            cx.scene.pop_clip();
            x += (name.width / s).min(room);
        }
        x += GAP;
        cx.text.paint_icon(
            cx.scene,
            oxide_ui::icons::chevron_down(),
            (x, mid(CHEVRON)),
            CHEVRON,
            FAINT,
        );
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseEntered | Event::MouseExited => {
                self.hover = matches!(event, Event::MouseEntered);
                if !self.hover {
                    self.pressed = false;
                }
                cx.set_needs_display();
                true
            }
            Event::MouseDown { .. } => {
                self.pressed = true;
                cx.set_needs_display();
                let b = cx.bounds();
                let h = height();
                self.clicked.set(Some(Rect::new(
                    b.x,
                    b.y + ((b.h - h) / 2.0).round(),
                    b.w,
                    h,
                )));
                true
            }
            Event::MouseUp { .. } => {
                self.pressed = false;
                cx.set_needs_display();
                true
            }
            Event::MouseDragged { .. } | Event::MouseMoved { .. } => true,
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Button);
        cx.node.set_label(format!("Project: {}", self.name));
    }

    oxide_ui::impl_as_any!();
}

const WIDTH: f32 = 380.0;
const RADIUS: f32 = 10.0;
const ACTION_ROW: f32 = 28.0;
/// Recent projects shown before the list scrolls.
const MAX_ROWS: usize = 8;
const BG: theme::Token = theme::MENU;
const BORDER: theme::Token = theme::MENU_BORDER;

/// What the popup's parts ask of it.
#[derive(Clone, Debug, PartialEq)]
enum Req {
    Move(isize),
    Enter,
    Close,
    /// One of the action rows.
    Action(usize),
}

#[derive(Default)]
struct Shared {
    query: Option<String>,
    reqs: Vec<Req>,
}

/// The rows above the list: what they do, their icon and title.
fn action_rows() -> [(Action, &'static Icon, &'static str); 3] {
    use crate::workbench_actions::{CLONE_REPOSITORY, NEW_PROJECT, OPEN_PROJECT};
    [
        (NEW_PROJECT, oxide_ui::icons::general_add(), "New Project…"),
        (OPEN_PROJECT, oxide_ui::icons::folder(), "Open…"),
        (
            CLONE_REPOSITORY,
            oxide_ui::icons::tool_window_vcs(),
            "Clone Repository…",
        ),
    ]
}

/// The popup's frame: its shadow and background; ↑, ↓, Enter and Escape
/// from the search field.
struct ProjectBox {
    shared: Rc<RefCell<Shared>>,
}

impl Widget for ProjectBox {
    fn style(&self) -> Style {
        Style {
            flex_direction: FlexDirection::Column,
            size: Size {
                width: Dimension::length(WIDTH),
                height: Dimension::auto(),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        cx.scene.quad(
            Quad::fill(Rect::new(b.x, b.y + 6.0, b.w, b.h), theme::SHADOW.get())
                .rounded(RADIUS)
                .blur(14.0),
        );
        cx.scene.quad(
            Quad::fill(b, BG.get())
                .rounded(RADIUS)
                .border(1.0, BORDER.get()),
        );
    }

    fn clips_to_bounds(&self) -> bool {
        false
    }

    fn overdraw(&self) -> f32 {
        30.0
    }

    fn perform(&mut self, _cx: &mut EventCx, action: &Action) -> bool {
        let req = if *action == actions::MOVE_UP {
            Req::Move(-1)
        } else if *action == actions::MOVE_DOWN {
            Req::Move(1)
        } else if *action == actions::INSERT_NEWLINE {
            Req::Enter
        } else if *action == actions::CANCEL {
            Req::Close
        } else {
            return false;
        };
        self.shared.borrow_mut().reqs.push(req);
        true
    }

    fn validate(&self, action: &Action) -> bool {
        [
            actions::MOVE_UP,
            actions::MOVE_DOWN,
            actions::INSERT_NEWLINE,
            actions::CANCEL,
        ]
        .contains(action)
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Dialog);
        cx.node.set_label("Projects");
    }

    oxide_ui::impl_as_any!();
}

/// New Project…, Open…, Clone Repository…: a row each, an icon and its
/// title, highlighted under the pointer.
struct ActionRows {
    shared: Rc<RefCell<Shared>>,
    hover: Option<usize>,
    shaped: Option<(f32, Vec<ShapedLine>)>,
}

impl ActionRows {
    fn row_rect(b: Rect, i: usize) -> Rect {
        Rect::new(b.x, b.y + 4.0 + i as f32 * ACTION_ROW, b.w, ACTION_ROW)
    }

    fn row_at(b: Rect, y: f32) -> Option<usize> {
        let i = ((y - b.y - 4.0) / ACTION_ROW).floor();
        (i >= 0.0 && (i as usize) < action_rows().len()).then_some(i as usize)
    }
}

impl Widget for ActionRows {
    fn theme_changed(&mut self) {
        self.shaped = None;
    }

    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(8.0 + ACTION_ROW * action_rows().len() as f32),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let rows = action_rows();
        if self.shaped.as_ref().is_none_or(|(k, _)| *k != s) {
            let lines = rows
                .iter()
                .map(|(_, _, t)| {
                    cx.text.shape_line(
                        t,
                        &[],
                        theme::UI_TEXT.get(),
                        &ui_style(theme::UI_FONT_SIZE),
                        s,
                    )
                })
                .collect();
            self.shaped = Some((s, lines));
        }
        for (i, (_, icon, _)) in rows.iter().enumerate() {
            let r = Self::row_rect(b, i);
            if self.hover == Some(i) {
                cx.scene.quad(
                    Quad::fill(
                        Rect::new(r.x + 6.0, r.y, r.w - 12.0, r.h),
                        theme::HOVER.get(),
                    )
                    .rounded(4.0),
                );
            }
            let mid = |size: f32| r.y + ((r.h - size) / 2.0 * s).round() / s;
            cx.text
                .paint_icon(cx.scene, icon, (r.x + 14.0, mid(16.0)), 16.0, 1.0);
            if let Some((_, lines)) = &self.shaped {
                let l = &lines[i];
                cx.text
                    .paint_line(cx.scene, l, (r.x + 40.0, mid(l.height / s)));
            }
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        let b = cx.bounds();
        match event {
            Event::MouseMoved { pos } | Event::MouseDragged { pos } => {
                let row = Self::row_at(b, pos.1);
                if row != self.hover {
                    for r in [self.hover, row].into_iter().flatten() {
                        cx.set_needs_display_in(Self::row_rect(b, r));
                    }
                    self.hover = row;
                }
                true
            }
            Event::MouseExited => {
                if let Some(r) = self.hover.take() {
                    cx.set_needs_display_in(Self::row_rect(b, r));
                }
                true
            }
            Event::MouseDown { pos, .. } => {
                if let Some(i) = Self::row_at(b, pos.1) {
                    self.shared.borrow_mut().reqs.push(Req::Action(i));
                }
                true
            }
            Event::MouseUp { .. } => true,
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::List);
        for (i, (_, _, title)) in action_rows().iter().enumerate() {
            let mut n = accesskit::Node::new(accesskit::Role::Button);
            n.set_label(*title);
            n.add_action(accesskit::Action::Click);
            cx.add_virtual_child(i as u32, n);
        }
    }

    fn accessibility_action(
        &mut self,
        _cx: &mut EventCx,
        action: accesskit::Action,
        virtual_child: Option<u32>,
    ) -> bool {
        match (action, virtual_child) {
            (accesskit::Action::Click, Some(i)) => {
                self.shared.borrow_mut().reqs.push(Req::Action(i as usize));
                true
            }
            _ => false,
        }
    }

    oxide_ui::impl_as_any!();
}

/// What the popup asks of the workbench.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// Open this project (in its own window).
    Open(PathBuf),
    /// New Project…, Open… or Clone Repository….
    Action(Action),
    /// Something to tell the user (a folder that's gone).
    Notice(String),
}

/// The open popup.
pub struct ProjectPopup {
    overlay: WidgetId,
    list: WidgetId,
    shared: Rc<RefCell<Shared>>,
    requests: Requests,
    menu: Option<RowMenu>,
}

/// The recent projects, `current` left out.
pub fn entries(recent: Vec<PathBuf>, current: &Path) -> Vec<Entry> {
    recent
        .into_iter()
        .filter(|p| p != current)
        .map(Entry::new)
        .collect()
}

impl ProjectPopup {
    /// Open under `anchor` (the widget, window px) with these projects.
    pub fn open(tree: &mut WidgetTree, anchor: Rect, entries: Vec<Entry>) -> Self {
        let shared: Rc<RefCell<Shared>> = Rc::default();
        let overlay = tree.show_overlay(
            ProjectBox {
                shared: shared.clone(),
            },
            anchor,
            OverlayOptions {
                placement: Placement::Below,
                gap: 4.0,
                takes_keys_first: false,
                dismiss_on_outside_click: true,
                window: Default::default(),
            },
        );
        // A dropdown: scaling and fading in and out (D-1139).
        tree.animate_overlay(overlay);
        let pad = LengthPercentage::length;
        let row = tree.add_child(
            overlay,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::CENTER,
                flex_shrink: 0.0,
                padding: oxide_ui::kit::taffy::Rect {
                    left: pad(4.0),
                    right: pad(6.0),
                    top: pad(6.0),
                    bottom: pad(6.0),
                },
                ..Default::default()
            }),
        );
        let field_box = tree.add_child(
            row,
            Panel::new(Style {
                flex_grow: 1.0,
                ..Default::default()
            }),
        );
        let q = shared.clone();
        let field = tree.add_child(
            field_box,
            SearchField::new("Search projects")
                .bare()
                .on_change(move |_, text| q.borrow_mut().query = Some(text.to_string()))
                // ↑, ↓ and Enter work the list; Escape closes.
                .pass_through(|a, _| {
                    *a == actions::MOVE_UP
                        || *a == actions::MOVE_DOWN
                        || *a == actions::INSERT_NEWLINE
                }),
        );
        tree.add_child(overlay, Hairline(BORDER.into()));
        tree.add_child(
            overlay,
            ActionRows {
                shared: shared.clone(),
                hover: None,
                shaped: None,
            },
        );
        tree.add_child(overlay, Hairline(BORDER.into()));
        let rows = entries.len().clamp(1, MAX_ROWS);
        let host = tree.add_child(
            overlay,
            Panel::new(Style {
                flex_direction: FlexDirection::Column,
                flex_shrink: 0.0,
                size: Size {
                    width: Dimension::percent(1.0),
                    height: Dimension::length(
                        if entries.is_empty() {
                            110.0
                        } else {
                            rows as f32 * recent::ROW_HEIGHT
                        } + 8.0,
                    ),
                },
                padding: oxide_ui::kit::taffy::Rect {
                    left: pad(4.0),
                    right: pad(4.0),
                    top: pad(4.0),
                    bottom: pad(4.0),
                },
                ..Default::default()
            }),
        );
        let requests: Requests = Rc::default();
        let list = tree.add_child(
            host,
            RecentList::new(entries, requests.clone()).background(BG),
        );
        tree.set_focus(Some(field));
        Self {
            overlay,
            list,
            shared,
            requests,
            menu: None,
        }
    }

    pub fn is_open(&self, tree: &WidgetTree) -> bool {
        tree.is_overlay(self.overlay)
    }

    pub fn close(&mut self, tree: &mut WidgetTree) {
        if let Some(m) = self.menu.take() {
            m.close(tree);
        }
        tree.close_overlay(self.overlay);
    }

    /// Each frame: apply what was asked; what the workbench must do (the
    /// popup closes first).
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Option<Outcome> {
        let (query, reqs) = {
            let mut s = self.shared.borrow_mut();
            (s.query.take(), std::mem::take(&mut s.reqs))
        };
        if let Some(q) = query
            && let Some(l) = tree.get_mut::<RecentList>(self.list)
        {
            l.set_query(&q);
        }
        let h = tree.frame(self.list).h;
        for r in reqs {
            match r {
                Req::Move(d) => {
                    if let Some(l) = tree.get_mut::<RecentList>(self.list) {
                        l.move_selection(d, h);
                    }
                }
                Req::Enter => {
                    if let Some(l) = tree.get_mut_quiet::<RecentList>(self.list) {
                        l.open_selected();
                    }
                }
                Req::Close => {
                    self.close(tree);
                    return None;
                }
                Req::Action(i) => {
                    self.close(tree);
                    return action_rows()
                        .into_iter()
                        .nth(i)
                        .map(|(a, ..)| Outcome::Action(a));
                }
            }
        }
        let requests: Vec<RowRequest> = self.requests.borrow_mut().drain(..).collect();
        for r in requests {
            match r {
                RowRequest::Open(p) => return self.open_project(tree, p),
                RowRequest::Menu(p, at) => {
                    if let Some(m) = self.menu.take() {
                        m.close(tree);
                    }
                    self.menu = Some(RowMenu::show(tree, p, at));
                }
            }
        }
        if let Some(choice) = self.menu.as_ref().and_then(RowMenu::take) {
            self.menu = None;
            match choice {
                RowChoice::Open(p) => return self.open_project(tree, p),
                RowChoice::Removed(p) => {
                    if let Some(l) = tree.get_mut::<RecentList>(self.list) {
                        l.remove(&p);
                    }
                }
                // Only the Home screen's menu has Git rows.
                RowChoice::Git(..) | RowChoice::Done => {}
            }
        }
        None
    }

    fn open_project(&mut self, tree: &mut WidgetTree, path: PathBuf) -> Option<Outcome> {
        if !path.is_dir() {
            return Some(Outcome::Notice(format!(
                "{} isn't there any more. Right-click it to remove it from the list.",
                recent::tilde(&path)
            )));
        }
        self.close(tree);
        Some(Outcome::Open(path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_the_current_project_out() {
        let e = entries(
            vec![PathBuf::from("/w/a"), PathBuf::from("/w/b")],
            Path::new("/w/a"),
        );
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].name, "b");
    }

    /// A click on the widget opens the popup; ↓ then Enter in its field
    /// opens the second project; a click on Open… asks for the action.
    #[test]
    fn opens_projects_and_actions() {
        let dir = std::env::temp_dir().join(format!("oxide-project-widget-{}", std::process::id()));
        let (a, b) = (dir.join("alpha"), dir.join("beta"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let mut text = oxide_render::TextSystem::new();
        let anchor = Rect::new(80.0, 0.0, 120.0, 30.0);
        let mut p =
            ProjectPopup::open(&mut tree, anchor, entries(vec![a.clone(), b.clone()], &dir));
        tree.layout((800.0, 600.0), 1.0, &mut text);
        assert!(p.is_open(&tree));
        assert!(tree.perform_action(&actions::MOVE_DOWN).is_some());
        assert_eq!(p.sync(&mut tree), None);
        assert!(tree.perform_action(&actions::INSERT_NEWLINE).is_some());
        assert_eq!(p.sync(&mut tree), Some(Outcome::Open(b.clone())));
        assert!(!p.is_open(&tree));

        let mut p = ProjectPopup::open(&mut tree, anchor, entries(vec![a, b], &dir));
        tree.layout((800.0, 600.0), 1.0, &mut text);
        p.shared.borrow_mut().reqs.push(Req::Action(1));
        assert_eq!(
            p.sync(&mut tree),
            Some(Outcome::Action(crate::workbench_actions::OPEN_PROJECT))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
