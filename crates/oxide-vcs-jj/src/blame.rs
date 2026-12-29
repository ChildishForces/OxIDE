//! Who changed each line of a file.

use std::collections::HashMap;
use std::path::Path;

use oxide_vcs::{Annotations, Blame, BlameLine, BlameOptions, Commit, Revision, line_changes};
use serde_json::Value;

use crate::cli::{How, file, json};
use crate::{COMMIT, Jj, cant, commit_of, union};

const LINE: &str = r#"json({"id"=>commit.commit_id(),"line"=>original_line_number})++"\n""#;
/// Commits asked about at once: the command line has a limit.
const AT_ONCE: usize = 200;

impl Jj {
    /// Each line's commit, and its line (0-based) there.
    fn lines(&self, rel: &str, rev: &str) -> Result<Vec<(String, usize)>, String> {
        let args = ["file", "annotate", "-r", rev, "-T", LINE, "--", rel];
        let found = json(&self.run(How::Seen, &args)?)?;
        let line = |line: &Value| {
            let id = line["id"].as_str().unwrap_or("").to_string();
            let from = line["line"].as_u64().unwrap_or(1).max(1);
            (id, from as usize - 1)
        };
        Ok(found.iter().map(line).collect())
    }

    /// jj says the commit that moved a file wrote all of it: those of its
    /// `lines` that were in the file it moved go to who wrote them there.
    fn follow(
        &self,
        lines: &mut [(String, usize)],
        commit: &str,
        new: &Path,
        old: &Path,
    ) -> Result<(), String> {
        if lines.iter().all(|(id, _)| id != commit) {
            return Ok(());
        }
        let before = format!("first_parent({commit})");
        let text = |path: &Path, rev: &str| -> Result<String, String> {
            let file = file(&self.rel(path)?);
            let said = self.run(How::Seen, &["file", "show", "-r", rev, "--", &file])?;
            Ok(String::from_utf8_lossy(&said.out).into_owned())
        };
        let (was, now) = (text(old, &before)?, text(new, commit)?);
        let older = self.lines(&self.rel(old)?, &before)?;
        // Each line of the new text, where it was in the old.
        let mut from: Vec<Option<usize>> = Vec::new();
        let mut next = 0;
        for change in line_changes(&was, &now) {
            from.extend(
                (from.len()..change.new.start)
                    .zip(next..)
                    .map(|(_, l)| Some(l)),
            );
            from.extend(change.new.map(|_| None));
            next = change.old.end;
        }
        from.extend((next..older.len()).map(Some));
        for line in lines.iter_mut().filter(|(id, _)| id == commit) {
            let was = from.get(line.1).copied().flatten();
            if let Some(was) = was.and_then(|l| older.get(l)) {
                *line = was.clone();
            }
        }
        Ok(())
    }
}

impl Annotations for Jj {
    fn annotate(
        &self,
        path: &Path,
        at: &Revision,
        options: &BlameOptions,
    ) -> Result<Blame, String> {
        // `ignore_whitespace` and `movements` are only how hard to look.
        if !options.hidden.is_empty() {
            return Err(cant("hide revisions in blame"));
        }
        // As jj last saw it, the current change too: its lines are asked
        // about more than once, and each look at the disk may be another
        // commit.
        let rev = self.at(at).0;
        let rel = self.rel(path)?;
        let mut found = self.lines(&rel, &rev)?;
        let history = self.history(&rel, &rev, false)?;
        for moved in history.windows(2) {
            if let [(commit, new), (_, old)] = moved
                && new != old
            {
                self.follow(&mut found, &commit.id, new, old)?;
            }
        }
        let mut blame = Blame::default();
        let (mut ids, mut index) = (Vec::new(), HashMap::new());
        for (id, orig_line) in found {
            let commit = *index.entry(id.clone()).or_insert_with(|| {
                ids.push(id);
                ids.len() - 1
            });
            blame.lines.push(BlameLine { commit, orig_line });
        }
        let template =
            format!(r#"json({{{COMMIT},"committed"=>committer.timestamp().format("%s")}})++"\n""#);
        let mut commits: HashMap<String, (Commit, Value)> = HashMap::new();
        for some in ids.chunks(AT_ONCE) {
            let args = ["log", "--no-graph", "-r", &union(some), "-T", &template];
            for value in json(&self.run(How::Seen, &args)?)? {
                let commit = commit_of(&value);
                commits.insert(commit.id.clone(), (commit, value));
            }
        }
        for id in &ids {
            let (commit, value) = commits
                .remove(id)
                .ok_or_else(|| format!("Jujutsu has no revision {id}"))?;
            let at = history.iter().position(|(c, _)| c.id == commit.id);
            let older = at.and_then(|i| history.get(i + 1)).map(|(_, p)| p.clone());
            let parent = commit.parents.first().cloned();
            blame.previous.push(parent.zip(older));
            let committed = value["committed"].as_str().and_then(|t| t.parse().ok());
            blame.committed.push(committed.unwrap_or(commit.time));
            blame.commits.push(commit);
        }
        Ok(blame)
    }
}
