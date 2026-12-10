//! The caret line's Git blame drawn after it (D-1152), when Editor ▸
//! General ▸ "After the caret's line, show" says so: `Ann Lee, 2 years
//! ago • Initial commit`, or `Not committed yet` for a line changed since
//! `HEAD`. Resting the mouse on it shows the commit's details, as an
//! annotation's do (D-662).
//!
//! It's worked out from the file's blame at `HEAD` (the one the author
//! hints use, D-481) through the editor's hunks against `HEAD`, only when
//! the caret's line, the text, the blame or the hunks change; while the
//! hunks are for an older version of the text (just typed), nothing shows
//! until they catch up, rather than another line's blame.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use oxide_editor::EditorView;
use oxide_render::Rect;
use oxide_ui::kit::{WidgetId, WidgetTree};

use crate::{Workbench, git};

/// What it depends on: the caret's line, the text's version, the blame's
/// generation.
type Key = (usize, u64, u64);

#[derive(Default)]
pub struct InlineBlame {
    /// The setting says blame.
    pub on: bool,
    /// Files whose blame has been asked for (again once `HEAD` moves).
    asked: HashSet<PathBuf>,
    /// Each editor's: what it was worked out for, and its line's commit.
    shown: HashMap<WidgetId, (Key, Option<oxide_git::Commit>)>,
}

impl InlineBlame {
    /// `HEAD` moved: blame is asked for again.
    pub fn head_moved(&mut self) {
        self.asked.clear();
    }
}

/// How long ago `time` was, from `now` (seconds since the epoch), in
/// words: `just now`, `5 minutes ago`, `3 hours ago`, `2 days ago`,
/// `4 weeks ago`, `7 months ago`, `2 years ago`. With "pretty" dates off
/// (Settings ▸ Date Formats), the date instead.
pub fn ago(c: &oxide_git::Commit, now: i64) -> String {
    if !oxide_git::pretty_dates() {
        return c.date();
    }
    let secs = (now - c.time).max(0);
    let (n, unit) = match secs {
        0..60 => return "just now".into(),
        60..3_600 => (secs / 60, "minute"),
        3_600..86_400 => (secs / 3_600, "hour"),
        86_400..604_800 => (secs / 86_400, "day"),
        604_800..2_629_746 => (secs / 604_800, "week"),
        2_629_746..31_556_952 => (secs / 2_629_746, "month"),
        _ => (secs / 31_556_952, "year"),
    };
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
}

/// A line's text: its commit's author, how long ago, and its summary.
pub fn label(c: &oxide_git::Commit, now: i64) -> String {
    let mut out = format!("{}, {}", c.author, ago(c, now));
    if !c.summary.trim().is_empty() {
        out.push_str(" • ");
        out.push_str(c.summary.trim());
    }
    out
}

/// What shows on a line changed since `HEAD`.
pub const NOT_COMMITTED: &str = "Not committed yet";

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

impl Workbench {
    /// The shown editors' caret lines' blame, brought up to date (D-1152);
    /// their files' blame asked for. Nothing unless the setting says
    /// blame.
    pub(crate) fn run_inline_blame(&mut self, tree: &mut WidgetTree) {
        if !self.inline_blame.on {
            if !self.inline_blame.shown.is_empty() {
                for (editor, _) in std::mem::take(&mut self.inline_blame.shown) {
                    if let Some(e) = tree.get_mut_quiet::<EditorView>(editor) {
                        for r in e.set_caret_blame(None) {
                            tree.invalidate(r);
                        }
                    }
                }
            }
            return;
        }
        let shown: Vec<(WidgetId, PathBuf)> = std::iter::once(&self.editors)
            .chain(self.other_groups.iter())
            .filter_map(|g| g.active())
            .map(|d| (d.editor, d.path.clone()))
            .collect();
        self.inline_blame
            .shown
            .retain(|e, _| shown.iter().any(|(s, _)| s == e));
        for (editor, path) in shown {
            let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
                continue;
            };
            if !self.inline_blame.asked.contains(&path) {
                // Asked once (again when HEAD moves); not yet if Git isn't
                // ready.
                if self.git.blame(&path) {
                    self.inline_blame.asked.insert(path.clone());
                }
            }
            let line = e.buffer.char_to_line_col(e.buffer.caret()).0;
            let version = e.buffer.version();
            let key = (line, version, self.blame_gen);
            if self
                .inline_blame
                .shown
                .get(&editor)
                .is_some_and(|(k, _)| *k == key)
            {
                continue;
            }
            // The hunks for this text, else nothing for now.
            let hunks = (self.git.hunks_version.get(&editor) == Some(&version))
                .then(|| self.git.hunks.get(&editor))
                .flatten();
            let (text, commit) = match hunks {
                None => (None, None),
                Some(h) => match git::head_line(h, line) {
                    None => (Some(NOT_COMMITTED.to_string()), None),
                    Some(at) => {
                        let c = self
                            .blames
                            .get(&path)
                            .and_then(|(lines, commits)| commits.get(*lines.get(at)?));
                        (c.map(|c| label(c, now())), c.cloned())
                    }
                },
            };
            for r in e.set_caret_blame(text.map(|t| (line, t))) {
                tree.invalidate(r);
            }
            // Only once the hunks are in: until then it's asked again.
            if hunks.is_some() {
                self.inline_blame.shown.insert(editor, (key, commit));
            } else {
                self.inline_blame.shown.remove(&editor);
            }
        }
    }

    /// The caret line's blame the mouse rests on (D-1152): its editor,
    /// line, commit, and where it's drawn.
    pub(crate) fn inline_blame_hovered(
        &self,
        tree: &mut WidgetTree,
    ) -> Option<(WidgetId, usize, oxide_git::Commit, Rect)> {
        self.inline_blame
            .shown
            .iter()
            .find_map(|(editor, (_, commit))| {
                let e = tree.get_mut_quiet::<EditorView>(*editor)?;
                let line = e.inline_blame_hovered(oxide_editor::ANNOTATION_HOVER_DELAY)?;
                Some((*editor, line, commit.clone()?, e.inline_blame_rect()?))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commit(time: i64, summary: &str) -> oxide_git::Commit {
        oxide_git::Commit {
            id: "0123456789abcdef".into(),
            parents: Vec::new(),
            author: "Ann Lee".into(),
            email: "ann@example.com".into(),
            time,
            offset: 0,
            summary: summary.into(),
            message: summary.into(),
        }
    }

    #[test]
    fn labels_say_who_how_long_ago_and_why() {
        let now = 1_800_000_000;
        let at = |ago: i64| label(&commit(now - ago, "Initial commit"), now);
        assert_eq!(at(10), "Ann Lee, just now • Initial commit");
        assert_eq!(at(60), "Ann Lee, 1 minute ago • Initial commit");
        assert_eq!(at(3 * 3_600), "Ann Lee, 3 hours ago • Initial commit");
        assert_eq!(at(2 * 86_400), "Ann Lee, 2 days ago • Initial commit");
        assert_eq!(at(3 * 604_800), "Ann Lee, 3 weeks ago • Initial commit");
        assert_eq!(at(100 * 86_400), "Ann Lee, 3 months ago • Initial commit");
        assert_eq!(at(800 * 86_400), "Ann Lee, 2 years ago • Initial commit");
        // A future time (a clock behind the author's): just now.
        assert_eq!(at(-50), "Ann Lee, just now • Initial commit");
        assert_eq!(
            label(&commit(now - 7_200, " "), now),
            "Ann Lee, 2 hours ago",
            "no summary, no bullet"
        );
    }
}
