//! Lore's blame: `file audit`, in ranges of lines.

use std::path::Path;

use oxide_vcs::{
    Annotations, Blame, BlameLine, BlameOptions, LineCommits, Repository, Revision, line_changes,
};

use crate::cli::Events;
use crate::{Lore, cant, cli, graph};

/// Each line's revision: an index into the ids.
#[derive(Debug, Default, PartialEq)]
struct Audit {
    lines: Vec<usize>,
    ids: Vec<String>,
}

fn audit(events: &Events) -> Result<Audit, String> {
    let mut audit = Audit::default();
    let mut lines: Vec<Option<usize>> = Vec::new();
    for range in events.all("fileAudit") {
        let id = cli::id(&range["revision"]).filter(|_| range["outcome"] == "attributed");
        let id = id.ok_or("Lore can't say who changed every line of this file")?;
        let commit = audit.ids.iter().position(|i| *i == id);
        let commit = commit.unwrap_or_else(|| {
            audit.ids.push(id);
            audit.ids.len() - 1
        });
        let at = |name: &str| range[name].as_u64().unwrap_or(0) as usize;
        let (first, last) = (at("lineFirst"), at("lineLast"));
        if first == 0 || last < first {
            return Err("Lore's blame has lines it doesn't number".into());
        }
        if lines.len() < last {
            lines.resize(last, None);
        }
        lines[first - 1..last].fill(Some(commit));
    }
    let lines: Option<Vec<usize>> = lines.into_iter().collect();
    audit.lines = lines.ok_or("Lore's blame leaves lines out")?;
    Ok(audit)
}

/// Where line `line` of `new` was in `old`, by what changed from `old` to
/// `new`. One in a change: where that starts.
fn before(changes: &[oxide_vcs::LineChange], line: usize) -> usize {
    let mut shift = 0isize;
    for change in changes {
        if line < change.new.start {
            break;
        }
        if line < change.new.end {
            return change.old.start;
        }
        shift += change.old.len() as isize - change.new.len() as isize;
    }
    (line as isize + shift).max(0) as usize
}

impl Lore {
    fn audited(&self, path: &str, id: &str, options: &BlameOptions) -> Result<Audit, String> {
        let mut args = vec!["file", "audit", "--revision", id, "--max-revisions", "0"];
        if options.ignore_whitespace {
            args.push("--ignore-space-change");
        }
        args.extend(["--", path]);
        audit(&self.run(&args)?)
    }
}

impl Annotations for Lore {
    fn latest(&self, path: &Path) -> Result<LineCommits, String> {
        let id = self.some_id(&Revision::Current)?;
        let audit = self.audited(&self.rel(path)?, &id, &BlameOptions::default())?;
        Ok(LineCommits {
            commits: self.named(&audit.ids)?,
            lines: audit.lines,
        })
    }

    fn annotate(
        &self,
        path: &Path,
        at: &Revision,
        options: &BlameOptions,
    ) -> Result<Blame, String> {
        if !options.hidden.is_empty() {
            return Err(cant("look past a commit in a blame"));
        }
        let (rel, id) = (self.rel(path)?, self.some_id(at)?);
        let audit = self.audited(&rel, &id, options)?;
        let commits = self.named(&audit.ids)?;
        // The path at each revision that changed the file, newest first.
        let history = self.history_of(&rel, &id)?;
        let place = |commit: &str| history.iter().position(|(h, _)| h == commit);
        let previous = commits.iter().map(|c| {
            let (_, was) = history.get(place(&c.id)? + 1)?;
            Some((c.parents.first()?.clone(), cli::absolute(&self.root, was)))
        });
        let previous = previous.collect();
        // Lore doesn't say a line's place in its commit: from the texts.
        let text = |path: &Path, id: &str| {
            let at = Revision::Id(id.to_string());
            let read = self.content(path, &at, oxide_vcs::NO_LIMIT);
            read.map(|c| c.into_text().unwrap_or_default())
        };
        let now = text(path, &id)?;
        let changes = graph::at_once(&commits, |c| {
            let there = place(&c.id).map_or(rel.as_str(), |i| history[i].1.as_str());
            let old = text(&cli::absolute(&self.root, there), &c.id)?;
            Ok::<_, String>(line_changes(&old, &now))
        });
        let changes: Vec<_> = changes.into_iter().collect::<Result<_, _>>()?;
        let lines = audit
            .lines
            .iter()
            .enumerate()
            .map(|(line, &commit)| BlameLine {
                commit,
                orig_line: before(&changes[commit], line),
            });
        Ok(Blame {
            lines: lines.collect(),
            previous,
            committed: commits.iter().map(|c| c.time).collect(),
            commits,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_as_lines() {
        let range = |id: &str, first: u32, last: u32, outcome: &str| {
            format!(
                r#"{{"tagName":"fileAudit","data":{{"revision":"{id}","lineFirst":{first},"lineLast":{last},"outcome":"{outcome}"}}}}"#
            )
        };
        let read = |ranges: &[String]| audit(&Events::parse(&ranges.join("\n")));
        let ok = "attributed";
        let found = read(&[
            range("b", 2, 3, ok),
            range("a", 1, 1, ok),
            range("a", 4, 4, ok),
        ]);
        let found = found.unwrap();
        assert_eq!(found.lines, [1, 0, 0, 1]);
        assert_eq!(found.ids, ["b", "a"]);
        assert!(read(&[range("b", 2, 3, ok)]).is_err(), "line 1 left out");
        assert!(read(&[range("b", 1, 1, "obliterated")]).is_err());
        assert_eq!(read(&[]).unwrap(), Audit::default());
    }

    #[test]
    fn where_a_line_was() {
        let changes = line_changes("a\nb\nc\nd\n", "new\na\nB\nd\n");
        assert_eq!(before(&changes, 1), 0);
        assert_eq!(before(&changes, 2), 1);
        assert_eq!(before(&changes, 3), 3);
        assert_eq!(before(&[], 7), 7);
    }
}
