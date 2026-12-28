//! The staging area (D-655), as IntelliJ's (`GitStageTracker`,
//! `StagingAreaOperation`): each file's staged and unstaged state from
//! `git status`, staging and unstaging files, staging or unstaging one
//! change, and committing what's staged.

use std::path::{Path, PathBuf};
use std::process::Command;

use oxide_vcs::{CommitOptions, StageEntry, StatusKind};

use crate::cli::{amend_args, git, older_target};

fn kind(c: u8) -> Option<StatusKind> {
    match c {
        b'M' | b'T' => Some(StatusKind::Modified),
        b'A' => Some(StatusKind::Added),
        b'D' => Some(StatusKind::Deleted),
        b'R' | b'C' => Some(StatusKind::Renamed),
        _ => None,
    }
}

/// `git status --porcelain=v1 -z` read: each entry's two columns.
pub fn parse_status(root: &Path, out: &str) -> Vec<StageEntry> {
    let mut entries = Vec::new();
    let mut parts = out.split('\0').filter(|s| !s.is_empty());
    while let Some(p) = parts.next() {
        if p.len() < 4 {
            continue;
        }
        let (x, y) = (p.as_bytes()[0], p.as_bytes()[1]);
        let path = root.join(&p[3..]);
        // A rename's or copy's old name follows.
        if x == b'R' || x == b'C' || y == b'R' || y == b'C' {
            parts.next();
        }
        let unmerged = matches!(
            (x, y),
            (b'D', b'D') | (b'A', b'U') | (b'U', _) | (_, b'U') | (b'A', b'A')
        );
        let untracked = x == b'?' && y == b'?';
        if x == b'!' {
            continue;
        }
        entries.push(StageEntry {
            path,
            staged: (!unmerged && !untracked).then(|| kind(x)).flatten(),
            unstaged: (!unmerged && !untracked).then(|| kind(y)).flatten(),
            untracked,
            unmerged,
        });
    }
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    entries
}

/// Add ignored files all the same (`git add -f`).
pub fn add_ignored(root: &Path, paths: &[PathBuf]) -> Result<(), String> {
    let paths: Vec<String> = paths
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    let mut args = vec!["add", "-f", "--"];
    args.extend(paths.iter().map(String::as_str));
    git(root, &args).map(drop)
}

/// Every changed file's staged and unstaged state.
pub fn status(root: &Path) -> Result<Vec<StageEntry>, String> {
    let out = crate::cli::git_unlogged(
        root,
        &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
    )?;
    Ok(parse_status(root, &out))
}

fn rels(root: &Path, paths: &[PathBuf]) -> Vec<String> {
    paths
        .iter()
        .map(|p| {
            p.strip_prefix(root)
                .unwrap_or(p)
                .to_string_lossy()
                .into_owned()
        })
        .collect()
}

/// Stage files (`git add -A`, which stages deletions too).
pub fn stage(root: &Path, paths: &[PathBuf]) -> Result<String, String> {
    let r = rels(root, paths);
    let mut a = vec!["add", "-A", "--"];
    a.extend(r.iter().map(String::as_str));
    git(root, &a)
}

/// Stage All (`git add -A`), or Stage All Tracked (`git add -u`).
pub fn stage_all(root: &Path, tracked_only: bool) -> Result<String, String> {
    git(root, &["add", if tracked_only { "-u" } else { "-A" }])
}

/// Unstage files: their index entries back to `HEAD`'s (none without a
/// `HEAD`).
pub fn unstage(root: &Path, paths: &[PathBuf]) -> Result<String, String> {
    let r = rels(root, paths);
    let head = git(root, &["rev-parse", "--verify", "-q", "HEAD"]).is_ok();
    let mut a = if head {
        vec!["reset", "-q", "--"]
    } else {
        vec!["rm", "--cached", "-q", "-r", "--"]
    };
    a.extend(r.iter().map(String::as_str));
    git(root, &a)
}

/// A file's staged text (`:path`), with `\n` line ends; `None` if it isn't
/// in the index.
pub fn index_text(root: &Path, path: &Path) -> Option<String> {
    crate::cli::text_at_rev(root, "", path)
}

/// Put `bytes` in the index as `path`'s content (staging or unstaging a
/// change: the file's new staged text).
pub fn set_index(root: &Path, path: &Path, bytes: &[u8]) -> Result<String, String> {
    use std::io::Write;
    let rel = rels(root, &[path.to_path_buf()]).remove(0);
    let mut child = Command::new(crate::cli::git_path())
        .args(["hash-object", "-w", "--stdin"])
        .current_dir(root)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("can't run git: {e}"))?;
    if let Some(mut i) = child.stdin.take() {
        i.write_all(bytes).map_err(|e| e.to_string())?;
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    let blob = String::from_utf8_lossy(&out.stdout).trim().to_string();
    // The mode the index has, else the file's.
    let staged = git(root, &["ls-files", "-s", "--", &rel]).unwrap_or_default();
    let mode = staged
        .split_whitespace()
        .next()
        .filter(|m| m.len() == 6)
        .map(str::to_string)
        .unwrap_or_else(|| "100644".into());
    git(
        root,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("{mode},{blob},{rel}"),
        ],
    )
}

/// Commit what's staged; with `all`, every tracked change instead
/// (Commit All when Nothing Is Staged).
pub fn commit_staged(
    root: &Path,
    message: &str,
    o: &CommitOptions,
    all: bool,
) -> Result<String, String> {
    let older = older_target(o, root);
    let mut args = vec!["commit", "-m", message];
    if all {
        args.push("-a");
    }
    args.extend(amend_args(o, &older));
    if o.signoff {
        args.push("--signoff");
    }
    let author = o.author.as_ref().map(|a| format!("--author={a}"));
    if let Some(a) = &author {
        args.push(a);
    }
    if o.no_verify {
        args.push("--no-verify");
    }
    let out = git(root, &args)?;
    crate::cli::finish_amend(root, &older, message, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_columns() {
        let root = Path::new("/r");
        let e = parse_status(
            root,
            "M  a.rs\0 M b.rs\0MM c.rs\0?? d.rs\0UU e.rs\0R  new.rs\0old.rs\0 D f.rs\0",
        );
        type Row = (String, Option<StatusKind>, Option<StatusKind>, bool, bool);
        let summary: Vec<Row> = e
            .iter()
            .map(|e| {
                (
                    e.path.file_name().unwrap().to_string_lossy().into_owned(),
                    e.staged,
                    e.unstaged,
                    e.untracked,
                    e.unmerged,
                )
            })
            .collect();
        use StatusKind::*;
        assert_eq!(
            summary,
            [
                ("a.rs".into(), Some(Modified), None, false, false),
                ("b.rs".into(), None, Some(Modified), false, false),
                ("c.rs".into(), Some(Modified), Some(Modified), false, false),
                ("d.rs".into(), None, None, true, false),
                ("e.rs".into(), None, None, false, true),
                ("f.rs".into(), None, Some(Deleted), false, false),
                ("new.rs".into(), Some(Renamed), None, false, false),
            ]
        );
    }

    /// Staging, a change put in the index, unstaging, and a commit of
    /// what's staged, on a real repository.
    #[test]
    fn stage_unstage_and_commit() {
        let tmp = std::env::temp_dir().join(format!("oxide-stage-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        git(&tmp, &["init", "-q"]).unwrap();
        git(&tmp, &["config", "user.name", "T"]).unwrap();
        git(&tmp, &["config", "user.email", "t@t"]).unwrap();
        git(&tmp, &["config", "commit.gpgsign", "false"]).unwrap();
        let a = tmp.join("a.txt");
        std::fs::write(&a, "one\n").unwrap();
        stage(&tmp, std::slice::from_ref(&a)).unwrap();
        commit_staged(&tmp, "first", &CommitOptions::default(), false).unwrap();
        std::fs::write(&a, "one\ntwo\nthree\n").unwrap();
        let st = status(&tmp).unwrap();
        assert_eq!(st[0].unstaged, Some(StatusKind::Modified));
        assert_eq!(st[0].staged, None);
        // Part of it into the index.
        set_index(&tmp, &a, b"one\ntwo\n").unwrap();
        assert_eq!(index_text(&tmp, &a).as_deref(), Some("one\ntwo\n"));
        let st = status(&tmp).unwrap();
        assert_eq!(
            (st[0].staged, st[0].unstaged),
            (Some(StatusKind::Modified), Some(StatusKind::Modified))
        );
        commit_staged(&tmp, "second", &CommitOptions::default(), false).unwrap();
        assert_eq!(git(&tmp, &["show", "HEAD:a.txt"]).unwrap(), "one\ntwo");
        // Stage, then unstage.
        stage(&tmp, std::slice::from_ref(&a)).unwrap();
        assert_eq!(status(&tmp).unwrap()[0].unstaged, None);
        unstage(&tmp, std::slice::from_ref(&a)).unwrap();
        assert_eq!(status(&tmp).unwrap()[0].staged, None);
        // Nothing staged: Commit All takes the tracked change.
        commit_staged(&tmp, "all", &CommitOptions::default(), true).unwrap();
        assert_eq!(
            git(&tmp, &["show", "HEAD:a.txt"]).unwrap(),
            "one\ntwo\nthree"
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
