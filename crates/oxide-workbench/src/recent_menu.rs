//! File ▸ Recent Projects (IntelliJ's, D-1072): the recently opened
//! projects (`state::recent`), newest first, each an action that opens it
//! as the welcome screen's list does, and Clear Recent Projects. Built
//! again when the list changes, in every window (another window opening a
//! project changes it), looked at once a second. The Dock icon's menu
//! lists the same projects (`dock_projects`).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use oxide_ui::kit::{Action, ActionRegistry, MenuBar, MenuItem};

/// Clear Recent Projects: the list emptied (the projects aren't touched).
pub const CLEAR: Action = Action::new("ide.clearRecentProjects");
/// The projects' actions: this and the place in the list.
const PREFIX: &str = "ide.openRecentProject.";
/// The submenu's title, IntelliJ's.
pub const TITLE: &str = "Recent Projects";
/// How many it lists.
const SHOWN: usize = 15;
/// How often the list is looked at.
const EVERY: Duration = Duration::from_secs(1);

/// A window's Recent Projects submenu, as last built.
#[derive(Default)]
pub struct RecentMenu {
    shown: Option<Vec<PathBuf>>,
    checked: Option<Instant>,
}

impl RecentMenu {
    /// The submenu and its actions, when the list changed (or the first
    /// time): `this`, the window's own project, left out. Whether they
    /// changed (the window's menu is built again).
    pub fn install(
        &mut self,
        registry: &mut ActionRegistry,
        menu: &mut Option<MenuBar>,
        this: Option<&Path>,
    ) -> bool {
        if self.checked.is_some_and(|t| t.elapsed() < EVERY) {
            return false;
        }
        self.checked = Some(Instant::now());
        let list = projects(crate::state::recent(), this);
        if self.shown.as_ref() == Some(&list) {
            return false;
        }
        let home = std::env::var_os("HOME").map(PathBuf::from);
        registry
            .entries
            .retain(|e| !e.action.as_str().starts_with(PREFIX));
        let titles = titles(&list, home.as_deref(), true);
        let mut items: Vec<MenuItem> = Vec::new();
        for (i, title) in titles.into_iter().enumerate() {
            let a = action(i);
            registry.register_owned(a.clone(), title);
            items.push(MenuItem::Action(a));
        }
        if registry.title(&CLEAR).is_none() {
            registry.register_owned(CLEAR, "Clear Recent Projects".to_string());
        }
        if !items.is_empty() {
            items.push(MenuItem::Separator);
        }
        items.push(MenuItem::Action(CLEAR));
        if let Some(bar) = menu {
            place(bar, items);
        }
        self.shown = Some(list);
        true
    }

    /// The project `action` opens, if it's one of the list's.
    pub fn project(&self, action: &Action) -> Option<PathBuf> {
        let i: usize = action.as_str().strip_prefix(PREFIX)?.parse().ok()?;
        self.shown.as_ref()?.get(i).cloned()
    }

    /// Whether `action` is the submenu's (enabled: Clear while there's
    /// something to clear).
    pub fn validate(&self, action: &Action) -> Option<bool> {
        if *action == CLEAR {
            return Some(self.shown.as_ref().is_some_and(|l| !l.is_empty()));
        }
        self.project(action).map(|_| true)
    }

    /// Clear Recent Projects: each project shown forgotten (the window's
    /// own stays first in the list), and the submenu built again. Those
    /// forgotten.
    pub fn clear(&mut self) -> Vec<PathBuf> {
        let gone = self.shown.take().unwrap_or_default();
        for p in &gone {
            let _ = crate::state::forget(p);
        }
        self.checked = None;
        gone
    }
}

fn action(i: usize) -> Action {
    Action(std::borrow::Cow::Owned(format!("{PREFIX}{i}")))
}

/// The submenu in File, after Open… (IntelliJ's place), replacing the one
/// there.
fn place(bar: &mut MenuBar, items: Vec<MenuItem>) {
    let Some(file) = bar.menus.iter_mut().find(|m| m.title == "File") else {
        return;
    };
    let submenu = MenuItem::Submenu(oxide_ui::kit::Menu::new(TITLE, items));
    if let Some(at) = file
        .items
        .iter()
        .position(|i| matches!(i, MenuItem::Submenu(m) if m.title == TITLE))
    {
        file.items[at] = submenu;
        return;
    }
    let at = file
        .items
        .iter()
        .position(|i| matches!(i, MenuItem::Action(a) if *a == crate::OPEN_PROJECT))
        .map_or(0, |i| i + 1);
    file.items.insert(at, submenu);
}

/// The projects to list: the recent ones but `this`, at most `SHOWN`.
pub fn projects(recent: Vec<PathBuf>, this: Option<&Path>) -> Vec<PathBuf> {
    recent
        .into_iter()
        .filter(|p| Some(p.as_path()) != this)
        .take(SHOWN)
        .collect()
}

/// Each project's title: its folder's name, with where it is (`~` for the
/// home folder) after it when `with_path`; without, the name alone unless
/// another has the same name, then where it is too.
pub fn titles(paths: &[PathBuf], home: Option<&Path>, with_path: bool) -> Vec<String> {
    let name = |p: &PathBuf| {
        p.file_name().map_or_else(
            || p.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        )
    };
    let place = |p: &PathBuf| {
        let dir = p.parent().unwrap_or(p);
        match home.and_then(|h| dir.strip_prefix(h).ok()) {
            Some(rel) if rel.as_os_str().is_empty() => "~".to_string(),
            Some(rel) => format!("~/{}", rel.display()),
            None => dir.display().to_string(),
        }
    };
    paths
        .iter()
        .map(|p| {
            let n = name(p);
            let twin = paths.iter().filter(|q| name(q) == n).count() > 1;
            if with_path || twin {
                format!("{n} — {}", place(p))
            } else {
                n
            }
        })
        .collect()
}

/// The Dock icon's menu (D-1072): the recent projects, each its title
/// (names, where they are only to tell two apart) and path.
pub fn dock_projects() -> Vec<(String, String)> {
    let list = projects(crate::state::recent(), None);
    let home = std::env::var_os("HOME").map(PathBuf::from);
    titles(&list, home.as_deref(), false)
        .into_iter()
        .zip(list.iter().map(|p| p.to_string_lossy().into_owned()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_say_where_and_tell_twins_apart() {
        let home = Path::new("/Users/u");
        let list = vec![
            PathBuf::from("/Users/u/Development/app"),
            PathBuf::from("/Users/u/Work/app"),
            PathBuf::from("/Users/u/site"),
            PathBuf::from("/opt/tool"),
        ];
        assert_eq!(
            titles(&list, Some(home), true),
            [
                "app — ~/Development",
                "app — ~/Work",
                "site — ~",
                "tool — /opt"
            ]
        );
        // The Dock's: names, and where only for the two apps.
        assert_eq!(
            titles(&list, Some(home), false),
            ["app — ~/Development", "app — ~/Work", "site", "tool"]
        );
    }

    #[test]
    fn the_window_s_own_project_is_left_out_and_the_list_is_short() {
        let recent: Vec<PathBuf> = (0..20).map(|i| PathBuf::from(format!("/p/{i}"))).collect();
        let shown = projects(recent, Some(Path::new("/p/0")));
        assert_eq!(shown.len(), SHOWN);
        assert_eq!(shown[0], PathBuf::from("/p/1"));
    }

    /// The submenu goes after Open… and is replaced when built again; its
    /// actions name the projects listed.
    #[test]
    fn the_submenu_follows_open_and_maps_its_actions() {
        let mut bar = MenuBar {
            menus: vec![oxide_ui::kit::Menu::new(
                "File",
                vec![
                    MenuItem::Action(crate::NEW_PROJECT),
                    MenuItem::Action(crate::OPEN_PROJECT),
                    MenuItem::Action(crate::CLOSE_PROJECT),
                ],
            )],
        };
        place(&mut bar, vec![MenuItem::Action(CLEAR)]);
        place(
            &mut bar,
            vec![MenuItem::Action(action(0)), MenuItem::Action(CLEAR)],
        );
        let file = &bar.menus[0].items;
        assert_eq!(file.len(), 4, "replaced, not added again");
        assert!(matches!(&file[2], MenuItem::Submenu(m) if m.title == TITLE && m.items.len() == 2));
        let menu = RecentMenu {
            shown: Some(vec![PathBuf::from("/p/a"), PathBuf::from("/p/b")]),
            checked: None,
        };
        assert_eq!(menu.project(&action(1)), Some(PathBuf::from("/p/b")));
        assert_eq!(menu.project(&action(2)), None);
        assert_eq!(menu.project(&crate::OPEN_PROJECT), None);
        assert_eq!(menu.validate(&CLEAR), Some(true));
        assert_eq!(menu.validate(&crate::OPEN_PROJECT), None);
    }
}
