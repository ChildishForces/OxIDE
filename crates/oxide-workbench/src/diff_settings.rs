//! The diff viewer's gear (S24, IntelliJ's): **Synchronize Scrolling**,
//! **Show Line Numbers**, **Show White Spaces** and **Use Soft Wraps**
//! (Settings ▸ Tools ▸ Diff & Merge too), **Annotate with Git Blame** in
//! the diff's panes, **Open in Separate Window**, and the Diff & Merge
//! settings; the same menu from **Diff Settings** (its action). Also
//! **Focus Opposite Pane** (⌃⇧Tab in a diff) and each side's commit shown
//! when the mouse rests on its title.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use oxide_editor::EditorView;
use oxide_ui::kit::widgets::{ContextMenu, MenuEntry, MenuRow};
use oxide_ui::kit::{Action, WidgetId, WidgetTree};

use crate::diff::DiffOptions;
use crate::settings::SettingDef;
use crate::{BlameView, Workbench, git};

/// Diff Settings: the gear's menu.
pub const SETTINGS_POPUP: Action = Action::new("diff.settingsPopup");
/// Focus Opposite Pane (⌃⇧Tab in a diff, where it isn't the Switcher).
pub const FOCUS_OPPOSITE: Action = Action::new("diff.focusOppositePane");

pub const SYNC_KEY: &str = "diff.sync_scroll";
pub const NUMBERS_KEY: &str = "diff.line_numbers";
pub const WHITESPACE_KEY: &str = "diff.whitespace";
pub const WRAP_KEY: &str = "diff.soft_wrap";

const PAGE: &str = "Tools/Diff & Merge";

pub fn settings() -> Vec<SettingDef> {
    vec![
        SettingDef::bool(SYNC_KEY, "Synchronize scrolling", PAGE, true)
            .section("Diff viewer")
            .help("Both sides of a diff scroll together, their changes level; off, each scrolls on its own."),
        SettingDef::bool(NUMBERS_KEY, "Show line numbers", PAGE, true).section("Diff viewer"),
        SettingDef::bool(WHITESPACE_KEY, "Show whitespaces", PAGE, false).section("Diff viewer"),
        SettingDef::bool(WRAP_KEY, "Use soft wraps", PAGE, false).section("Diff viewer"),
    ]
}

/// The gear's rows.
const SYNC: usize = 0;
const NUMBERS: usize = 1;
const WHITESPACE: usize = 2;
const WRAP: usize = 3;
const ANNOTATE: usize = 4;
const WINDOW: usize = 5;
const SETTINGS: usize = 6;

/// The gear's menu open: its overlay, the row chosen, and the diff.
pub(crate) type GearMenu = (WidgetId, Rc<Cell<Option<usize>>>, WidgetId);

impl Workbench {
    /// The diff settings as the settings say.
    fn diff_options(&self) -> DiffOptions {
        let s = &self.settings;
        DiffOptions {
            sync_scroll: s.bool(SYNC_KEY),
            line_numbers: s.bool(NUMBERS_KEY),
            whitespace: s.bool(WHITESPACE_KEY),
            soft_wrap: s.bool(WRAP_KEY),
        }
    }

    /// Each frame: the diffs' settings applied (only what differs), their
    /// panes' numbers and whitespace, and a gear asked for.
    pub(crate) fn run_diff_settings(&mut self, tree: &mut WidgetTree) {
        if self.diffs.is_empty() {
            return;
        }
        let o = self.diff_options();
        let mut gear = None;
        for d in &mut self.diffs {
            d.set_options(tree, o);
            // The right pane shows numbers and whitespace as the diff's
            // settings say; the left's numbers are the divider's.
            let [left, right] = d.panes();
            for (pane, numbers) in [(left, false), (right, o.line_numbers)] {
                if let Some(e) = tree.get_mut_quiet::<EditorView>(pane) {
                    let v = e.visuals();
                    if v.line_numbers != numbers || v.whitespace != o.whitespace {
                        let mut v = v.clone();
                        v.line_numbers = numbers;
                        v.whitespace = o.whitespace;
                        e.set_visuals(v);
                        let f = tree.frame(pane);
                        tree.invalidate(f);
                        tree.set_needs_layout();
                    }
                }
            }
            if let Some(at) = d.take_gear(tree) {
                gear = Some((d.container, at));
            }
        }
        if let Some((container, at)) = gear {
            self.show_diff_gear(tree, container, (at.x, at.y + at.h));
        }
        self.run_diff_gear(tree);
    }

    /// Diff Settings (the action): the focused diff's gear menu.
    pub(crate) fn diff_settings_popup(&mut self, tree: &mut WidgetTree) -> bool {
        let Some(container) = self.focused_diff(tree) else {
            return false;
        };
        let Some(d) = self.diffs.iter().find(|d| d.container == container) else {
            return false;
        };
        let at = d.gear_frame(tree);
        self.show_diff_gear(tree, container, (at.x, at.y + at.h));
        true
    }

    /// The diff the focus is in, else the open tab's.
    fn focused_diff(&self, tree: &WidgetTree) -> Option<WidgetId> {
        let focus = tree.focused();
        self.diffs
            .iter()
            .find(|d| focus.is_some_and(|f| d.panes().contains(&f)))
            .or_else(|| {
                let open = self.editors.active().map(|a| a.editor)?;
                self.diffs.iter().find(|d| d.container == open)
            })
            .map(|d| d.container)
    }

    /// Focus Opposite Pane: whether a diff had the focus.
    pub(crate) fn diff_focus_opposite(&self, tree: &mut WidgetTree) -> bool {
        self.diffs.iter().any(|d| d.focus_opposite(tree))
    }

    fn show_diff_gear(&mut self, tree: &mut WidgetTree, container: WidgetId, at: (f32, f32)) {
        let Some(d) = self.diffs.iter().find(|d| d.container == container) else {
            return;
        };
        let o = d.options();
        let check = |on: bool, row: MenuRow| {
            if on {
                row.icon(oxide_ui::icons::actions_checked())
            } else {
                row
            }
        };
        let can_annotate =
            self.git.vcs().is_some() && self.vcs_offers(&crate::GIT_ANNOTATE) && d.file.is_some();
        let entries: Vec<MenuEntry> = vec![
            check(o.sync_scroll, MenuRow::new("Synchronize Scrolling", SYNC)).into(),
            check(o.line_numbers, MenuRow::new("Show Line Numbers", NUMBERS)).into(),
            check(o.whitespace, MenuRow::new("Show White Spaces", WHITESPACE)).into(),
            check(o.soft_wrap, MenuRow::new("Use Soft Wraps", WRAP)).into(),
            MenuEntry::Separator,
            check(d.annotated, MenuRow::new(self.annotate_title(), ANNOTATE))
                .enabled(can_annotate)
                .into(),
            MenuRow::new("Open in Separate Window", WINDOW).into(),
            MenuEntry::Separator,
            MenuRow::new("Diff & Merge Settings…", SETTINGS).into(),
        ];
        let chosen: Rc<Cell<Option<usize>>> = Rc::default();
        let menu = ContextMenu::show(tree, entries, at, chosen.clone());
        self.diff_gear = Some((menu, chosen, container));
    }

    fn run_diff_gear(&mut self, tree: &mut WidgetTree) {
        let Some((menu, chosen, container)) = self.diff_gear.take() else {
            return;
        };
        let Some(row) = chosen.get() else {
            if tree.is_overlay(menu) {
                self.diff_gear = Some((menu, chosen, container));
            }
            return;
        };
        tree.close_overlay(menu);
        self.choose_diff_gear(tree, container, row);
    }

    /// A gear row chosen.
    pub(crate) fn choose_diff_gear(
        &mut self,
        tree: &mut WidgetTree,
        container: WidgetId,
        row: usize,
    ) {
        let key = match row {
            SYNC => Some(SYNC_KEY),
            NUMBERS => Some(NUMBERS_KEY),
            WHITESPACE => Some(WHITESPACE_KEY),
            WRAP => Some(WRAP_KEY),
            _ => None,
        };
        if let Some(key) = key {
            let on = !self.settings.bool(key);
            self.settings.set(
                key,
                Some(serde_json::Value::from(on)),
                crate::settings::Scope::Global,
            );
            self.save_settings();
            return;
        }
        match row {
            ANNOTATE => self.toggle_diff_annotate(tree, container),
            WINDOW => {
                // Its tab, current, moved into a window of its own.
                if let Some(i) = self.editors.docs.iter().position(|d| d.editor == container) {
                    self.editors.select(tree, i);
                    self.open_in_new_window(tree, true, None);
                }
            }
            SETTINGS => {
                self.settings_dialog.show(tree, &self.settings, true);
                self.settings_dialog.select_page(tree, PAGE);
            }
            _ => {}
        }
    }

    /// Annotate with Git Blame in a diff (S24): each side blamed at its
    /// revision (the working copy's against `HEAD`), or the annotations
    /// gone.
    fn toggle_diff_annotate(&mut self, tree: &mut WidgetTree, container: WidgetId) {
        let Some(d) = self.diffs.iter_mut().find(|d| d.container == container) else {
            return;
        };
        let [left, right] = d.panes();
        let Some(path) = d.file.clone() else {
            return;
        };
        if d.annotated {
            d.annotated = false;
            for pane in [left, right] {
                self.blame_views.remove(&pane);
                self.annotate.remove(&pane);
                if let Some(e) = tree.get_mut_quiet::<EditorView>(pane)
                    && e.set_annotations(None)
                {
                    let f = tree.frame(pane);
                    tree.invalidate(f);
                    tree.start_animation(pane);
                }
            }
            d.set_left_gutter(tree, false);
            return;
        }
        d.annotated = true;
        let right_working = tree
            .get_mut_quiet::<EditorView>(right)
            .is_some_and(|e| !e.buffer.read_only());
        let (lrev, rrev) = d.revs.clone();
        let mut sides: Vec<(WidgetId, String, bool)> = Vec::new();
        if let Some(r) = lrev {
            d.set_left_gutter(tree, true);
            sides.push((left, r, false));
        }
        match rrev {
            Some(r) => sides.push((right, r, false)),
            None if right_working => sides.push((right, "HEAD".into(), true)),
            None => {}
        }
        if sides.is_empty() {
            self.notice = Some("Nothing to annotate: neither side is a revision".into());
            if let Some(d) = self.diffs.iter_mut().find(|d| d.container == container) {
                d.annotated = false;
            }
            return;
        }
        for (pane, rev, working) in sides {
            self.annotate.insert(pane, path.clone());
            self.blame_views.insert(
                pane,
                BlameView {
                    path: path.clone(),
                    rev,
                    working,
                    hidden: Vec::new(),
                    blame: None,
                },
            );
            self.spawn_blame_view(pane);
        }
    }

    /// The diff just opened knows its sides' revisions (S24): kept for
    /// annotating, and their commits described for the titles.
    pub(crate) fn set_diff_revs(
        &mut self,
        before: usize,
        path: &std::path::Path,
        left: Option<String>,
        right: Option<String>,
    ) {
        if self.diffs.len() <= before {
            return; // an external tool showed it
        }
        let Some(d) = self.diffs.last_mut() else {
            return;
        };
        if d.file.as_deref() != Some(path) {
            return;
        }
        d.revs = (left.clone(), right.clone());
        let container = d.container;
        let at: PathBuf = path.to_path_buf();
        self.git.spawn_repo(&at, move |repo| {
            let describe = |rev: Option<String>| {
                let rev = rev?;
                let commit = repo.log_of(&git::revision(&rev), None, 1).ok()?.pop()?;
                Some(format!(
                    "Commit {}\n{} <{}>, {}\n\n{}",
                    &commit.id[..commit.id.len().min(8)],
                    commit.author,
                    commit.email,
                    oxide_vcs::time_as("d MMM yyyy HH:mm", commit.time, commit.offset),
                    commit.summary
                ))
            };
            git::Done::DiffTips {
                container,
                left: describe(left),
                right: describe(right),
            }
        });
    }

    /// The titles' commits described.
    pub(crate) fn set_diff_tips(
        &mut self,
        tree: &mut WidgetTree,
        container: WidgetId,
        left: Option<String>,
        right: Option<String>,
    ) {
        if let Some(d) = self.diffs.iter().find(|d| d.container == container) {
            d.set_title_tips(tree, left, right);
        }
    }
}
