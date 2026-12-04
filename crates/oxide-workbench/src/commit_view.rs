//! The Commit window's View Options (S24, IntelliJ's): **Group By ▸
//! Directory, Module, Repository**, **Show Ignored Files** and **Show
//! Commit Controls** in the toolbar's eye menu; and what double-click (or
//! Enter) on a file does, **Show Diff** or **Show Source**. Modules are
//! the folders holding a project file the active profile names (its
//! project reload's: `Cargo.toml`, `package.json`…).

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use oxide_ui::kit::widgets::{ContextMenu, MenuEntry, MenuRow};
use oxide_ui::kit::{WidgetId, WidgetTree};

use crate::Workbench;
use crate::settings::{Scope, SettingDef};

pub const BY_DIR_KEY: &str = "vcs.group_by_directory";
pub const BY_MODULE_KEY: &str = "vcs.group_by_module";
pub const BY_REPO_KEY: &str = "vcs.group_by_repository";
pub const CONTROLS_KEY: &str = "vcs.commit_controls";
pub const DOUBLE_CLICK_KEY: &str = "vcs.commit_double_click";
pub const LOCAL_TAB_KEY: &str = "vcs.local_changes_tab";

/// The menu's rows.
const DIR: usize = 0;
const MODULE: usize = 1;
const REPO: usize = 2;
const IGNORED: usize = 3;
const CONTROLS: usize = 4;

pub fn settings() -> Vec<SettingDef> {
    vec![
        SettingDef::bool(BY_DIR_KEY, "Group changes by directory", "Version Control/Commit", false)
            .section("Changes"),
        SettingDef::bool(BY_MODULE_KEY, "Group changes by module", "Version Control/Commit", false)
            .section("Changes"),
        SettingDef::bool(CONTROLS_KEY, "Show commit controls", "Version Control/Commit", true)
            .section("Changes")
            .help("The Commit window's message, Amend and buttons; off, the window lists the changes alone."),
        SettingDef::bool(
            LOCAL_TAB_KEY,
            "Show local changes as a tab of the Git window",
            "Version Control/Commit",
            false,
        )
        .section("Changes")
        .help("The Commit window's changes, message and buttons in the Git window's Local Changes tab, and no Commit window, as IntelliJ's modal commit interface lays them out."),
        SettingDef::choice(
            DOUBLE_CLICK_KEY,
            "Double-click or Enter on a file",
            "Version Control/Commit",
            &[("diff", "Shows its diff"), ("source", "Opens its source")],
            "diff",
        )
        .section("Changes"),
    ]
}

/// The View Options menu open: its overlay and the row chosen.
pub(crate) type ViewMenu = (WidgetId, Rc<Cell<Option<usize>>>);

impl Workbench {
    /// The module roots of the changed files: each one's nearest folder
    /// (inside its repository) holding a project file the profile names.
    fn module_roots(&self) -> Vec<PathBuf> {
        let Some(names) = self.project_reload.as_ref().map(|r| r.names.clone()) else {
            return Vec::new();
        };
        let mut out: Vec<PathBuf> = Vec::new();
        for path in self.git.status.keys() {
            let stop = self
                .git
                .root_of(path)
                .unwrap_or_else(|| self.root_dir.clone());
            for dir in path.ancestors().skip(1) {
                if !dir.starts_with(&stop) {
                    break;
                }
                if names.iter().any(|n| dir.join(n).is_file()) {
                    if !out.iter().any(|o| o == dir) {
                        out.push(dir.to_path_buf());
                    }
                    break;
                }
            }
        }
        out.sort();
        out
    }

    /// The Commit window's view as the settings say.
    /// Only when the settings or the status changed (it runs each frame;
    /// finding modules looks at the disk).
    pub(crate) fn sync_commit_view(&mut self, tree: &mut WidgetTree) {
        let key = (self.settings.version(), self.git.status_generation);
        if self.commit_view_seen == Some(key) {
            return;
        }
        self.commit_view_seen = Some(key);
        let modules = if self.settings.bool(BY_MODULE_KEY) {
            self.module_roots()
        } else {
            Vec::new()
        };
        self.sync_local_changes_tab(tree);
        self.commit.set_view(
            tree,
            self.settings.bool(BY_DIR_KEY),
            modules,
            self.settings.text(DOUBLE_CLICK_KEY) == "source",
            self.settings.bool(CONTROLS_KEY),
        );
    }

    /// Local Changes as a tab (S24): the Commit window's content moved
    /// into the Git window's tab, and the Commit window gone; or back.
    pub(crate) fn sync_local_changes_tab(&mut self, tree: &mut WidgetTree) {
        let on = self.settings.bool(LOCAL_TAB_KEY);
        let Some(content) = self.commit.content() else {
            return;
        };
        let commit = oxide_ui::kit::Action::new("toolwindow.commit");
        match (on, self.local_changes_home) {
            (true, None) => {
                let Some(page) = self.git_log.set_local_changes(true) else {
                    return;
                };
                let Some(home) = tree.parent(content) else {
                    return;
                };
                tree.detach(content);
                tree.append(page, content);
                self.local_changes_home = Some(home);
                self.sync_available(tree, &commit);
                tree.set_needs_layout();
            }
            (false, Some(home)) => {
                self.git_log.set_local_changes(false);
                tree.detach(content);
                tree.append(home, content);
                self.local_changes_home = None;
                self.sync_available(tree, &commit);
                tree.set_needs_layout();
            }
            _ => {}
        }
    }

    /// The toolbar's eye: View Options.
    pub(crate) fn show_commit_view_options(&mut self, tree: &mut WidgetTree) {
        let check = |on: bool, row: MenuRow| {
            if on {
                row.icon(oxide_ui::icons::actions_checked())
            } else {
                row
            }
        };
        let s = &self.settings;
        let several = self.git.roots().len() > 1;
        let group = vec![
            check(s.bool(BY_DIR_KEY), MenuRow::new("Directory", DIR)).into(),
            check(s.bool(BY_MODULE_KEY), MenuRow::new("Module", MODULE))
                .enabled(self.project_reload.is_some())
                .into(),
            check(
                several && s.bool(BY_REPO_KEY),
                MenuRow::new("Repository", REPO),
            )
            .enabled(several)
            .into(),
        ];
        let entries: Vec<MenuEntry> = vec![
            MenuRow::submenu("Group By", group).into(),
            MenuEntry::Separator,
            check(
                self.commit.show_ignored(),
                MenuRow::new("Show Ignored Files", IGNORED),
            )
            .into(),
            check(
                s.bool(CONTROLS_KEY),
                MenuRow::new("Show Commit Controls", CONTROLS),
            )
            .into(),
        ];
        let at = self.commit.view_options_at(tree);
        let chosen: Rc<Cell<Option<usize>>> = Rc::default();
        let menu = ContextMenu::show(tree, entries, at, chosen.clone());
        self.commit_view_menu = Some((menu, chosen));
    }

    /// Each frame: View Options' choice.
    pub(crate) fn run_commit_view_menu(&mut self, tree: &mut WidgetTree) {
        let Some((menu, chosen)) = self.commit_view_menu.take() else {
            return;
        };
        let Some(row) = chosen.get() else {
            if tree.is_overlay(menu) {
                self.commit_view_menu = Some((menu, chosen));
            }
            return;
        };
        tree.close_overlay(menu);
        self.choose_commit_view(tree, row);
    }

    /// A View Options row chosen: its switch flipped.
    pub(crate) fn choose_commit_view(&mut self, tree: &mut WidgetTree, row: usize) {
        let flip = |wb: &mut Workbench, key: &str, scope: Scope| {
            let on = !wb.settings.bool(key);
            wb.settings
                .set(key, Some(serde_json::Value::from(on)), scope);
            wb.save_settings();
        };
        match row {
            DIR => flip(self, BY_DIR_KEY, Scope::Global),
            MODULE => flip(self, BY_MODULE_KEY, Scope::Global),
            REPO => {
                flip(self, BY_REPO_KEY, Scope::Project);
                self.sync_repo_nodes(tree);
            }
            IGNORED => {
                let on = !self.commit.show_ignored();
                self.set_show_ignored(tree, on);
            }
            CONTROLS => flip(self, CONTROLS_KEY, Scope::Global),
            _ => {}
        }
        self.sync_commit_view(tree);
    }
}
