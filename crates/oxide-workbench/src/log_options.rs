//! The Git log's View Options (S24, IntelliJ's eye in the log's
//! toolbar): **Compact References View**, **Show Tag Names**, **Show
//! Commit Timestamp**, **Show Changes to Parents** (merges), **Columns**
//! (Author, Date, Hash), **Highlight** (My Commits, Merge Commits, Current
//! Branch) and **Show Diff Preview** (a file selected in a commit's
//! changes previewed in one diff tab). Each is a setting (Settings ▸
//! Version Control ▸ Git ▸ Log), and every commit list follows them.

use std::cell::Cell;
use std::rc::Rc;

use oxide_ui::kit::widgets::{ContextMenu, MenuEntry, MenuRow};
use oxide_ui::kit::{WidgetId, WidgetTree};

use crate::log::LogOptions;
use crate::settings::{Scope, SettingDef};
use crate::{Workbench, git, merge_review};

pub const COMPACT_KEY: &str = "vcs.log_compact_refs";
pub const TAGS_KEY: &str = "vcs.log_tag_names";
pub const COMMIT_TIME_KEY: &str = "vcs.log_commit_time";
pub const AUTHOR_KEY: &str = "vcs.log_column_author";
pub const DATE_KEY: &str = "vcs.log_column_date";
pub const HASH_KEY: &str = "vcs.log_column_hash";
pub const MINE_KEY: &str = "vcs.log_highlight_mine";
pub const MERGES_KEY: &str = "vcs.log_highlight_merges";
pub const BRANCH_KEY: &str = "vcs.log_highlight_branch";
pub const PREVIEW_KEY: &str = "vcs.log_diff_preview";

const PAGE: &str = "Version Control/Git";

pub fn settings() -> Vec<SettingDef> {
    let b = |key, title, default| SettingDef::bool(key, title, PAGE, default).section("Log");
    vec![
        b(COMPACT_KEY, "Compact references view", false)
            .help("Each commit's first branch or tag, and how many more, rather than all of them."),
        b(TAGS_KEY, "Show tag names", true),
        b(COMMIT_TIME_KEY, "Show commit timestamp", false)
            .help("The date column says when each commit was made, rather than when it was authored (they differ for rebased and cherry-picked commits)."),
        b(AUTHOR_KEY, "Show the Author column", true),
        b(DATE_KEY, "Show the Date column", true),
        b(HASH_KEY, "Show the Hash column", false),
        b(MINE_KEY, "Highlight my commits", true),
        b(MERGES_KEY, "Highlight merge commits", true),
        b(BRANCH_KEY, "Highlight the current branch", false),
        b(PREVIEW_KEY, "Show diff preview", false)
            .help("Selecting a file in a commit's changes shows its diff in a preview tab, replaced by the next one."),
    ]
}

/// The menu's rows.
const COMPACT: usize = 0;
const TAGS: usize = 1;
const COMMIT_TIME: usize = 2;
const PARENTS: usize = 3;
const AUTHOR: usize = 10;
const DATE: usize = 11;
const HASH: usize = 12;
const MINE: usize = 20;
const MERGES: usize = 21;
const BRANCH: usize = 22;
const PREVIEW: usize = 30;

/// The menu open: its overlay and the row chosen.
pub(crate) type OptionsMenu = (WidgetId, Rc<Cell<Option<usize>>>);

fn key_of(row: usize) -> Option<&'static str> {
    Some(match row {
        COMPACT => COMPACT_KEY,
        TAGS => TAGS_KEY,
        COMMIT_TIME => COMMIT_TIME_KEY,
        AUTHOR => AUTHOR_KEY,
        DATE => DATE_KEY,
        HASH => HASH_KEY,
        MINE => MINE_KEY,
        MERGES => MERGES_KEY,
        BRANCH => BRANCH_KEY,
        PREVIEW => PREVIEW_KEY,
        _ => return None,
    })
}

impl Workbench {
    /// The options as the settings say.
    fn log_options(&self) -> LogOptions {
        let s = &self.settings;
        LogOptions {
            compact_refs: s.bool(COMPACT_KEY),
            tag_names: s.bool(TAGS_KEY),
            commit_time: s.bool(COMMIT_TIME_KEY),
            author: s.bool(AUTHOR_KEY),
            date: s.bool(DATE_KEY),
            hash: s.bool(HASH_KEY),
            mine: s.bool(MINE_KEY),
            merges: s.bool(MERGES_KEY),
            branch: s.bool(BRANCH_KEY),
        }
    }

    /// Each frame: the options into the lists when they change; the menu's
    /// choice.
    pub(crate) fn run_log_options(&mut self, tree: &mut WidgetTree) {
        let o = self.log_options();
        let cell = self.git_log.look.options.clone();
        if cell.get() != o {
            let times_now = o.commit_time && !cell.get().commit_time;
            cell.set(o);
            self.git_log.redraw_lists(tree);
            if times_now {
                self.load_commit_times();
            }
        }
        if let Some((menu, chosen)) = self.log_options_menu.take() {
            match chosen.get() {
                Some(row) => {
                    tree.close_overlay(menu);
                    self.choose_log_option(tree, row);
                }
                None if tree.is_overlay(menu) => self.log_options_menu = Some((menu, chosen)),
                None => {}
            }
        }
    }

    /// The log's View Options menu at `at`.
    pub(crate) fn show_log_options(&mut self, tree: &mut WidgetTree, at: (f32, f32)) {
        let s = &self.settings;
        let row = |title: &str, id: usize, on: bool| -> MenuEntry {
            let r = MenuRow::new(title, id);
            if on {
                r.icon(oxide_ui::icons::actions_checked()).into()
            } else {
                r.into()
            }
        };
        let entries = vec![
            row("Compact References View", COMPACT, s.bool(COMPACT_KEY)),
            row("Show Tag Names", TAGS, s.bool(TAGS_KEY)),
            row(
                "Show Commit Timestamp",
                COMMIT_TIME,
                s.bool(COMMIT_TIME_KEY),
            ),
            row(
                "Show Changes to Parents",
                PARENTS,
                s.bool(merge_review::PARENTS_KEY),
            ),
            MenuEntry::Separator,
            MenuRow::submenu(
                "Columns",
                vec![
                    row("Author", AUTHOR, s.bool(AUTHOR_KEY)),
                    row("Date", DATE, s.bool(DATE_KEY)),
                    row("Hash", HASH, s.bool(HASH_KEY)),
                ],
            )
            .into(),
            MenuRow::submenu(
                "Highlight",
                vec![
                    row("My Commits", MINE, s.bool(MINE_KEY)),
                    row("Merge Commits", MERGES, s.bool(MERGES_KEY)),
                    row("Current Branch", BRANCH, s.bool(BRANCH_KEY)),
                ],
            )
            .into(),
            MenuEntry::Separator,
            row("Show Diff Preview", PREVIEW, s.bool(PREVIEW_KEY)),
        ];
        let chosen: Rc<Cell<Option<usize>>> = Rc::default();
        let menu = ContextMenu::show(tree, entries, at, chosen.clone());
        self.log_options_menu = Some((menu, chosen));
    }

    /// A row chosen: its option flipped.
    pub(crate) fn choose_log_option(&mut self, tree: &mut WidgetTree, row: usize) {
        if row == PARENTS {
            self.flip_changes_to_parents(tree);
            return;
        }
        let Some(key) = key_of(row) else {
            return;
        };
        let on = !self.settings.bool(key);
        self.settings
            .set(key, Some(serde_json::Value::from(on)), Scope::Global);
        self.save_settings();
        self.run_log_options(tree);
    }

    /// When each listed commit was committed (Show Commit Timestamp), off
    /// the UI thread.
    pub(crate) fn load_commit_times(&mut self) {
        if !self.settings.bool(COMMIT_TIME_KEY) || self.git.repo.is_none() {
            return;
        }
        for root in self.git.roots() {
            self.git.spawn_at(&root, |root| {
                let out = oxide_git::cli::git(root, &["log", "--all", "-n2000", "--format=%H %ct"]);
                git::Done::CommitTimes(
                    out.unwrap_or_default()
                        .lines()
                        .filter_map(|l| {
                            let (id, t) = l.split_once(' ')?;
                            Some((id.to_string(), t.trim().parse().ok()?))
                        })
                        .collect(),
                )
            });
        }
    }

    /// The user's email (Highlight ▸ My Commits), read once.
    pub(crate) fn load_log_user(&mut self) {
        if self.git.repo.is_none() || self.log_user_asked {
            return;
        }
        self.log_user_asked = true;
        self.git.spawn(|root| {
            git::Done::LogUser(
                oxide_git::cli::git(root, &["config", "user.email"])
                    .unwrap_or_default()
                    .trim()
                    .to_string(),
            )
        });
    }

    /// A file selected in a changes tree: its diff in the preview tab,
    /// when Show Diff Preview is on.
    pub(crate) fn preview_log_file(
        &mut self,
        tree: &mut WidgetTree,
        changes: WidgetId,
    ) -> Option<crate::log::Request> {
        if !self.settings.bool(PREVIEW_KEY) {
            return None;
        }
        let r = self.git_log.preview_request(tree, changes)?;
        self.preview_next = Some(changes);
        Some(r)
    }

    /// A diff opened while previewing: the preview before it closed, the
    /// focus back in the changes.
    pub(crate) fn preview_opened(&mut self, tree: &mut WidgetTree, container: WidgetId) {
        let Some(changes) = self.preview_next.take() else {
            return;
        };
        if let Some(old) = self.log_preview.replace(container)
            && old != container
            && self.editors.docs.iter().any(|d| d.editor == old)
        {
            self.close_tab(tree, old);
        }
        tree.set_focus(Some(changes));
    }
}
