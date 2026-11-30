//! A file's or folder's history and a selection's (D-659), as IntelliJ's
//! Show History and Show History for Selection: `git log` on a path,
//! following a file's renames, and `git log -L` on lines.

use std::path::Path;

use crate::Commit;
use crate::cli::{FIELD, RECORD, git_raw, parse_log};

fn format() -> String {
    format!("--format=%H{FIELD}%P{FIELD}%an{FIELD}%ae{FIELD}%at{FIELD}%ai{FIELD}%B{RECORD}")
}

/// The commits that changed `rel` (a file or folder, relative to `root`),
/// newest first, each with the path it had there: a file's renames are
/// followed (`--follow`, `file` true); a folder's is its own.
pub fn file_history(root: &Path, rel: &str, file: bool) -> Result<Vec<(Commit, String)>, String> {
    let fmt = format();
    let mut args = vec!["log", fmt.as_str()];
    if file {
        args.push("--follow");
    }
    args.extend(["--", rel]);
    let commits = parse_log(&git_raw(root, &args)?);
    if !file {
        return Ok(commits.into_iter().map(|c| (c, rel.to_string())).collect());
    }
    // Each commit's name for it.
    let names = git_raw(
        root,
        &[
            "log",
            "--follow",
            "--name-only",
            &format!("--format={RECORD}%H"),
            "--",
            rel,
        ],
    )?;
    let paths: std::collections::HashMap<&str, &str> = names
        .split(RECORD)
        .filter_map(|r| {
            let mut lines = r.lines().filter(|l| !l.trim().is_empty());
            let id = lines.next()?.trim();
            let path = lines.next_back()?.trim();
            Some((id, path))
        })
        .collect();
    Ok(commits
        .into_iter()
        .map(|c| {
            let p = paths.get(c.id.as_str()).map_or(rel, |p| *p).to_string();
            (c, p)
        })
        .collect())
}

/// The commits that changed lines `lines` (0-based, end exclusive) of
/// `rel` as it is at `HEAD`, newest first (`git log -L`).
pub fn line_history(
    root: &Path,
    rel: &str,
    lines: std::ops::Range<usize>,
) -> Result<Vec<Commit>, String> {
    let (start, end) = (lines.start + 1, lines.end.max(lines.start + 1));
    let range = format!("-L{start},{end}:{rel}");
    let fmt = format();
    Ok(parse_log(&git_raw(root, &["log", &range, "-s", &fmt])?))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::cli::git;

    /// A renamed file's history goes on before the rename, each commit
    /// with its name then; a folder's, every commit under it; a line's,
    /// the commits that touched it.
    #[test]
    fn histories_of_files_folders_and_lines() {
        let dir = std::env::temp_dir().join(format!("oxide-hist-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        let g = |a: &[&str]| git(&dir, a).unwrap();
        g(&["init", "-q"]);
        g(&["config", "user.name", "T"]);
        g(&["config", "user.email", "t@t"]);
        g(&["config", "commit.gpgsign", "false"]);
        std::fs::write(dir.join("src/a.txt"), "one\ntwo\nthree\n").unwrap();
        g(&["add", "."]);
        g(&["commit", "-qm", "add a"]);
        g(&["mv", "src/a.txt", "src/b.txt"]);
        g(&["commit", "-qm", "rename"]);
        std::fs::write(dir.join("src/b.txt"), "one\nTWO\nthree\n").unwrap();
        g(&["commit", "-qam", "change two"]);
        std::fs::write(dir.join("other.txt"), "x\n").unwrap();
        g(&["add", "."]);
        g(&["commit", "-qm", "other"]);
        let h = file_history(&dir, "src/b.txt", true).unwrap();
        let got: Vec<(&str, &str)> = h
            .iter()
            .map(|(c, p)| (c.summary.as_str(), p.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                ("change two", "src/b.txt"),
                ("rename", "src/b.txt"),
                ("add a", "src/a.txt")
            ]
        );
        let folder = file_history(&dir, "src", false).unwrap();
        assert_eq!(folder.len(), 3);
        let line = line_history(&dir, "src/b.txt", 1..2).unwrap();
        let got: Vec<&str> = line.iter().map(|c| c.summary.as_str()).collect();
        assert_eq!(got, ["change two", "add a"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
