//! Steps in a row folded into one line, as the desktop's chat tab folds
//! them (`group`, `work` and `summary` in the workbench's
//! `agents/log.rs`): "Ran 3 commands · Read 2 files". Here rather than in
//! the app so that every phone's app folds alike, and it's tested.

use std::collections::HashSet;

use crate::types::{ToolKind, ToolStatus};

/// A transcript entry as folding sees it: no texts but a tool's title, so
/// a long transcript costs little to hand over each time it changes.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum FoldEntry {
    Thought,
    Tool {
        tool: ToolKind,
        title: String,
    },
    /// The changes of the tool call before it.
    Diff,
    Other,
}

/// Entries `first..=last` (by index), shown as one line.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct StepRun {
    pub first: u32,
    pub last: u32,
    pub summary: String,
}

/// The runs of two or more steps in a row (thoughts and tool calls), in
/// order. A call that changed files isn't a step: it stays in sight with
/// its diffs.
#[uniffi::export]
pub fn fold_steps(entries: Vec<FoldEntry>) -> Vec<StepRun> {
    let is_step = |i: usize| match &entries[i] {
        FoldEntry::Thought => true,
        FoldEntry::Tool { .. } => !matches!(entries.get(i + 1), Some(FoldEntry::Diff)),
        FoldEntry::Diff | FoldEntry::Other => false,
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i < entries.len() {
        let first = i;
        while i < entries.len() && is_step(i) {
            i += 1;
        }
        if i - first >= 2 {
            out.push(StepRun {
                first: first as u32,
                last: i as u32 - 1,
                summary: summary(&entries[first..i]),
            });
        }
        i = i.max(first + 1);
    }
    out
}

/// The transcript's last entry, as the working line sees it.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Enum)]
pub enum LastEntry {
    Thought,
    Agent,
    Tool { tool: ToolKind, status: ToolStatus },
    Other,
}

/// What the working line at the transcript's end says while the agent
/// works, in the desktop's words (`working_label` in the workbench's
/// `agents/log.rs`). `waiting`: for the user, whatever came last.
#[uniffi::export]
pub fn working_label(last: LastEntry, waiting: bool) -> String {
    if waiting {
        return "Waiting for your answer…".into();
    }
    match last {
        LastEntry::Agent => "Writing…",
        // Pending too: agents may leave a call so while it runs.
        LastEntry::Tool {
            tool,
            status: ToolStatus::Pending | ToolStatus::Running,
        } => match tool {
            ToolKind::Read => "Reading…",
            ToolKind::Edit => "Editing…",
            ToolKind::Search => "Searching…",
            ToolKind::Execute => "Running a command…",
            ToolKind::Fetch => "Fetching…",
            ToolKind::Think | ToolKind::Subagent | ToolKind::Other => "Working…",
        },
        // A step that's finished: the agent's thinking again.
        LastEntry::Thought | LastEntry::Tool { .. } | LastEntry::Other => "Thinking…",
    }
    .into()
}

/// What the steps did, counted, in the desktop's words and order.
fn summary(steps: &[FoldEntry]) -> String {
    let count = |kind: ToolKind| {
        steps
            .iter()
            .filter(|s| matches!(s, FoldEntry::Tool { tool, .. } if *tool == kind))
            .count()
    };
    // The desktop counts files edited by path; these calls reported no
    // diff, so their titles (which name the file) stand in for it.
    let edited: HashSet<&str> = steps
        .iter()
        .filter_map(|s| match s {
            FoldEntry::Tool {
                tool: ToolKind::Edit,
                title,
            } => Some(title.as_str()),
            _ => None,
        })
        .collect();
    let parts: Vec<String> = [
        (count(ToolKind::Subagent), "1 subagent", "{} subagents"),
        (edited.len(), "Edited 1 file", "Edited {} files"),
        (count(ToolKind::Execute), "Ran 1 command", "Ran {} commands"),
        (count(ToolKind::Read), "Read 1 file", "Read {} files"),
        (
            count(ToolKind::Search),
            "Searched once",
            "Searched {} times",
        ),
        (count(ToolKind::Fetch), "Fetched 1 page", "Fetched {} pages"),
        (
            count(ToolKind::Other),
            "1 other tool call",
            "{} other tool calls",
        ),
    ]
    .into_iter()
    .filter(|(n, ..)| *n > 0)
    .map(|(n, one, many)| match n {
        1 => one.to_string(),
        n => many.replace("{}", &n.to_string()),
    })
    .collect();
    if !parts.is_empty() {
        parts.join(" · ")
    } else if steps.contains(&FoldEntry::Thought) {
        "Reasoning".into()
    } else {
        "No tool calls".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(tool: ToolKind, title: &str) -> FoldEntry {
        FoldEntry::Tool {
            tool,
            title: title.into(),
        }
    }

    fn run(first: u32, last: u32, summary: &str) -> StepRun {
        StepRun {
            first,
            last,
            summary: summary.into(),
        }
    }

    #[test]
    fn the_working_line_says_what_is_going_on() {
        use ToolStatus::*;
        let step = |tool, status| working_label(LastEntry::Tool { tool, status }, false);
        assert_eq!(step(ToolKind::Execute, Running), "Running a command…");
        assert_eq!(step(ToolKind::Execute, Pending), "Running a command…");
        assert_eq!(step(ToolKind::Subagent, Running), "Working…");
        assert_eq!(step(ToolKind::Execute, Done), "Thinking…");
        assert_eq!(step(ToolKind::Execute, Failed), "Thinking…");
        assert_eq!(working_label(LastEntry::Agent, false), "Writing…");
        assert_eq!(working_label(LastEntry::Other, false), "Thinking…");
        assert_eq!(
            working_label(LastEntry::Agent, true),
            "Waiting for your answer…"
        );
    }

    #[test]
    fn steps_in_a_row_fold_and_one_alone_does_not() {
        use ToolKind::*;
        let runs = fold_steps(vec![
            FoldEntry::Other,
            tool(Execute, "ls"),
            tool(Execute, "pwd"),
            FoldEntry::Other,
            tool(Execute, "alone"),
            FoldEntry::Other,
            FoldEntry::Thought,
            tool(Read, "a.rs"),
            tool(Read, "b.rs"),
            tool(Execute, "cargo test"),
            tool(Search, "x"),
        ]);
        assert_eq!(
            runs,
            [
                run(1, 2, "Ran 2 commands"),
                run(6, 10, "Ran 1 command · Read 2 files · Searched once"),
            ]
        );
        assert!(fold_steps(Vec::new()).is_empty());
    }

    #[test]
    fn a_call_that_changed_files_stays_in_sight() {
        use ToolKind::*;
        let runs = fold_steps(vec![
            tool(Read, "a.rs"),
            tool(Execute, "ls"),
            tool(Edit, "Edit a.rs"),
            FoldEntry::Diff,
            FoldEntry::Diff,
            FoldEntry::Thought,
            FoldEntry::Thought,
        ]);
        assert_eq!(
            runs,
            [
                run(0, 1, "Ran 1 command · Read 1 file"),
                run(5, 6, "Reasoning")
            ]
        );
    }

    #[test]
    fn edits_without_a_diff_count_by_file() {
        use ToolKind::*;
        let runs = fold_steps(vec![
            tool(Edit, "Edit a.rs"),
            tool(Edit, "Edit a.rs"),
            tool(Edit, "Edit b.rs"),
            tool(Subagent, "Explore"),
            tool(Think, "Plan"),
            tool(Other, "x"),
        ]);
        assert_eq!(
            runs,
            [run(0, 5, "1 subagent · Edited 2 files · 1 other tool call")]
        );
    }
}
