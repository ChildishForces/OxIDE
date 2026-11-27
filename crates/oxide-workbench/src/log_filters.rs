//! The Git log's filter menus and dialogs, as RustRover's (D-436).
//!
//! Each filter button (Branch, User, Date, Paths) opens a menu: Select…
//! first (a dialog), then its quick choices, and a footer saying ⌫
//! clears the filter. Branch: Favorites, HEAD and the starred branches,
//! then Local and each remote as submenus. User: me. Date: the last 24
//! hours or 7 days. Paths: Select in Tree… (folders and files with
//! checkboxes).
//!
//! Select… for branches, users and paths is a field of values separated
//! by commas, with the known ones matching what's typed listed under it;
//! for dates, a period (From and To, `YYYY-MM-DD`, either left empty).

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use oxide_ui::kit::taffy::{Dimension, FlexDirection, LengthPercentage, Style};
use oxide_ui::kit::widgets::{Dialog, Label, ListView, MenuEntry, MenuRow, Panel, TextField};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::theme;

use crate::log::{Filter, Since};

/// Which filter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Branch,
    User,
    Date,
    Paths,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::Branch, Kind::User, Kind::Date, Kind::Paths];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Branch => "Branch",
            Kind::User => "User",
            Kind::Date => "Date",
            Kind::Paths => "Paths",
        }
    }
}

/// Menu rows' ids: Select…; each menu's second row (Favorites, me, the
/// last 24 hours, Select in Tree…); its third (the last 7 days); ⌫'s
/// clear; and named values from `NAMED` on (`Menu::names`).
pub const SELECT: usize = 0;
pub const SECOND: usize = 1;
pub const THIRD: usize = 2;
pub const CLEAR: usize = 999;
pub const NAMED: usize = 1000;

/// The footer of every filter menu.
pub const FOOTER: &str = "Press ⌫ to clear the filter";

/// What the menus offer, kept as the log and branches change.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choices {
    /// Local branches, remote ones (`origin/main`), and the starred ones
    /// (as the Branches popup's favourites).
    pub locals: Vec<String>,
    pub remotes: Vec<String>,
    pub favorites: Vec<String>,
    /// Authors in the loaded history.
    pub users: Vec<String>,
    /// The repository's top folders (completions for Select… paths).
    pub folders: Vec<String>,
}

/// A menu: its rows, and the values its `NAMED` ids stand for.
pub struct Menu {
    pub entries: Vec<MenuEntry>,
    pub names: Vec<String>,
}

/// `kind`'s menu, from `choices`.
pub fn menu(kind: Kind, choices: &Choices) -> Menu {
    let mut names: Vec<String> = Vec::new();
    let mut named = |name: &str, star: bool| -> MenuEntry {
        names.push(name.to_string());
        let mut row = MenuRow::new(name, NAMED + names.len() - 1);
        if star {
            row = row.icon(oxide_ui::icons::vcs_favorite());
        }
        row.into()
    };
    let mut entries: Vec<MenuEntry> = vec![MenuRow::new("Select…", SELECT).into()];
    match kind {
        Kind::Branch => {
            if !choices.favorites.is_empty() {
                entries.push(MenuRow::new("Favorites", SECOND).into());
            }
            entries.push(named("HEAD", true));
            for f in &choices.favorites {
                entries.push(named(f, true));
            }
            let mut groups: Vec<MenuEntry> = Vec::new();
            if !choices.locals.is_empty() {
                let rows = choices
                    .locals
                    .iter()
                    .map(|b| named(b, choices.favorites.contains(b)))
                    .collect();
                groups.push(MenuRow::submenu("Local", rows).into());
            }
            // Each remote's branches under `origin/…`.
            let mut remotes: Vec<&str> = choices
                .remotes
                .iter()
                .filter_map(|r| r.split_once('/').map(|(rem, _)| rem))
                .collect();
            remotes.dedup();
            for remote in remotes {
                let rows = choices
                    .remotes
                    .iter()
                    .filter(|r| r.split_once('/').is_some_and(|(x, _)| x == remote))
                    .map(|b| named(b, choices.favorites.contains(b)))
                    .collect();
                groups.push(MenuRow::submenu(format!("{remote}/…"), rows).into());
            }
            if !groups.is_empty() {
                entries.push(MenuEntry::Separator);
                entries.extend(groups);
            }
        }
        Kind::User => entries.push(MenuRow::new("me", SECOND).into()),
        Kind::Date => {
            entries.push(MenuRow::new("Last 24 hours", SECOND).into());
            entries.push(MenuRow::new("Last 7 days", THIRD).into());
        }
        Kind::Paths => entries.push(MenuRow::new("Select in Tree…", SECOND).into()),
    }
    Menu { entries, names }
}

/// What choosing `id` from `kind`'s menu does to the filter, or the
/// dialog it opens (`None`: a dialog, or nothing).
pub fn apply(kind: Kind, id: usize, names: &[String], choices: &Choices, f: &mut Filter) -> bool {
    if id == CLEAR {
        match kind {
            Kind::Branch => f.branches.clear(),
            Kind::User => {
                f.users.clear();
                f.me = false;
            }
            Kind::Date => f.since = None,
            Kind::Paths => f.paths.clear(),
        }
        return true;
    }
    if let Some(name) = id.checked_sub(NAMED).and_then(|i| names.get(i)) {
        f.branches = vec![name.clone()];
        return true;
    }
    match (kind, id) {
        (Kind::Branch, SECOND) => {
            f.branches = choices.favorites.clone();
            true
        }
        (Kind::User, SECOND) => {
            f.users.clear();
            f.me = true;
            true
        }
        (Kind::Date, SECOND) => {
            f.since = Some(Since::Day);
            true
        }
        (Kind::Date, THIRD) => {
            f.since = Some(Since::Week);
            true
        }
        _ => false,
    }
}

/// A filter button's title: its name, or what it's set to (`Branch:
/// main`, `User: me, Ann`, `Branch: main +2`).
pub fn title(kind: Kind, f: &Filter) -> String {
    let values: Vec<String> = match kind {
        Kind::Branch => f.branches.clone(),
        Kind::User => {
            f.me.then(|| "me".to_string())
                .into_iter()
                .chain(f.users.iter().cloned())
                .collect()
        }
        Kind::Date => f.since.as_ref().map(Since::title).into_iter().collect(),
        Kind::Paths => f.paths.clone(),
    };
    match values.as_slice() {
        [] => kind.name().to_string(),
        [one] => format!("{}: {one}", kind.name()),
        [one, two] if one.len() + two.len() < 24 => format!("{}: {one}, {two}", kind.name()),
        [one, rest @ ..] => format!("{}: {one} +{}", kind.name(), rest.len()),
    }
}

/// Values separated by commas, trimmed, the empty ones dropped.
pub fn split_values(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for v in text.split(',').map(str::trim).filter(|v| !v.is_empty()) {
        if !out.iter().any(|o| o == v) {
            out.push(v.to_string());
        }
    }
    out
}

/// The text with its last value (after the last comma) replaced by
/// `value`, ready for the next one.
pub fn complete_last(text: &str, value: &str) -> String {
    let head = text.rsplit_once(',').map_or("", |(h, _)| h);
    if head.trim().is_empty() {
        format!("{value}, ")
    } else {
        format!("{}, {value}, ", head.trim_end())
    }
}

/// The known values matching what's typed last (any case), not already
/// in the text, at most a dozen.
pub fn suggestions(known: &[String], text: &str) -> Vec<String> {
    let typed = split_values(text);
    let last = text.rsplit(',').next().unwrap_or("").trim().to_lowercase();
    known
        .iter()
        .filter(|k| !typed.iter().any(|t| t == *k) || k.to_lowercase() == last)
        .filter(|k| k.to_lowercase().contains(&last))
        .take(12)
        .cloned()
        .collect()
}

/// A day as `YYYY-MM-DD`: its days since 1970-01-01.
pub fn parse_day(s: &str) -> Option<i64> {
    let mut it = s.trim().splitn(3, '-');
    let y: i64 = it.next()?.parse().ok()?;
    let m: i64 = it.next()?.parse().ok()?;
    let d: i64 = it.next()?.parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || !(1900..=9999).contains(&y) {
        return None;
    }
    // Howard Hinnant's days_from_civil.
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

/// A Select… dialog open, and what to read from it.
pub struct OpenDialog {
    pub kind: Kind,
    pub overlay: WidgetId,
    pub choice: Rc<std::cell::Cell<Option<usize>>>,
    /// The values' field (From for dates), To's field, or the tree.
    pub field: WidgetId,
    pub second: Option<WidgetId>,
    /// Select in Tree… (the tree is `field`).
    pub in_tree: bool,
    /// Select…'s known values, those matching the field's text (the
    /// list shows them), and the text they're for.
    pub known: Vec<String>,
    pub matches: Rc<RefCell<Vec<String>>>,
    pub matched: String,
}

impl OpenDialog {
    /// The list follows the field (typed in, or a value put in from the
    /// list): its matches found again when the text changed.
    pub fn sync_suggestions(&mut self, tree: &mut WidgetTree) {
        let Some(list) = self
            .second
            .filter(|_| !self.in_tree && self.kind != Kind::Date)
        else {
            return;
        };
        let text = tree
            .get_mut_quiet::<TextField>(self.field)
            .map(|t| t.text().to_string())
            .unwrap_or_default();
        if text == self.matched {
            return;
        }
        *self.matches.borrow_mut() = suggestions(&self.known, &text);
        self.matched = text;
        let n = self.matches.borrow().len();
        if let Some(l) = tree.get_mut::<ListView>(list) {
            l.set_rows(n);
        }
        let f = tree.frame(list);
        tree.invalidate(f);
    }
}

/// The dialogs' buttons: Cancel, OK (the default).
const BUTTONS: [&str; 2] = ["Cancel", "OK"];
const OK: usize = 1;

fn column(gap: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Column,
        gap: oxide_ui::kit::taffy::Size {
            width: LengthPercentage::length(0.0),
            height: LengthPercentage::length(gap),
        },
        ..Default::default()
    }
}

/// Select… for branches, users or paths: a field of values separated by
/// commas (the filter's now), the known ones matching the last listed
/// under it; a click on one puts it in.
pub fn select_values(
    tree: &mut WidgetTree,
    kind: Kind,
    filter: &Filter,
    known: Vec<String>,
) -> OpenDialog {
    let (title, now) = match kind {
        Kind::Branch => ("Select Branches", filter.branches.clone()),
        Kind::User => (
            "Select Users",
            filter
                .me
                .then(|| "me".to_string())
                .into_iter()
                .chain(filter.users.iter().cloned())
                .collect(),
        ),
        _ => ("Select Paths", filter.paths.clone()),
    };
    let text = if now.is_empty() {
        String::new()
    } else {
        format!("{}, ", now.join(", "))
    };
    let fields: Rc<RefCell<Option<(WidgetId, WidgetId)>>> = Rc::default();
    let matches: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(suggestions(&known, &text)));
    let (f, matches_in, text_in) = (fields.clone(), matches.clone(), text.clone());
    let (overlay, choice) = Dialog::show_with(
        tree,
        title,
        &["Values separated by commas"],
        Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
            let col = tree.add_child(
                body,
                Panel::new(Style {
                    size: oxide_ui::kit::taffy::Size {
                        width: Dimension::length(360.0),
                        height: Dimension::auto(),
                    },
                    margin: oxide_ui::kit::taffy::Rect {
                        left: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
                        right: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
                        top: oxide_ui::kit::taffy::LengthPercentageAuto::length(10.0),
                        bottom: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
                    },
                    ..column(6.0)
                }),
            );
            // The list follows the field in `sync_suggestions`.
            let mut field = TextField::new("");
            field.set_text(text_in.clone());
            let field = tree.add_child(col, field);
            let shown = matches_in.clone();
            let picked = matches_in.clone();
            let n = matches_in.borrow().len();
            let list_box = tree.add_child(
                col,
                Panel::new(Style {
                    size: oxide_ui::kit::taffy::Size {
                        width: Dimension::percent(1.0),
                        height: Dimension::length(180.0),
                    },
                    ..Default::default()
                }),
            );
            let list = tree.add_child(
                list_box,
                ListView::new(n, move |i| {
                    shown.borrow().get(i).cloned().unwrap_or_default()
                })
                .labeled("Suggestions")
                .on_select(move |cx, i| {
                    let Some(value) = picked.borrow().get(i).cloned() else {
                        return;
                    };
                    if let Some(t) = cx.widget_mut::<TextField>(field) {
                        let next = complete_last(t.text(), &value);
                        let end = next.len();
                        t.set_text(next);
                        t.select(end..end);
                    }
                    if let Some(r) = cx.widget_frame(field) {
                        cx.invalidate(r);
                    }
                    cx.focus(field);
                }),
            );
            tree.set_focus(Some(field));
            *f.borrow_mut() = Some((field, list));
        })),
        &BUTTONS,
        OK,
        0,
    );
    let (field, list) = fields.borrow().expect("the dialog's form was built");
    OpenDialog {
        kind,
        overlay,
        choice,
        field,
        second: Some(list),
        in_tree: false,
        known,
        matches,
        matched: text,
    }
}

/// Select… for dates: a period, From and To (`YYYY-MM-DD`; either
/// empty).
pub fn select_period(tree: &mut WidgetTree, filter: &Filter) -> OpenDialog {
    let (from, to) = match &filter.since {
        Some(Since::Range(a, b)) => (a.clone().unwrap_or_default(), b.clone().unwrap_or_default()),
        _ => (String::new(), String::new()),
    };
    let fields: Rc<RefCell<Option<(WidgetId, WidgetId)>>> = Rc::default();
    let f = fields.clone();
    let (overlay, choice) = Dialog::show_with(
        tree,
        "Select Period",
        &["Dates as YYYY-MM-DD; leave one empty for no limit"],
        Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
            let col = tree.add_child(
                body,
                Panel::new(Style {
                    size: oxide_ui::kit::taffy::Size {
                        width: Dimension::length(260.0),
                        height: Dimension::auto(),
                    },
                    margin: oxide_ui::kit::taffy::Rect {
                        left: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
                        right: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
                        top: oxide_ui::kit::taffy::LengthPercentageAuto::length(10.0),
                        bottom: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
                    },
                    ..column(4.0)
                }),
            );
            let mut ids = Vec::new();
            for (name, value) in [("From", from), ("To", to)] {
                tree.add_child(col, Label::new(name).color(theme::UI_TEXT_SECONDARY));
                let mut field = TextField::new("YYYY-MM-DD");
                field.set_text(value);
                ids.push(tree.add_child(col, field));
            }
            tree.set_focus(Some(ids[0]));
            *f.borrow_mut() = Some((ids[0], ids[1]));
        })),
        &BUTTONS,
        OK,
        0,
    );
    let (from, to) = fields.borrow().expect("the dialog's form was built");
    OpenDialog {
        kind: Kind::Date,
        overlay,
        choice,
        field: from,
        second: Some(to),
        in_tree: false,
        known: Vec::new(),
        matches: Rc::default(),
        matched: String::new(),
    }
}

/// Select in Tree…: the repository's folders and files with checkboxes
/// (RustRover's "Select Paths to Filter by"), the filter's paths checked
/// where they're loaded.
pub fn select_in_tree(tree: &mut WidgetTree, root: &Path, filter: &Filter) -> OpenDialog {
    // One level, the rest read as folders open: a repository's whole
    // tree (its build output too) would hold the window up.
    let rules = oxide_ui::tree::ScanRules {
        hidden: vec![".git".into()],
        ..Default::default()
    };
    let mut files = oxide_ui::tree::FileTree::scan_shallow(root, &rules)
        .expect("a one-level scan doesn't fail");
    // The filter's paths, their folders read down to them first (the
    // view sizes itself to the tree it's given).
    let checked: Vec<u32> = filter
        .paths
        .iter()
        .filter_map(|p| {
            let mut id = 0u32;
            for part in p.split('/') {
                files.load(id, &rules);
                id = files.nodes[id as usize]
                    .children
                    .iter()
                    .copied()
                    .find(|&c| *files.nodes[c as usize].name == *part)?;
            }
            Some(id)
        })
        .collect();
    let mut view = oxide_ui::tree::TreeView::new(files).checkable();
    view.set_scan_rules(rules.clone());
    view.set_hide_root(true);
    for id in checked {
        view.set_checked(id, true);
    }
    let cell: Rc<std::cell::Cell<Option<WidgetId>>> = Rc::default();
    let c = cell.clone();
    let view = RefCell::new(Some(view));
    let (overlay, choice) = Dialog::show_with(
        tree,
        "Select Paths to Filter by",
        &[],
        Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
            let frame = tree.add_child(
                body,
                Panel::new(Style {
                    size: oxide_ui::kit::taffy::Size {
                        width: Dimension::length(460.0),
                        height: Dimension::length(360.0),
                    },
                    ..Default::default()
                })
                .focus_frame(),
            );
            if let Some(v) = view.borrow_mut().take() {
                let id = tree.add_child(frame, v);
                tree.set_focus(Some(id));
                c.set(Some(id));
            }
        })),
        &BUTTONS,
        OK,
        0,
    );
    OpenDialog {
        kind: Kind::Paths,
        overlay,
        choice,
        field: cell.get().expect("the dialog's tree was built"),
        second: None,
        in_tree: true,
        known: Vec::new(),
        matches: Rc::default(),
        matched: String::new(),
    }
}

/// What an OK'd dialog sets: the filter changed from what it shows.
pub fn read(d: &OpenDialog, tree: &mut WidgetTree, root: &Path, f: &mut Filter) {
    if d.in_tree {
        if let Some(v) = tree.get_mut_quiet::<oxide_ui::tree::TreeView>(d.field) {
            f.paths = v
                .checked_paths()
                .into_iter()
                .filter_map(|p| relative(root, &p))
                .collect();
        }
        return;
    }
    let text = |tree: &mut WidgetTree, id: WidgetId| {
        tree.get_mut_quiet::<TextField>(id)
            .map(|t| t.text().to_string())
            .unwrap_or_default()
    };
    match d.kind {
        Kind::Branch => f.branches = split_values(&text(tree, d.field)),
        Kind::User => {
            let mut users = split_values(&text(tree, d.field));
            f.me = users.iter().any(|u| u == "me");
            users.retain(|u| u != "me");
            f.users = users;
        }
        Kind::Paths => f.paths = split_values(&text(tree, d.field)),
        Kind::Date => {
            let day = |s: String| parse_day(&s).map(|_| s.trim().to_string());
            let from = day(text(tree, d.field));
            let to = d.second.and_then(|s| day(text(tree, s)));
            f.since = (from.is_some() || to.is_some()).then_some(Since::Range(from, to));
        }
    }
}

/// `p` relative to `root`, with `/` (git's pathspec).
fn relative(root: &Path, p: &Path) -> Option<String> {
    let rel = p.strip_prefix(root).ok()?;
    let s = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/");
    (!s.is_empty()).then_some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choices() -> Choices {
        Choices {
            locals: vec!["main".into(), "phase-1".into()],
            remotes: vec!["origin/main".into(), "origin/phase-1".into()],
            favorites: vec!["main".into(), "origin/main".into()],
            users: vec!["Ann".into(), "Bob".into()],
            folders: vec!["crates".into(), "docs".into()],
        }
    }

    fn titles(entries: &[MenuEntry]) -> Vec<String> {
        entries
            .iter()
            .map(|e| match e {
                MenuEntry::Item(r) => r.title.clone(),
                MenuEntry::Separator => "—".into(),
            })
            .collect()
    }

    /// RustRover's Branch menu: Select…, Favorites, HEAD and the starred
    /// branches, then Local and each remote as submenus.
    #[test]
    fn the_branch_menu_is_rustrovers() {
        let m = menu(Kind::Branch, &choices());
        assert_eq!(
            titles(&m.entries),
            [
                "Select…",
                "Favorites",
                "HEAD",
                "main",
                "origin/main",
                "—",
                "Local",
                "origin/…"
            ]
        );
        let MenuEntry::Item(local) = &m.entries[6] else {
            panic!()
        };
        assert_eq!(titles(&local.submenu), ["main", "phase-1"]);
        let MenuEntry::Item(star) = &local.submenu[0] else {
            panic!()
        };
        assert!(star.icon.is_some(), "a favourite starred");
        // Choosing a named row filters to it; Favorites to all of them.
        let mut f = Filter::default();
        let MenuEntry::Item(phase) = &local.submenu[1] else {
            panic!()
        };
        assert!(apply(Kind::Branch, phase.id, &m.names, &choices(), &mut f));
        assert_eq!(f.branches, ["phase-1"]);
        assert!(apply(Kind::Branch, SECOND, &m.names, &choices(), &mut f));
        assert_eq!(f.branches, ["main", "origin/main"]);
        assert_eq!(title(Kind::Branch, &f), "Branch: main, origin/main");
        assert!(apply(Kind::Branch, CLEAR, &m.names, &choices(), &mut f));
        assert_eq!(title(Kind::Branch, &f), "Branch");
        assert!(!apply(Kind::Branch, SELECT, &m.names, &choices(), &mut f));
    }

    #[test]
    fn the_other_menus() {
        let c = choices();
        assert_eq!(titles(&menu(Kind::User, &c).entries), ["Select…", "me"]);
        assert_eq!(
            titles(&menu(Kind::Date, &c).entries),
            ["Select…", "Last 24 hours", "Last 7 days"]
        );
        assert_eq!(
            titles(&menu(Kind::Paths, &c).entries),
            ["Select…", "Select in Tree…"]
        );
        let mut f = Filter::default();
        apply(Kind::User, SECOND, &[], &c, &mut f);
        assert!(f.me);
        assert_eq!(title(Kind::User, &f), "User: me");
        apply(Kind::Date, THIRD, &[], &c, &mut f);
        assert_eq!(title(Kind::Date, &f), "Date: Last 7 days");
        f.paths = vec!["crates".into(), "docs".into(), "tools".into()];
        assert_eq!(title(Kind::Paths, &f), "Paths: crates +2");
    }

    #[test]
    fn values_are_split_completed_and_suggested() {
        assert_eq!(split_values(" main, ,phase-1 , main"), ["main", "phase-1"]);
        assert_eq!(complete_last("main, ph", "phase-1"), "main, phase-1, ");
        assert_eq!(complete_last("ph", "phase-1"), "phase-1, ");
        let known: Vec<String> = vec!["main".into(), "phase-1".into(), "origin/main".into()];
        assert_eq!(suggestions(&known, "main, MA"), ["origin/main"]);
        assert_eq!(suggestions(&known, ""), known);
    }

    #[test]
    fn days_parse() {
        assert_eq!(parse_day("1970-01-01"), Some(0));
        assert_eq!(parse_day("2026-11-27"), Some(20_784));
        assert_eq!(parse_day("2026-13-01"), None);
        assert_eq!(parse_day("soon"), None);
    }
}

#[cfg(test)]
mod dialog_tests {
    use super::*;
    use winit::event::MouseButton;

    /// Select in Tree… (D-436): a click on a row's box checks it; OK reads
    /// the checked paths, relative to the repository.
    #[test]
    fn select_in_tree_checks_paths() {
        let dir = std::env::temp_dir().join(format!("oxide-paths-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("crates")).unwrap();
        std::fs::create_dir_all(dir.join("docs")).unwrap();
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let d = select_in_tree(&mut tree, &dir, &Filter::default());
        let mut text = oxide_render::TextSystem::new();
        tree.layout((1000.0, 800.0), 1.0, &mut text);
        let mut scene = oxide_render::Scene::new(1.0);
        tree.paint(&mut scene, &mut text);
        let f = tree.frame(d.field);
        // The second row (docs): its box after the chevron.
        let rh = oxide_ui::tree::row_height();
        let at = (f.x + 8.0 + 18.0 + 7.0, f.y + rh * 1.5);
        tree.mouse_down(at, MouseButton::Left, 1);
        tree.mouse_up(at, MouseButton::Left);
        let mut filter = Filter::default();
        read(&d, &mut tree, &dir, &mut filter);
        assert_eq!(filter.paths, ["docs"]);
        tree.close_overlay(d.overlay);
        // A nested path the filter has: checked, its folder read for it.
        std::fs::create_dir_all(dir.join("crates/inner")).unwrap();
        let had = Filter {
            paths: vec!["crates/inner".into()],
            ..Default::default()
        };
        let d = select_in_tree(&mut tree, &dir, &had);
        let mut filter = Filter::default();
        read(&d, &mut tree, &dir, &mut filter);
        assert_eq!(filter.paths, ["crates/inner"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
