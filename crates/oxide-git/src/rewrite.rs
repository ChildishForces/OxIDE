//! Changing history (D-663), as IntelliJ's log does: cherry-pick, revert,
//! undo the last commit, reset the branch, and rewrites through an
//! interactive rebase whose todo OxIDE writes itself (drop, reword,
//! squash, fixup, stop to edit). No editor ever opens: messages go in
//! through `exec git commit --amend --only -F file`.

use std::path::{Path, PathBuf};

use crate::cli::git;

/// How Reset Current Branch to Here resets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResetMode {
    /// The changes stay staged.
    Soft,
    /// The changes stay, unstaged.
    Mixed,
    /// The changes go.
    Hard,
    /// Like hard, but local changes are kept (refused where they'd clash).
    Keep,
}

impl ResetMode {
    fn flag(self) -> &'static str {
        match self {
            ResetMode::Soft => "--soft",
            ResetMode::Mixed => "--mixed",
            ResetMode::Hard => "--hard",
            ResetMode::Keep => "--keep",
        }
    }
}

/// Cherry-pick `ids` (oldest first) onto the current branch.
pub fn cherry_pick(root: &Path, ids: &[String]) -> Result<String, String> {
    let mut a = vec!["-c", "core.editor=true", "cherry-pick"];
    a.extend(ids.iter().map(String::as_str));
    git(root, &a)
}

/// Revert `ids` (newest first), each a new commit with git's message.
pub fn revert(root: &Path, ids: &[String]) -> Result<String, String> {
    let mut a = vec!["-c", "core.editor=true", "revert", "--no-edit"];
    a.extend(ids.iter().map(String::as_str));
    git(root, &a)
}

/// Undo Commit: the last commit undone, its changes kept staged.
pub fn undo_commit(root: &Path) -> Result<String, String> {
    git(root, &["reset", "--soft", "HEAD~1"])
}

/// Reset Current Branch to Here.
pub fn reset(root: &Path, id: &str, mode: ResetMode) -> Result<String, String> {
    git(root, &["reset", mode.flag(), id])
}

/// Whether `id` is on the current branch (an ancestor of `HEAD`).
pub fn on_branch(root: &Path, id: &str) -> bool {
    git(root, &["merge-base", "--is-ancestor", id, "HEAD"]).is_ok()
}

/// Whether `id` is on a remote branch already (pushed).
pub fn pushed(root: &Path, id: &str) -> bool {
    git(root, &["branch", "-r", "--contains", id]).is_ok_and(|o| !o.trim().is_empty())
}

/// One commit's part in a rewrite.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Pick(String),
    /// With a new message.
    Reword(String, String),
    /// Stop after it, to amend it.
    Edit(String),
    /// Into the one before, its message dropped.
    Fixup(String),
    /// Into the one before, the messages joined; `Some`: the joined
    /// message as given (after the last of a run of squashes).
    Squash(String, Option<String>),
    Drop(String),
    /// Picked, then a patch (a file) taken back out of it and the commit
    /// amended: Drop Selected Changes.
    PickWithout(String, PathBuf),
    /// As `PickWithout`, then the patch committed on its own after it,
    /// with the message in the file (S24: Extract Selected Changes to
    /// Separate Commit).
    PickExtracting(String, PathBuf, PathBuf),
}

impl Step {
    pub fn id(&self) -> &str {
        match self {
            Step::Pick(i)
            | Step::Reword(i, _)
            | Step::Edit(i)
            | Step::Fixup(i)
            | Step::Squash(i, _)
            | Step::Drop(i)
            | Step::PickWithout(i, _)
            | Step::PickExtracting(i, ..) => i,
        }
    }
}

/// The commits after `base` (`None`: from the first) up to `HEAD`, oldest
/// first, refusing merges (a rewrite would flatten them).
pub fn commits_since(root: &Path, base: Option<&str>) -> Result<Vec<String>, String> {
    let range = match base {
        Some(b) => format!("{b}..HEAD"),
        None => "HEAD".into(),
    };
    let merges = git(root, &["rev-list", "--merges", &range])?;
    if !merges.trim().is_empty() {
        return Err("There are merge commits in the way; rewriting would flatten them".into());
    }
    Ok(git(root, &["rev-list", "--reverse", &range])?
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect())
}

/// Interactively Rebase from Here: `id` and the commits after it up to
/// `HEAD`, oldest first, with their messages, and the base (`id`'s
/// parent; `None`: it's the first commit).
pub fn rebase_commits(
    root: &Path,
    id: &str,
) -> Result<(Option<String>, Vec<crate::Commit>), String> {
    if !on_branch(root, id) {
        return Err("That commit isn't on the current branch".into());
    }
    let base = parent(root, id);
    let range = match &base {
        Some(b) => format!("{b}..HEAD"),
        None => "HEAD".into(),
    };
    let merges = git(root, &["rev-list", "--merges", &range])?;
    if !merges.trim().is_empty() {
        return Err("There are merge commits in the way; rewriting would flatten them".into());
    }
    let format = format!(
        "--format=%H{f}%P{f}%an{f}%ae{f}%at{f}%ai{f}%B{r}",
        f = crate::cli::FIELD,
        r = crate::cli::RECORD
    );
    let mut commits = crate::cli::parse_log(&crate::cli::git_raw(
        root,
        &["log", &format, "--reverse", &range],
    )?);
    // `--reverse` with a range keeps the order oldest first.
    commits.retain(|c| !c.id.is_empty());
    Ok((base, commits))
}

/// Rebase… interactively (S15): the commits on the current branch after
/// `upstream` (`upstream..HEAD`), oldest first, with `upstream` as the
/// base they're rebased onto.
pub fn commits_after(
    root: &Path,
    upstream: &str,
) -> Result<(Option<String>, Vec<crate::Commit>), String> {
    let range = format!("{upstream}..HEAD");
    let merges = git(root, &["rev-list", "--merges", &range])?;
    if !merges.trim().is_empty() {
        return Err("There are merge commits in the way; rewriting would flatten them".into());
    }
    let format = format!(
        "--format=%H{f}%P{f}%an{f}%ae{f}%at{f}%ai{f}%B{r}",
        f = crate::cli::FIELD,
        r = crate::cli::RECORD
    );
    let mut commits = crate::cli::parse_log(&crate::cli::git_raw(
        root,
        &["log", &format, "--reverse", &range],
    )?);
    commits.retain(|c| !c.id.is_empty());
    if commits.is_empty() {
        return Err(format!("Nothing to rebase: no commits after {upstream}"));
    }
    Ok((Some(upstream.to_string()), commits))
}

/// The parent of `id` (`None`: it's a root commit).
pub fn parent(root: &Path, id: &str) -> Option<String> {
    git(root, &["rev-parse", "--verify", "-q", &format!("{id}^")])
        .ok()
        .map(|s| s.trim().to_string())
}

fn temp(name: &str, text: &str) -> Result<PathBuf, String> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let p = std::env::temp_dir().join(format!(
        "oxide-rewrite-{}-{}-{name}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&p, text).map_err(|e| format!("can't write {}: {e}", p.display()))?;
    Ok(p)
}

/// A path for the shell git runs editors and `exec` lines with.
fn quoted(p: &Path) -> String {
    format!(
        "'{}'",
        p.to_string_lossy()
            .replace('\\', "/")
            .replace('\'', "'\\''")
    )
}

/// The todo for `steps`; message files written as needed (listed in
/// `files`).
fn todo(steps: &[Step], files: &mut Vec<PathBuf>) -> Result<String, String> {
    let mut out = String::new();
    let mut amend = |out: &mut String, msg: &str| -> Result<(), String> {
        let f = temp("message", msg)?;
        files.push(f.clone());
        out.push_str(&format!(
            "exec git commit --amend --only --allow-empty --no-verify -F {}\n",
            quoted(&f)
        ));
        Ok(())
    };
    for s in steps {
        match s {
            Step::Pick(i) => out.push_str(&format!("pick {i}\n")),
            Step::Reword(i, m) => {
                out.push_str(&format!("pick {i}\n"));
                amend(&mut out, m)?;
            }
            Step::Edit(i) => out.push_str(&format!("edit {i}\n")),
            Step::Fixup(i) => out.push_str(&format!("fixup {i}\n")),
            Step::Squash(i, m) => {
                // Fixup, the message given after: no editor for squash's.
                out.push_str(&format!("fixup {i}\n"));
                if let Some(m) = m {
                    amend(&mut out, m)?;
                }
            }
            Step::Drop(i) => out.push_str(&format!("drop {i}\n")),
            Step::PickWithout(i, patch) => {
                out.push_str(&format!("pick {i}\n"));
                out.push_str(&format!(
                    "exec git apply -R --index {} && git commit --amend --no-edit --allow-empty --no-verify\n",
                    quoted(patch)
                ));
            }
            Step::PickExtracting(i, patch, message) => {
                out.push_str(&format!("pick {i}\n"));
                out.push_str(&format!(
                    "exec git apply -R --index {p} && git commit --amend --no-edit --allow-empty --no-verify && git apply --index {p} && git commit --no-verify --cleanup=strip -F {m}\n",
                    p = quoted(patch),
                    m = quoted(message)
                ));
            }
        }
    }
    Ok(out)
}

/// Rewrite the commits after `base` (`None`: all) as `steps` say (every
/// one of them, oldest first). Local changes are stashed around it; a
/// conflict stops it, to be continued or aborted as any rebase.
pub fn rewrite(root: &Path, base: Option<&str>, steps: &[Step]) -> Result<String, String> {
    rewrite_onto(root, None, base, steps)
}

/// [`rewrite`], the commits going onto `onto` (`--onto`) when given.
pub fn rewrite_onto(
    root: &Path,
    onto: Option<&str>,
    base: Option<&str>,
    steps: &[Step],
) -> Result<String, String> {
    let mut messages = Vec::new();
    let todo = temp("todo", &todo(steps, &mut messages)?)?;
    let seq = format!("sequence.editor=cp {}", quoted(&todo));
    let mut a = vec![
        "-c",
        "core.editor=true",
        "-c",
        seq.as_str(),
        "rebase",
        "-i",
        "--autostash",
    ];
    if let Some(o) = onto {
        a.extend(["--onto", o]);
    }
    match base {
        Some(b) => a.push(b),
        None => a.push("--root"),
    }
    let r = git(root, &a);
    let _ = std::fs::remove_file(&todo);
    // A rebase stopped part way still needs its messages.
    if r.is_ok() {
        for m in messages {
            let _ = std::fs::remove_file(m);
        }
    }
    r
}

/// Steps keeping every commit after `base`, with `change` applied to the
/// ones it names (`None`: unchanged).
pub fn steps_with(
    root: &Path,
    base: Option<&str>,
    change: &dyn Fn(&str) -> Option<Step>,
) -> Result<Vec<Step>, String> {
    Ok(commits_since(root, base)?
        .into_iter()
        .map(|id| change(&id).unwrap_or(Step::Pick(id)))
        .collect())
}

/// What commit `id` changed in `files` (relative), as a patch.
pub fn patch_of(root: &Path, id: &str, files: &[String]) -> Result<String, String> {
    let mut a = vec![
        "diff-tree",
        "-p",
        "--root",
        "--binary",
        "--no-color",
        id,
        "--",
    ];
    a.extend(files.iter().map(String::as_str));
    let out = crate::cli::git_raw(root, &a)?;
    // diff-tree starts with the commit's id: the patch is what follows.
    Ok(out.split_once('\n').map_or(String::new(), |(first, rest)| {
        if first.trim() == id {
            rest.to_string()
        } else {
            out.clone()
        }
    }))
}

/// Cherry-Pick Selected Changes (`reverse` false) and Revert Selected
/// Changes (true): commit `id`'s changes to `files` applied to the working
/// tree, or taken back out of it, as local changes.
pub fn apply_changes(
    root: &Path,
    id: &str,
    files: &[String],
    reverse: bool,
) -> Result<String, String> {
    let patch = patch_of(root, id, files)?;
    if patch.trim().is_empty() {
        return Err("Those files have no changes in that commit".into());
    }
    let f = temp("patch", &patch)?;
    let fs = f.to_string_lossy().into_owned();
    let mut a = vec!["apply", "--whitespace=nowarn"];
    if reverse {
        a.push("-R");
    }
    a.push(&fs);
    let r = git(root, &a);
    let _ = std::fs::remove_file(&f);
    r
}

/// Drop Selected Changes: commit `id` rewritten without its changes to
/// `files`.
pub fn drop_changes(root: &Path, id: &str, files: &[String]) -> Result<String, String> {
    let patch = patch_of(root, id, files)?;
    if patch.trim().is_empty() {
        return Err("Those files have no changes in that commit".into());
    }
    let f = temp("patch", &patch)?;
    let base = oldest_base(root, &[id.to_string()])?;
    let steps = steps_with(root, base.as_deref(), &|c| {
        (c == id).then(|| Step::PickWithout(c.to_string(), f.clone()))
    })?;
    let r = rewrite(root, base.as_deref(), &steps);
    if r.is_ok() {
        let _ = std::fs::remove_file(&f);
    }
    r
}

/// Extract Selected Changes to Separate Commit (S24): commit `id`
/// rewritten without its changes to `files`, which become a commit of
/// their own right after it, with `message` (the author's the original's
/// committer: git's for the new commit).
pub fn extract_changes(
    root: &Path,
    id: &str,
    files: &[String],
    message: &str,
) -> Result<String, String> {
    if message.trim().is_empty() {
        return Err("The new commit needs a message".into());
    }
    let patch = patch_of(root, id, files)?;
    if patch.trim().is_empty() {
        return Err("Those files have no changes in that commit".into());
    }
    let f = temp("patch", &patch)?;
    let m = temp("message", message)?;
    let base = oldest_base(root, &[id.to_string()])?;
    let steps = steps_with(root, base.as_deref(), &|c| {
        (c == id).then(|| Step::PickExtracting(c.to_string(), f.clone(), m.clone()))
    })?;
    let r = rewrite(root, base.as_deref(), &steps);
    if r.is_ok() {
        let _ = std::fs::remove_file(&f);
        let _ = std::fs::remove_file(&m);
    }
    r
}

/// Drop Commits: `ids` taken out of the branch.
pub fn drop(root: &Path, ids: &[String]) -> Result<String, String> {
    let base = oldest_base(root, ids)?;
    let steps = steps_with(root, base.as_deref(), &|id| {
        ids.iter()
            .any(|i| i == id)
            .then(|| Step::Drop(id.to_string()))
    })?;
    rewrite(root, base.as_deref(), &steps)
}

/// Edit Commit Message: `HEAD`'s amended, an earlier one's rewritten.
pub fn reword(root: &Path, id: &str, message: &str) -> Result<String, String> {
    let head = git(root, &["rev-parse", "HEAD"])?;
    if head.trim() == id {
        let f = temp("message", message)?;
        let r = git(
            root,
            &[
                "commit",
                "--amend",
                "--only",
                "--allow-empty",
                "--no-verify",
                "-F",
                &f.to_string_lossy(),
            ],
        );
        let _ = std::fs::remove_file(&f);
        return r;
    }
    let base = parent(root, id);
    let steps = steps_with(root, base.as_deref(), &|c| {
        (c == id).then(|| Step::Reword(c.to_string(), message.to_string()))
    })?;
    rewrite(root, base.as_deref(), &steps)
}

/// Amend an older commit (S24): `HEAD` (just committed for it) folded
/// into `target`, whose message becomes `message`; the commits between
/// kept, after it.
pub fn fold_head_into(root: &Path, target: &str, message: &str) -> Result<String, String> {
    let head = git(root, &["rev-parse", "HEAD"])?.trim().to_string();
    let base = parent(root, target);
    let all = commits_since(root, base.as_deref())?;
    let mut steps = Vec::new();
    for c in all.iter().filter(|c| **c != head) {
        steps.push(Step::Pick(c.clone()));
        if c == target {
            steps.push(Step::Squash(head.clone(), Some(message.to_string())));
        }
    }
    rewrite(root, base.as_deref(), &steps)
}

/// Squash Commits: `ids` (each on the branch, in any order) into the
/// oldest of them, with `message`; the others between stay where they
/// are, after it.
pub fn squash(root: &Path, ids: &[String], message: &str) -> Result<String, String> {
    let base = oldest_base(root, ids)?;
    let all = commits_since(root, base.as_deref())?;
    let chosen: Vec<&String> = all.iter().filter(|c| ids.contains(c)).collect();
    let Some((first, rest)) = chosen.split_first() else {
        return Err("Nothing to squash".into());
    };
    let mut steps = vec![Step::Pick((*first).clone())];
    for (k, c) in rest.iter().enumerate() {
        let last = k + 1 == rest.len();
        steps.push(Step::Squash(
            (*c).clone(),
            last.then(|| message.to_string()),
        ));
    }
    for c in &all {
        if c != *first && !ids.contains(c) {
            steps.push(Step::Pick(c.clone()));
        }
    }
    rewrite(root, base.as_deref(), &steps)
}

/// The base for rewriting `ids`: the oldest one's parent (`None`: it's
/// the first commit). Each must be on the branch.
fn oldest_base(root: &Path, ids: &[String]) -> Result<Option<String>, String> {
    if let Some(off) = ids.iter().find(|i| !on_branch(root, i)) {
        return Err(format!(
            "{} isn't on the current branch",
            &off[..off.len().min(8)]
        ));
    }
    let all = commits_since(root, None)?;
    let oldest = all
        .iter()
        .find(|c| ids.contains(c))
        .ok_or("No commits to rewrite")?;
    Ok(parent(root, oldest))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn repo(name: &str) -> (PathBuf, Vec<String>) {
        let dir = std::env::temp_dir().join(format!("oxide-rw-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let g = |a: &[&str]| git(&dir, a).unwrap();
        g(&["init", "-q", "-b", "main"]);
        g(&["config", "user.name", "T"]);
        g(&["config", "user.email", "t@t"]);
        g(&["config", "commit.gpgsign", "false"]);
        let mut ids = Vec::new();
        for (i, n) in ["a", "b", "c", "d"].iter().enumerate() {
            std::fs::write(dir.join(format!("{n}.txt")), format!("{i}\n")).unwrap();
            g(&["add", "."]);
            g(&["commit", "-qm", &format!("add {n}")]);
            ids.push(g(&["rev-parse", "HEAD"]).trim().to_string());
        }
        (dir, ids)
    }

    fn subjects(dir: &Path) -> Vec<String> {
        git(dir, &["log", "--format=%s"])
            .unwrap()
            .lines()
            .map(str::to_string)
            .collect()
    }

    /// Drop, reword (HEAD's and an earlier one's), squash with a message,
    /// local changes kept round them.
    #[test]
    fn rewrites_drop_reword_and_squash() {
        let (dir, ids) = repo("a");
        std::fs::write(dir.join("a.txt"), "local\n").unwrap();
        drop(&dir, std::slice::from_ref(&ids[1])).unwrap();
        assert_eq!(subjects(&dir), ["add d", "add c", "add a"]);
        assert!(!dir.join("b.txt").exists());
        assert_eq!(
            std::fs::read_to_string(dir.join("a.txt")).unwrap(),
            "local\n"
        );
        let head = git(&dir, &["rev-parse", "HEAD"]).unwrap();
        reword(&dir, &head, "D!").unwrap();
        let c = git(&dir, &["rev-parse", "HEAD~1"]).unwrap();
        reword(&dir, &c, "C!\n\nbody").unwrap();
        assert_eq!(subjects(&dir), ["D!", "C!", "add a"]);
        let all: Vec<String> = git(&dir, &["rev-list", "HEAD"])
            .unwrap()
            .lines()
            .map(str::to_string)
            .collect();
        // Squash the first and the third (a and D!): into a, C! after.
        squash(&dir, &[all[0].clone(), all[2].clone()], "a and d").unwrap();
        assert_eq!(subjects(&dir), ["C!", "a and d"]);
        assert!(dir.join("d.txt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Selected changes: one file's changes of a commit reverted and
    /// cherry-picked in the working tree, and dropped from the commit.
    #[test]
    fn selected_changes_revert_pick_and_drop() {
        let (dir, ids) = repo("c");
        // A commit changing two files.
        std::fs::write(dir.join("a.txt"), "A\n").unwrap();
        std::fs::write(dir.join("b.txt"), "B\n").unwrap();
        git(&dir, &["commit", "-qam", "both"]).unwrap();
        let both = git(&dir, &["rev-parse", "HEAD"]).unwrap();
        apply_changes(&dir, &both, &["a.txt".into()], true).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "0\n");
        assert_eq!(std::fs::read_to_string(dir.join("b.txt")).unwrap(), "B\n");
        git(&dir, &["checkout", "--", "."]).unwrap();
        // On another branch: a.txt's change alone picked.
        git(&dir, &["checkout", "-q", "-b", "side", &ids[3]]).unwrap();
        apply_changes(&dir, &both, &["a.txt".into()], false).unwrap();
        assert_eq!(git(&dir, &["status", "--porcelain"]).unwrap(), "M a.txt");
        git(&dir, &["checkout", "-q", "-f", "main"]).unwrap();
        // Dropped from the commit: it keeps b.txt's change only.
        drop_changes(&dir, &both, &["a.txt".into()]).unwrap();
        assert_eq!(
            git(&dir, &["show", "--name-only", "--format=", "HEAD"]).unwrap(),
            "b.txt"
        );
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "0\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Extract Selected Changes (S24): a commit split, the selected file's
    /// changes in a new commit right after it; the commits after kept.
    #[test]
    fn extract_selected_changes() {
        let (dir, _) = repo("x");
        std::fs::write(dir.join("a.txt"), "A\n").unwrap();
        std::fs::write(dir.join("b.txt"), "B\n").unwrap();
        git(&dir, &["commit", "-qam", "both"]).unwrap();
        let both = git(&dir, &["rev-parse", "HEAD"]).unwrap();
        std::fs::write(dir.join("c.txt"), "C\n").unwrap();
        git(&dir, &["add", "c.txt"]).unwrap();
        git(&dir, &["commit", "-qm", "after"]).unwrap();
        assert!(extract_changes(&dir, &both, &["a.txt".into()], "  ").is_err());
        extract_changes(&dir, &both, &["a.txt".into()], "only a\n\nsplit out").unwrap();
        assert_eq!(subjects(&dir)[..3], ["after", "only a", "both"]);
        let files = |rev: &str| git(&dir, &["show", "--name-only", "--format=", rev]).unwrap();
        assert_eq!(files("HEAD~1"), "a.txt");
        assert_eq!(files("HEAD~2"), "b.txt");
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "A\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Cherry-pick, revert, undo, reset.
    #[test]
    fn pick_revert_undo_and_reset() {
        let (dir, ids) = repo("b");
        git(&dir, &["checkout", "-q", "-b", "side", &ids[1]]).unwrap();
        cherry_pick(&dir, &[ids[3].clone()]).unwrap();
        assert_eq!(subjects(&dir), ["add d", "add b", "add a"]);
        revert(&dir, &[git(&dir, &["rev-parse", "HEAD"]).unwrap()]).unwrap();
        assert!(!dir.join("d.txt").exists());
        assert!(subjects(&dir)[0].starts_with("Revert"));
        undo_commit(&dir).unwrap();
        assert_eq!(git(&dir, &["status", "--porcelain"]).unwrap(), "D  d.txt");
        git(&dir, &["checkout", "-q", "-f", "main"]).unwrap();
        reset(&dir, &ids[1], ResetMode::Hard).unwrap();
        assert_eq!(subjects(&dir), ["add b", "add a"]);
        assert!(on_branch(&dir, &ids[0]) && !on_branch(&dir, &ids[3]));
        assert!(!pushed(&dir, &ids[0]));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
