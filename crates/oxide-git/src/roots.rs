//! Several Git roots in one project (S16 multi-root, IntelliJ's Directory
//! Mappings): the repositories inside a project besides the one it's in,
//! found by walking its folders for a `.git` (a folder, or a worktree's or
//! submodule's file), without running git.

use std::path::{Path, PathBuf};

/// Folders not looked in: build output and dependencies (big, and their
/// checkouts aren't the project's own), and hidden folders.
const SKIP: [&str; 9] = [
    "node_modules",
    "target",
    "build",
    "dist",
    "out",
    "Pods",
    "venv",
    "__pycache__",
    "DerivedData",
];

/// How deep to look, and how many folders at most (a huge tree stops the
/// walk rather than stalling it).
const MAX_DEPTH: usize = 6;
const MAX_DIRS: usize = 20_000;

/// The repositories under `project` (not `project` itself), sorted.
pub fn detect(project: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![(project.to_path_buf(), 0usize)];
    let mut seen = 0;
    while let Some((dir, depth)) = stack.pop() {
        seen += 1;
        if seen > MAX_DIRS {
            break;
        }
        if depth > 0 && dir.join(".git").exists() {
            out.push(dir.clone());
        }
        if depth >= MAX_DEPTH {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            let name = e.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.') || SKIP.contains(&name.as_ref()) {
                continue;
            }
            // Not through links: a link out of the project, or a loop.
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                stack.push((e.path(), depth + 1));
            }
        }
    }
    out.sort();
    out
}

/// Whether `dir` is a repository's root (its own `.git`).
pub fn is_root(dir: &Path) -> bool {
    dir.join(".git").exists()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_nested_repositories_not_in_build_folders() {
        let base = std::env::temp_dir().join(format!("oxide-roots-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        for d in [
            "libs/a/.git",
            "libs/b",
            "node_modules/x/.git",
            "deep/1/2/3/c/.git",
            ".hidden/d/.git",
        ] {
            std::fs::create_dir_all(base.join(d)).unwrap();
        }
        // A worktree's or submodule's `.git` is a file.
        std::fs::write(base.join("libs/b/.git"), "gitdir: elsewhere\n").unwrap();
        assert_eq!(
            detect(&base),
            [
                base.join("deep/1/2/3/c"),
                base.join("libs/a"),
                base.join("libs/b")
            ]
        );
        assert!(is_root(&base.join("libs/a")));
        let _ = std::fs::remove_dir_all(&base);
    }
}
