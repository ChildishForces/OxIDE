//! The welcome screen's recent projects (D-376), as IntelliJ's: each a
//! row with an icon of the project's initials, its name, and its folder
//! (`~` for home). The search field filters them; a click selects, a
//! double-click or Enter opens, a right-click asks for the row's menu.
//! Folders that are gone show "Not found" instead of opening.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use oxide_render::{Quad, Rect, ShapedLine};
use oxide_ui::kit::taffy::{self, Dimension, Style};
use oxide_ui::kit::widgets::{ContextMenu, MenuEntry, MenuRow, ui_style};
use oxide_ui::kit::{
    AccessCx, Action, DrawCx, Event, EventCx, Widget, WidgetId, WidgetTree, actions,
};
use oxide_ui::theme;
use winit::event::MouseButton;

pub const ROW_HEIGHT: f32 = 48.0;

/// A recent project.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    /// Its folder as shown: `~/…` under home.
    pub shown: String,
    pub exists: bool,
    /// Its Git branch (S24), read from its `HEAD`; a detached `HEAD`'s
    /// short hash.
    pub branch: Option<String>,
}

impl Entry {
    pub fn new(path: PathBuf) -> Self {
        let name = path.file_name().map_or_else(
            || path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let shown = tilde(&path);
        let exists = path.is_dir();
        let branch = if exists { git_branch(&path) } else { None };
        Self {
            path,
            name,
            shown,
            exists,
            branch,
        }
    }

    /// Whether `query` (lower case) matches its name or folder.
    fn matches(&self, query: &str) -> bool {
        query.is_empty()
            || self.name.to_lowercase().contains(query)
            || self.shown.to_lowercase().contains(query)
    }
}

/// The Git folder of the repository at `dir`: `.git`, or where a
/// worktree's `.git` file points.
pub fn git_dir(dir: &Path) -> Option<PathBuf> {
    let dot = dir.join(".git");
    if dot.is_dir() {
        return Some(dot);
    }
    let text = std::fs::read_to_string(&dot).ok()?;
    let to = text.lines().find_map(|l| l.strip_prefix("gitdir:"))?.trim();
    let p = PathBuf::from(to);
    Some(if p.is_absolute() { p } else { dir.join(p) })
}

/// The branch checked out at `dir` (S24), from its `HEAD` file alone (no
/// process): the branch's name, or a detached `HEAD`'s short hash.
pub fn git_branch(dir: &Path) -> Option<String> {
    let head = std::fs::read_to_string(git_dir(dir)?.join("HEAD")).ok()?;
    let head = head.trim();
    match head.strip_prefix("ref: refs/heads/") {
        Some(b) => Some(b.to_string()),
        None => (head.len() >= 7).then(|| head[..7].to_string()),
    }
}

/// The repository's local branches (S24), from its refs and
/// `packed-refs` (no process); a worktree's from its common folder.
pub fn git_branches(dir: &Path) -> Vec<String> {
    let Some(g) = git_dir(dir) else {
        return Vec::new();
    };
    let common = std::fs::read_to_string(g.join("commondir"))
        .ok()
        .map(|c| {
            let p = PathBuf::from(c.trim());
            if p.is_absolute() { p } else { g.join(p) }
        })
        .unwrap_or(g);
    let mut out = Vec::new();
    let heads = common.join("refs/heads");
    let mut stack = vec![heads.clone()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if let Ok(rel) = p.strip_prefix(&heads) {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    if let Ok(packed) = std::fs::read_to_string(common.join("packed-refs")) {
        for l in packed.lines() {
            if let Some((_, r)) = l.split_once(' ')
                && let Some(b) = r.strip_prefix("refs/heads/")
            {
                out.push(b.to_string());
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// `path` with the home folder as `~`.
pub fn tilde(path: &Path) -> String {
    if let Some(home) = std::env::var_os("HOME")
        && let Ok(rest) = path.strip_prefix(&home)
    {
        return if rest.as_os_str().is_empty() {
            "~".into()
        } else {
            format!("~/{}", rest.display())
        };
    }
    path.display().to_string()
}

/// Up to two initials: the first letters of the first two words
/// (`my-app` → `MA`, `oxide` → `OX`).
pub fn initials(name: &str) -> String {
    let words: Vec<&str> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let s: String = match words.as_slice() {
        [] => "?".into(),
        [one] => one.chars().take(2).collect(),
        [a, b, ..] => a.chars().take(1).chain(b.chars().take(1)).collect(),
    };
    s.to_uppercase()
}

/// Which of the icon colours a project gets, from its name.
pub fn colour_index(name: &str) -> usize {
    let h = name.bytes().fold(5381u32, |h, b| {
        h.wrapping_mul(33).wrapping_add(u32::from(b))
    });
    h as usize % theme::PROJECT_ICONS.len()
}

/// What a row asks of the window (it can't show menus or open projects
/// itself).
#[derive(Clone, Debug, PartialEq)]
pub enum RowRequest {
    Open(PathBuf),
    /// The row's menu, at a point in the window.
    Menu(PathBuf, (f32, f32)),
}

pub type Requests = Rc<RefCell<Vec<RowRequest>>>;

/// A row's menu (the welcome screen's and the title bar's projects
/// popup's): Open, Show in Finder, Copy Path, Remove from Recent Projects.
pub struct RowMenu {
    path: PathBuf,
    overlay: WidgetId,
    chosen: Rc<Cell<Option<usize>>>,
    /// Its repository's branches, by row (100 on), if it's one.
    branches: Vec<String>,
}

/// The menu's Git rows' ids.
const UPDATE: usize = 4;
const NEW_BRANCH: usize = 5;
const NEW_WORKTREE: usize = 6;
const BRANCH: usize = 100;

/// A recent project's Git action (S24).
#[derive(Clone, Debug, PartialEq)]
pub enum GitAsk {
    Update,
    Checkout(String),
    NewBranch,
    NewWorktree,
}

/// What's left to the menu's owner once a choice is made.
#[derive(Clone, Debug, PartialEq)]
pub enum RowChoice {
    Open(PathBuf),
    /// A Git action on its repository (S24).
    Git(PathBuf, GitAsk),
    /// Forgotten (`state::forget`): take it out of the list.
    Removed(PathBuf),
    /// Done here (revealed, copied).
    Done,
}

impl RowMenu {
    /// Show `path`'s menu at `at` (window px).
    pub fn show(tree: &mut WidgetTree, path: PathBuf, at: (f32, f32)) -> Self {
        Self::show_with(tree, path, at, false)
    }

    /// The Home screen's: with its repository's Git rows (S24).
    pub fn show_git(tree: &mut WidgetTree, path: PathBuf, at: (f32, f32)) -> Self {
        Self::show_with(tree, path, at, true)
    }

    fn show_with(tree: &mut WidgetTree, path: PathBuf, at: (f32, f32), git: bool) -> Self {
        let reveal = if cfg!(target_os = "macos") {
            "Show in Finder"
        } else {
            "Show in Files"
        };
        let exists = path.is_dir();
        let mut entries = vec![
            MenuEntry::Item(MenuRow::new("Open", 0).enabled(exists)),
            MenuEntry::Item(MenuRow::new(reveal, 1).enabled(exists)),
            MenuEntry::Item(MenuRow::new("Copy Path", 2)),
        ];
        // Its repository's (S24): Update, its branches, a new one, a new
        // worktree.
        let current = if exists && git {
            git_branch(&path)
        } else {
            None
        };
        let branches = if current.is_some() {
            git_branches(&path)
        } else {
            Vec::new()
        };
        if let Some(current) = &current {
            entries.push(MenuEntry::Separator);
            entries.push(MenuEntry::Item(MenuRow::new("Update Project", UPDATE)));
            let rows: Vec<MenuEntry> = branches
                .iter()
                .enumerate()
                .map(|(i, b)| {
                    let mut r = MenuRow::new(b.clone(), BRANCH + i);
                    if b == current {
                        r = r.enabled(false);
                    }
                    MenuEntry::Item(r)
                })
                .collect();
            entries.push(MenuRow::submenu("Branches", rows).into());
            entries.push(MenuEntry::Item(MenuRow::new("New Branch…", NEW_BRANCH)));
            entries.push(MenuEntry::Item(MenuRow::new("New Worktree…", NEW_WORKTREE)));
        }
        entries.push(MenuEntry::Separator);
        entries.push(MenuEntry::Item(MenuRow::new(
            "Remove from Recent Projects",
            3,
        )));
        let chosen: Rc<Cell<Option<usize>>> = Rc::default();
        let overlay = ContextMenu::show(tree, entries, at, chosen.clone());
        Self {
            path,
            overlay,
            chosen,
            branches,
        }
    }

    /// The choice, once made: revealing and copying done here, the rest
    /// for the owner.
    pub fn take(&self) -> Option<RowChoice> {
        let path = self.path.clone();
        Some(match self.chosen.take()? {
            0 => RowChoice::Open(path),
            1 => {
                oxide_ui::reveal_in_file_manager(&path);
                RowChoice::Done
            }
            2 => {
                oxide_ui::clipboard::set(&path.to_string_lossy());
                RowChoice::Done
            }
            3 => {
                let _ = crate::state::forget(&path);
                RowChoice::Removed(path)
            }
            UPDATE => RowChoice::Git(path, GitAsk::Update),
            NEW_BRANCH => RowChoice::Git(path, GitAsk::NewBranch),
            NEW_WORKTREE => RowChoice::Git(path, GitAsk::NewWorktree),
            i if i >= BRANCH => match self.branches.get(i - BRANCH) {
                Some(b) => RowChoice::Git(path, GitAsk::Checkout(b.clone())),
                None => RowChoice::Done,
            },
            _ => RowChoice::Done,
        })
    }

    pub fn close(&self, tree: &mut WidgetTree) {
        tree.close_overlay(self.overlay);
    }
}

pub struct RecentList {
    all: Vec<Entry>,
    /// Indices into `all` that the filter keeps.
    shown: Vec<usize>,
    query: String,
    pub selected: Option<usize>,
    hover: Option<usize>,
    scroll: f32,
    requests: Requests,
    /// Each shown row's (name, folder) lines, as shaped at `shaped_scale`.
    shaped: Vec<Option<(ShapedLine, ShapedLine, ShapedLine)>>,
    shaped_scale: f32,
    background: theme::Token,
}

impl RecentList {
    pub fn new(entries: Vec<Entry>, requests: Requests) -> Self {
        let mut l = Self {
            all: entries,
            shown: Vec::new(),
            query: String::new(),
            selected: None,
            hover: None,
            scroll: 0.0,
            requests,
            shaped: Vec::new(),
            shaped_scale: 0.0,
            background: theme::BG,
        };
        l.refilter();
        l
    }

    /// What it's drawn on (the window's background unless set: a
    /// popup's, D-568).
    pub fn background(mut self, token: theme::Token) -> Self {
        self.background = token;
        self
    }

    fn refilter(&mut self) {
        let q = self.query.to_lowercase();
        self.shown = (0..self.all.len())
            .filter(|&i| self.all[i].matches(&q))
            .collect();
        self.shaped = vec![None; self.shown.len()];
        self.selected = (!self.shown.is_empty()).then_some(0);
        self.hover = None;
        self.scroll = 0.0;
    }

    /// Show only the projects matching `query` (the search field).
    pub fn set_query(&mut self, query: &str) {
        if query != self.query {
            self.query = query.to_string();
            self.refilter();
        }
    }

    /// Take `path` out of the list.
    /// `path`'s branch read again (S24: after a checkout), and shown.
    pub fn refresh_branch(&mut self, path: &Path) {
        for e in self.all.iter_mut().filter(|e| e.path == path) {
            e.branch = git_branch(path);
        }
        self.shaped.iter_mut().for_each(|s| *s = None);
    }

    pub fn remove(&mut self, path: &Path) {
        self.all.retain(|e| e.path != path);
        self.refilter();
    }

    pub fn len(&self) -> usize {
        self.shown.len()
    }

    pub fn is_empty(&self) -> bool {
        self.shown.is_empty()
    }

    /// The shown row `row`'s project.
    pub fn entry(&self, row: usize) -> Option<&Entry> {
        self.shown.get(row).map(|&i| &self.all[i])
    }

    /// Whether there were any projects at all (before filtering).
    pub fn has_any(&self) -> bool {
        !self.all.is_empty()
    }

    /// Move the selection by `delta` rows (↑/↓ from the search field).
    pub fn move_selection(&mut self, delta: isize, view_height: f32) {
        if self.shown.is_empty() {
            return;
        }
        let last = self.shown.len() as isize - 1;
        let cur = self.selected.map_or(-1, |s| s as isize);
        let row = (cur + delta).clamp(0, last) as usize;
        self.selected = Some(row);
        let top = row as f32 * ROW_HEIGHT;
        if top < self.scroll {
            self.scroll = top;
        } else if top + ROW_HEIGHT > self.scroll + view_height {
            self.scroll = (top + ROW_HEIGHT - view_height).max(0.0);
        }
    }

    /// Open the selected project.
    pub fn open_selected(&mut self) -> bool {
        let Some(e) = self.selected.and_then(|r| self.entry(r)) else {
            return false;
        };
        let path = e.path.clone();
        self.requests.borrow_mut().push(RowRequest::Open(path));
        true
    }

    fn row_rect(&self, b: Rect, row: usize) -> Rect {
        Rect::new(
            b.x,
            b.y + row as f32 * ROW_HEIGHT - self.scroll,
            b.w,
            ROW_HEIGHT,
        )
    }

    fn row_at(&self, b: Rect, y: f32) -> Option<usize> {
        let row = ((y - b.y + self.scroll) / ROW_HEIGHT).floor();
        (row >= 0.0 && (row as usize) < self.shown.len()).then_some(row as usize)
    }

    fn scroll_to(&mut self, cx: &mut EventCx, y: f32) {
        let b = cx.bounds();
        let s = cx.scale();
        let max = (self.shown.len() as f32 * ROW_HEIGHT - b.h).max(0.0);
        let y = (y.clamp(0.0, max) * s).round() / s;
        if y != self.scroll {
            cx.scroll_rect(b, 0.0, self.scroll - y);
            self.scroll = y;
            cx.accessibility_changed();
        }
    }

    fn select(&mut self, cx: &mut EventCx, row: usize) {
        if self.selected == Some(row) {
            return;
        }
        let b = cx.bounds();
        if let Some(old) = self.selected {
            cx.set_needs_display_in(self.row_rect(b, old));
        }
        cx.set_needs_display_in(self.row_rect(b, row));
        self.selected = Some(row);
        let top = row as f32 * ROW_HEIGHT;
        if top < self.scroll {
            self.scroll_to(cx, top);
        } else if top + ROW_HEIGHT > self.scroll + b.h {
            self.scroll_to(cx, top + ROW_HEIGHT - b.h);
        }
        cx.accessibility_changed();
    }

    fn set_hover(&mut self, cx: &mut EventCx, row: Option<usize>) {
        if row != self.hover {
            let b = cx.bounds();
            for r in [self.hover, row].into_iter().flatten() {
                cx.set_needs_display_in(self.row_rect(b, r));
            }
            self.hover = row;
        }
    }

    fn draw_empty(&mut self, cx: &mut DrawCx, b: Rect) {
        let s = cx.scale;
        let (title, hint) = if self.has_any() {
            ("No projects match", "Try another name or folder.")
        } else {
            (
                "No recent projects",
                "Create a project, open a folder, or clone a repository.",
            )
        };
        let mut big = ui_style(15.0);
        big.weight = 600.0;
        let t = cx
            .text
            .shape_line(title, &[], theme::UI_TEXT.get(), &big, s);
        let h = cx.text.shape_line(
            hint,
            &[],
            theme::UI_TEXT_SECONDARY.get(),
            &ui_style(theme::UI_FONT_SIZE),
            s,
        );
        let y = b.y + (b.h * 0.4).min(160.0);
        let tx = b.x + ((b.w - t.width / s) / 2.0).max(0.0);
        let hx = b.x + ((b.w - h.width / s) / 2.0).max(0.0);
        cx.text.paint_line(cx.scene, &t, (tx, y));
        cx.text
            .paint_line(cx.scene, &h, (hx, y + t.height / s + 6.0));
    }
}

impl Widget for RecentList {
    fn theme_changed(&mut self) {
        self.shaped.iter_mut().for_each(|s| *s = None);
    }

    fn style(&self) -> Style {
        Style {
            flex_grow: 1.0,
            size: taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::auto(),
            },
            min_size: taffy::Size {
                width: taffy::LengthPercentageAuto::length(0.0),
                height: taffy::LengthPercentageAuto::length(0.0),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        if self.shaped_scale != s {
            self.shaped.iter_mut().for_each(|x| *x = None);
            self.shaped_scale = s;
        }
        cx.scene.quad(Quad::fill(b, self.background.get()));
        if self.shown.is_empty() {
            self.draw_empty(cx, b);
            return;
        }
        let first = (self.scroll / ROW_HEIGHT) as usize;
        let count = (b.h / ROW_HEIGHT) as usize + 2;
        cx.scene.push_clip(b);
        for row in first..(first + count).min(self.shown.len()) {
            let r = self.row_rect(b, row);
            if !cx.scene.shows(r) {
                continue;
            }
            let bg = Rect::new(r.x + 2.0, r.y + 2.0, r.w - 4.0, r.h - 4.0);
            if self.selected == Some(row) {
                let c = if cx.is_focused() && cx.is_window_focused() {
                    theme::SELECTION
                } else {
                    theme::SELECTION_INACTIVE
                };
                cx.scene.quad(Quad::fill(bg, c.get()).rounded(6.0));
            } else if self.hover == Some(row) {
                cx.scene
                    .quad(Quad::fill(bg, theme::LIST_HOVER.get()).rounded(6.0));
            }
            let e = &self.all[self.shown[row]];
            // The icon: initials on the project's colour.
            let icon = Rect::new(r.x + 12.0, r.y + (ROW_HEIGHT - 30.0) / 2.0, 30.0, 30.0);
            let colour = theme::PROJECT_ICONS[colour_index(&e.name)].get();
            let colour = if e.exists {
                colour
            } else {
                colour.with_alpha(0.4)
            };
            cx.scene.quad(Quad::fill(icon, colour).rounded(7.0));
            let shaped = self.shaped[row].get_or_insert_with(|| {
                let mut bold = ui_style(11.0);
                bold.weight = 700.0;
                let ini = cx.text.shape_line(
                    &initials(&e.name),
                    &[],
                    theme::PROJECT_ICON_TEXT.get(),
                    &bold,
                    s,
                );
                let mut title = ui_style(theme::UI_FONT_SIZE + 0.5);
                title.weight = 500.0;
                let name_colour = if e.exists {
                    theme::UI_TEXT.get()
                } else {
                    theme::UI_TEXT_SECONDARY.get()
                };
                let name = cx.text.shape_line(&e.name, &[], name_colour, &title, s);
                let folder = if e.exists {
                    // Its branch (S24), after its folder.
                    match &e.branch {
                        Some(b) => format!("{}  ·  {b}", e.shown),
                        None => e.shown.clone(),
                    }
                } else {
                    format!("Not found · {}", e.shown)
                };
                let colour = if e.exists {
                    theme::UI_TEXT_SECONDARY.get()
                } else {
                    theme::ERROR_TEXT.get()
                };
                let path = cx.text.shape_line(&folder, &[], colour, &ui_style(11.5), s);
                (ini, name, path)
            });
            let (ini, name, path) = (&shaped.0, &shaped.1, &shaped.2);
            cx.text.paint_line(
                cx.scene,
                ini,
                (
                    icon.x + (icon.w - ini.width / s) / 2.0,
                    icon.y + (icon.h - ini.height / s) / 2.0,
                ),
            );
            let text = Rect::new(r.x + 54.0, r.y, (r.w - 66.0).max(0.0), r.h);
            cx.scene.push_clip(text);
            let top = r.y + (ROW_HEIGHT - name.height / s - path.height / s - 2.0) / 2.0;
            cx.text.paint_line(cx.scene, name, (text.x, top));
            cx.text
                .paint_line(cx.scene, path, (text.x, top + name.height / s + 2.0));
            cx.scene.pop_clip();
        }
        cx.scene.pop_clip();
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        let b = cx.bounds();
        match event {
            Event::MouseDown {
                pos,
                button,
                click_count,
            } => {
                cx.request_focus();
                let Some(row) = self.row_at(b, pos.1) else {
                    return true;
                };
                self.select(cx, row);
                let path = self.all[self.shown[row]].path.clone();
                if *button == MouseButton::Right {
                    self.requests
                        .borrow_mut()
                        .push(RowRequest::Menu(path, *pos));
                } else if *click_count == 2 {
                    self.requests.borrow_mut().push(RowRequest::Open(path));
                }
                cx.set_needs_display();
                true
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } => true,
            Event::MouseMoved { pos } => {
                let row = self.row_at(b, pos.1);
                self.set_hover(cx, row);
                true
            }
            Event::MouseExited => {
                self.set_hover(cx, None);
                true
            }
            Event::Scroll { dy, .. } => {
                self.scroll_to(cx, self.scroll + dy);
                true
            }
            Event::FocusGained | Event::FocusLost => {
                if let Some(r) = self.selected {
                    cx.set_needs_display_in(self.row_rect(b, r));
                }
                true
            }
            _ => false,
        }
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        let last = self.shown.len().saturating_sub(1);
        let cur = self.selected.unwrap_or(0);
        if *action == actions::INSERT_NEWLINE {
            return self.open_selected();
        }
        let row = if *action == actions::MOVE_DOWN {
            (cur + 1).min(last)
        } else if *action == actions::MOVE_UP {
            cur.saturating_sub(1)
        } else if *action == actions::MOVE_TO_BEGINNING_OF_DOCUMENT {
            0
        } else if *action == actions::MOVE_TO_END_OF_DOCUMENT {
            last
        } else {
            return false;
        };
        if !self.shown.is_empty() {
            self.select(cx, row);
        }
        true
    }

    fn validate(&self, action: &Action) -> bool {
        [
            actions::INSERT_NEWLINE,
            actions::MOVE_DOWN,
            actions::MOVE_UP,
            actions::MOVE_TO_BEGINNING_OF_DOCUMENT,
            actions::MOVE_TO_END_OF_DOCUMENT,
        ]
        .contains(action)
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::ListBox);
        cx.node.set_label("Recent projects");
        cx.node.set_size_of_set(self.shown.len());
        let first = (self.scroll / ROW_HEIGHT) as usize;
        for row in first..(first + 40).min(self.shown.len()) {
            let e = &self.all[self.shown[row]];
            let mut n = accesskit::Node::new(accesskit::Role::ListBoxOption);
            n.set_label(format!("{}, {}", e.name, e.shown));
            n.set_selected(self.selected == Some(row));
            n.set_position_in_set(row + 1);
            n.set_size_of_set(self.shown.len());
            n.add_action(accesskit::Action::Click);
            cx.add_virtual_child(row as u32, n);
        }
        if let Some(s) = self.selected {
            cx.set_virtual_focus(s as u32);
        }
    }

    fn accessibility_action(
        &mut self,
        cx: &mut EventCx,
        action: accesskit::Action,
        virtual_child: Option<u32>,
    ) -> bool {
        match (action, virtual_child) {
            (accesskit::Action::Click, Some(row)) => {
                self.select(cx, row as usize);
                self.open_selected()
            }
            _ => false,
        }
    }

    oxide_ui::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initials_and_colours() {
        assert_eq!(initials("oxide"), "OX");
        assert_eq!(initials("my-app"), "MA");
        assert_eq!(initials("axum service api"), "AS");
        assert_eq!(initials("--"), "?");
        assert_eq!(colour_index("oxide"), colour_index("oxide"));
    }

    #[test]
    fn filters_by_name_and_folder() {
        let e = |p: &str| Entry {
            path: PathBuf::from(p),
            name: Path::new(p).file_name().unwrap().to_string_lossy().into(),
            shown: p.into(),
            exists: true,
            branch: None,
        };
        let mut l = RecentList::new(
            vec![e("/w/oxide"), e("/w/axum"), e("/other/tool")],
            Rc::default(),
        );
        assert_eq!(l.len(), 3);
        l.set_query("AX");
        assert_eq!(l.len(), 1);
        assert_eq!(l.entry(0).unwrap().name, "axum");
        l.set_query("/w/");
        assert_eq!(l.len(), 2);
        l.set_query("");
        l.remove(Path::new("/w/axum"));
        assert_eq!(l.len(), 2);
        l.move_selection(5, 100.0);
        assert_eq!(l.selected, Some(1));
        assert!(l.open_selected());
        assert_eq!(
            l.requests.borrow().as_slice(),
            &[RowRequest::Open(PathBuf::from("/other/tool"))]
        );
    }

    /// A recent project's branch and branches (S24), from its files; its
    /// menu's Git rows on the Home screen only.
    #[test]
    fn branches_read_and_offered() {
        let dir = std::env::temp_dir().join(format!("oxide-welcome-git-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let git = |d: &Path, args: &[&str]| oxide_git::cli::git(d, args).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        git(
            &dir,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@e",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "a",
            ],
        );
        git(&dir, &["branch", "feature/x"]);
        git(&dir, &["pack-refs", "--all"]);
        git(&dir, &["branch", "later"]);
        assert_eq!(git_branch(&dir).as_deref(), Some("main"));
        assert_eq!(git_branches(&dir), ["feature/x", "later", "main"]);
        // A worktree: its own HEAD, the repository's branches.
        let wt = dir.with_extension("wt");
        let _ = std::fs::remove_dir_all(&wt);
        git(
            &dir,
            &["worktree", "add", "-q", wt.to_str().unwrap(), "later"],
        );
        assert_eq!(git_branch(&wt).as_deref(), Some("later"));
        assert_eq!(git_branches(&wt).len(), 3);
        assert_eq!(Entry::new(dir.clone()).branch.as_deref(), Some("main"));
        // The menu: Checkout a branch, New Worktree….
        let mut tree = WidgetTree::new();
        let root = tree.add(oxide_ui::kit::widgets::Panel::new(Default::default()));
        tree.set_root(root);
        let m = RowMenu::show_git(&mut tree, dir.clone(), (0.0, 0.0));
        m.chosen.set(Some(BRANCH));
        assert_eq!(
            m.take(),
            Some(RowChoice::Git(
                dir.clone(),
                GitAsk::Checkout("feature/x".into())
            ))
        );
        m.chosen.set(Some(NEW_WORKTREE));
        assert_eq!(
            m.take(),
            Some(RowChoice::Git(dir.clone(), GitAsk::NewWorktree))
        );
        // The title bar's popup: none.
        let plain = RowMenu::show(&mut tree, dir.clone(), (0.0, 0.0));
        assert!(plain.branches.is_empty());
        let _ = std::fs::remove_dir_all(&wt);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
