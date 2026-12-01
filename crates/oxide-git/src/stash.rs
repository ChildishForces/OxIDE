//! The stash (D-666), as IntelliJ's Stash Changes and Unstash Changes:
//! list, push, apply or pop (with the index), drop, clear, unstash as a
//! branch, and a stash's files.

use std::path::{Path, PathBuf};

use crate::cli::git;

/// A stash: `stash@{n}`, its commit, when, and its message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stash {
    pub name: String,
    pub id: String,
    pub time: i64,
    pub message: String,
}

/// The stashes, newest first.
pub fn list(root: &Path) -> Result<Vec<Stash>, String> {
    let out = git(root, &["stash", "list", "--format=%gd%x1f%H%x1f%ct%x1f%gs"])?;
    Ok(out
        .lines()
        .filter_map(|l| {
            let mut f = l.split('\u{1f}');
            Some(Stash {
                name: f.next()?.to_string(),
                id: f.next()?.to_string(),
                time: f.next()?.parse().unwrap_or(0),
                message: f.next().unwrap_or("").to_string(),
            })
        })
        .collect())
}

/// Stash Changes: local changes stashed (`message`, if any); with
/// `keep_index`, what's staged stays; untracked files go too with
/// `untracked`.
pub fn push(
    root: &Path,
    message: &str,
    keep_index: bool,
    untracked: bool,
) -> Result<String, String> {
    let mut a = vec!["stash", "push"];
    if keep_index {
        a.push("--keep-index");
    }
    if untracked {
        a.push("--include-untracked");
    }
    if !message.trim().is_empty() {
        a.push("-m");
        a.push(message.trim());
    }
    git(root, &a)
}

/// Apply or pop (`pop`) `name`; with `index`, what was staged is staged
/// again.
pub fn apply(root: &Path, name: &str, pop: bool, index: bool) -> Result<String, String> {
    let mut a = vec!["stash", if pop { "pop" } else { "apply" }];
    if index {
        a.push("--index");
    }
    a.push(name);
    git(root, &a)
}

pub fn drop(root: &Path, name: &str) -> Result<String, String> {
    git(root, &["stash", "drop", name])
}

pub fn clear(root: &Path) -> Result<String, String> {
    git(root, &["stash", "clear"])
}

/// Unstash as a new branch `branch`, made at the commit the stash was
/// taken on.
pub fn branch(root: &Path, branch: &str, name: &str) -> Result<String, String> {
    git(root, &["stash", "branch", branch, name])
}

/// A stash's files (absolute) with their status letters, untracked ones
/// too (`?`).
pub fn files(root: &Path, name: &str) -> Result<Vec<(char, PathBuf)>, String> {
    let out = git(
        root,
        &["stash", "show", "--name-status", "--no-renames", name],
    )?;
    let mut v: Vec<(char, PathBuf)> = out
        .lines()
        .filter_map(|l| {
            let (s, p) = l.split_once('\t')?;
            Some((s.chars().next()?, root.join(p)))
        })
        .collect();
    // Untracked files are the stash's third parent.
    if let Ok(u) = git(
        root,
        &["show", "--name-only", "--format=", &format!("{name}^3")],
    ) {
        v.extend(
            u.lines()
                .filter(|l| !l.is_empty())
                .map(|p| ('?', root.join(p))),
        );
    }
    Ok(v)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// Push (keeping the index, with untracked), list, files, apply with
    /// the index, pop, drop, branch, clear.
    #[test]
    fn stash_round_trips() {
        let dir = std::env::temp_dir().join(format!("oxide-stash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let g = |a: &[&str]| git(&dir, a).unwrap();
        g(&["init", "-q", "-b", "main"]);
        g(&["config", "user.name", "T"]);
        g(&["config", "user.email", "t@t"]);
        g(&["config", "commit.gpgsign", "false"]);
        std::fs::write(dir.join("a.txt"), "a\n").unwrap();
        g(&["add", "."]);
        g(&["commit", "-qm", "first"]);
        std::fs::write(dir.join("a.txt"), "A\n").unwrap();
        g(&["add", "a.txt"]);
        std::fs::write(dir.join("new.txt"), "n\n").unwrap();
        push(&dir, "work", false, true).unwrap();
        assert_eq!(g(&["status", "--porcelain"]), "");
        let l = list(&dir).unwrap();
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].name, "stash@{0}");
        assert!(l[0].message.ends_with("work"));
        let f = files(&dir, "stash@{0}").unwrap();
        assert!(f.contains(&('M', dir.join("a.txt"))) && f.contains(&('?', dir.join("new.txt"))));
        apply(&dir, "stash@{0}", false, true).unwrap();
        assert_eq!(g(&["status", "--porcelain"]), "M  a.txt\n?? new.txt");
        g(&["reset", "-q", "--hard"]);
        std::fs::remove_file(dir.join("new.txt")).unwrap();
        apply(&dir, "stash@{0}", true, false).unwrap();
        assert!(list(&dir).unwrap().is_empty());
        push(&dir, "", true, false).unwrap();
        push(&dir, "two", false, true).unwrap_or_default();
        drop(&dir, "stash@{0}").unwrap_or_default();
        branch(&dir, "from-stash", "stash@{0}").unwrap();
        assert_eq!(g(&["branch", "--show-current"]), "from-stash");
        clear(&dir).unwrap();
        assert!(list(&dir).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
