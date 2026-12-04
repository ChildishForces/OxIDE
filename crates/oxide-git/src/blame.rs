//! Blame at any revision, ignoring revisions (D-662), as IntelliJ's
//! Annotate Revision, Annotate Previous Revision and Hide Revision need:
//! `git blame --porcelain`, each line's commit and its line there, and
//! each commit's previous one.

use std::collections::HashMap;
use std::path::Path;

use crate::Commit;
use crate::cli::git_raw;

/// A line's blame: its commit (an index into the commits) and its line
/// (0-based) in that commit's version of the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlameLine {
    pub commit: usize,
    pub orig_line: usize,
}

/// A file blamed: each line's, the commits, and each commit's previous
/// commit and the file's name there (`None`: it added the line first).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Blame {
    pub lines: Vec<BlameLine>,
    pub commits: Vec<Commit>,
    pub previous: Vec<Option<(String, String)>>,
    /// Each commit's commit time (S24; the commits' `time` is the
    /// author's).
    pub committed: Vec<i64>,
}

/// How lines are attributed (S24, IntelliJ's Annotate ▸ Options).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BlameOptions {
    /// Whitespace changes don't count (`-w`).
    pub ignore_whitespace: bool,
    pub movements: Movements,
}

/// Lines moved or copied go to where they came from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Movements {
    #[default]
    None,
    /// Within the file (`-M`).
    WithinFile,
    /// From other files changed in the same commit too (`-C`).
    AcrossFiles,
}

/// Blame `rel` at `rev` (`None`: the working tree's file), ignoring the
/// revisions `ignore` (their lines go to the commits before them).
pub fn blame(
    root: &Path,
    rev: Option<&str>,
    rel: &str,
    ignore: &[String],
) -> Result<Blame, String> {
    blame_with(root, rev, rel, ignore, BlameOptions::default())
}

/// `blame` with options (S24).
pub fn blame_with(
    root: &Path,
    rev: Option<&str>,
    rel: &str,
    ignore: &[String],
    opts: BlameOptions,
) -> Result<Blame, String> {
    let mut args: Vec<String> = vec!["blame".into(), "--porcelain".into()];
    if opts.ignore_whitespace {
        args.push("-w".into());
    }
    match opts.movements {
        Movements::None => {}
        Movements::WithinFile => args.push("-M".into()),
        Movements::AcrossFiles => args.push("-C".into()),
    }
    for i in ignore {
        args.push(format!("--ignore-rev={i}"));
    }
    if let Some(r) = rev {
        args.push(r.to_string());
    }
    args.push("--".into());
    args.push(rel.to_string());
    let argv: Vec<&str> = args.iter().map(String::as_str).collect();
    Ok(parse(&git_raw(root, &argv)?))
}

/// `git blame --porcelain`'s output read.
pub fn parse(out: &str) -> Blame {
    let mut b = Blame::default();
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut current: Option<usize> = None;
    for line in out.lines() {
        if line.starts_with('\t') {
            continue;
        }
        let mut words = line.split(' ');
        let first = words.next().unwrap_or("");
        let is_header = first.len() == 40 && first.chars().all(|c| c.is_ascii_hexdigit());
        if is_header {
            let orig: usize = words.next().and_then(|w| w.parse().ok()).unwrap_or(1);
            let k = *index.entry(first.to_string()).or_insert_with(|| {
                b.commits.push(Commit {
                    id: first.to_string(),
                    parents: Vec::new(),
                    author: String::new(),
                    email: String::new(),
                    time: 0,
                    offset: 0,
                    summary: String::new(),
                    message: String::new(),
                });
                b.previous.push(None);
                b.committed.push(0);
                b.commits.len() - 1
            });
            current = Some(k);
            b.lines.push(BlameLine {
                commit: k,
                orig_line: orig.saturating_sub(1),
            });
            continue;
        }
        let Some(k) = current else { continue };
        let rest = line.split_once(' ').map_or("", |(_, r)| r);
        let c = &mut b.commits[k];
        match first {
            "author" => c.author = rest.to_string(),
            "author-mail" => c.email = rest.trim_matches(['<', '>']).to_string(),
            "author-time" => c.time = rest.parse().unwrap_or(0),
            "committer-time" => b.committed[k] = rest.parse().unwrap_or(0),
            "author-tz" => {
                let sign = if rest.starts_with('-') { -1 } else { 1 };
                let digits = rest.trim_start_matches(['+', '-']);
                let (h, m) = digits.split_at(digits.len().min(2));
                c.offset = sign
                    * (h.parse::<i32>().unwrap_or(0) * 3600 + m.parse::<i32>().unwrap_or(0) * 60);
            }
            "summary" => {
                c.summary = rest.to_string();
                c.message = rest.to_string();
            }
            "previous" => {
                if let Some((sha, file)) = rest.split_once(' ') {
                    c.parents = vec![sha.to_string()];
                    b.previous[k] = Some((sha.to_string(), file.to_string()));
                }
            }
            _ => {}
        }
    }
    b
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::cli::git;

    /// Options (S24): a whitespace-only change ignored gives its lines to
    /// the commit before; a line moved within the file stays its first
    /// commit's with Detect Movements; commit times read.
    #[test]
    fn blame_options() {
        let dir = std::env::temp_dir().join(format!("oxide-blame-opts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let g = |a: &[&str]| git(&dir, a).unwrap();
        g(&["init", "-q"]);
        g(&["config", "user.name", "Ann"]);
        g(&["config", "user.email", "ann@x"]);
        let body: String = (0..8)
            .map(|i| format!("line number {i} of the file\n"))
            .collect();
        std::fs::write(dir.join("f"), &body).unwrap();
        g(&["add", "f"]);
        g(&["commit", "-qm", "first"]);
        let first = g(&["rev-parse", "HEAD"]);
        // Whitespace only on line 0; lines 5..8 moved to the top.
        let lines: Vec<String> = body.lines().map(String::from).collect();
        let mut moved: Vec<String> = lines[5..].to_vec();
        moved.push(format!("  {}", lines[0]));
        moved.extend(lines[1..5].iter().cloned());
        std::fs::write(dir.join("f"), moved.join("\n") + "\n").unwrap();
        g(&["commit", "-qam", "second"]);
        let who = |b: &Blame, line: usize| b.commits[b.lines[line].commit].id.clone();
        let plain = blame(&dir, None, "f", &[]).unwrap();
        assert_ne!(who(&plain, 3), first, "the reindented line is the second's");
        assert!(plain.committed.iter().all(|t| *t > 0));
        let opts = BlameOptions {
            ignore_whitespace: true,
            movements: Movements::WithinFile,
        };
        let b = blame_with(&dir, None, "f", &[], opts).unwrap();
        assert_eq!(who(&b, 3), first, "whitespace ignored");
        assert_eq!(who(&b, 0), first, "moved within the file");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Each line's commit and its line there; a revision hidden gives its
    /// lines to the commit before; blame at an older revision.
    #[test]
    fn blame_at_revisions_and_hiding_them() {
        let dir = std::env::temp_dir().join(format!("oxide-blame-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let g = |a: &[&str]| git(&dir, a).unwrap();
        g(&["init", "-q"]);
        g(&["config", "user.name", "Ann Lee"]);
        g(&["config", "user.email", "ann@x"]);
        g(&["config", "commit.gpgsign", "false"]);
        std::fs::write(dir.join("a.txt"), "one\ntwo\n").unwrap();
        g(&["add", "."]);
        g(&["commit", "-qm", "first"]);
        let first = g(&["rev-parse", "HEAD"]).trim().to_string();
        std::fs::write(dir.join("a.txt"), "zero\none\nTWO\n").unwrap();
        g(&["commit", "-qam", "second"]);
        let second = g(&["rev-parse", "HEAD"]).trim().to_string();
        let b = blame(&dir, Some("HEAD"), "a.txt", &[]).unwrap();
        let who: Vec<(&str, usize)> = b
            .lines
            .iter()
            .map(|l| (b.commits[l.commit].summary.as_str(), l.orig_line))
            .collect();
        assert_eq!(who, [("second", 0), ("first", 0), ("second", 2)]);
        let s = b.commits.iter().position(|c| c.id == second).unwrap();
        assert_eq!(
            b.previous[s].as_ref().map(|p| p.0.as_str()),
            Some(first.as_str())
        );
        assert_eq!(b.commits[s].author, "Ann Lee");
        assert_eq!(b.commits[s].email, "ann@x");
        // At the first revision: its two lines.
        let old = blame(&dir, Some(&first), "a.txt", &[]).unwrap();
        assert_eq!(old.lines.len(), 2);
        assert!(old.lines.iter().all(|l| old.commits[l.commit].id == first));
        // Hiding the second: `TWO` goes to the first (where `two` was).
        let hidden = blame(&dir, Some("HEAD"), "a.txt", std::slice::from_ref(&second)).unwrap();
        let c = &hidden.commits[hidden.lines[2].commit];
        assert_eq!(c.id, first);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
