//! Add to .gitignore and Add to .git/info/exclude (S15), IntelliJ's: the
//! files a path can be ignored in, and the line that ignores it there.

use std::path::{Path, PathBuf};

/// Where `path` (in the repository at `root`) can be ignored: each
/// `.gitignore` from its folder up to the root that exists, nearest first,
/// then the root's (even if it doesn't exist yet: it's made), as IntelliJ
/// lists them. The repository's own `info/exclude` is [`exclude_file`].
pub fn ignore_files(root: &Path, path: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut dir = path.parent();
    while let Some(d) = dir {
        if !d.starts_with(root) {
            break;
        }
        let f = d.join(".gitignore");
        if d == root || f.is_file() {
            out.push(f);
        }
        if d == root {
            break;
        }
        dir = d.parent();
    }
    out
}

/// The repository's `info/exclude` (ignored for this clone only).
pub fn exclude_file(root: &Path) -> PathBuf {
    let git = root.join(".git");
    // A worktree's `.git` file names its git dir; `info/` is the common one.
    let dir = std::fs::read_to_string(&git)
        .ok()
        .and_then(|t| {
            t.trim()
                .strip_prefix("gitdir:")
                .map(|d| PathBuf::from(d.trim()))
        })
        .map(|d| {
            let d = if d.is_absolute() { d } else { root.join(d) };
            std::fs::read_to_string(d.join("commondir"))
                .ok()
                .map(|c| d.join(c.trim()))
                .unwrap_or(d)
        })
        .unwrap_or(git);
    dir.join("info").join("exclude")
}

/// The line ignoring `path` in `ignore_file`: its path from the file's
/// folder (`info/exclude`'s: from the root), anchored with `/`, a folder's
/// ending in `/`, gitignore's special characters escaped.
pub fn ignore_line(ignore_file: &Path, root: &Path, path: &Path, is_dir: bool) -> String {
    let base = match ignore_file.file_name().and_then(|n| n.to_str()) {
        Some(".gitignore") => ignore_file.parent().unwrap_or(root),
        _ => root,
    };
    let rel = path.strip_prefix(base).unwrap_or(path);
    let mut line = String::from("/");
    let parts: Vec<String> = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    for (i, p) in parts.iter().enumerate() {
        if i > 0 {
            line.push('/');
        }
        for (j, ch) in p.chars().enumerate() {
            let lead = i == 0 && j == 0 && (ch == '#' || ch == '!');
            if lead || matches!(ch, '*' | '?' | '[' | '\\') {
                line.push('\\');
            }
            line.push(ch);
        }
    }
    // A trailing space is dropped by git unless escaped.
    if line.ends_with(' ') {
        line.pop();
        line.push_str("\\ ");
    }
    if is_dir {
        line.push('/');
    }
    line
}

/// Add `line` to `ignore_file` (made, with its folder, if need be) unless
/// it's there already, on a line of its own.
pub fn add_line(ignore_file: &Path, line: &str) -> Result<(), String> {
    let text = std::fs::read_to_string(ignore_file).unwrap_or_default();
    if text.lines().any(|l| l.trim_end() == line) {
        return Ok(());
    }
    if let Some(dir) = ignore_file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let mut out = text;
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(line);
    out.push('\n');
    std::fs::write(ignore_file, out)
        .map_err(|e| format!("Can't write {}: {e}", ignore_file.display()))
}

/// The repository's ignored files and folders (the Commit window's
/// Ignored Files, S15): git's `status --ignored`, a folder that's ignored
/// whole listed once, as itself. Absolute paths, sorted.
pub fn ignored(root: &Path) -> Result<Vec<PathBuf>, String> {
    let out = crate::cli::git_unlogged(
        root,
        &[
            "status",
            "--porcelain=v1",
            "--ignored=matching",
            "--untracked-files=normal",
            "-z",
        ],
    )?;
    let mut all: Vec<PathBuf> = out
        .split('\0')
        .filter_map(|e| e.strip_prefix("!! "))
        .map(|rel| root.join(rel.trim_end_matches('/')))
        .collect();
    all.sort();
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_files_and_escapes() {
        let root = std::env::temp_dir().join(format!("oxide-ignore-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("src/deep")).unwrap();
        std::fs::write(root.join("src/.gitignore"), "old\n").unwrap();
        let file = root.join("src/deep/a b.log");
        assert_eq!(
            ignore_files(&root, &file),
            [root.join("src/.gitignore"), root.join(".gitignore")],
            "the nearest that exists, then the root's"
        );
        assert_eq!(
            ignore_line(&root.join("src/.gitignore"), &root, &file, false),
            "/deep/a b.log"
        );
        assert_eq!(
            ignore_line(
                &root.join(".gitignore"),
                &root,
                &root.join("src/deep"),
                true
            ),
            "/src/deep/"
        );
        assert_eq!(
            ignore_line(&exclude_file(&root), &root, &root.join("#x[1].rs"), false),
            "/\\#x\\[1].rs"
        );
        add_line(&root.join("src/.gitignore"), "/deep/a b.log").unwrap();
        add_line(&root.join("src/.gitignore"), "/deep/a b.log").unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join("src/.gitignore")).unwrap(),
            "old\n/deep/a b.log\n"
        );
        add_line(&exclude_file(&root), "/x").unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join(".git/info/exclude")).unwrap(),
            "/x\n"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn ignored_files_and_folders_are_listed() {
        let root = std::env::temp_dir().join(format!("oxide-ignored-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("target/debug")).unwrap();
        crate::cli::git(&root, &["init", "-q"]).unwrap();
        std::fs::write(root.join(".gitignore"), "/target/\n*.log\n").unwrap();
        std::fs::write(root.join("target/debug/x"), "").unwrap();
        std::fs::write(root.join("a.log"), "").unwrap();
        std::fs::write(root.join("main.rs"), "").unwrap();
        assert_eq!(
            ignored(&root).unwrap(),
            [root.join("a.log"), root.join("target")]
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
