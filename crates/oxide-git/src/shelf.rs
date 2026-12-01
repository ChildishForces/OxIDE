//! The shelf (D-668), IntelliJ's Shelve Changes and Unshelve: local
//! changes put aside as a patch (with a message, and the files' texts as
//! they were, to show), the files rolled back; applied again later. A
//! shelf is a folder in OxIDE's own data for the project, never in the
//! repository: `changes.patch`, `message.txt`, `files.txt` (a status
//! letter, a tab and a path a line) and `files/` with the texts.

use std::path::{Path, PathBuf};

use crate::cli::git;

/// A shelved change list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shelf {
    pub dir: PathBuf,
    pub message: String,
    /// Seconds since the epoch.
    pub time: i64,
    /// Each file's status letter and path (relative).
    pub files: Vec<(char, String)>,
}

/// The local changes to `files` (relative; none: all), with their status
/// letters: `M`, `A`, `D`, or `?` for untracked.
pub fn changed(root: &Path, files: &[String]) -> Result<Vec<(char, String)>, String> {
    let head = git(root, &["rev-parse", "--verify", "-q", "HEAD"]).is_ok();
    let mut out = Vec::new();
    if head {
        let mut a = vec!["diff", "--name-status", "--no-renames", "HEAD", "--"];
        a.extend(files.iter().map(String::as_str));
        for l in git(root, &a)?.lines() {
            if let Some((s, p)) = l.split_once('\t') {
                out.push((s.chars().next().unwrap_or('M'), p.to_string()));
            }
        }
    }
    let mut u = vec!["ls-files", "--others", "--exclude-standard", "--"];
    u.extend(files.iter().map(String::as_str));
    for p in git(root, &u)?.lines().filter(|l| !l.is_empty()) {
        out.push(('?', p.to_string()));
    }
    Ok(out)
}

/// Shelve the changes to `files` (relative; none: all) into a new shelf
/// under `store`, then take them out of the working tree.
pub fn shelve(root: &Path, store: &Path, message: &str, files: &[String]) -> Result<Shelf, String> {
    let changes = changed(root, files)?;
    if changes.is_empty() {
        return Err("No changes to shelve".into());
    }
    let rels: Vec<String> = changes.iter().map(|(_, p)| p.clone()).collect();
    let patch = crate::patch::local_patch(root, &rels)?;
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let mut dir = store.join(format!("{time}"));
    let mut n = 1;
    while dir.exists() {
        dir = store.join(format!("{time}-{n}"));
        n += 1;
    }
    let io = |e: std::io::Error| format!("can't write the shelf: {e}");
    std::fs::create_dir_all(dir.join("files")).map_err(io)?;
    std::fs::write(dir.join("changes.patch"), &patch).map_err(io)?;
    std::fs::write(dir.join("message.txt"), message.trim()).map_err(io)?;
    let list: String = changes.iter().map(|(s, p)| format!("{s}\t{p}\n")).collect();
    std::fs::write(dir.join("files.txt"), list).map_err(io)?;
    for (s, p) in &changes {
        if *s != 'D' {
            let to = dir.join("files").join(p);
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent).map_err(io)?;
            }
            std::fs::copy(root.join(p), &to).map_err(io)?;
        }
    }
    // Out of the working tree: tracked ones as at HEAD, new ones gone.
    let tracked: Vec<&str> = changes
        .iter()
        .filter(|(s, _)| matches!(s, 'M' | 'D' | 'T'))
        .map(|(_, p)| p.as_str())
        .collect();
    if !tracked.is_empty() {
        let mut a = vec!["restore", "--source=HEAD", "--staged", "--worktree", "--"];
        a.extend(tracked);
        git(root, &a)?;
    }
    for (s, p) in &changes {
        if matches!(s, 'A' | '?') {
            if *s == 'A' {
                let _ = git(root, &["rm", "--cached", "-q", "--", p]);
            }
            let _ = std::fs::remove_file(root.join(p));
        }
    }
    Ok(Shelf {
        dir,
        message: message.trim().to_string(),
        time,
        files: changes,
    })
}

/// The shelves under `store`, newest first.
pub fn list(store: &Path) -> Vec<Shelf> {
    let Ok(rd) = std::fs::read_dir(store) else {
        return Vec::new();
    };
    let mut v: Vec<Shelf> = rd
        .flatten()
        .filter(|e| e.path().join("changes.patch").exists())
        .map(|e| read(&e.path()))
        .collect();
    v.sort_by(|a, b| b.time.cmp(&a.time).then(b.dir.cmp(&a.dir)));
    v
}

fn read(dir: &Path) -> Shelf {
    let name = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let time = name
        .split('-')
        .next()
        .and_then(|t| t.parse().ok())
        .unwrap_or(0);
    let files = std::fs::read_to_string(dir.join("files.txt"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let (s, p) = l.split_once('\t')?;
            Some((s.chars().next()?, p.to_string()))
        })
        .collect();
    Shelf {
        dir: dir.to_path_buf(),
        message: std::fs::read_to_string(dir.join("message.txt")).unwrap_or_default(),
        time,
        files,
    }
}

/// A shelved file's text as shelved (`None`: it was deleted).
pub fn text(shelf: &Shelf, rel: &str) -> Option<String> {
    std::fs::read_to_string(shelf.dir.join("files").join(rel)).ok()
}

/// Unshelve: the shelf's patch applied to the working tree; with `remove`,
/// the shelf goes once it has.
pub fn unshelve(root: &Path, shelf: &Shelf, remove: bool) -> Result<String, String> {
    let patch = std::fs::read_to_string(shelf.dir.join("changes.patch"))
        .map_err(|e| format!("can't read the shelf: {e}"))?;
    let r = crate::patch::apply(root, &patch)?;
    if remove {
        delete(shelf)?;
    }
    Ok(r)
}

pub fn delete(shelf: &Shelf) -> Result<String, String> {
    std::fs::remove_dir_all(&shelf.dir).map_err(|e| format!("can't delete the shelf: {e}"))?;
    Ok(String::new())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// Shelve (a change, a new file), the tree clean; listed with its
    /// message and files; a file's text as shelved; unshelve brings it all
    /// back and removes the shelf.
    #[test]
    fn shelve_and_unshelve() {
        let dir = std::env::temp_dir().join(format!("oxide-shelf-{}", std::process::id()));
        let store = dir.with_extension("store");
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&store);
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
        std::fs::write(dir.join("new.txt"), "n\n").unwrap();
        let s = shelve(&dir, &store, "wip", &[]).unwrap();
        assert_eq!(g(&["status", "--porcelain"]), "");
        assert!(!dir.join("new.txt").exists());
        let l = list(&store);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].message, "wip");
        assert_eq!(
            l[0].files,
            [('M', "a.txt".to_string()), ('?', "new.txt".to_string())]
        );
        assert_eq!(text(&s, "a.txt").as_deref(), Some("A\n"));
        unshelve(&dir, &l[0], true).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "A\n");
        assert_eq!(std::fs::read_to_string(dir.join("new.txt")).unwrap(), "n\n");
        assert!(list(&store).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&store);
    }
}
