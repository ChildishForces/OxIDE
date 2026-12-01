//! Patches (D-667), as IntelliJ's Create Patch, Copy as Patch to
//! Clipboard and Apply Patch: unified diffs git can apply, of commits or
//! of local changes (untracked files too), and applying one.

use std::path::Path;
use std::process::Command;

use crate::cli::{git, git_path, git_raw};

/// The empty tree: what a first commit's changes are against.
const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

/// The changes of commits `ids` (oldest first) as one patch: from the
/// oldest's parent to the newest.
pub fn commits_patch(root: &Path, ids: &[String]) -> Result<String, String> {
    let (Some(oldest), Some(newest)) = (ids.first(), ids.last()) else {
        return Err("No commits".into());
    };
    let base = crate::rewrite::parent(root, oldest).unwrap_or_else(|| EMPTY_TREE.to_string());
    git_raw(
        root,
        &["diff", "--binary", "--no-color", &base, newest, "--"],
    )
}

/// Local changes to `files` (relative; none: all) against `HEAD` (or,
/// before the first commit, nothing) as a patch, untracked files as
/// added ones.
pub fn local_patch(root: &Path, files: &[String]) -> Result<String, String> {
    let head = git(root, &["rev-parse", "--verify", "-q", "HEAD"]).is_ok();
    let base = if head { "HEAD" } else { EMPTY_TREE };
    let mut a = vec!["diff", "--binary", "--no-color", base, "--"];
    a.extend(files.iter().map(String::as_str));
    let mut out = git_raw(root, &a)?;
    // Untracked files: `diff --no-index` against nothing (exit 1: differ).
    let mut u = vec!["ls-files", "--others", "--exclude-standard", "--"];
    u.extend(files.iter().map(String::as_str));
    for f in git(root, &u)?.lines().filter(|l| !l.is_empty()) {
        let o = Command::new(git_path())
            .args([
                "--no-pager",
                "diff",
                "--binary",
                "--no-color",
                "--no-index",
                "/dev/null",
                f,
            ])
            .current_dir(root)
            .output()
            .map_err(|e| format!("can't run git: {e}"))?;
        let text = String::from_utf8_lossy(&o.stdout);
        // Its paths as the rest's: `a/` and `b/` with the file's name.
        out.push_str(&text.replace("b/dev/null", "/dev/null"));
    }
    Ok(out)
}

/// Apply `patch` to the working tree: plainly, else three-way (conflicts
/// marked in the files).
pub fn apply(root: &Path, patch: &str) -> Result<String, String> {
    if patch.trim().is_empty() {
        return Err("The patch is empty".into());
    }
    let f = std::env::temp_dir().join(format!(
        "oxide-apply-{}-{}.patch",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    std::fs::write(&f, patch).map_err(|e| e.to_string())?;
    let fs = f.to_string_lossy().into_owned();
    let r = git(root, &["apply", "--whitespace=nowarn", &fs])
        .or_else(|_| git(root, &["apply", "--3way", "--whitespace=nowarn", &fs]));
    let _ = std::fs::remove_file(&f);
    r
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// A commit's patch and local changes' (untracked included) taken out
    /// and applied back.
    #[test]
    fn patches_of_commits_and_local_changes_apply() {
        let dir = std::env::temp_dir().join(format!("oxide-patch-{}", std::process::id()));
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
        let first = g(&["rev-parse", "HEAD"]);
        std::fs::write(dir.join("a.txt"), "A\n").unwrap();
        g(&["commit", "-qam", "second"]);
        let second = g(&["rev-parse", "HEAD"]);
        // Both commits: a.txt added as `A`.
        let p = commits_patch(&dir, &[first.clone(), second.clone()]).unwrap();
        assert!(p.contains("new file mode") && p.contains("+A"));
        // The second alone, taken back and applied again.
        let p = commits_patch(&dir, std::slice::from_ref(&second)).unwrap();
        g(&["reset", "-q", "--hard", &first]);
        apply(&dir, &p).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "A\n");
        // Local changes with an untracked file.
        std::fs::write(dir.join("new.txt"), "n\n").unwrap();
        let p = local_patch(&dir, &[]).unwrap();
        g(&["checkout", "--", "."]);
        std::fs::remove_file(dir.join("new.txt")).unwrap();
        apply(&dir, &p).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "A\n");
        assert_eq!(std::fs::read_to_string(dir.join("new.txt")).unwrap(), "n\n");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
