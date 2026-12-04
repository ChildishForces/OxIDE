//! Warnings before a commit (S24, IntelliJ's): **Line Separators
//! Warning** when files about to be committed have CRLF line ends and
//! Git won't convert them (`core.autocrlf` unset or false): **Fix and
//! Commit** sets `core.autocrlf` (`input`; `true` on Windows) for the
//! repository, **Commit As Is**, or Cancel; and a commit made in a
//! detached `HEAD`, or while a rebase is under way, where the commit may
//! be lost or land somewhere unexpected: Commit or Cancel. Each has a
//! setting (Settings ▸ Version Control ▸ Git).

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use oxide_ui::kit::widgets::Dialog;
use oxide_ui::kit::{WidgetId, WidgetTree};

use crate::Workbench;
use crate::commit_checks::CommitRequest;
use crate::settings::SettingDef;

pub const CRLF_KEY: &str = "git.warn_crlf";
pub const DETACHED_KEY: &str = "git.warn_detached";

/// Files bigger than this aren't read for line ends.
const MAX_READ: u64 = 4 << 20;

pub fn settings() -> Vec<SettingDef> {
    vec![
        SettingDef::bool(
            CRLF_KEY,
            "Warn if CRLF line separators are about to be committed",
            "Version Control/Git",
            true,
        )
        .section("Commit"),
        SettingDef::bool(
            DETACHED_KEY,
            "Warn when committing in detached HEAD or during rebase",
            "Version Control/Git",
            true,
        )
        .section("Commit"),
    ]
}

/// What a warning is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Warning {
    /// These files have CRLF line ends.
    Crlf(Vec<PathBuf>),
    Detached,
    Rebasing,
}

/// A warning shown, and the commit waiting on it with the warnings after.
pub(crate) struct Warned {
    overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    warning: Warning,
    req: CommitRequest,
    rest: Vec<Warning>,
    root: PathBuf,
}

/// The repository's state: detached, rebasing (from its `HEAD` and
/// rebase folders; no process).
fn head_state(root: &Path) -> (bool, bool) {
    let Some(git) = crate::welcome::recent::git_dir(root) else {
        return (false, false);
    };
    let detached = std::fs::read_to_string(git.join("HEAD"))
        .is_ok_and(|h| !h.trim_start().starts_with("ref:"));
    let rebasing = git.join("rebase-merge").is_dir() || git.join("rebase-apply").is_dir();
    (detached, rebasing)
}

/// Whether Git converts line ends on commit here (`core.autocrlf` true or
/// input).
fn converts(root: &Path) -> bool {
    oxide_git::cli::git(root, &["config", "--get", "core.autocrlf"])
        .is_ok_and(|v| matches!(v.trim(), "true" | "input"))
}

/// The files of `files` with a CRLF line end.
fn crlf_files(files: &[PathBuf]) -> Vec<PathBuf> {
    files
        .iter()
        .filter(|f| {
            std::fs::metadata(f).is_ok_and(|m| m.is_file() && m.len() <= MAX_READ)
                && std::fs::read(f)
                    .is_ok_and(|b| !b.contains(&0) && b.windows(2).any(|w| w == b"\r\n"))
        })
        .cloned()
        .collect()
}

impl Workbench {
    /// The warnings for `req`, in order.
    fn commit_warnings(&self, root: &Path, req: &CommitRequest) -> Vec<Warning> {
        let mut out = Vec::new();
        if self.settings.bool(CRLF_KEY) && !converts(root) {
            let crlf = crlf_files(&req.files);
            if !crlf.is_empty() {
                out.push(Warning::Crlf(crlf));
            }
        }
        if self.settings.bool(DETACHED_KEY) {
            let (detached, rebasing) = head_state(root);
            if rebasing {
                out.push(Warning::Rebasing);
            } else if detached {
                out.push(Warning::Detached);
            }
        }
        out
    }

    /// Before a commit: its warnings, one at a time. Whether it waits on
    /// one (the commit goes on once answered).
    pub(crate) fn warn_before_commit(
        &mut self,
        tree: &mut WidgetTree,
        req: CommitRequest,
    ) -> Option<CommitRequest> {
        if std::mem::take(&mut self.commit_warned) {
            return Some(req);
        }
        let Some(root) = self.git.repo.as_ref().map(|r| r.root().to_path_buf()) else {
            return Some(req);
        };
        let mut list = self.commit_warnings(&root, &req);
        if list.is_empty() {
            return Some(req);
        }
        let first = list.remove(0);
        self.show_warning(tree, first, req, list, root);
        None
    }

    fn show_warning(
        &mut self,
        tree: &mut WidgetTree,
        warning: Warning,
        req: CommitRequest,
        rest: Vec<Warning>,
        root: PathBuf,
    ) {
        let action = req.action_text();
        let (title, lines, buttons): (&str, Vec<String>, Vec<&str>) = match &warning {
            Warning::Crlf(files) => {
                let names: Vec<String> = files
                    .iter()
                    .take(5)
                    .map(|f| f.strip_prefix(&root).unwrap_or(f).display().to_string())
                    .collect();
                let more = files.len().saturating_sub(5);
                let fix = if cfg!(windows) { "true" } else { "input" };
                (
                    "Line Separators Warning",
                    vec![
                        "You are about to commit CRLF line separators to the Git repository:".into(),
                        if more > 0 {
                            format!("{} and {more} more", names.join(", "))
                        } else {
                            names.join(", ")
                        },
                        format!("Fix and Commit sets core.autocrlf to {fix}, so Git commits them as LF line separators."),
                    ],
                    vec!["Fix and Commit", "Commit As Is", "Cancel"],
                )
            }
            Warning::Detached => (
                "Commit in Detached HEAD",
                vec![
                    "You're about to commit in a detached HEAD: no branch points at the commit, so it may be lost once you check out something else.".into(),
                    "Make a branch first to keep it.".into(),
                ],
                vec![action, "Cancel"],
            ),
            Warning::Rebasing => (
                "Commit During Rebase",
                vec![
                    "A rebase is under way: the commit goes in the middle of it, onto the commit the rebase has stopped at.".into(),
                    "To go on with the rebase instead, use Continue Rebase.".into(),
                ],
                vec![action, "Cancel"],
            ),
        };
        let line_refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        let cancel = buttons.len() - 1;
        let (overlay, choice) = Dialog::show(tree, title, &line_refs, &buttons, 0, cancel);
        self.commit_warning = Some(Warned {
            overlay,
            choice,
            warning,
            req,
            rest,
            root,
        });
    }

    /// Each frame: a warning's answer; the next warning, or the commit.
    pub(crate) fn run_commit_warnings(&mut self, tree: &mut WidgetTree) {
        let Some(w) = self.commit_warning.take() else {
            return;
        };
        let Some(c) = w.choice.get() else {
            if tree.is_overlay(w.overlay) {
                self.commit_warning = Some(w);
            }
            return;
        };
        tree.close_overlay(w.overlay);
        let Warned {
            warning,
            req,
            mut rest,
            root,
            ..
        } = w;
        let crlf = matches!(warning, Warning::Crlf(_));
        let cancel = if crlf { 2 } else { 1 };
        if c == cancel {
            return;
        }
        if crlf && c == 0 {
            let value = if cfg!(windows) { "true" } else { "input" };
            if let Err(e) = oxide_git::cli::git(&root, &["config", "core.autocrlf", value]) {
                self.notice = Some(format!("Can't set core.autocrlf: {e}"));
                return;
            }
        }
        if rest.is_empty() {
            self.commit_warned = true;
            self.start_commit(tree, req);
        } else {
            let next = rest.remove(0);
            self.show_warning(tree, next, req, rest, root);
        }
    }

    /// The warning shown, if any (tests).
    #[cfg(test)]
    pub(crate) fn commit_warning_for_tests(&self) -> Option<Warning> {
        self.commit_warning.as_ref().map(|w| w.warning.clone())
    }

    /// Answer the warning shown (tests).
    #[cfg(test)]
    pub(crate) fn answer_commit_warning_for_tests(&self, button: usize) {
        if let Some(w) = &self.commit_warning {
            w.choice.set(Some(button));
        }
    }
}
