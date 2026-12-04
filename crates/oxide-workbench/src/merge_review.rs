//! Reviewing a merge commit (S24, IntelliJ's): selected in the log, a
//! merge lists the files it changed against every parent (what was
//! resolved when it was made), each opening as its first parent's
//! version, the merge's and its second parent's side by side; or, with
//! **Show Changes to Parents** (the changes' View Options), everything it
//! changed against each parent, under a folder per parent.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use oxide_ui::kit::widgets::{ContextMenu, MenuEntry, MenuRow};
use oxide_ui::kit::{WidgetId, WidgetTree};

use crate::settings::SettingDef;
use crate::{Workbench, git, stage3};

/// Show Changes to Parents.
pub const PARENTS_KEY: &str = "vcs.log_changes_to_parents";

pub fn settings() -> Vec<SettingDef> {
    vec![
        SettingDef::bool(
            PARENTS_KEY,
            "Show changes to parents for merge commits",
            "Version Control/Git",
            false,
        )
        .section("Log")
        .help("A merge commit's changes in the log: everything it changed against each parent, rather than only the files it changed against every parent (its resolutions)."),
    ]
}

/// The View Options menu open: its overlay and the row chosen.
pub(crate) type OptionsMenu = (WidgetId, Rc<Cell<Option<usize>>>);

impl Workbench {
    /// A commit selected in the log (`history` `None`) or a tab: a merge's
    /// files asked for (whether it was one).
    pub(crate) fn select_merge(
        &mut self,
        tree: &mut WidgetTree,
        history: Option<u32>,
        at: &Path,
        id: &str,
    ) -> bool {
        let Some(parents) = self.git_log.parents_of(tree, history, id) else {
            return false;
        };
        if parents.len() < 2 {
            return false;
        }
        let id = id.to_string();
        self.git.spawn_at(at, move |root| git::Done::MergeFiles {
            history,
            result: oxide_git::cli::merge_files(root, &id, &parents),
            id,
        });
        true
    }

    /// A merge's files read: shown, as View Options says.
    pub(crate) fn merge_files_loaded(
        &mut self,
        tree: &mut WidgetTree,
        history: Option<u32>,
        id: &str,
        files: oxide_git::cli::MergeFiles,
    ) {
        let to_parents = self.settings.bool(PARENTS_KEY);
        self.git_log
            .set_merge_details(tree, history, id, files, to_parents);
    }

    /// The changes' View Options: Show Changes to Parents.
    pub(crate) fn show_details_options(&mut self, tree: &mut WidgetTree, at: (f32, f32)) {
        let mut row = MenuRow::new("Show Changes to Parents", 0);
        if self.settings.bool(PARENTS_KEY) {
            row = row.icon(oxide_ui::icons::actions_checked());
        }
        let chosen: Rc<Cell<Option<usize>>> = Rc::default();
        let menu = ContextMenu::show(tree, vec![MenuEntry::from(row)], at, chosen.clone());
        self.details_options = Some((menu, chosen));
    }

    /// Each frame: View Options' choice; the merges' three-way tabs.
    pub(crate) fn run_merge_review(&mut self, tree: &mut WidgetTree, open: &[WidgetId]) {
        if let Some((menu, chosen)) = self.details_options.take() {
            match chosen.get() {
                Some(_) => {
                    tree.close_overlay(menu);
                    self.flip_changes_to_parents(tree);
                }
                None if tree.is_overlay(menu) => self.details_options = Some((menu, chosen)),
                None => {}
            }
        }
        self.merge_reviews.retain(|t| open.contains(&t.container));
        for t in &mut self.merge_reviews {
            t.sync(tree);
        }
    }

    /// Show Changes to Parents flipped: the selections shown again.
    pub(crate) fn flip_changes_to_parents(&mut self, tree: &mut WidgetTree) {
        let on = !self.settings.bool(PARENTS_KEY);
        self.settings.set(
            PARENTS_KEY,
            Some(serde_json::Value::from(on)),
            crate::settings::Scope::Global,
        );
        self.save_settings();
        self.git_log.reannounce(tree);
    }

    /// A merge's resolved file opened: its three versions read.
    pub(crate) fn open_merge_diff(&mut self, commit: String, parents: Vec<String>, path: PathBuf) {
        let at = path.clone();
        self.git.spawn_at(&at, move |root| {
            let text =
                |rev: &str| oxide_git::cli::text_at_rev(root, rev, &path).unwrap_or_default();
            let texts = [text(&parents[0]), text(&commit), text(&parents[1])];
            git::Done::MergeTexts {
                path,
                commit,
                parents,
                texts,
            }
        });
    }

    /// The three versions read: a tab of them.
    pub(crate) fn merge_texts_loaded(
        &mut self,
        tree: &mut WidgetTree,
        path: PathBuf,
        commit: String,
        parents: Vec<String>,
        texts: [String; 3],
    ) {
        let short = |r: &str| r[..r.len().min(8)].to_string();
        let rel = path
            .strip_prefix(&self.root_dir)
            .unwrap_or(&path)
            .display()
            .to_string();
        let titles = [
            format!("{}  \u{b7}  {rel}", short(&parents[0])),
            format!("Merge {} (Result)", short(&commit)),
            short(&parents[1]),
        ];
        let hl = &self.highlighter_for;
        let p = path.clone();
        let tab = stage3::ThreeWayTab::fixed(tree, path.clone(), titles, texts, &|| hl(&p));
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let title = path.with_file_name(format!("Merge {}: {name}", short(&commit)));
        let container = tab.container;
        self.editors.add_widget(tree, &title, container);
        self.merge_reviews.push(tab);
        self.preview_opened(tree, container);
    }
}
