//! Writes and network operations through the user's `git` (ADR 0007): the
//! same binary, config, hooks, signing and credentials as the terminal.
//! `git` never prompts here (`GIT_TERMINAL_PROMPT=0`): an operation that
//! needs a password the credential helper doesn't have fails with git's
//! message instead of hanging.

use std::path::{Path, PathBuf};
use std::process::Command;

use oxide_vcs::{FileStatus, StatusKind};

/// Run `git args…` in `root`. `Ok` with its output (stdout then stderr)
/// if it succeeded, else `Err` with its error output.
pub fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new(git_path())
        // No colour codes or pager in what we show.
        // Never the index's optional lock (a status refreshing it): a
        // rebase's own commits mustn't find it taken (D-663).
        .args(["--no-optional-locks", "-c", "color.ui=false", "--no-pager"])
        .args(args)
        .current_dir(root)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .map_err(|e| format!("can't run git: {e}"))?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    crate::console::record(root, args, &text, out.status.success());
    if out.status.success() {
        Ok(text.trim().to_string())
    } else {
        Err(text.trim().to_string())
    }
}

/// `git args…`' standard output exactly as written (a file's text, its
/// last newline kept), or its error output.
pub(crate) fn git_raw(root: &Path, args: &[&str]) -> Result<String, String> {
    let r = git_unlogged(root, args);
    // A file's text isn't worth showing: just whether it worked.
    crate::console::record(
        root,
        args,
        r.as_ref().err().map_or("", String::as_str),
        r.is_ok(),
    );
    r
}

/// As `git_raw`, left out of the Git console (D-428): the branch list
/// read after every status, which would bury what was asked for.
pub(crate) fn git_unlogged(root: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new(git_path())
        // Never the index's optional lock (a status refreshing it): a
        // rebase's own commits mustn't find it taken (D-663).
        .args(["--no-optional-locks", "-c", "color.ui=false", "--no-pager"])
        .args(args)
        .current_dir(root)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .map_err(|e| format!("can't run git: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .unwrap_or(p)
        .to_string_lossy()
        .into_owned()
}

/// The `git` to run (the settings' Path to Git executable, D-160).
static GIT: std::sync::RwLock<String> = std::sync::RwLock::new(String::new());

/// Use `path` as `git` from now on (empty: `git` on the `PATH`).
pub fn set_git_path(path: &str) {
    if let Ok(mut g) = GIT.write() {
        *g = path.to_string();
    }
}

pub(crate) fn git_path() -> String {
    GIT.read()
        .ok()
        .map(|g| g.clone())
        .filter(|g| !g.trim().is_empty())
        .unwrap_or_else(|| "git".into())
}

/// Commit `paths` (changes, additions and deletions) with `message`,
/// whatever else is staged, as IntelliJ commits the files ticked. With
/// `amend`, amend the last commit instead; with `signoff`, add a
/// Signed-off-by line. Returns git's summary.
pub fn commit(
    root: &Path,
    paths: &[PathBuf],
    message: &str,
    amend: bool,
    signoff: bool,
) -> Result<String, String> {
    commit_with(
        root,
        paths,
        message,
        &CommitOptions {
            amend,
            signoff,
            ..Default::default()
        },
    )
}

/// A commit's options (D-651, IntelliJ's Commit Options): amend, sign
/// off, another author (`Name <email>`, `--author`), and the hooks
/// skipped (Run Git hooks off: `--no-verify`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CommitOptions {
    pub amend: bool,
    /// With `amend`, the commit to amend (S24), when not `HEAD`: the
    /// changes committed, then folded into it with the message.
    pub amend_target: Option<String>,
    pub signoff: bool,
    pub author: Option<String>,
    pub no_verify: bool,
}

impl CommitOptions {
    /// The older commit to amend, if it's that and not `HEAD`.
    pub fn older_target(&self, root: &Path) -> Option<String> {
        let t = self.amend_target.as_ref().filter(|_| self.amend)?;
        let head = git(root, &["rev-parse", "HEAD"]).ok()?;
        let t = git(root, &["rev-parse", "--verify", "-q", t]).ok()?;
        (t.trim() != head.trim()).then(|| t.trim().to_string())
    }

    /// `commit`'s arguments for amending: `--amend` for `HEAD`; for an
    /// older commit, a commit of its own (allowed empty: only the
    /// message may change), folded in after.
    pub fn amend_args(&self, older: &Option<String>) -> &'static [&'static str] {
        match (self.amend, older) {
            (true, None) => &["--amend"],
            (true, Some(_)) => &["--allow-empty"],
            _ => &[],
        }
    }
}

/// After committing for an older commit's amend: that commit folded in.
pub fn finish_amend(
    root: &Path,
    older: &Option<String>,
    message: &str,
    out: String,
) -> Result<String, String> {
    match older {
        Some(t) => crate::rewrite::fold_head_into(root, t, message).map(|_| out),
        None => Ok(out),
    }
}

/// `commit` with every option.
pub fn commit_with(
    root: &Path,
    paths: &[PathBuf],
    message: &str,
    o: &CommitOptions,
) -> Result<String, String> {
    let (amend, signoff) = (o.amend, o.signoff);
    let older = o.older_target(root);
    if paths.is_empty() && !amend {
        return Err("No files selected to commit".into());
    }
    let rels: Vec<String> = paths.iter().map(|p| rel(root, p)).collect();
    if !rels.is_empty() {
        // Tracked files (changed or deleted) with `add -u`, which doesn't
        // refuse ones under an ignored folder; new files with `add`.
        let mut ls = vec!["ls-files", "--"];
        ls.extend(rels.iter().map(String::as_str));
        let tracked: std::collections::HashSet<String> =
            git(root, &ls)?.lines().map(str::to_string).collect();
        let (old, new): (Vec<&String>, Vec<&String>) = rels
            .iter()
            .partition(|r| tracked.contains(r.as_str()) || tracked.contains(&r.replace('\\', "/")));
        if !old.is_empty() {
            let mut add = vec!["add", "-u", "--"];
            add.extend(old.iter().map(|s| s.as_str()));
            git(root, &add)?;
        }
        if !new.is_empty() {
            let mut add = vec!["add", "--"];
            add.extend(new.iter().map(|s| s.as_str()));
            git(root, &add)?;
        }
    }
    let mut args = vec!["commit", "-m", message];
    args.extend(o.amend_args(&older));
    if signoff {
        args.push("--signoff");
    }
    let author = o.author.as_ref().map(|a| format!("--author={a}"));
    if let Some(a) = &author {
        args.push(a);
    }
    if o.no_verify {
        args.push("--no-verify");
    }
    if !rels.is_empty() {
        args.push("--");
        args.extend(rels.iter().map(String::as_str));
    }
    let out = git(root, &args)?;
    finish_amend(root, &older, message, out)
}

/// `git` with an index of its own (`GIT_INDEX_FILE`), `input` on stdin.
fn git_with_index(
    root: &Path,
    index: &Path,
    args: &[&str],
    input: Option<&[u8]>,
) -> Result<String, String> {
    use std::io::Write;
    let mut cmd = Command::new(git_path());
    cmd.args(["-c", "color.ui=false", "--no-pager"])
        .args(args)
        .current_dir(root)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_INDEX_FILE", index)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("can't run git: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(input.unwrap_or_default());
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("can't run git: {e}"))?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    crate::console::record(root, args, text.trim(), out.status.success());
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(text.trim().to_string())
    }
}

/// A partial commit (D-653): `whole` files as they are on disk and
/// `parts` with the contents given (what was ticked of their changes),
/// committed from an index of its own built from `HEAD`, so nothing else
/// that's staged goes in and the working tree is left as it is. The real
/// index's entries for those paths are then set to what was committed.
pub fn commit_parts(
    root: &Path,
    whole: &[PathBuf],
    parts: &[(PathBuf, Vec<u8>)],
    message: &str,
    o: &CommitOptions,
) -> Result<String, String> {
    if whole.is_empty() && parts.is_empty() && !o.amend {
        return Err("No files selected to commit".into());
    }
    let older = o.older_target(root);
    let git_dir = git(root, &["rev-parse", "--git-dir"])?;
    let git_dir = {
        let d = PathBuf::from(git_dir.trim());
        if d.is_absolute() { d } else { root.join(d) }
    };
    let index = git_dir.join("oxide-commit-index");
    let _ = std::fs::remove_file(&index);
    let result = (|| {
        let head = git(root, &["rev-parse", "--verify", "-q", "HEAD"]).is_ok();
        if head {
            git_with_index(root, &index, &["read-tree", "HEAD"], None)?;
        } else {
            git_with_index(root, &index, &["read-tree", "--empty"], None)?;
        }
        let whole_rels: Vec<String> = whole.iter().map(|p| rel(root, p)).collect();
        if !whole_rels.is_empty() {
            let mut a = vec!["update-index", "--add", "--remove", "--"];
            a.extend(whole_rels.iter().map(String::as_str));
            git_with_index(root, &index, &a, None)?;
        }
        for (path, text) in parts {
            let r = rel(root, path);
            let blob = git_with_index(
                root,
                &index,
                &["hash-object", "-w", "--stdin"],
                Some(text.as_slice()),
            )?;
            let mode = if executable(path) { "100755" } else { "100644" };
            let info = format!("{mode},{blob},{r}");
            git_with_index(
                root,
                &index,
                &["update-index", "--add", "--cacheinfo", &info],
                None,
            )?;
        }
        let mut args = vec!["commit", "-m", message];
        args.extend(o.amend_args(&older));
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
        let out = git_with_index(root, &index, &args, None)?;
        // The real index: what was committed, for these paths.
        let mut all: Vec<String> = whole_rels;
        all.extend(parts.iter().map(|(p, _)| rel(root, p)));
        if !all.is_empty() {
            let mut reset = vec!["reset", "-q", "--"];
            reset.extend(all.iter().map(String::as_str));
            git(root, &reset)?;
        }
        Ok(out)
    })();
    let _ = std::fs::remove_file(&index);
    result.and_then(|out| finish_amend(root, &older, message, out))
}

/// Whether `path` is executable (its index mode).
fn executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        false
    }
}

/// The authors the history has (`Name <email>`, most recent first, each
/// once): the Author field's completion (`getKnownCommitAuthors`).
pub fn known_authors(root: &Path, limit: usize) -> Vec<String> {
    let n = format!("-n{limit}");
    let out = git_unlogged(root, &["log", "--format=%an <%ae>", &n]).unwrap_or_default();
    let mut seen = Vec::new();
    for l in out.lines() {
        if !l.trim().is_empty() && !seen.iter().any(|s: &String| s == l) {
            seen.push(l.to_string());
        }
    }
    seen
}

/// Whether the repository has a hook of `name` (`pre-commit`, …): the
/// Run Git hooks option shows then.
pub fn has_hook(root: &Path, name: &str) -> bool {
    let dir = match git(root, &["config", "--get", "core.hooksPath"]) {
        Ok(p) if !p.is_empty() => {
            let p = PathBuf::from(p);
            if p.is_absolute() { p } else { root.join(p) }
        }
        _ => match git(root, &["rev-parse", "--git-path", "hooks"]) {
            Ok(d) => {
                let d = PathBuf::from(d);
                if d.is_absolute() { d } else { root.join(d) }
            }
            Err(_) => return false,
        },
    };
    dir.join(name).is_file()
}

/// A file's text at `rev` (`HEAD`, `HEAD~1`; D-652's TODO check), with
/// `\n` line ends; `None` if it isn't there (a new file) or isn't text.
pub fn text_at_rev(root: &Path, rev: &str, path: &Path) -> Option<String> {
    // The path from the repository's root (`/tmp` may be `/private/tmp`).
    let rel = path.strip_prefix(root).map(Path::to_path_buf).or_else(|_| {
        let (r, p) = (root.canonicalize(), path.canonicalize());
        match (r, p) {
            (Ok(r), Ok(p)) => p.strip_prefix(&r).map(Path::to_path_buf).map_err(|_| ()),
            _ => Err(()),
        }
    });
    let rel = rel.ok()?;
    let spec = format!("{rev}:{}", rel.to_string_lossy().replace('\\', "/"));
    let out = Command::new(git_path())
        .args(["-c", "color.ui=false", "--no-pager", "show", &spec])
        .current_dir(root)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    oxide_text::decode(&out.stdout).ok().map(|(t, _)| t)
}

/// The commit message template (`commit.template`, D-651), as IntelliJ's
/// `GitCommitTemplateTracker` reads it: the file it names (`~/` is the
/// home folder; a relative path is from the repository), its text.
pub fn commit_template(root: &Path) -> Option<String> {
    let p = git(root, &["config", "--get", "commit.template"]).ok()?;
    let p = p.trim();
    if p.is_empty() {
        return None;
    }
    let path = if let Some(rest) = p.strip_prefix("~/") {
        PathBuf::from(std::env::var("HOME").ok()?).join(rest)
    } else {
        let p = PathBuf::from(p);
        if p.is_absolute() { p } else { root.join(p) }
    };
    std::fs::read_to_string(path).ok()
}

/// Undo the changes to `files` (IntelliJ's Rollback): tracked files go
/// back to `HEAD` (staged changes too), added files are unstaged (the file
/// stays, untracked). Untracked files are left alone.
pub fn rollback(root: &Path, files: &[FileStatus]) -> Result<(), String> {
    let pick = |kinds: &[StatusKind]| -> Vec<String> {
        files
            .iter()
            .filter(|f| kinds.contains(&f.kind))
            .map(|f| rel(root, &f.path))
            .collect()
    };
    let tracked = pick(&[
        StatusKind::Modified,
        StatusKind::Deleted,
        StatusKind::Renamed,
        StatusKind::Conflicted,
    ]);
    if !tracked.is_empty() {
        let mut args = vec!["restore", "--source=HEAD", "--staged", "--worktree", "--"];
        args.extend(tracked.iter().map(String::as_str));
        git(root, &args)?;
    }
    let added = pick(&[StatusKind::Added]);
    if !added.is_empty() {
        let mut args = vec!["rm", "--cached", "-q", "--"];
        args.extend(added.iter().map(String::as_str));
        git(root, &args)?;
    }
    Ok(())
}

/// Push the current branch, setting its upstream to `origin` the first
/// time.
pub fn push(root: &Path) -> Result<String, String> {
    match git(root, &["push"]) {
        Err(e) if e.contains("has no upstream branch") || e.contains("--set-upstream") => {
            let branch = git(root, &["rev-parse", "--abbrev-ref", "HEAD"])?;
            git(root, &["push", "--set-upstream", "origin", branch.trim()])
        }
        r => r,
    }
}

/// Whether the repository is a shallow clone (S15).
pub fn is_shallow(root: &Path) -> bool {
    git_unlogged(root, &["rev-parse", "--is-shallow-repository"]).is_ok_and(|o| o.trim() == "true")
}

/// Unshallow (S15): the rest of a shallow clone's history.
pub fn unshallow(root: &Path) -> Result<String, String> {
    git(root, &["fetch", "--unshallow"])
}

/// Update the current branch from its upstream (git's configured merge or
/// rebase).
pub fn pull(root: &Path) -> Result<String, String> {
    git(root, &["pull"])
}

pub fn fetch(root: &Path) -> Result<String, String> {
    let mut args = vec!["fetch", "--all", "--prune"];
    args.extend(crate::fetch_tag_args());
    git(root, &args)
}

/// Switch to `branch`: a local one, or a remote one (`origin/x`) as a new
/// local branch tracking it.
pub fn checkout(root: &Path, branch: &str, remote: bool) -> Result<String, String> {
    if remote {
        let local = branch.split_once('/').map_or(branch, |(_, b)| b);
        git(root, &["switch", "--track", "-c", local, branch])
    } else {
        git(root, &["switch", branch])
    }
}

/// A new branch from `HEAD`, switched to.
pub fn new_branch(root: &Path, name: &str) -> Result<String, String> {
    git(root, &["switch", "-c", name])
}

/// The files a commit changed: (status letter, path). A merge's are what
/// it changed against its first parent, as IntelliJ shows them; the first
/// commit's, everything it added.
pub fn commit_files(root: &Path, id: &str) -> Result<Vec<(char, PathBuf)>, String> {
    let out = git(
        root,
        &[
            "diff-tree",
            "-r",
            "--root",
            "--no-commit-id",
            "--name-status",
            "--no-renames",
            "-m",
            "--first-parent",
            id,
        ],
    )?;
    Ok(out
        .lines()
        .filter_map(|l| {
            let (s, p) = l.split_once('\t')?;
            Some((s.chars().next()?, root.join(p)))
        })
        .collect())
}

/// A merge commit's files (S24, IntelliJ's): those it changed against
/// every parent (its resolutions, `merged`), and what it changed against
/// each parent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MergeFiles {
    pub merged: Vec<(char, PathBuf)>,
    pub parents: Vec<(String, Vec<(char, PathBuf)>)>,
}

/// Merge `id`'s files against its `parents`.
pub fn merge_files(root: &Path, id: &str, parents: &[String]) -> Result<MergeFiles, String> {
    let out = git(
        root,
        &[
            "diff-tree",
            "-r",
            "-c",
            "--name-status",
            "--no-commit-id",
            id,
        ],
    )?;
    let merged = out
        .lines()
        .filter_map(|l| {
            let (s, p) = l.split_once('\t')?;
            let status = if s.chars().all(|c| c == 'A') {
                'A'
            } else if s.chars().all(|c| c == 'D') {
                'D'
            } else {
                'M'
            };
            Some((status, root.join(p)))
        })
        .collect();
    let mut per = Vec::new();
    for p in parents {
        per.push((p.clone(), files_between(root, p, id)?));
    }
    Ok(MergeFiles {
        merged,
        parents: per,
    })
}

/// The files that differ between commits `old` and `new` (absolute).
fn files_between(root: &Path, old: &str, new: &str) -> Result<Vec<(char, PathBuf)>, String> {
    let out = git(
        root,
        &[
            "diff-tree",
            "-r",
            "--name-status",
            "--no-renames",
            "--no-commit-id",
            old,
            new,
        ],
    )?;
    Ok(out
        .lines()
        .filter_map(|l| {
            let (s, p) = l.split_once('\t')?;
            Some((s.chars().next()?, root.join(p)))
        })
        .collect())
}

/// A file in several commits' changes combined (S24, IntelliJ's for a
/// multi-selection in the log): its status overall, and the two versions
/// compared: `commit`'s (the newest selected commit that changed it)
/// against `parent` (the version before the oldest that did).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CombinedFile {
    pub status: char,
    pub path: PathBuf,
    pub commit: String,
    pub parent: Option<String>,
}

/// Several commits' changes combined: each file once, from before the
/// oldest of `commits` that changed it to the newest that did. `commits`
/// are (id, first parent), newest first, as the log lists them; a file
/// added and then deleted among them is left out.
pub fn combined_files(
    root: &Path,
    commits: &[(String, Option<String>)],
) -> Result<Vec<CombinedFile>, String> {
    // Per file: its first and last status, and its versions.
    let mut by_path: std::collections::BTreeMap<PathBuf, (char, CombinedFile)> =
        std::collections::BTreeMap::new();
    for (id, parent) in commits.iter().rev() {
        for (status, path) in commit_files(root, id)? {
            let e = by_path.entry(path.clone()).or_insert_with(|| {
                (
                    status,
                    CombinedFile {
                        status,
                        path,
                        commit: id.clone(),
                        parent: parent.clone(),
                    },
                )
            });
            e.1.status = status;
            e.1.commit = id.clone();
        }
    }
    Ok(by_path
        .into_values()
        .filter_map(|(first, mut f)| {
            f.status = match (first, f.status) {
                ('A', 'D') => return None,
                ('A', _) => 'A',
                (_, 'D') => 'D',
                _ => 'M',
            };
            Some(f)
        })
        .collect())
}

/// What the log is searched for (D-312), through `git log`: the whole
/// history, not just what's loaded.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct LogQuery {
    /// In a commit's message (any case), or the start of its hash.
    pub text: String,
    /// The commits these branches reach (else every branch's; D-436).
    pub branches: Vec<String>,
    /// Authors' names, any of them (D-436).
    pub users: Vec<String>,
    /// The user git's config names (`user.name`), as an author too: the
    /// User filter's "me" (D-436).
    pub me: bool,
    /// Since when and until when, as git reads them (`"1 week ago"`,
    /// `"2026-11-01 00:00"`).
    pub since: Option<String>,
    pub until: Option<String>,
    /// Commits touching any of these (relative to the repository).
    pub paths: Vec<String>,
    /// `text` is a regular expression (git's extended ones), and matches
    /// case as typed (else any case) (D-428).
    pub regex: bool,
    pub match_case: bool,
}

/// `s` as a regular expression matching it exactly (git's `-E`).
fn regex_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if "\\.^$|?*+()[]{}".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

pub(crate) const FIELD: char = '\u{1f}';
pub(crate) const RECORD: char = '\u{1e}';

/// Commits as `--format` below writes them.
pub(crate) fn parse_log(out: &str) -> Vec<crate::Commit> {
    out.split(RECORD)
        .filter_map(|rec| {
            let rec = rec.trim_start_matches('\n');
            let f: Vec<&str> = rec.splitn(7, FIELD).collect();
            if f.len() < 7 || f[0].is_empty() {
                return None;
            }
            // `%ai`: "2026-11-24 19:01:00 +0100".
            let tz = f[5].rsplit(' ').next().unwrap_or("+0000");
            let sign = if tz.starts_with('-') { -1 } else { 1 };
            let digits = tz.trim_start_matches(['+', '-']);
            let (h, m) = (
                digits
                    .get(..2)
                    .and_then(|x| x.parse::<i32>().ok())
                    .unwrap_or(0),
                digits
                    .get(2..4)
                    .and_then(|x| x.parse::<i32>().ok())
                    .unwrap_or(0),
            );
            let message = f[6].trim_end().to_string();
            Some(crate::Commit {
                id: f[0].to_string(),
                parents: f[1].split_whitespace().map(str::to_string).collect(),
                author: f[2].to_string(),
                email: f[3].to_string(),
                time: f[4].parse().unwrap_or(0),
                offset: sign * (h * 3600 + m * 60),
                summary: message.lines().next().unwrap_or("").to_string(),
                message,
            })
        })
        .collect()
}

/// The commits of `range` (`a..b`), newest first, at most `limit`: a
/// branch's incoming or outgoing commits, or what one ref has that
/// another hasn't (D-320).
pub fn log_range(root: &Path, range: &str, limit: usize) -> Result<Vec<crate::Commit>, String> {
    let format =
        format!("--format=%H{FIELD}%P{FIELD}%an{FIELD}%ae{FIELD}%at{FIELD}%ai{FIELD}%B{RECORD}");
    let n = format!("-n{limit}");
    Ok(parse_log(&git_raw(
        root,
        &["log", &format, &n, range, "--"],
    )?))
}

/// The files that differ between `rev` and the working tree: (status
/// letter, path relative to the repository).
pub fn diff_files(root: &Path, rev: &str) -> Result<Vec<(char, String)>, String> {
    diff_files_in(root, rev, None)
}

/// `diff_files` under `scope` (a folder or file, relative; D-660).
pub fn diff_files_in(
    root: &Path,
    rev: &str,
    scope: Option<&str>,
) -> Result<Vec<(char, String)>, String> {
    let mut args = vec!["diff", "--name-status", "--no-renames", rev, "--"];
    args.extend(scope);
    let out = git(root, &args)?;
    Ok(out
        .lines()
        .filter_map(|l| {
            let (s, p) = l.split_once('\t')?;
            Some((s.chars().next()?, p.to_string()))
        })
        .collect())
}

/// The files that differ between commits `old` and `new` (D-658: Compare
/// Versions), with their status letters.
pub fn diff_files_between(
    root: &Path,
    old: &str,
    new: &str,
) -> Result<Vec<(char, String)>, String> {
    let out = git(
        root,
        &["diff", "--name-status", "--no-renames", old, new, "--"],
    )?;
    Ok(out
        .lines()
        .filter_map(|l| {
            let (s, p) = l.split_once('\t')?;
            Some((s.chars().next()?, p.to_string()))
        })
        .collect())
}

/// The commits `q` finds, newest first, at most `limit`.
pub fn log_query(root: &Path, q: &LogQuery, limit: usize) -> Result<Vec<crate::Commit>, String> {
    let format =
        format!("--format=%H{FIELD}%P{FIELD}%an{FIELD}%ae{FIELD}%at{FIELD}%ai{FIELD}%B{RECORD}");
    let n = format!("-n{limit}");
    let mut args: Vec<String> = vec!["log".into(), format, n, "--date-order".into()];
    if q.branches.is_empty() {
        args.push("--all".into());
    } else {
        args.extend(q.branches.iter().cloned());
    }
    // "me": the name git commits as (none set: no one).
    let mut users = q.users.clone();
    if q.me {
        let name = git(root, &["config", "user.name"]).unwrap_or_default();
        let name = name.trim();
        if name.is_empty() {
            return Ok(Vec::new());
        }
        users.push(name.to_string());
    }
    // Patterns as fixed strings (`-F`: names and text with brackets),
    // or the text as a regular expression (`-E`, the author escaped); an
    // author is "Name <email>". Several authors: any of them.
    if q.regex {
        args.push("-E".into());
        for u in &users {
            args.push(format!("--author={} <", regex_escape(u)));
        }
    } else {
        args.push("-F".into());
        for u in &users {
            args.push(format!("--author={u} <"));
        }
    }
    if let Some(s) = &q.since {
        args.push(format!("--since={s}"));
    }
    if let Some(u) = &q.until {
        args.push(format!("--until={u}"));
    }
    let text = q.text.trim();
    if !text.is_empty() {
        if !q.match_case {
            args.push("-i".into());
        }
        args.push(format!("--grep={text}"));
    }
    args.push("--".into());
    args.extend(q.paths.iter().cloned());
    let argv: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut commits = parse_log(&git_raw(root, &argv)?);
    // A hash's start: that commit too, first (if git knows it).
    if text.len() >= 4 && text.chars().all(|c| c.is_ascii_hexdigit()) {
        let spec = format!("{text}^{{commit}}");
        let format = format!(
            "--format=%H{FIELD}%P{FIELD}%an{FIELD}%ae{FIELD}%at{FIELD}%ai{FIELD}%B{RECORD}"
        );
        if let Ok(out) = git_raw(root, &["log", "-1", &format, &spec, "--"])
            && let Some(c) = parse_log(&out).into_iter().next()
            && !commits.iter().any(|x| x.id == c.id)
        {
            commits.insert(0, c);
        }
    }
    Ok(commits)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// Amend an older commit (S24): the change and the message go into
    /// it; the commit after it stays, on top.
    #[test]
    fn amends_an_older_commit() {
        let dir = std::env::temp_dir().join(format!("oxide-amend-older-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let g = |a: &[&str]| git(&dir, a).unwrap();
        g(&["init", "-q", "-b", "main"]);
        g(&["config", "user.name", "t"]);
        g(&["config", "user.email", "t@e"]);
        std::fs::write(dir.join("x"), "1\n").unwrap();
        g(&["add", "x"]);
        g(&["commit", "-q", "-m", "first"]);
        let first = g(&["rev-parse", "HEAD"]);
        std::fs::write(dir.join("y"), "1\n").unwrap();
        g(&["add", "y"]);
        g(&["commit", "-q", "-m", "second"]);
        // Something else changed, not committed: kept (autostash).
        std::fs::write(dir.join("y"), "2\n").unwrap();
        std::fs::write(dir.join("x"), "2\n").unwrap();
        let o = CommitOptions {
            amend: true,
            amend_target: Some(first.clone()),
            ..Default::default()
        };
        assert_eq!(o.older_target(&dir).as_deref(), Some(first.trim()));
        commit_with(&dir, &[dir.join("x")], "first, amended", &o).unwrap();
        assert_eq!(g(&["log", "--format=%s"]), "second\nfirst, amended");
        assert_eq!(g(&["show", "HEAD~1:x"]), "2");
        assert_eq!(g(&["show", "HEAD:y"]), "1");
        assert_eq!(
            std::fs::read_to_string(dir.join("y")).unwrap(),
            "2\n",
            "left as it was"
        );
        // HEAD as the target: an ordinary amend.
        let head = g(&["rev-parse", "HEAD"]);
        let o = CommitOptions {
            amend: true,
            amend_target: Some(head),
            ..Default::default()
        };
        assert_eq!(o.older_target(&dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A merge's files (S24): only its resolutions against both parents;
    /// and against each parent, all it changed.
    #[test]
    fn a_merges_files() {
        let dir = std::env::temp_dir().join(format!("oxide-merge-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let g = |a: &[&str]| git(&dir, a);
        g(&["init", "-q", "-b", "main"]).unwrap();
        g(&["config", "user.name", "t"]).unwrap();
        g(&["config", "user.email", "t@e"]).unwrap();
        std::fs::write(dir.join("f"), "a\nb\nc\n").unwrap();
        std::fs::write(dir.join("g"), "x\n").unwrap();
        g(&["add", "-A"]).unwrap();
        g(&["commit", "-qm", "base"]).unwrap();
        g(&["switch", "-qc", "side"]).unwrap();
        std::fs::write(dir.join("f"), "a\nB\nc\n").unwrap();
        std::fs::write(dir.join("s"), "s\n").unwrap();
        g(&["add", "-A"]).unwrap();
        g(&["commit", "-qm", "side"]).unwrap();
        g(&["switch", "-q", "main"]).unwrap();
        std::fs::write(dir.join("f"), "a\nb2\nc\n").unwrap();
        std::fs::write(dir.join("g"), "y\n").unwrap();
        g(&["commit", "-qam", "main"]).unwrap();
        let _ = g(&["merge", "-q", "side", "-m", "merge"]);
        std::fs::write(dir.join("f"), "a\nR\nc\n").unwrap();
        g(&["add", "-A"]).unwrap();
        g(&["commit", "-qm", "Merge side"]).unwrap();
        let p1 = g(&["rev-parse", "HEAD^1"]).unwrap();
        let p2 = g(&["rev-parse", "HEAD^2"]).unwrap();
        let m = merge_files(&dir, "HEAD", &[p1.clone(), p2.clone()]).unwrap();
        let names = |v: &[(char, PathBuf)]| -> Vec<(char, String)> {
            v.iter()
                .map(|(s, p)| (*s, p.file_name().unwrap().to_string_lossy().into_owned()))
                .collect()
        };
        assert_eq!(names(&m.merged), [('M', "f".to_string())]);
        assert_eq!(m.parents[0].0, p1);
        assert_eq!(
            names(&m.parents[0].1),
            [('M', "f".into()), ('A', "s".into())]
        );
        assert_eq!(
            names(&m.parents[1].1),
            [('M', "f".into()), ('M', "g".into())]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Several commits' changes combined (S24): each file once, from
    /// before the oldest that changed it to the newest; added and then
    /// deleted left out.
    #[test]
    fn combines_several_commits_changes() {
        let dir = std::env::temp_dir().join(format!("oxide-combined-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let g = |a: &[&str]| git(&dir, a).unwrap();
        g(&["init", "-q", "-b", "main"]);
        g(&["config", "user.name", "t"]);
        g(&["config", "user.email", "t@e"]);
        let commit = |msg: &str| {
            g(&["add", "-A"]);
            g(&["commit", "-q", "-m", msg]);
            g(&["rev-parse", "HEAD"])
        };
        std::fs::write(dir.join("a"), "1\n").unwrap();
        std::fs::write(dir.join("gone"), "1\n").unwrap();
        let c0 = commit("zero");
        std::fs::write(dir.join("a"), "2\n").unwrap();
        std::fs::write(dir.join("tmp"), "1\n").unwrap();
        let c1 = commit("one");
        std::fs::write(dir.join("a"), "3\n").unwrap();
        std::fs::remove_file(dir.join("tmp")).unwrap();
        std::fs::remove_file(dir.join("gone")).unwrap();
        std::fs::write(dir.join("new"), "1\n").unwrap();
        let c2 = commit("two");
        let files = combined_files(
            &dir,
            &[
                (c2.clone(), Some(c1.clone())),
                (c1.clone(), Some(c0.clone())),
            ],
        )
        .unwrap();
        let got: Vec<(char, String, &str, Option<&str>)> = files
            .iter()
            .map(|f| {
                (
                    f.status,
                    f.path.file_name().unwrap().to_string_lossy().into_owned(),
                    if f.commit == c2 { "c2" } else { "c1" },
                    f.parent
                        .as_deref()
                        .map(|p| if p == c0 { "c0" } else { "c1" }),
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                ('M', "a".into(), "c2", Some("c0")),
                ('D', "gone".into(), "c2", Some("c1")),
                ('A', "new".into(), "c2", Some("c1")),
            ]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Text in messages (any case), a hash's start, a branch, a user, a
    /// path, and since when, each as git finds them in the whole history.
    #[test]
    fn log_queries_search_the_whole_history() {
        let dir = std::env::temp_dir().join(format!("oxide-logq-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let g = |args: &[&str]| git(&dir, args).unwrap();
        g(&["init", "-q", "-b", "main"]);
        g(&["config", "user.email", "a@example.com"]);
        let commit = |author: &str, file: &str, msg: &str| {
            std::fs::write(dir.join(file), msg).unwrap();
            g(&["add", "."]);
            g(&["-c", &format!("user.name={author}"), "commit", "-qm", msg]);
        };
        commit("Ann", "a.txt", "Start the parser");
        g(&["checkout", "-qb", "side"]);
        commit("Bob (dev)", "b.txt", "Fix the lexer");
        g(&["checkout", "-q", "main"]);
        commit("Ann", "a.txt", "Finish the Parser");
        let find = |q: LogQuery| -> Vec<String> {
            log_query(&dir, &q, 100)
                .unwrap()
                .into_iter()
                .map(|c| c.summary)
                .collect()
        };
        assert_eq!(find(LogQuery::default()).len(), 3);
        let text = |t: &str| LogQuery {
            text: t.into(),
            ..Default::default()
        };
        assert_eq!(
            find(text("parser")),
            ["Finish the Parser", "Start the parser"]
        );
        let first = log_query(&dir, &text("lexer"), 10).unwrap();
        assert_eq!(first[0].author, "Bob (dev)");
        assert!(first[0].offset.abs() < 15 * 3600);
        assert_eq!(find(text(&first[0].id[..7])), ["Fix the lexer"]);
        assert_eq!(
            find(LogQuery {
                branches: vec!["main".into()],
                ..Default::default()
            }),
            ["Finish the Parser", "Start the parser"]
        );
        assert_eq!(
            find(LogQuery {
                users: vec!["Bob (dev)".into()],
                ..Default::default()
            }),
            ["Fix the lexer"]
        );
        assert_eq!(
            find(LogQuery {
                paths: vec!["b.txt".into()],
                ..Default::default()
            }),
            ["Fix the lexer"]
        );
        assert!(
            find(LogQuery {
                since: Some("1 week ago".into()),
                ..Default::default()
            })
            .len()
                == 3
        );
        // Until a day long past: nothing (D-436).
        assert!(
            find(LogQuery {
                until: Some("2001-01-01 00:00".into()),
                ..Default::default()
            })
            .is_empty()
        );
        // Two authors: either's commits; two branches: what either
        // reaches (D-436).
        assert_eq!(
            find(LogQuery {
                users: vec!["Bob (dev)".into(), "nobody".into()],
                ..Default::default()
            }),
            ["Fix the lexer"]
        );
        assert_eq!(
            find(LogQuery {
                branches: vec!["main".into(), "side".into()],
                ..Default::default()
            })
            .len(),
            3
        );
        // "me": the configured user's commits.
        g(&["config", "user.name", "Ann"]);
        assert_eq!(
            find(LogQuery {
                me: true,
                ..Default::default()
            }),
            ["Finish the Parser", "Start the parser"]
        );
        // A regular expression (D-428); case as typed; an author with
        // brackets still found with one.
        assert_eq!(
            find(LogQuery {
                text: "^(Start|Fix) ".into(),
                regex: true,
                ..Default::default()
            }),
            ["Fix the lexer", "Start the parser"]
        );
        assert_eq!(
            find(LogQuery {
                text: "Parser".into(),
                match_case: true,
                ..Default::default()
            }),
            ["Finish the Parser"]
        );
        assert_eq!(
            find(LogQuery {
                text: "l.xer".into(),
                regex: true,
                users: vec!["Bob (dev)".into()],
                ..Default::default()
            }),
            ["Fix the lexer"]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Clone `url` into `dest` (a folder that doesn't exist yet, D-376):
/// `git clone --progress`, telling `progress` each of git's progress lines
/// ("Receiving objects:  45% (…)"). Setting `cancel` stops it and removes
/// what was cloned so far.
pub fn clone(
    url: &str,
    dest: &Path,
    cancel: &std::sync::atomic::AtomicBool,
    progress: impl FnMut(&str),
) -> Result<(), String> {
    clone_with(url, dest, None, cancel, progress)
}

/// [`clone`], shallow (`--depth`) when `depth` is given (S15: the last
/// commits only, for a big history; Unshallow fetches the rest).
pub fn clone_with(
    url: &str,
    dest: &Path,
    depth: Option<u32>,
    cancel: &std::sync::atomic::AtomicBool,
    mut progress: impl FnMut(&str),
) -> Result<(), String> {
    use std::io::Read;
    use std::sync::atomic::Ordering;
    let parent = dest.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent).map_err(|e| format!("can't make {}: {e}", parent.display()))?;
    let mut child = Command::new(git_path())
        .args(["-c", "color.ui=false", "clone", "--progress"])
        .args(depth.map(|d| format!("--depth={d}")))
        .args(["--", url])
        .arg(dest)
        .current_dir(parent)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("can't run git: {e}"))?;
    let mut err = child.stderr.take().expect("piped");
    // git's stderr on a thread: progress lines end in `\r`, the rest `\n`.
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    let reader = std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        let mut line = Vec::new();
        while let Ok(n) = err.read(&mut buf) {
            if n == 0 {
                break;
            }
            for &b in &buf[..n] {
                if b == b'\r' || b == b'\n' {
                    if !line.is_empty() {
                        let _ = tx.send(String::from_utf8_lossy(&line).into_owned());
                        line.clear();
                    }
                } else {
                    line.push(b);
                }
            }
        }
        if !line.is_empty() {
            let _ = tx.send(String::from_utf8_lossy(&line).into_owned());
        }
    });
    let mut last = Vec::new();
    let status = loop {
        while let Ok(l) = rx.try_recv() {
            progress(&l);
            last.push(l);
            if last.len() > 20 {
                last.remove(0);
            }
        }
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = reader.join();
            let _ = std::fs::remove_dir_all(dest);
            return Err("Canceled".into());
        }
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) => {
                let _ = rx
                    .recv_timeout(std::time::Duration::from_millis(50))
                    .map(|l| {
                        progress(&l);
                        last.push(l);
                    });
            }
            Err(e) => return Err(e.to_string()),
        }
    };
    let _ = reader.join();
    last.extend(rx.try_iter());
    let dest_s = dest.to_string_lossy();
    crate::console::record(
        parent,
        &["clone", "--progress", "--", url, &dest_s],
        &last.join("\n"),
        status.success(),
    );
    if status.success() {
        Ok(())
    } else {
        // git's message: its `fatal:` lines, else the last it said.
        let fatal: Vec<&str> = last
            .iter()
            .map(String::as_str)
            .filter(|l| l.starts_with("fatal:") || l.starts_with("error:"))
            .collect();
        Err(if fatal.is_empty() {
            last.last()
                .cloned()
                .unwrap_or_else(|| "git clone failed".into())
        } else {
            fatal.join("\n")
        })
    }
}

/// The folder a clone of `url` gets by default: its last part, without
/// `.git` (`https://github.com/a/b.git` → `b`).
pub fn repository_name(url: &str) -> String {
    let u = url.trim().trim_end_matches('/');
    let last = u.rsplit(['/', ':']).next().unwrap_or(u);
    last.strip_suffix(".git").unwrap_or(last).to_string()
}

#[cfg(test)]
mod clone_tests {
    use super::*;

    /// Shallow clone and Unshallow (S15).
    #[test]
    fn shallow_clones_and_unshallow() {
        let base = std::env::temp_dir().join(format!("oxide-shallow-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let up = base.join("up");
        std::fs::create_dir_all(&up).unwrap();
        let g = |a: &[&str]| git(&up, a).unwrap();
        g(&["init", "-q", "-b", "main"]);
        g(&["config", "user.email", "t@t"]);
        g(&["config", "user.name", "T"]);
        for n in 0..3 {
            std::fs::write(up.join("f.txt"), format!("{n}\n")).unwrap();
            g(&["add", "."]);
            g(&["commit", "-qm", &format!("c{n}")]);
        }
        let url = format!("file://{}", up.display());
        let dest = base.join("work");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        clone_with(&url, &dest, Some(1), &cancel, |_| {}).unwrap();
        assert!(is_shallow(&dest));
        assert_eq!(git(&dest, &["rev-list", "--count", "HEAD"]).unwrap(), "1");
        unshallow(&dest).unwrap();
        assert!(!is_shallow(&dest));
        assert_eq!(git(&dest, &["rev-list", "--count", "HEAD"]).unwrap(), "3");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn repository_names() {
        assert_eq!(repository_name("https://github.com/a/b.git"), "b");
        assert_eq!(repository_name("git@github.com:a/my-repo.git"), "my-repo");
        assert_eq!(repository_name("https://example.com/x/y/"), "y");
        assert_eq!(repository_name("repo"), "repo");
    }

    /// A local repository clones, with progress, and a bad URL fails with
    /// git's message.
    #[test]
    fn clones_a_local_repository() {
        let tmp = std::env::temp_dir().join(format!("oxide-clone-test-{}", line!()));
        let _ = std::fs::remove_dir_all(&tmp);
        let src = tmp.join("src");
        std::fs::create_dir_all(&src).unwrap();
        git(&src, &["init", "-q"]).unwrap();
        std::fs::write(src.join("a.txt"), "a").unwrap();
        git(&src, &["add", "."]).unwrap();
        git(
            &src,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "-qm",
                "a",
            ],
        )
        .unwrap();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let dest = tmp.join("out/copy");
        clone(src.to_str().unwrap(), &dest, &cancel, |_| {}).unwrap();
        assert!(dest.join("a.txt").is_file());
        let e = clone(
            tmp.join("missing").to_str().unwrap(),
            &tmp.join("x"),
            &cancel,
            |_| {},
        )
        .unwrap_err();
        assert!(e.contains("fatal"), "{e}");
        let _ = std::fs::remove_dir_all(&tmp);
    }
}

#[cfg(test)]
mod commit_option_tests {
    use super::*;

    /// Commit Options (D-651): another author, the hooks skipped, the
    /// history's authors, the hooks found, and the template read.
    #[test]
    fn commits_with_options_and_reads_the_setup() {
        let tmp = std::env::temp_dir().join(format!("oxide-commit-opts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        git(&tmp, &["init", "-q"]).unwrap();
        git(&tmp, &["config", "user.name", "Me"]).unwrap();
        git(&tmp, &["config", "user.email", "me@x"]).unwrap();
        git(&tmp, &["config", "commit.gpgsign", "false"]).unwrap();
        assert_eq!(commit_template(&tmp), None);
        assert!(!has_hook(&tmp, "pre-commit"));
        let a = tmp.join("a.txt");
        std::fs::write(&a, "a").unwrap();
        commit(&tmp, std::slice::from_ref(&a), "one", false, false).unwrap();
        // A hook that refuses: the commit fails, unless skipped.
        let hooks = tmp.join(".git/hooks");
        std::fs::create_dir_all(&hooks).unwrap();
        let hook = hooks.join("pre-commit");
        std::fs::write(&hook, "#!/bin/sh\necho refused >&2\nexit 1\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert!(has_hook(&tmp, "pre-commit"));
        std::fs::write(&a, "b").unwrap();
        #[cfg(unix)]
        assert!(commit(&tmp, std::slice::from_ref(&a), "two", false, false).is_err());
        let o = CommitOptions {
            author: Some("Ann <ann@x>".into()),
            no_verify: true,
            ..Default::default()
        };
        commit_with(&tmp, std::slice::from_ref(&a), "two", &o).unwrap();
        assert_eq!(
            git(&tmp, &["log", "-1", "--format=%an <%ae>|%cn"]).unwrap(),
            "Ann <ann@x>|Me"
        );
        assert_eq!(known_authors(&tmp, 10), ["Ann <ann@x>", "Me <me@x>"]);
        // The template: a path from the repository.
        std::fs::write(tmp.join("tpl.txt"), "Subject\n\nWhy:\n").unwrap();
        git(&tmp, &["config", "commit.template", "tpl.txt"]).unwrap();
        assert_eq!(commit_template(&tmp).as_deref(), Some("Subject\n\nWhy:\n"));
        // A partial commit (D-653): part of a file's change, from an index
        // of its own; the rest stays in the working tree, and something
        // else staged stays staged and out of it.
        std::fs::write(&a, "b\nmore\n").unwrap();
        let other = tmp.join("other.txt");
        std::fs::write(&other, "x").unwrap();
        git(&tmp, &["add", "other.txt"]).unwrap();
        let o = CommitOptions {
            no_verify: true,
            ..Default::default()
        };
        commit_parts(&tmp, &[], &[(a.clone(), b"b\n".to_vec())], "part", &o).unwrap();
        assert_eq!(git(&tmp, &["show", "HEAD:a.txt"]).unwrap(), "b");
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "b\nmore\n");
        assert_eq!(
            git(&tmp, &["status", "--porcelain"]).unwrap(),
            "M a.txt\nA  other.txt\n?? tpl.txt",
            "a.txt's rest unstaged, other.txt still staged"
        );
        assert!(
            git(&tmp, &["show", "--stat", "HEAD"])
                .unwrap()
                .contains("a.txt")
        );
        assert!(
            !git(&tmp, &["show", "--stat", "HEAD"])
                .unwrap()
                .contains("other.txt")
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
