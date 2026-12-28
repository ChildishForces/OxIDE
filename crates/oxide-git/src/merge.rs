//! Three-way merges (D-308), for resolving a file git left conflicted: its
//! versions from the index (the common base, yours and theirs).

use std::path::Path;

use oxide_vcs::merge::Sides;

use crate::cli::{git, git_raw};

/// Read `path`'s versions from the index of the repository at `root`.
pub fn sides(root: &Path, path: &Path) -> Result<Sides, String> {
    let rel = path.strip_prefix(root).unwrap_or(path);
    let rel = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/");
    let stage = |n: u8| git_raw(root, &["show", &format!(":{n}:{rel}")]);
    Ok(Sides {
        base: stage(1).unwrap_or_default(),
        ours: stage(2)?,
        theirs: stage(3)?,
    })
}

/// What kind of conflict a file is in (D-310): text to merge, one side
/// deleting what the other changed, or binary (no lines to merge).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Conflict {
    Text(Sides),
    /// You deleted it; theirs changed it (their text).
    DeletedByUs {
        theirs: String,
    },
    /// They deleted it; you changed it (your text).
    DeletedByThem {
        ours: String,
    },
    Binary,
}

/// The kind of conflict `path` is in, from the index's stages.
pub fn conflict(root: &Path, path: &Path) -> Result<Conflict, String> {
    let rel = rel(root, path);
    let stage = |n: u8| git_raw(root, &["show", &format!(":{n}:{rel}")]).ok();
    let (base, ours, theirs) = (stage(1), stage(2), stage(3));
    let binary = |t: &Option<String>| t.as_ref().is_some_and(|t| t.contains('\0'));
    if binary(&base) || binary(&ours) || binary(&theirs) {
        return Ok(Conflict::Binary);
    }
    Ok(match (ours, theirs) {
        (Some(ours), Some(theirs)) => Conflict::Text(Sides {
            base: base.unwrap_or_default(),
            ours,
            theirs,
        }),
        (None, Some(theirs)) => Conflict::DeletedByUs { theirs },
        (Some(ours), None) => Conflict::DeletedByThem { ours },
        (None, None) => return Err(format!("{rel} isn't in conflict")),
    })
}

/// How a conflict without lines to merge is settled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolution {
    /// Your version (`git checkout --ours`), then `git add`.
    Ours,
    /// Theirs.
    Theirs,
    /// The file deleted (`git rm`).
    Delete,
}

/// Settle `path`'s conflict as `how` says.
pub fn resolve(root: &Path, path: &Path, how: Resolution) -> Result<(), String> {
    let p = path.to_string_lossy();
    match how {
        Resolution::Delete => git(root, &["rm", "-q", "--", &p]).map(|_| ()),
        Resolution::Ours | Resolution::Theirs => {
            let side = if how == Resolution::Ours {
                "--ours"
            } else {
                "--theirs"
            };
            git(root, &["checkout", side, "--", &p])?;
            mark_resolved(root, path)
        }
    }
}

fn rel(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// Mark `path` resolved (`git add`), its text as written.
pub fn mark_resolved(root: &Path, path: &Path) -> Result<(), String> {
    let p = path.to_string_lossy();
    git(root, &["add", "--", &p]).map(|_| ())
}

/// A conflicted file for the Conflicts dialog (S15): its path (relative)
/// and what each side did to it (`Modified`, `Added`, `Deleted`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflicted {
    pub path: String,
    /// Its repository (S16: several roots), and the path as shown (the
    /// root's folder first, for another root than the project's).
    pub root: std::path::PathBuf,
    pub shown: String,
    pub ours: &'static str,
    pub theirs: &'static str,
}

/// The files in conflict, from git's status (`UU`, `AA`, `DU`, `UD`,
/// `AU`, `UA`, `DD`), sorted.
pub fn conflicted(root: &Path) -> Result<Vec<Conflicted>, String> {
    let out = crate::cli::git_unlogged(root, &["status", "--porcelain=v1", "-z"])?;
    let word = |c: char| match c {
        'A' => "Added",
        'D' => "Deleted",
        _ => "Modified",
    };
    let mut all: Vec<Conflicted> = out
        .split('\0')
        .filter_map(|e| {
            let (code, path) = (e.get(..2)?, e.get(3..)?);
            let mut c = code.chars();
            let (x, y) = (c.next()?, c.next()?);
            let unmerged = matches!(code, "DD" | "AU" | "UD" | "UA" | "DU" | "AA" | "UU");
            unmerged.then(|| Conflicted {
                path: path.to_string(),
                root: root.to_path_buf(),
                shown: path.to_string(),
                ours: word(x),
                theirs: word(y),
            })
        })
        .collect();
    all.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(all)
}

/// What stopped on conflicts, as the Conflicts dialog's heading says it
/// (IntelliJ's "Merging branch feature into branch main").
pub fn heading(root: &Path) -> String {
    let dir = git(root, &["rev-parse", "--git-dir"])
        .map(|d| root.join(d.trim()))
        .unwrap_or_else(|_| root.join(".git"));
    let current = git(root, &["symbolic-ref", "--short", "-q", "HEAD"]).unwrap_or_default();
    let read = |f: &str| std::fs::read_to_string(dir.join(f)).ok();
    for d in ["rebase-merge", "rebase-apply"] {
        if let Some(name) = read(&format!("{d}/head-name")) {
            let name = name.trim().trim_start_matches("refs/heads/").to_string();
            let onto = read(&format!("{d}/onto"))
                .and_then(|o| {
                    git(
                        root,
                        &["name-rev", "--name-only", "--no-undefined", o.trim()],
                    )
                    .ok()
                })
                .map(|o| format!(" onto {}", o.trim()))
                .unwrap_or_default();
            return format!("Rebasing branch {name}{onto}");
        }
    }
    if read("CHERRY_PICK_HEAD").is_some() {
        return format!("Cherry-picking into branch {current}");
    }
    if read("REVERT_HEAD").is_some() {
        return format!("Reverting on branch {current}");
    }
    if let Some(msg) = read("MERGE_MSG") {
        let first = msg.lines().next().unwrap_or("").trim().to_string();
        // "Merge branch 'x'", "Merge branch 'x' of url", "Merge remote-tracking branch 'origin/x'".
        if let Some(from) = first.split('\'').nth(1) {
            return format!("Merging branch {from} into branch {current}");
        }
    }
    if current.is_empty() {
        "Conflicts".into()
    } else {
        format!("Merging into branch {current}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "a\nb\nc\nd\ne\nf\ng\n";

    #[cfg(unix)]
    #[test]
    fn reads_a_conflicted_files_versions() {
        let dir = std::env::temp_dir().join(format!("oxide-merge-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let g = |args: &[&str]| git(&dir, args).unwrap();
        g(&["init", "-q", "-b", "main"]);
        g(&["config", "user.email", "t@example.com"]);
        g(&["config", "user.name", "T"]);
        let f = dir.join("f.txt");
        std::fs::write(&f, BASE).unwrap();
        g(&["add", "."]);
        g(&["commit", "-qm", "base"]);
        g(&["checkout", "-qb", "other"]);
        std::fs::write(&f, "a\nb\nc\nTHEIRS\ne\nf\ng\n").unwrap();
        g(&["commit", "-qam", "theirs"]);
        g(&["checkout", "-q", "main"]);
        std::fs::write(&f, "a\nb\nc\nOURS\ne\nf\ng\n").unwrap();
        g(&["commit", "-qam", "ours"]);
        assert!(git(&dir, &["merge", "other"]).is_err(), "conflicts");
        let s = sides(&dir, &f).unwrap();
        assert_eq!(s.base, BASE);
        assert!(s.ours.contains("OURS") && s.theirs.contains("THEIRS"));
        assert!(matches!(conflict(&dir, &f), Ok(Conflict::Text(_))));
        std::fs::write(&f, "a\nb\nc\nBOTH\ne\nf\ng\n").unwrap();
        mark_resolved(&dir, &f).unwrap();
        assert!(!g(&["status", "--porcelain"]).starts_with("UU"));
        g(&["commit", "-qm", "merged"]);
        // They delete it, you change it: kept, or deleted.
        g(&["checkout", "-qb", "gone"]);
        g(&["rm", "-q", "f.txt"]);
        g(&["commit", "-qm", "delete"]);
        g(&["checkout", "-q", "main"]);
        std::fs::write(&f, "changed\n").unwrap();
        g(&["commit", "-qam", "change"]);
        assert!(git(&dir, &["merge", "gone"]).is_err());
        assert_eq!(
            conflict(&dir, &f),
            Ok(Conflict::DeletedByThem {
                ours: "changed\n".into()
            })
        );
        assert_eq!(
            conflicted(&dir).unwrap(),
            [Conflicted {
                path: "f.txt".into(),
                root: dir.clone(),
                shown: "f.txt".into(),
                ours: "Modified",
                theirs: "Deleted"
            }]
        );
        assert_eq!(heading(&dir), "Merging branch gone into branch main");
        resolve(&dir, &f, Resolution::Ours).unwrap();
        assert!(
            g(&["status", "--porcelain"]).is_empty()
                || !g(&["status", "--porcelain"]).contains("UD")
        );
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "changed\n");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
