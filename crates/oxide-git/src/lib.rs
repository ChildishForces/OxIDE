//! Git (ADR 0007, D-151): what the workbench shows and does with a
//! project's repository.
//!
//! - **Reads go through gitoxide** (pure Rust, in process): status, a
//!   file's text at `HEAD`, branches, the log, blame.
//! - **Writes and the network go through the user's `git`** ([`cli`]):
//!   commit, push, pull, fetch, checkout, rollback. That's what the
//!   terminal does, so hooks, signing, SSH agents and credential helpers
//!   behave the same.
//!
//! Everything here blocks: call it off the UI thread (the workbench's Git
//! service runs it on a worker).

pub mod blame;
pub mod branch_ops;
pub mod cli;
pub mod console;
pub mod diff;
pub mod forge;
pub mod graph;
pub mod history;
pub mod ignore;
pub mod merge;
pub mod patch;
pub mod push;
pub mod refs;
pub mod remotes;
pub mod rewrite;
pub mod roots;
pub mod shelf;
pub mod signing;
pub mod stage;
pub mod stash;
pub mod worktree;

use std::path::{Path, PathBuf};

use oxide_vcs::{Changed, Content, FileStatus, Repository, Revision, Status, StatusKind};

pub use diff::{LineChange, LineChangeKind, char_changes, line_changes, word_changes};

/// A commit in the log.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Commit {
    /// Full hex id.
    pub id: String,
    pub parents: Vec<String>,
    pub author: String,
    pub email: String,
    /// Seconds since the epoch, and the author's UTC offset (seconds).
    pub time: i64,
    pub offset: i32,
    /// The message's first line.
    pub summary: String,
    pub message: String,
}

impl Commit {
    pub fn short(&self) -> &str {
        &self.id[..self.id.len().min(8)]
    }

    /// When, as IntelliJ's log shows it, in the author's time zone:
    /// `Today 14:02`, `Yesterday 09:30`, else `22/11/2026` (`now` is the
    /// current time, seconds since the epoch).
    pub fn when(&self, now: i64) -> String {
        when(self.time, self.offset, now)
    }

    /// The day, `22/11/2026` (or as the date format says, S19), in the
    /// author's time zone.
    pub fn date(&self) -> String {
        date_of(self.time, self.offset)
    }
}

/// When `time` (seconds since the epoch) was, as IntelliJ shows it in a
/// zone `offset` seconds from UTC: `Today 14:02`, `Yesterday 09:30`, else
/// `22/11/2026` (`now`: the current time). Also Local History's (D-219).
pub fn when(time: i64, offset: i32, now: i64) -> String {
    let local = time + offset as i64;
    let (day, secs) = (local.div_euclid(86_400), local.rem_euclid(86_400));
    let today = (now + offset as i64).div_euclid(86_400);
    let (date_pat, time_pat, pretty) = date_format();
    let hm = format_time(&time_pat, secs);
    let (y, m, d) = civil(day);
    if !pretty {
        format!("{} {hm}", format_date(&date_pat, y, m, d))
    } else if day == today {
        format!("Today {hm}")
    } else if day == today - 1 {
        format!("Yesterday {hm}")
    } else {
        format_date(&date_pat, y, m, d)
    }
}

/// The date and time formats (S19, IntelliJ's Date Formats settings):
/// patterns (empty: `dd/MM/yyyy` and `HH:mm`) and whether to say
/// `Today` and `Yesterday` (and `3 minutes ago` where that's shown).
static DATE_FORMAT: std::sync::RwLock<(String, String, bool)> =
    std::sync::RwLock::new((String::new(), String::new(), true));

/// Fetch's tags (S19, IntelliJ's Fetch tags): `auto` (git's own: those
/// on the branches fetched), `always` (`--tags`) or `never`
/// (`--no-tags`).
static FETCH_TAGS: std::sync::RwLock<&'static str> = std::sync::RwLock::new("auto");

pub fn set_fetch_tags(policy: &str) {
    let p = match policy {
        "always" => "always",
        "never" => "never",
        _ => "auto",
    };
    if let Ok(mut f) = FETCH_TAGS.write() {
        *f = p;
    }
}

/// The fetch arguments for the tags policy.
pub fn fetch_tag_args() -> &'static [&'static str] {
    match FETCH_TAGS.read().map(|f| *f).unwrap_or("auto") {
        "always" => &["--tags"],
        "never" => &["--no-tags"],
        _ => &[],
    }
}

pub fn set_date_format(date: &str, time: &str, pretty: bool) {
    if let Ok(mut f) = DATE_FORMAT.write() {
        *f = (date.trim().to_string(), time.trim().to_string(), pretty);
    }
}

fn date_format() -> (String, String, bool) {
    DATE_FORMAT
        .read()
        .map(|f| f.clone())
        .unwrap_or_else(|_| (String::new(), String::new(), true))
}

/// Whether dates are pretty (`Today`, `5 minutes ago`).
pub fn pretty_dates() -> bool {
    date_format().2
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// `pattern`'s letters replaced (Java's: `yyyy`, `yy`, `MMMM`, `MMM`, `MM`,
/// `M`, `dd`, `d`, `HH`, `H`, `hh`, `h`, `mm`, `ss`, `a`; text in `'…'`
/// kept as it is) by the date (`y`, `m`, `d`) and time (`secs` into the
/// day).
fn format_pattern(pattern: &str, ymd: (i64, u32, u32), secs: i64) -> String {
    let (y, mo, d) = ymd;
    let (h, mi, s) = (secs / 3600, secs % 3600 / 60, secs % 60);
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' {
            let end = chars[i + 1..]
                .iter()
                .position(|&x| x == '\'')
                .map_or(chars.len(), |e| i + 1 + e);
            out.extend(&chars[i + 1..end]);
            i = end + 1;
            continue;
        }
        let mut n = 1;
        while i + n < chars.len() && chars[i + n] == c {
            n += 1;
        }
        let h12 = if h % 12 == 0 { 12 } else { h % 12 };
        let piece = match (c, n) {
            ('y', 2) => format!("{:02}", y.rem_euclid(100)),
            ('y', _) => y.to_string(),
            ('M', 1) => mo.to_string(),
            ('M', 2) => format!("{mo:02}"),
            ('M', 3) => MONTHS[(mo as usize).saturating_sub(1).min(11)][..3].to_string(),
            ('M', _) => MONTHS[(mo as usize).saturating_sub(1).min(11)].to_string(),
            ('d', 1) => d.to_string(),
            ('d', _) => format!("{d:02}"),
            ('H', 1) => h.to_string(),
            ('H', _) => format!("{h:02}"),
            ('h', 1) => h12.to_string(),
            ('h', _) => format!("{h12:02}"),
            ('m', _) => format!("{mi:02}"),
            ('s', _) => format!("{s:02}"),
            ('a', _) => if h < 12 { "AM" } else { "PM" }.to_string(),
            _ => chars[i..i + n].iter().collect(),
        };
        out.push_str(&piece);
        i += n;
    }
    out
}

fn format_date(pattern: &str, y: i64, m: u32, d: u32) -> String {
    let p = if pattern.is_empty() {
        "dd/MM/yyyy"
    } else {
        pattern
    };
    format_pattern(p, (y, m, d), 0)
}

fn format_time(pattern: &str, secs: i64) -> String {
    let p = if pattern.is_empty() { "HH:mm" } else { pattern };
    format_pattern(p, (1970, 1, 1), secs)
}

/// The day `time` (seconds since the epoch) falls on in a zone `offset`
/// seconds from UTC, as `24/11/2026` (the Build window's times, D-253).
pub fn date_of(time: i64, offset: i32) -> String {
    let (y, m, d) = civil((time + offset as i64).div_euclid(86_400));
    format_date(&date_format().0, y, m, d)
}

/// The calendar date of a day number since 1970-01-01 (Howard Hinnant's
/// `civil_from_days`).
fn civil(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

/// A run of lines blamed on one commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlameRange {
    /// 0-based lines in the file at `HEAD`.
    pub lines: std::ops::Range<usize>,
    pub commit: String,
}

/// A branch or tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ref {
    pub name: String,
    pub commit: String,
    pub kind: RefKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefKind {
    Local,
    Remote,
    Tag,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Branches {
    /// The current branch's short name, or `None` when `HEAD` is detached.
    pub current: Option<String>,
    pub local: Vec<String>,
    /// `origin/main` and so on.
    pub remote: Vec<String>,
    /// Every branch with its upstream and counts (D-317).
    pub refs: Vec<refs::BranchRef>,
    pub tags: Vec<String>,
    /// `HEAD`'s commit (`None`: no commits yet).
    pub head_commit: Option<String>,
    /// An operation stopped part way, and the branch a rebase is on.
    pub operation: Option<refs::Operation>,
    pub rebasing: Option<String>,
}

impl Branches {
    /// The current branch, with its upstream and counts.
    pub fn current_ref(&self) -> Option<&refs::BranchRef> {
        let c = self.current.as_deref()?;
        self.refs.iter().find(|r| !r.remote && r.name == c)
    }

    /// What the title bar shows for `HEAD` (OpenIDEA's `headLabel`): the
    /// branch, else the first 8 characters of a detached commit, else "No
    /// commits".
    pub fn head_label(&self) -> String {
        match (&self.current, &self.head_commit) {
            (Some(b), _) => b.clone(),
            (None, Some(c)) => c.chars().take(8).collect(),
            (None, None) => "No commits".into(),
        }
    }
}

impl Repository for Repo {
    fn root(&self) -> &Path {
        &self.root
    }

    /// Git compares with the disk itself: `changed` isn't needed.
    fn status(&self, _changed: &Changed) -> Result<Status, String> {
        // `HEAD` first: if it moves meanwhile, the next status says so.
        let current = self.head_id();
        Ok(Status {
            current,
            files: Repo::status(self)?,
        })
    }

    fn content(&self, path: &Path, at: &Revision, limit: u64) -> Result<Content, String> {
        let Some(rel) = self.rela(path) else {
            return Ok(Content::Missing);
        };
        let repo = self.local();
        let commit = match at {
            Revision::Current => match repo.head_commit() {
                Ok(commit) => commit,
                // No commits yet: nothing is in `HEAD`.
                Err(_) if repo.head_id().is_err() => return Ok(Content::Missing),
                Err(e) => return Err(err(e)),
            },
            Revision::Id(id) => {
                let id = gix::ObjectId::from_hex(id.as_bytes()).map_err(err)?;
                repo.find_commit(id).map_err(err)?
            }
        };
        let tree = commit.tree().map_err(err)?;
        let Some(entry) = tree.lookup_entry_by_path(&rel).map_err(err)? else {
            return Ok(Content::Missing);
        };
        if limit < oxide_vcs::NO_LIMIT {
            let size = repo.find_header(entry.object_id()).map_err(err)?.size();
            if size > limit {
                return Ok(Content::TooLarge(size));
            }
        }
        let object = entry.object().map_err(err)?;
        Ok(match oxide_text::decode(&object.data) {
            Ok((text, _)) => Content::Text(text),
            Err(_) => Content::Binary,
        })
    }
}

/// A repository, for reading from any thread (each call opens a
/// thread-local handle, which is cheap).
#[derive(Clone)]
pub struct Repo {
    repo: gix::ThreadSafeRepository,
    root: PathBuf,
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl Repo {
    /// The repository `path` is in, if any.
    pub fn discover(path: &Path) -> Option<Repo> {
        let repo = gix::discover(path).ok()?;
        let root = repo.workdir()?.to_path_buf();
        let root = root.canonicalize().unwrap_or(root);
        Some(Repo {
            repo: repo.into_sync(),
            root,
        })
    }

    /// The working tree's root.
    pub fn root(&self) -> &Path {
        &self.root
    }

    fn local(&self) -> gix::Repository {
        self.repo.to_thread_local()
    }

    fn rela(&self, path: &Path) -> Option<String> {
        let rel = path.strip_prefix(&self.root).ok()?;
        Some(
            rel.components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/"),
        )
    }

    /// Changed and untracked files (untracked folders listed file by
    /// file), sorted by path.
    pub fn status(&self) -> Result<Vec<FileStatus>, String> {
        use gix::status::index_worktree::iter::Summary;
        let repo = self.local();
        let iter = repo
            .status(gix::progress::Discard)
            .map_err(err)?
            .untracked_files(gix::status::UntrackedFiles::Files)
            .into_iter(None)
            .map_err(err)?;
        let mut out: std::collections::BTreeMap<PathBuf, StatusKind> = Default::default();
        for item in iter {
            let item = item.map_err(err)?;
            let rel = item.location().to_string();
            let kind = match &item {
                gix::status::Item::IndexWorktree(i) => match i.summary() {
                    Some(Summary::Added) => StatusKind::Untracked,
                    Some(Summary::Removed) => StatusKind::Deleted,
                    Some(Summary::Modified | Summary::TypeChange) => StatusKind::Modified,
                    Some(Summary::Renamed | Summary::Copied) => StatusKind::Renamed,
                    Some(Summary::IntentToAdd) => StatusKind::Added,
                    Some(Summary::Conflict) => StatusKind::Conflicted,
                    None => continue,
                },
                gix::status::Item::TreeIndex(c) => match c {
                    gix::diff::index::Change::Addition { .. } => StatusKind::Added,
                    gix::diff::index::Change::Deletion { .. } => StatusKind::Deleted,
                    gix::diff::index::Change::Modification { .. } => StatusKind::Modified,
                    gix::diff::index::Change::Rewrite { .. } => StatusKind::Renamed,
                },
            };
            let path = self.root.join(&rel);
            // Staged and changed again: one entry. An added file stays
            // added when modified; a conflict wins over everything.
            let e = out.entry(path).or_insert(kind);
            if kind == StatusKind::Conflicted || (*e == StatusKind::Untracked && kind != *e) {
                *e = kind;
            } else if *e == StatusKind::Modified && kind == StatusKind::Added {
                *e = StatusKind::Added;
            }
        }
        Ok(out
            .into_iter()
            .map(|(path, kind)| FileStatus { path, kind })
            .collect())
    }

    /// `path`'s text at `HEAD` with `\n` line ends (as the editor keeps
    /// it), if it's text there.
    pub fn head_text(&self, path: &Path) -> Option<String> {
        self.content(path, &Revision::Current, oxide_vcs::NO_LIMIT)
            .ok()?
            .into_text()
    }

    /// Branches and tags and the commits they point at, for the log's
    /// labels.
    pub fn refs(&self) -> Result<Vec<Ref>, String> {
        let repo = self.local();
        let refs = repo.references().map_err(err)?;
        let mut out = Vec::new();
        for (iter, kind) in [
            (refs.local_branches().map_err(err)?, RefKind::Local),
            (refs.remote_branches().map_err(err)?, RefKind::Remote),
            (refs.tags().map_err(err)?, RefKind::Tag),
        ] {
            for r in iter.flatten() {
                let name = r.name().shorten().to_string();
                if name.ends_with("/HEAD") {
                    continue;
                }
                if let Ok(id) = r.into_fully_peeled_id() {
                    out.push(Ref {
                        name,
                        commit: id.to_string(),
                        kind,
                    });
                }
            }
        }
        Ok(out)
    }

    /// `HEAD`'s commit id, if there are commits.
    pub fn head_id(&self) -> Option<String> {
        self.local().head_id().ok().map(|id| id.to_string())
    }

    pub fn branches(&self) -> Result<Branches, String> {
        let repo = self.local();
        let current = repo
            .head_name()
            .map_err(err)?
            .map(|n| n.shorten().to_string());
        let refs = repo.references().map_err(err)?;
        let names = |iter: gix::reference::iter::Iter<'_, '_>| -> Vec<String> {
            let mut v: Vec<String> = iter
                .flatten()
                .map(|r| r.name().shorten().to_string())
                .filter(|n| !n.ends_with("/HEAD"))
                .collect();
            v.sort();
            v
        };
        let local = names(refs.local_branches().map_err(err)?);
        let remote = names(refs.remote_branches().map_err(err)?);
        // Upstreams, counts and tags through git (D-317); without them the
        // names still show.
        let (all, tags) = refs::read(&self.root).unwrap_or_default();
        let (operation, rebasing) = refs::operation(repo.state(), repo.git_dir());
        Ok(Branches {
            current,
            local,
            remote,
            refs: all,
            tags,
            head_commit: repo.head_id().ok().map(|id| id.to_string()),
            operation,
            rebasing,
        })
    }

    /// Up to `limit` commits from `HEAD` (and, with `all`, every branch),
    /// newest first.
    pub fn log(&self, limit: usize, all: bool) -> Result<Vec<Commit>, String> {
        let repo = self.local();
        let mut tips: Vec<gix::ObjectId> = Vec::new();
        if let Ok(id) = repo.head_id() {
            tips.push(id.detach());
        }
        if all && let Ok(refs) = repo.references() {
            for r in refs
                .local_branches()
                .map_err(err)?
                .chain(refs.remote_branches().map_err(err)?)
                .flatten()
            {
                if let Some(id) = r.try_id() {
                    tips.push(id.detach());
                }
            }
        }
        if tips.is_empty() {
            return Ok(Vec::new());
        }
        let walk = repo
            .rev_walk(tips)
            .sorting(gix::revision::walk::Sorting::ByCommitTime(
                Default::default(),
            ))
            .all()
            .map_err(err)?;
        let mut out = Vec::new();
        for info in walk.take(limit) {
            let info = info.map_err(err)?;
            let commit = repo.find_commit(info.id).map_err(err)?;
            let author = commit.author().map_err(err)?;
            let message = commit.message_raw_sloppy().to_string();
            out.push(Commit {
                id: info.id.to_string(),
                parents: commit.parent_ids().map(|p| p.to_string()).collect(),
                author: author.name.to_string(),
                email: author.email.to_string(),
                time: author.time().map(|t| t.seconds).unwrap_or(0),
                offset: author.time().map(|t| t.offset).unwrap_or(0),
                summary: message.lines().next().unwrap_or("").to_string(),
                message: message.trim_end().to_string(),
            });
        }
        Ok(out)
    }

    /// Who last changed each line of `path` at `HEAD`, in line order.
    pub fn blame(&self, path: &Path) -> Result<Vec<BlameRange>, String> {
        let rel = self.rela(path).ok_or("not in the repository")?;
        let repo = self.local();
        let head = repo.head_id().map_err(err)?.detach();
        let outcome = repo
            .blame_file(rel.as_str().into(), head, Default::default())
            .map_err(err)?;
        Ok(outcome
            .entries
            .iter()
            .map(|e| {
                let start = e.start_in_blamed_file as usize;
                BlameRange {
                    lines: start..start + e.len.get() as usize,
                    commit: e.commit_id.to_string(),
                }
            })
            .collect())
    }

    /// One commit, by id.
    pub fn commit(&self, id: &str) -> Result<Commit, String> {
        let repo = self.local();
        let oid = gix::ObjectId::from_hex(id.as_bytes()).map_err(err)?;
        let commit = repo.find_commit(oid).map_err(err)?;
        let author = commit.author().map_err(err)?;
        let message = commit.message_raw_sloppy().to_string();
        Ok(Commit {
            id: oid.to_string(),
            parents: commit.parent_ids().map(|p| p.to_string()).collect(),
            author: author.name.to_string(),
            email: author.email.to_string(),
            time: author.time().map(|t| t.seconds).unwrap_or(0),
            offset: author.time().map(|t| t.offset).unwrap_or(0),
            summary: message.lines().next().unwrap_or("").to_string(),
            message: message.trim_end().to_string(),
        })
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn date_patterns_as_java_writes_them() {
        use super::format_pattern;
        let at = (2026, 3, 7);
        let secs = 14 * 3600 + 5 * 60 + 9;
        assert_eq!(format_pattern("dd/MM/yyyy", at, 0), "07/03/2026");
        assert_eq!(format_pattern("yyyy-MM-dd", at, 0), "2026-03-07");
        assert_eq!(format_pattern("MMM d, yy", at, 0), "Mar 7, 26");
        assert_eq!(format_pattern("MMMM d", at, 0), "March 7");
        assert_eq!(format_pattern("HH:mm:ss", at, secs), "14:05:09");
        assert_eq!(format_pattern("h:mm a", at, secs), "2:05 PM");
        assert_eq!(format_pattern("'at' HH'h'", at, secs), "at 14h");
    }

    use super::*;

    /// A repository with one commit: `a.txt` and `src/b.txt`.
    fn repo() -> (PathBuf, Repo) {
        let dir = std::env::temp_dir().join(format!(
            "oxide-git-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        let dir = dir.canonicalize().unwrap();
        let g = |args: &[&str]| cli::git(&dir, args).unwrap();
        g(&["init", "-q", "-b", "main"]);
        g(&["config", "user.name", "Tester"]);
        g(&["config", "user.email", "t@example.com"]);
        g(&["config", "commit.gpgsign", "false"]);
        std::fs::write(dir.join("a.txt"), "one\ntwo\nthree\n").unwrap();
        std::fs::write(dir.join("src/b.txt"), "bee\r\n").unwrap();
        g(&["add", "-A"]);
        g(&["commit", "-q", "-m", "First\n\nBody"]);
        let repo = Repo::discover(&dir.join("src")).unwrap();
        (dir, repo)
    }

    #[test]
    fn dates_as_the_log_shows_them() {
        let mut c = Commit {
            id: "x".into(),
            parents: vec![],
            author: String::new(),
            email: String::new(),
            time: 1_795_828_920, // 2026-11-28 01:22 UTC
            offset: 3600,
            summary: String::new(),
            message: String::new(),
        };
        assert_eq!(c.when(1_795_840_000), "Today 02:22");
        assert_eq!(c.when(1_795_840_000 + 86_400), "Yesterday 02:22");
        assert_eq!(c.when(1_795_840_000 + 3 * 86_400), "28/11/2026");
        c.time = 0;
        c.offset = 0;
        assert_eq!(c.when(1_795_840_000), "01/01/1970");
    }

    /// A file at a revision, as the shared windows ask for it (ADR 0027).
    #[test]
    fn content_at_a_revision() {
        let (dir, repo) = repo();
        let repo: &dyn Repository = &repo;
        let (a, b) = (dir.join("a.txt"), dir.join("src/b.txt"));
        let first = repo.status(&Changed::Everything).unwrap().current.unwrap();
        std::fs::write(&a, "changed\n").unwrap();
        std::fs::write(dir.join("c.bin"), [0u8, 159, 146, 150, 0]).unwrap();
        cli::git(&dir, &["add", "-A"]).unwrap();
        cli::git(&dir, &["commit", "-q", "-m", "Second"]).unwrap();
        let status = repo.status(&Changed::Paths(Vec::new())).unwrap();
        assert_ne!(status.current.as_ref(), Some(&first));
        let at = |path: &Path, at: &Revision, limit| repo.content(path, at, limit).unwrap();
        let (now, before) = (Revision::Current, Revision::Id(first));
        let text = |t: &str| Content::Text(t.into());
        assert_eq!(at(&a, &now, oxide_vcs::NO_LIMIT), text("changed\n"));
        assert_eq!(
            at(&a, &before, oxide_vcs::NO_LIMIT),
            text("one\ntwo\nthree\n")
        );
        assert_eq!(
            at(&b, &now, oxide_vcs::NO_LIMIT),
            text("bee\n"),
            "line ends"
        );
        assert_eq!(
            at(&dir.join("c.bin"), &now, oxide_vcs::NO_LIMIT),
            Content::Binary
        );
        assert_eq!(at(&dir.join("c.bin"), &before, 1), Content::Missing);
        assert_eq!(at(Path::new("/elsewhere"), &now, 1), Content::Missing);
        assert_eq!(
            at(&a, &before, 14),
            text("one\ntwo\nthree\n"),
            "at the limit"
        );
        assert_eq!(at(&a, &before, 13), Content::TooLarge(14));
        assert!(repo.content(&a, &Revision::Id("no".into()), 1).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn status_head_text_log_blame_and_branches() {
        let (dir, repo) = repo();
        assert_eq!(repo.root(), dir);
        assert!(repo.status().unwrap().is_empty(), "clean");
        std::fs::write(dir.join("a.txt"), "one\nTWO\nthree\n").unwrap();
        std::fs::write(dir.join("new.txt"), "x\n").unwrap();
        std::fs::remove_file(dir.join("src/b.txt")).unwrap();
        let st = repo.status().unwrap();
        let kinds: Vec<(String, StatusKind)> = st
            .iter()
            .map(|f| {
                (
                    f.path.strip_prefix(&dir).unwrap().display().to_string(),
                    f.kind,
                )
            })
            .collect();
        assert_eq!(
            kinds,
            [
                ("a.txt".into(), StatusKind::Modified),
                ("new.txt".into(), StatusKind::Untracked),
                ("src/b.txt".into(), StatusKind::Deleted),
            ]
        );
        assert_eq!(
            repo.head_text(&dir.join("a.txt")).unwrap(),
            "one\ntwo\nthree\n"
        );
        assert_eq!(
            repo.head_text(&dir.join("src/b.txt")).unwrap(),
            "bee\n",
            "line ends as the editor keeps them"
        );
        assert!(repo.head_text(&dir.join("new.txt")).is_none());
        let log = repo.log(10, false).unwrap();
        assert_eq!(log.len(), 1);
        assert_eq!(log[0].summary, "First");
        assert_eq!(log[0].author, "Tester");
        let blame = repo.blame(&dir.join("a.txt")).unwrap();
        assert_eq!(blame.len(), 1);
        assert_eq!(blame[0].lines, 0..3);
        assert_eq!(blame[0].commit, log[0].id);
        let refs = repo.refs().unwrap();
        assert_eq!(refs.len(), 1);
        assert_eq!(
            (refs[0].name.as_str(), refs[0].kind, refs[0].commit.as_str()),
            ("main", RefKind::Local, log[0].id.as_str())
        );
        let b = repo.branches().unwrap();
        assert_eq!(b.current.as_deref(), Some("main"));
        assert_eq!(b.local, ["main"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn commit_selected_files_rollback_and_switch_branches() {
        let (dir, repo) = repo();
        std::fs::write(dir.join("a.txt"), "changed\n").unwrap();
        std::fs::write(dir.join("new.txt"), "x\n").unwrap();
        std::fs::write(dir.join("src/b.txt"), "changed too\n").unwrap();
        // Commit two of the three.
        cli::commit(
            &dir,
            &[dir.join("a.txt"), dir.join("new.txt")],
            "Second",
            false,
            false,
        )
        .unwrap();
        let st = repo.status().unwrap();
        assert_eq!(st.len(), 1, "{st:?}");
        assert_eq!(st[0].path, dir.join("src/b.txt"));
        assert_eq!(repo.log(10, false).unwrap()[0].summary, "Second");
        let files = cli::commit_files(&dir, &repo.log(1, false).unwrap()[0].id).unwrap();
        assert_eq!(files.len(), 2);
        // The first commit's: everything it added.
        let first = repo.log(10, false).unwrap().last().unwrap().id.clone();
        assert_eq!(cli::commit_files(&dir, &first).unwrap().len(), 2);
        // A merge's: what it brought in against its first parent.
        cli::new_branch(&dir, "side").unwrap();
        std::fs::write(dir.join("side.txt"), "s\n").unwrap();
        cli::commit(&dir, &[dir.join("side.txt")], "Side", false, true).unwrap();
        cli::checkout(&dir, "main", false).unwrap();
        cli::git(
            &dir,
            &["merge", "-q", "--no-ff", "side", "-m", "Merge side"],
        )
        .unwrap();
        // Signed off.
        let side = repo.log(5, true).unwrap();
        assert!(
            side.iter()
                .any(|c| c.message.contains("Signed-off-by: Tester"))
        );
        let merge = repo.log(1, false).unwrap()[0].id.clone();
        let files = cli::commit_files(&dir, &merge).unwrap();
        assert_eq!(files, [('A', dir.join("side.txt"))]);
        // A tracked file under a folder that's ignored now commits too
        // (`git add` refuses those by name).
        std::fs::write(dir.join(".gitignore"), "src/\n").unwrap();
        cli::commit(
            &dir,
            &[dir.join("src/b.txt")],
            "Ignored folder",
            false,
            false,
        )
        .unwrap();
        cli::git(&dir, &["reset", "-q", "--soft", "HEAD~1"]).unwrap();
        cli::git(&dir, &["reset", "-q"]).unwrap();
        std::fs::remove_file(dir.join(".gitignore")).unwrap();
        // Roll back the rest.
        cli::rollback(&dir, &st).unwrap();
        assert!(repo.status().unwrap().is_empty());
        assert_eq!(
            std::fs::read_to_string(dir.join("src/b.txt")).unwrap(),
            "bee\r\n"
        );
        // A new branch, and back.
        cli::new_branch(&dir, "feature").unwrap();
        assert_eq!(repo.branches().unwrap().current.as_deref(), Some("feature"));
        cli::checkout(&dir, "main", false).unwrap();
        assert_eq!(repo.branches().unwrap().local, ["feature", "main", "side"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod timing {
    /// Status, blame and log on this repository (`cargo test --release
    /// -p oxide-git -- --ignored --nocapture`), for D-157's numbers.
    #[test]
    #[ignore]
    fn this_repository() {
        // Tests run in the crate's folder.
        let root = std::env::current_dir().unwrap().join("../..");
        let repo = super::Repo::discover(&root).unwrap();
        for _ in 0..2 {
            let t = std::time::Instant::now();
            let st = repo.status().unwrap();
            eprintln!(
                "status: {} files in {:.1} ms",
                st.len(),
                t.elapsed().as_secs_f64() * 1e3
            );
        }
        let t = std::time::Instant::now();
        let log = repo.log(2000, true).unwrap();
        eprintln!(
            "log: {} commits in {:.1} ms",
            log.len(),
            t.elapsed().as_secs_f64() * 1e3
        );
        let t = std::time::Instant::now();
        let g = super::graph::graph(&log);
        eprintln!(
            "graph: {} rows in {:.2} ms",
            g.len(),
            t.elapsed().as_secs_f64() * 1e3
        );
        let f = repo.root().join("crates/oxide-workbench/src/lib.rs");
        let t = std::time::Instant::now();
        let b = repo.blame(&f).unwrap();
        eprintln!(
            "blame lib.rs: {} ranges in {:.1} ms",
            b.len(),
            t.elapsed().as_secs_f64() * 1e3
        );
        let t = std::time::Instant::now();
        let head = repo.head_text(&f).unwrap();
        eprintln!(
            "HEAD text: {} bytes in {:.2} ms",
            head.len(),
            t.elapsed().as_secs_f64() * 1e3
        );
        let now = std::fs::read_to_string(&f).unwrap();
        let t = std::time::Instant::now();
        let c = super::line_changes(&head, &now);
        eprintln!(
            "diff: {} hunks over {} lines in {:.2} ms",
            c.len(),
            now.lines().count(),
            t.elapsed().as_secs_f64() * 1e3
        );
    }
}
