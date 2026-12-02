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

/// A unified diff of one file (S19: Local History's Create Patch), as
/// `git diff` writes it: `a/` and `b/` paths (`/dev/null` for a side that
/// didn't exist), three lines of context, hunks merged where their
/// context meets. Empty when nothing changed.
pub fn unified_text(rel: &str, old: Option<&str>, new: Option<&str>) -> String {
    const CTX: usize = 3;
    let (o, n) = (old.unwrap_or(""), new.unwrap_or(""));
    let changes = crate::diff::line_changes(o, n);
    if changes.is_empty() {
        return String::new();
    }
    let ol: Vec<&str> = o.lines().collect();
    let nl: Vec<&str> = n.lines().collect();
    let mut out = format!("diff --git a/{rel} b/{rel}\n");
    out.push_str(&match old {
        Some(_) => format!("--- a/{rel}\n"),
        None => "--- /dev/null\n".to_string(),
    });
    out.push_str(&match new {
        Some(_) => format!("+++ b/{rel}\n"),
        None => "+++ /dev/null\n".to_string(),
    });
    let mut i = 0;
    while i < changes.len() {
        let mut j = i;
        while j + 1 < changes.len() && changes[j + 1].old.start <= changes[j].old.end + 2 * CTX {
            j += 1;
        }
        let first = &changes[i];
        let last = &changes[j];
        let so = first.old.start.saturating_sub(CTX);
        let sn = first.new.start - (first.old.start - so);
        let eo = (last.old.end + CTX).min(ol.len());
        let en = (last.new.end + (eo - last.old.end)).min(nl.len());
        let mut body = String::new();
        let mut at = so;
        for c in &changes[i..=j] {
            for l in &ol[at..c.old.start] {
                body.push_str(&format!(" {l}\n"));
            }
            for l in &ol[c.old.clone()] {
                body.push_str(&format!("-{l}\n"));
            }
            for l in &nl[c.new.clone()] {
                body.push_str(&format!("+{l}\n"));
            }
            at = c.old.end;
        }
        for l in &ol[at..eo] {
            body.push_str(&format!(" {l}\n"));
        }
        let span = |start: usize, len: usize| {
            if len == 0 {
                format!("{start},0")
            } else {
                format!("{},{len}", start + 1)
            }
        };
        out.push_str(&format!(
            "@@ -{} +{} @@\n",
            span(so, eo - so),
            span(sn, en - sn)
        ));
        out.push_str(&body);
        i = j + 1;
    }
    out
}

#[cfg(test)]
mod unified_tests {
    #[test]
    fn unified_hunks_as_git_writes_them() {
        let old = "a\nb\nc\nd\ne\nf\ng\nh\ni\nj\n";
        let new = "a\nB\nc\nd\ne\nf\ng\nh\ni\nj\nk\n";
        let t = super::unified_text("x.txt", Some(old), Some(new));
        assert_eq!(
            t,
            "diff --git a/x.txt b/x.txt\n--- a/x.txt\n+++ b/x.txt\n\
             @@ -1,5 +1,5 @@\n a\n-b\n+B\n c\n d\n e\n\
             @@ -8,3 +8,4 @@\n h\n i\n j\n+k\n"
        );
        let added = super::unified_text("n.txt", None, Some("one\n"));
        assert!(
            added.contains("--- /dev/null\n+++ b/n.txt\n@@ -0,0 +1,1 @@\n+one\n"),
            "{added}"
        );
        assert!(super::unified_text("s.txt", Some("same\n"), Some("same\n")).is_empty());
    }
}
