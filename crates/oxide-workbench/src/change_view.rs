//! The Commit window for a repository with a current change (ADR 0028;
//! `oxide_vcs::WorkingChange`): its files, its description in the message
//! box, and New Change, Describe, Split and Squash. The window shows one
//! repository's change: the one the file being edited is in, else the
//! project's own.
//!
//! What's typed in the box is never lost: a description that changes under
//! it is shown only if nothing was typed, what was typed for a change that
//! isn't current any more goes to the message history, and each
//! repository's box is kept while another's is shown.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use oxide_ui::kit::{Action, WidgetTree};
use oxide_vcs::{Change, FileStatus, Part, Repository, WorkingChange};

use crate::Workbench;
use crate::commit_checks::{CommitRequest, parts_to_commit};

/// What the window's buttons, and these actions, do with the change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Describe it, and start a new one on it.
    New,
    Describe,
    /// The ticked files and lines, as a change of their own before it.
    Split,
    /// The ticked files and lines (with none, everything), into the change
    /// before it.
    Squash,
}

pub const STEPS: [Step; 4] = [Step::New, Step::Describe, Step::Split, Step::Squash];

impl Step {
    pub const fn action(self) -> Action {
        Action::new(match self {
            Step::New => "vcs.newChange",
            Step::Describe => "vcs.describeChange",
            Step::Split => "vcs.splitChange",
            Step::Squash => "vcs.squashChange",
        })
    }

    /// Its button's title, and its name while it runs.
    pub fn title(self) -> &'static str {
        match self {
            Step::New => "New Change",
            Step::Describe => "Describe",
            Step::Split => "Split",
            Step::Squash => "Squash",
        }
    }

    /// Its action's title, which has no window around it.
    pub fn long_title(self) -> &'static str {
        match self {
            Step::New => "New Change",
            Step::Describe => "Describe Change",
            Step::Split => "Split Change",
            Step::Squash => "Squash into the Change Before",
        }
    }

    pub fn of(action: &Action) -> Option<Step> {
        STEPS.into_iter().find(|s| s.action() == *action)
    }
}

const NONE: &str = "This version control system has no current change";

/// The part of `repo` that has a current change.
pub(crate) fn working(repo: &dyn Repository) -> Result<&dyn WorkingChange, String> {
    repo.working_change().ok_or_else(|| NONE.to_string())
}

/// What the message box shows, and what's under way.
#[derive(Default)]
pub(crate) struct Shown {
    /// The repository whose change's description it is; `None`: a commit
    /// message.
    root: Option<PathBuf>,
    /// The change, as last shown.
    change: Option<Result<Change, String>>,
    /// The boxes of the repositories not shown: the change each was typed
    /// for, and the text. Only those with something typed.
    drafts: HashMap<Option<PathBuf>, (Option<String>, String)>,
    /// The step running, and the text it took from the box.
    running: Option<(Step, Option<String>)>,
}

impl Shown {
    fn id(&self) -> Option<&str> {
        Some(self.change.as_ref()?.as_ref().ok()?.id.as_str())
    }

    /// Whether `text` isn't what was last shown.
    fn typed(&self, text: &str) -> bool {
        let shown = match &self.change {
            Some(Ok(change)) => change.description.as_str(),
            _ => "",
        };
        text.trim_end() != shown.trim_end()
    }
}

/// The change in a line: its id, and what it's on.
fn label(change: &Result<Change, String>) -> String {
    let change = match change {
        Ok(change) => change,
        Err(e) => return e.lines().next().unwrap_or_default().to_string(),
    };
    let on = match change.parents.as_slice() {
        [] => String::new(),
        [one] => match one.description.lines().next().filter(|l| !l.is_empty()) {
            Some(first) => format!(" on \u{201c}{first}\u{201d}"),
            None => format!(" on {}", one.id.get(..8).unwrap_or(&one.id)),
        },
        several => format!(", a merge of {}", several.len()),
    };
    format!("{}{on}", change.short_id())
}

impl Workbench {
    /// The repository whose current change the Commit window shows, if the
    /// one in use has one.
    pub(crate) fn change_root(&self) -> Option<PathBuf> {
        if self.git.working.is_empty() {
            return None;
        }
        let root = self.current_root()?;
        self.git.working.contains_key(&root).then_some(root)
    }

    /// Whether the Commit window lists `path`: the shown change's files, or
    /// those of every repository that has no current change.
    fn lists_file(&self, shown: Option<&PathBuf>, path: &Path) -> bool {
        if self.git.working.is_empty() {
            return true;
        }
        let of = self.git.root_of(path);
        match shown {
            Some(root) => of.as_ref() == Some(root),
            None => of.is_none_or(|r| !self.git.working.contains_key(&r)),
        }
    }

    /// The changed files the Commit window lists, sorted by path.
    pub(crate) fn listed_files(&self) -> Vec<FileStatus> {
        let shown = self.change_root();
        let all = self.git.status.iter().map(|(path, kind)| FileStatus {
            path: path.clone(),
            kind: *kind,
        });
        let mut files: Vec<_> = all
            .filter(|f| self.lists_file(shown.as_ref(), &f.path))
            .collect();
        files.sort_by(|a, b| a.path.cmp(&b.path));
        files
    }

    /// The message box and the line over it follow the change. Each frame;
    /// it only looks at the text when the change or the repository isn't
    /// the one shown.
    pub(crate) fn sync_change(&mut self, tree: &mut WidgetTree) {
        // What a step running does to the box is known when it ends.
        if self.change_shown.running.is_some() {
            return;
        }
        let root = self.change_root();
        if root != self.change_shown.root {
            let text = self.box_text(tree);
            let shown = &mut self.change_shown;
            if shown.typed(&text) {
                let draft = (shown.id().map(str::to_string), text);
                shown.drafts.insert(shown.root.clone(), draft);
            }
            shown.root = root.clone();
            shown.change = None;
            let text = match root {
                Some(_) => String::new(),
                None => shown.drafts.remove(&None).unwrap_or_default().1,
            };
            self.commit.set_message(tree, &text);
        }
        let Some(root) = root else {
            return;
        };
        let now = self.git.working.get(&root);
        if now == self.change_shown.change.as_ref() {
            return;
        }
        let Some(now) = now.cloned() else {
            return;
        };
        self.commit.set_change(tree, &label(&now));
        let Ok(change) = &now else {
            // What's typed stays; the change last read is still the one
            // it's for.
            if self.change_shown.id().is_none() {
                self.change_shown.change = Some(now);
            }
            return;
        };
        let (typed_for, typed) = match self.change_shown.drafts.remove(&Some(root)) {
            Some((id, text)) => (id, Some(text)),
            None => {
                let text = self.box_text(tree);
                let first = self.change_shown.change.is_none();
                let typed = !first && self.change_shown.typed(&text);
                let id = self.change_shown.id().map(str::to_string);
                (id, typed.then_some(text))
            }
        };
        let text = match typed {
            // Typed before the change was known: for this one.
            Some(text) if typed_for.as_ref().is_none_or(|id| *id == change.id) => text,
            Some(text) => {
                if !text.trim().is_empty() {
                    self.remember_message(&text);
                    self.notice = Some(
                        "Another change is current: what you typed is in Commit Message History"
                            .into(),
                    );
                }
                change.description.clone()
            }
            None => change.description.clone(),
        };
        if text != self.box_text(tree) {
            self.commit.set_message(tree, &text);
        }
        self.change_shown.change = Some(now);
    }

    fn box_text(&self, tree: &mut WidgetTree) -> String {
        let input = self.commit.commit_input(tree);
        input.map(|(_, text, _)| text).unwrap_or_default()
    }

    /// One of the window's buttons, or its action.
    pub(crate) fn change_step(&mut self, tree: &mut WidgetTree, step: Step) {
        self.sync_change(tree);
        let Some(root) = self.change_root() else {
            self.notice = Some(NONE.into());
            return;
        };
        if let Some((running, _)) = &self.change_shown.running {
            self.notice = Some(format!("{} is under way", running.title()));
            return;
        }
        let change = match self.git.working.get(&root) {
            Some(Ok(change)) => change.clone(),
            Some(Err(e)) => {
                self.notice = Some(e.clone());
                return;
            }
            None => return,
        };
        let Some((ticked, text, _)) = self.commit.commit_input(tree) else {
            return;
        };
        let text = text.trim_end().to_string();
        // Saved first: what's on disk is what goes in.
        self.save_everything(tree);
        let parts = self.ticked_parts(&ticked);
        let listed = self.listed_files();
        let all: Vec<PathBuf> = listed.iter().map(|f| f.path.clone()).collect();
        let whole = parts.is_empty() && all.iter().all(|f| ticked.contains(f));
        let request = |files, parts| CommitRequest {
            files,
            message: text.clone(),
            amend: false,
            amend_target: None,
            push: false,
            parts,
            stage: None,
            step: Some(step),
        };
        match step {
            Step::New => self.start_commit(tree, request(all, Vec::new())),
            Step::Split => {
                let no = if ticked.is_empty() {
                    "Tick the files to split off"
                } else if whole {
                    "Everything is ticked: use New Change, or untick what should stay"
                } else if text.is_empty() {
                    "Describe what you're splitting off"
                } else {
                    return self.start_commit(tree, request(ticked, parts));
                };
                self.notice = Some(no.into());
            }
            Step::Describe => {
                self.step_started(step, Some(&text));
                self.git.run_repo(&root, step.title(), move |repo| {
                    working(repo)?.describe(&text).map(|()| String::new())
                });
            }
            Step::Squash => {
                let into = match change.squashes_into() {
                    _ if listed.is_empty() => Err("There are no changes to squash".to_string()),
                    into => into,
                };
                let into = match into {
                    Ok(into) => into,
                    Err(e) => {
                        self.notice = Some(e);
                        return;
                    }
                };
                let everything = whole || ticked.is_empty();
                let description = match everything {
                    true => into.described_with(&text),
                    false => into.description.clone(),
                };
                self.step_started(step, everything.then_some(&text));
                self.forget_parts(&parts);
                self.git.run_repo(&root, step.title(), move |repo| {
                    let part = match everything {
                        true => None,
                        false => {
                            let (whole, texts) = parts_to_commit(repo, &ticked, &parts)?;
                            Some(Part { whole, texts })
                        }
                    };
                    let done = working(repo)?.squash(part.as_ref(), &description);
                    done.map(|()| String::new())
                });
            }
        }
    }

    /// A step runs, with the box's text if it takes that.
    pub(crate) fn step_started(&mut self, step: Step, text: Option<&str>) {
        self.change_shown.running = Some((step, text.map(str::to_string)));
    }

    /// An operation ended: the text a step took from the box is the
    /// change's now, not something typed. The step, if it was one.
    pub(crate) fn step_ended(&mut self, title: &str, ok: bool) -> Option<Step> {
        let (step, text) = self
            .change_shown
            .running
            .take_if(|(s, _)| s.title() == title)?;
        if ok
            && let Some(text) = text
            && let Some(Ok(change)) = &mut self.change_shown.change
        {
            change.description = text.clone();
            if matches!(step, Step::New | Step::Split) {
                let first = text.lines().next().unwrap_or_default();
                let root = self.root_dir.clone();
                self.history
                    .put_label(&root, &format!("{}: {first}", step.long_title()));
            }
        }
        Some(step)
    }
}

/// Do a step that goes through the commit checks: what the change was
/// started on.
pub(crate) fn finish(
    repo: &dyn Repository,
    step: Step,
    message: &str,
    commit: impl FnOnce() -> Result<oxide_vcs::Committed, String>,
) -> Result<oxide_vcs::Committed, String> {
    let working = working(repo)?;
    let change = working.current()?;
    if step == Step::New {
        working.start_new(message)?;
        return Ok(oxide_vcs::Committed {
            said: String::new(),
            before: change.parents.into_iter().next().map(|p| p.id),
        });
    }
    let made = commit()?;
    // What's split off took the description: the rest has none yet.
    if !message.is_empty() && change.description.trim_end() == message {
        working.describe("")?;
    }
    Ok(made)
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use oxide_vcs::{Parent, StatusKind};

    use oxide_ui::kit::WindowDelegate;

    use super::*;
    use crate::commit::Layout;
    use crate::git::tests::{Told, told};

    pub(crate) struct Bench {
        pub tree: WidgetTree,
        pub wb: Workbench,
        pub told: Arc<Told>,
        dir: PathBuf,
    }

    /// A project in a system with a current change, `c1` on "Start", with
    /// two files changed and one new.
    pub(crate) fn bench(name: &str) -> Bench {
        let dir = std::env::temp_dir().join(format!("oxide-change-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        for f in ["a.txt", "b.txt", "n.txt"] {
            std::fs::write(dir.join(f), "new\nsame\nmore\n").unwrap();
        }
        let mut tree = WidgetTree::new();
        let mut wb = Workbench::build(
            &mut tree,
            dir.clone(),
            Vec::new(),
            Box::new(|_| Box::new(|_| Vec::new())),
        );
        let told = told(&dir);
        *told.change.lock().unwrap() = Some(Change {
            id: "c1".into(),
            description: String::new(),
            parents: vec![Parent {
                id: "p".into(),
                description: "Start\n\nMore".into(),
                fixed: false,
            }],
        });
        *told.files.lock().unwrap() = vec![
            ("a.txt", StatusKind::Modified),
            ("b.txt", StatusKind::Modified),
            ("n.txt", StatusKind::Added),
        ];
        wb.git.set_for_tests(Some(told.clone()));
        wb.git.start_for_tests();
        let mut b = Bench {
            tree,
            wb,
            told,
            dir,
        };
        b.until("the change", |b| {
            !b.wb.git.status.is_empty() && b.wb.change_shown.change.is_some()
        });
        b
    }

    impl Bench {
        /// Frames, until `done`.
        #[track_caller]
        pub fn until(&mut self, what: &str, done: impl Fn(&mut Bench) -> bool) {
            let until = Instant::now() + Duration::from_secs(20);
            loop {
                self.wb.run_git(&mut self.tree);
                if done(self) {
                    return;
                }
                assert!(Instant::now() < until, "waited for {what}");
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        /// Do a step, and wait for it and the change after it.
        #[track_caller]
        fn step(&mut self, step: Step) {
            let read = self.told.told_so_far();
            self.wb.change_step(&mut self.tree, step);
            assert!(
                self.wb.change_shown.running.is_some(),
                "{:?}",
                self.wb.notice
            );
            self.until(step.title(), |b| {
                b.wb.change_shown.running.is_none() && b.told.told_so_far() > read
            });
            let told = self.told.clone();
            self.until("the change after", move |b| {
                let now = Some(oxide_vcs::WorkingChange::current(&*told));
                b.wb.git.working.values().next().cloned() == now
            });
            self.wb.sync_change(&mut self.tree);
        }

        fn refused(&mut self, step: Step, with: &str) {
            self.wb.change_step(&mut self.tree, step);
            assert!(self.wb.change_shown.running.is_none());
            let notice = self.wb.notice.take().unwrap_or_default();
            assert!(notice.contains(with), "{notice}");
        }

        fn typed(&mut self, text: &str) {
            self.wb.commit.set_message(&mut self.tree, text);
        }

        fn shown(&mut self) -> String {
            self.wb.box_text(&mut self.tree)
        }

        fn tick(&mut self, names: &[&str]) {
            let files: Vec<PathBuf> = names.iter().map(|n| self.dir.join(n)).collect();
            self.wb.commit.check_only(&mut self.tree, &files);
        }

        pub fn steps(&self) -> Vec<String> {
            std::mem::take(&mut *self.told.steps.lock().unwrap())
        }
    }

    impl Drop for Bench {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// The window has the change's layout, nothing ticked, and its buttons
    /// and actions; New Change describes it and starts another.
    #[test]
    fn a_change_is_described_and_finished() {
        let mut b = bench("new");
        assert_eq!(b.wb.commit_layout(), Layout::Change);
        assert_eq!(
            b.wb.commit.groups_for_tests(&mut b.tree),
            [("Changes".to_string(), 2), ("New Files".to_string(), 1)]
        );
        let (ticked, ..) = b.wb.commit.commit_input(&mut b.tree).unwrap();
        assert!(ticked.is_empty());
        assert_eq!(b.wb.commit.change_for_tests(&mut b.tree), "c1 on “Start”");
        for step in STEPS {
            assert!(b.wb.vcs_offers(&step.action()) && b.wb.validate_action(&step.action()));
        }

        b.typed("One");
        b.step(Step::Describe);
        assert_eq!(b.steps(), ["describe \"One\""]);
        assert_eq!(b.shown(), "One");
        b.typed("One, better");
        b.step(Step::New);
        assert_eq!(b.steps(), ["describe \"One, better\"", "new"]);
        assert_eq!(b.shown(), "", "the new change has none");
        assert_eq!(
            b.wb.commit.change_for_tests(&mut b.tree),
            "c1+ on “One, better”"
        );
        assert_eq!(b.wb.commit_messages, ["One, better"]);

        // Refused: the text stays, still to be described.
        b.typed("refused");
        b.step(Step::Describe);
        assert_eq!(b.shown(), "refused");
        b.refused(Step::Squash, "no changes");
    }

    /// In a narrow window the buttons go from the right, and those that
    /// stay are as wide as their titles need.
    #[test]
    fn the_buttons_go_from_the_right() {
        let mut b = bench("narrow");
        let commit = Action::new("toolwindow.commit");
        b.wb.show_tool_window(&mut b.tree, &commit, false);
        let (a, _) = b.wb.find_tool_window(&commit).unwrap();
        let split = b.wb.areas[a].split;
        oxide_ui::kit::widgets::set_pane_visible(&mut b.tree, split, true, false);
        let buttons = b.wb.commit.change_buttons_for_tests(&b.tree);
        let mut text = oxide_render::TextSystem::new();
        let (mut order, mut widths) = (Vec::new(), Vec::new());
        for w in (120..=500).rev().step_by(4) {
            oxide_ui::kit::widgets::set_pane_size(&mut b.tree, split, w as f32);
            b.tree.layout((1200.0, 800.0), 1.0, &mut text);
            for (i, &id) in buttons.iter().enumerate() {
                let width = b.tree.frame(id).w;
                if b.tree.is_dropped(id) {
                    if !order.contains(&i) {
                        order.push(i);
                    }
                } else if widths.len() <= i {
                    widths.push(width);
                } else {
                    assert!((width - widths[i]).abs() < 1.0, "{i} at {w}");
                }
            }
        }
        assert_eq!(order, [3, 2, 1, 0], "New Change last");
    }

    /// What's ticked, whole files and parts of them, is split off with the
    /// box's text, or squashed into the change before.
    #[test]
    fn some_is_split_off_or_squashed() {
        let mut b = bench("split");
        b.refused(Step::Split, "Tick the files");
        b.tick(&["a.txt", "b.txt", "n.txt"]);
        b.refused(Step::Split, "Everything is ticked");
        b.tick(&["a.txt"]);
        b.refused(Step::Split, "Describe what");
        // The rest keeps the description it had, and gives up one that went
        // with what was split off.
        b.typed("Fix a");
        b.step(Step::Split);
        let committed = |b: &Bench| b.told.committed_so_far();
        assert_eq!(committed(&b), [(vec![b.dir.join("a.txt")], "Fix a".into())]);
        assert!(b.steps().is_empty());
        assert_eq!(b.shown(), "");
        b.typed("Both");
        b.step(Step::Describe);
        b.steps();
        b.tick(&["b.txt"]);
        b.step(Step::Split);
        assert_eq!(b.steps(), ["describe \"\""]);
        assert_eq!(b.shown(), "");

        // Part of a file: its second change left out.
        b.tick(&["a.txt", "n.txt"]);
        let old = "r1\nsame\n";
        let keyed = crate::partial::keyed(old, "new\nsame\nmore\n");
        let selection = crate::partial::Selection {
            excluded: [keyed[1].0].into(),
            ..Default::default()
        };
        let part = b.wb.partials.entry(b.dir.join("a.txt")).or_default();
        *part.selection.borrow_mut() = selection;
        b.typed("Not for this");
        b.step(Step::Squash);
        assert_eq!(
            b.steps(),
            ["squash Some(\"n.txt and 1 partly\") \"Start\\n\\nMore\""]
        );
        assert_eq!(b.shown(), "Not for this", "still this change's");

        // All of it, with its description.
        b.tick(&[]);
        b.wb.commit.untick_for_tests(&mut b.tree);
        b.step(Step::Squash);
        assert_eq!(
            b.steps(),
            ["squash None \"Start\\n\\nMore\\n\\nNot for this\""]
        );
        assert_eq!(b.shown(), "");
    }

    /// The box follows a change made elsewhere, and what was typed isn't
    /// lost.
    #[test]
    fn what_was_typed_is_kept() {
        let mut b = bench("typed");
        let change = |b: &mut Bench, id: &str, description: &str| {
            let now = Change {
                id: id.into(),
                description: description.into(),
                parents: Vec::new(),
            };
            b.wb.git.working.insert(b.dir.clone(), Ok(now));
            b.wb.sync_change(&mut b.tree);
        };
        change(&mut b, "c1", "Elsewhere");
        assert_eq!(b.shown(), "Elsewhere");
        b.typed("Mine");
        change(&mut b, "c1", "Elsewhere again");
        assert_eq!(b.shown(), "Mine");
        // Not read for once: nothing changes.
        let failed = Err("away".to_string());
        b.wb.git.working.insert(b.dir.clone(), failed);
        b.wb.sync_change(&mut b.tree);
        assert_eq!(b.wb.commit.change_for_tests(&mut b.tree), "away");
        assert_eq!(b.shown(), "Mine");
        b.refused(Step::New, "away");
        change(&mut b, "c2", "Another");
        assert_eq!(b.shown(), "Another");
        assert_eq!(b.wb.commit_messages, ["Mine"]);
        assert!(b.wb.notice.take().unwrap().contains("History"));

        // Another system's repository shown, and this one's again.
        b.typed("Half");
        b.wb.git.working.clear();
        b.wb.sync_commit_layout(&mut b.tree);
        b.wb.sync_change(&mut b.tree);
        assert_eq!(b.wb.commit_layout(), Layout::Changelists);
        assert_eq!(b.shown(), "");
        b.typed("A commit");
        change(&mut b, "c2", "Another");
        assert_eq!(b.shown(), "Half");
        b.wb.git.working.clear();
        b.wb.sync_change(&mut b.tree);
        assert_eq!(b.shown(), "A commit");
    }

    #[test]
    fn a_line_for_each_kind_of_change() {
        let parent = |description: &str| Parent {
            id: "0123456789".into(),
            description: description.into(),
            fixed: false,
        };
        let mut change = Change {
            id: "kkmpptxzrspx".into(),
            ..Default::default()
        };
        assert_eq!(label(&Ok(change.clone())), "kkmpptxz");
        change.parents = vec![parent("")];
        assert_eq!(label(&Ok(change.clone())), "kkmpptxz on 01234567");
        change.parents.push(parent("Two"));
        assert_eq!(label(&Ok(change)), "kkmpptxz, a merge of 2");
        assert_eq!(label(&Err("no\nmore".into())), "no");
    }
}
