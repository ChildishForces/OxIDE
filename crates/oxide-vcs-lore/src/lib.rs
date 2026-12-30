//! Lore, Epic Games' version control system, as one the workbench's shared
//! windows use (`oxide-vcs`, ADR 0027), through the user's `lore` program.
//!
//! What Lore does its own way:
//!
//! - its status doesn't look at the disk: it's told which files changed, or
//!   asked to scan. A scan writes to its store even when nothing changed,
//!   so one never answers a change of the store ([`Lore::status`]);
//! - staging marks a file and keeps no text: a commit takes the disk's;
//! - its history follows first parents only ([`graph`]).

mod blame;
mod branches;
mod cli;
mod graph;
mod locks;
mod merging;
mod remote;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use oxide_vcs::locks::Locks;
use oxide_vcs::merge::Merging;
use oxide_vcs::{
    Annotations, BranchOps, Changed, Commit, CommitOptions, Committed, Content, FileStatus,
    LogQuery, Ref, RefKind, Remote, Repository, Revision, Status, StatusKind, System, When,
};
use serde_json::Value;

use cli::{Events, code};
use graph::{Node, Nodes};

/// The user documentation's page.
pub const DOCS: &str = include_str!("../docs/lore.md");

/// Lore's name.
pub const NAME: &str = "Lore";
/// The folder a repository keeps itself in.
const FOLDER: &str = ".lore";
/// What the server's branches are named after: `server/main`. Lore has one
/// server and no name for it.
const SERVER: &str = "server";
/// Commits looked through by a search or a folder's history.
const SEARCHED: usize = 20_000;
/// More changed paths than this, and everything is scanned.
const MANY: usize = 500;

/// Lore, as one of the workbench's version control systems.
pub struct LoreVcs;

/// Lore, to hand to the workbench.
pub static LORE: LoreVcs = LoreVcs;

/// The repositories opened, by their folder: what one has read (the
/// history, the server's branches) is kept for whoever asks next.
static OPEN: Mutex<BTreeMap<PathBuf, Arc<Lore>>> = Mutex::new(BTreeMap::new());

impl System for LoreVcs {
    fn name(&self) -> &'static str {
        NAME
    }

    fn about(&self) -> &'static str {
        "One central server, with locks for files that can't be merged."
    }

    fn folder(&self) -> &'static str {
        FOLDER
    }

    fn find(&self, path: &Path) -> Option<Arc<dyn Repository>> {
        let path = path.canonicalize().ok()?;
        let root = path.ancestors().find(|dir| self.is_root(dir))?;
        let mut open = lock(&OPEN);
        let lore = open
            .entry(root.to_path_buf())
            .or_insert_with(|| Arc::new(Lore::new(root)));
        Some(lore.clone())
    }

    fn inside(&self, project: &Path) -> Vec<PathBuf> {
        let mut found = Vec::new();
        look_inside(project, 0, &mut found);
        found
    }

    fn is_root(&self, dir: &Path) -> bool {
        // Lore's settings for the user are in a folder of the same name.
        dir.join(FOLDER).join("config.toml").is_file() && dir.join(FOLDER).join("id").is_file()
    }

    /// Everything Lore does to a repository, marking a file changed
    /// included, writes this file.
    fn is_state(&self, root: &Path, path: &Path) -> bool {
        path == root.join(FOLDER).join("mutable").join("epoch")
    }
}

/// Repositories in the folders of `dir`, as deep as projects nest them.
fn look_inside(dir: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    const DEEP: usize = 4;
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let hidden = entry.file_name().to_string_lossy().starts_with('.');
        if hidden || !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let path = entry.path();
        if LORE.is_root(&path) {
            found.push(path);
        } else if depth < DEEP {
            look_inside(&path, depth + 1, found);
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// A repository, and what's been read of it.
pub struct Lore {
    root: PathBuf,
    /// Whether it has a server.
    served: bool,
    state: Mutex<State>,
    nodes: Mutex<Nodes>,
    /// The files each revision changed.
    changed: Mutex<HashMap<String, Vec<FileStatus>>>,
    /// Held by operations of several commands: another's staging mustn't
    /// come between.
    writing: Mutex<()>,
}

#[derive(Default)]
struct State {
    /// The last status; `None` before the first.
    last: Option<Seen>,
    /// The ignored files the last scan found.
    ignored: Vec<PathBuf>,
    /// The files in folders deleted whole, by the folder: only a scan
    /// lists them.
    deleted: BTreeMap<String, Vec<String>>,
    /// The server's branches, as last asked.
    server: Vec<branches::Branch>,
    /// Branches deleted since OxIDE started, by name: their ids.
    archived: HashMap<String, String>,
    /// People's names on the server, by their ids.
    names: HashMap<String, String>,
}

/// What a status said.
#[derive(Clone, Debug, Default, PartialEq)]
struct Seen {
    branch: String,
    current: Option<String>,
    /// A merge is under way.
    merging: bool,
    files: Vec<Entry>,
}

/// A file in a status.
#[derive(Clone, Debug, PartialEq)]
struct Entry {
    path: String,
    /// Where it was, for one moved.
    from: Option<String>,
    kind: StatusKind,
    staged: bool,
    /// The merge under way brought it.
    merged: bool,
    folder: bool,
}

/// A status's events, its files sorted by path.
fn seen(events: &Events) -> Seen {
    let Some(revision) = events.first("repositoryStatusRevision") else {
        return Seen::default();
    };
    let mut files: BTreeMap<String, Entry> = BTreeMap::new();
    for data in events.all("repositoryStatusFile") {
        if let Some(entry) = entry(data) {
            files.insert(entry.path.clone(), entry);
        }
    }
    Seen {
        branch: revision["branchName"].as_str().unwrap_or("").to_string(),
        current: cli::id(&revision["revision"]),
        // It names the last merge after that's committed too.
        merging: cli::id(&revision["revisionStaged"]).is_some()
            && cli::id(&revision["revisionMerged"]).is_some(),
        files: files.into_values().collect(),
    }
}

fn entry(data: &Value) -> Option<Entry> {
    let flag = |name: &str| data[name].as_bool() == Some(true);
    let (staged, merged) = (flag("flagStaged"), flag("flagMerged"));
    let folder = data["type"] == "directory";
    let kind = match data["action"].as_str()? {
        _ if flag("flagConflictUnresolved") => StatusKind::Conflicted,
        "add" | "copy" if staged || merged => StatusKind::Added,
        "add" | "copy" => StatusKind::Untracked,
        "delete" => StatusKind::Deleted,
        "move" => StatusKind::Renamed,
        _ => StatusKind::Modified,
    };
    // Of folders, only those deleted: their files aren't always listed.
    if folder && kind != StatusKind::Deleted {
        return None;
    }
    Some(Entry {
        path: data["path"].as_str()?.to_string(),
        from: data["fromPath"]
            .as_str()
            .filter(|p| !p.is_empty())
            .map(str::to_string),
        kind,
        staged,
        merged,
        folder,
    })
}

/// A file changed between revisions, from an event with an `action`: a
/// moved one is one deleted and one added.
fn changes(root: &Path, data: &Value) -> Vec<FileStatus> {
    let file = |path: &Value, kind| {
        let path = path.as_str().filter(|p| !p.is_empty())?;
        Some(FileStatus {
            path: cli::absolute(root, path),
            kind,
        })
    };
    let path = &data["path"];
    let from = &data["fromPath"];
    match data["action"].as_str() {
        Some("add" | "copy") => file(path, StatusKind::Added).into_iter().collect(),
        Some("delete") => file(path, StatusKind::Deleted).into_iter().collect(),
        Some("move") => [
            file(from, StatusKind::Deleted),
            file(path, StatusKind::Added),
        ]
        .into_iter()
        .flatten()
        .collect(),
        _ => file(path, StatusKind::Modified).into_iter().collect(),
    }
}

fn sorted(mut files: Vec<FileStatus>) -> Vec<FileStatus> {
    files.sort_by(|a, b| a.path.cmp(&b.path));
    files.dedup();
    files
}

impl Lore {
    fn new(root: &Path) -> Lore {
        Lore {
            root: root.to_path_buf(),
            served: setting_of(root, "remote_url").is_some(),
            state: Mutex::default(),
            nodes: Mutex::default(),
            changed: Mutex::default(),
            writing: Mutex::default(),
        }
    }

    fn run(&self, args: &[&str]) -> Result<Events, cli::Failure> {
        cli::run(&self.root, args)
    }

    fn rel(&self, path: &Path) -> Result<String, String> {
        cli::relative(&self.root, path)
            .ok_or_else(|| format!("{} isn't in the repository", path.display()))
    }

    fn rels<'a>(&self, paths: impl Iterator<Item = &'a PathBuf>) -> Result<Vec<String>, String> {
        paths.map(|p| self.rel(p)).collect()
    }

    /// The status as Lore has it, the disk not looked at. It writes
    /// nothing, and doesn't wait for the server.
    fn look(&self) -> Result<Seen, String> {
        let events = self.run(&["--offline", "status"])?;
        Ok(self.keep(&events))
    }

    /// Keep what a status said, the files of folders deleted whole put in.
    fn keep(&self, events: &Events) -> Seen {
        let mut seen = seen(events);
        let mut state = lock(&self.state);
        let folders: Vec<String> = seen
            .files
            .iter()
            .filter(|f| f.folder)
            .map(|f| f.path.clone())
            .collect();
        state.deleted.retain(|folder, _| folders.contains(folder));
        let inside = |folder: &str, path: &str| {
            path.strip_prefix(folder)
                .is_some_and(|rest| rest.starts_with('/'))
        };
        for folder in &folders {
            let listed = seen.files.iter().filter(|f| !f.folder);
            let listed: Vec<String> = listed
                .filter(|f| f.kind == StatusKind::Deleted && inside(folder, &f.path))
                .map(|f| f.path.clone())
                .collect();
            if !listed.is_empty() {
                state.deleted.insert(folder.clone(), listed);
            }
        }
        seen.files.retain(|f| !f.folder);
        for path in state.deleted.values().flatten() {
            if !seen.files.iter().any(|f| f.path == *path) {
                seen.files.push(Entry {
                    path: path.clone(),
                    from: None,
                    kind: StatusKind::Deleted,
                    staged: false,
                    merged: false,
                    folder: false,
                });
            }
        }
        seen.files.sort_by(|a, b| a.path.cmp(&b.path));
        state.last = Some(seen.clone());
        seen
    }

    /// The last status, or one now if there's been none.
    fn last(&self) -> Result<Seen, String> {
        let last = lock(&self.state).last.clone();
        last.map_or_else(|| self.look(), Ok)
    }

    /// An operation that changes the repository, alone, and its state read
    /// again whether it worked or not.
    fn write<T, E>(&self, op: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
        let _alone = lock(&self.writing);
        let result = op();
        let _ = self.look();
        result
    }

    /// The ids of the revisions a branch, here or on the server, is at.
    fn tips(&self) -> Result<Vec<String>, String> {
        let mut tips: Vec<String> = self.last()?.current.into_iter().collect();
        tips.extend(self.local()?.into_iter().filter_map(|b| b.tip));
        let server = lock(&self.state).server.clone();
        tips.extend(server.into_iter().filter_map(|b| b.tip));
        tips.sort();
        tips.dedup();
        Ok(tips)
    }

    fn commits(
        &self,
        tips: &[String],
        hide: &[String],
        limit: usize,
    ) -> Result<Vec<Commit>, String> {
        graph::commits(&self.root, &self.nodes, tips, hide, limit)
    }

    fn know(&self, nodes: Vec<Node>) {
        let mut known = lock(&self.nodes);
        for node in nodes {
            known.entry(node.commit.id.clone()).or_insert(node);
        }
    }

    /// The commits with these ids, in their order.
    fn named(&self, ids: &[String]) -> Result<Vec<Commit>, String> {
        let unknown: Vec<String> = {
            let known = lock(&self.nodes);
            let unknown = ids.iter().filter(|id| !known.contains_key(*id));
            unknown.cloned().collect()
        };
        let read = graph::at_once(&unknown, |id| {
            self.run(&["history", "1", "--revision", id])
                .map(|events| graph::nodes(&events, "revisionHistoryEntry"))
                .map_err(String::from)
        });
        for nodes in read {
            self.know(nodes?);
        }
        let known = lock(&self.nodes);
        ids.iter()
            .map(|id| {
                let node = known.get(id).map(|n| n.commit.clone());
                node.ok_or_else(|| format!("Lore has no revision {id}"))
            })
            .collect()
    }

    /// The id `at` stands for; `None` before the first commit.
    fn id_at(&self, at: &Revision) -> Result<Option<String>, String> {
        match at {
            Revision::Current => Ok(self.last()?.current),
            Revision::Id(name) => self.resolve(name).map(Some),
        }
    }

    /// As [`id_at`](Self::id_at), where there has to be one.
    fn some_id(&self, at: &Revision) -> Result<String, String> {
        self.id_at(at)?
            .ok_or_else(|| "There are no commits yet".to_string())
    }

    /// A file's bytes at a revision; `None`: it isn't there. Lore only
    /// writes them to a new file.
    fn bytes(&self, path: &str, id: &str) -> Result<Option<Vec<u8>>, String> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let out = std::env::temp_dir().join(format!("oxide-lore-{}-{n}", std::process::id()));
        let _ = std::fs::remove_file(&out);
        let to = out
            .to_str()
            .ok_or("The temporary folder's name isn't text")?;
        let args = ["file", "write", "--path", path, "--revision", id];
        let written = self.run(&[&args[..], &["--output", to]].concat());
        let read = match written {
            Ok(_) => std::fs::read(&out).map(Some).map_err(|e| e.to_string()),
            Err(f) if f.code == code::FILE_NOT_FOUND => Ok(None),
            Err(f) => Err(f.into()),
        };
        let _ = std::fs::remove_file(&out);
        read
    }

    /// A file's history, each revision with the path it had: moves are
    /// followed.
    fn history_of(&self, path: &str, at: &str) -> Result<Vec<(String, String)>, String> {
        let args = ["file", "history", "--revision", at, "--", path, "10000"];
        let events = self.run(&args)?;
        self.know(graph::nodes(&events, "fileHistory"));
        let entries = events.all("fileHistory").filter_map(|e| {
            let id = cli::id(&e["revision"])?;
            Some((id, e["path"].as_str()?.to_string()))
        });
        Ok(entries.collect())
    }

    /// The commits that changed something in a folder: Lore's own history
    /// of one says only when it was made.
    fn folder_history(&self, folder: &Path) -> Result<Vec<Commit>, String> {
        let current: Vec<String> = self.last()?.current.into_iter().collect();
        let commits = self.commits(&current, &[], SEARCHED)?;
        let touched = graph::at_once(&commits, |c| {
            let files = self.commit_files(&c.id)?;
            Ok::<bool, String>(files.iter().any(|f| f.path.starts_with(folder)))
        });
        let mut out = Vec::new();
        for (commit, touched) in commits.into_iter().zip(touched) {
            if touched? {
                out.push(commit);
            }
        }
        Ok(out)
    }

    /// Who the user commits as here.
    fn identity(&self) -> Option<String> {
        self.setting("identity")
    }

    /// A top setting of the repository's `config.toml`.
    fn setting(&self, name: &str) -> Option<String> {
        setting_of(&self.root, name)
    }

    /// Mark what changed on disk, for [`look`](Self::look) to list.
    fn mark(&self, paths: &[PathBuf]) -> Result<Events, String> {
        let _alone = lock(&self.writing);
        let rels: Vec<String> = paths
            .iter()
            .filter_map(|p| cli::relative(&self.root, p))
            .filter(|p| *p != FOLDER && !p.starts_with(".lore/"))
            .collect();
        if rels.is_empty() {
            return Ok(self.run(&["--offline", "status"])?);
        }
        let marked = cli::run_paths(&self.root, &["--offline", "dirty", "--check-dirty"], &rels)?;
        lock(&self.state)
            .ignored
            .extend(ignored(&self.root, &marked));
        // One put back as it was isn't changed any more.
        let status = self.run(&["--offline", "status", "--check-dirty"])?;
        let gone: Vec<String> = {
            let known = lock(&self.state);
            let folders = seen(&status).files.into_iter().filter(|f| f.folder);
            let new = folders.filter(|f| !known.deleted.contains_key(&f.path));
            new.map(|f| f.path).collect()
        };
        if gone.is_empty() {
            return Ok(status);
        }
        // Folders deleted whole: only a scan names their files. Once each,
        // as a scan writes to the store and so asks for another status.
        let mut all = status;
        let found = cli::run_paths(&self.root, &["--offline", "status", "--scan"], &gone)?;
        let files = found.0.into_iter();
        all.0
            .extend(files.filter(|e| e["tagName"] == "repositoryStatusFile"));
        Ok(all)
    }
}

/// A setting before the first table of a `config.toml`.
fn setting_of(root: &Path, name: &str) -> Option<String> {
    let text = std::fs::read_to_string(root.join(FOLDER).join("config.toml")).ok()?;
    setting(&text, name)
}

fn setting(text: &str, name: &str) -> Option<String> {
    let top = text
        .lines()
        .take_while(|l| !l.trim_start().starts_with('['));
    top.filter_map(|l| l.split_once('='))
        .find(|(key, _)| key.trim() == name)
        .map(|(_, value)| value.trim().trim_matches('"').to_string())
        .filter(|v| !v.is_empty())
}

/// The files a scan passed over as ignored.
fn ignored(root: &Path, events: &Events) -> Vec<PathBuf> {
    let passed = events.all("filterExclude").filter(|e| e["reason"] == 0);
    let paths = passed.filter_map(|e| e["path"].as_str());
    paths.map(|p| cli::absolute(root, p)).collect()
}

/// `date` (`2026-11-01 00:00:00`, local) as seconds since the epoch.
fn moment(when: &When) -> Result<i64, String> {
    match when {
        When::Ago(seconds) => Ok(jiff::Timestamp::now().as_second() - *seconds as i64),
        When::Local(date) => {
            let civil: jiff::civil::DateTime = date
                .parse()
                .map_err(|_| format!("{date} isn't a date and time"))?;
            let zoned = civil.to_zoned(jiff::tz::TimeZone::system());
            Ok(zoned.map_err(|e| e.to_string())?.timestamp().as_second())
        }
    }
}

/// A path of a status as Lore's commands take it.
fn given(path: &str) -> String {
    match path.starts_with('-') {
        true => format!("./{path}"),
        false => path.to_string(),
    }
}

/// Said to what Lore can't do.
fn cant(what: &str) -> String {
    format!("Lore can't {what}")
}

impl Repository for Lore {
    fn system(&self) -> &'static str {
        NAME
    }

    fn root(&self) -> &Path {
        &self.root
    }

    /// `Everything` scans the disk; `Paths` marks those and reads the
    /// marks. None of them (the store changed: a commit in a terminal, or
    /// what this did itself) only reads, or it would never end.
    fn status(&self, changed: &Changed) -> Result<Status, String> {
        let events = match changed {
            Changed::Paths(paths) if paths.is_empty() => self.run(&["--offline", "status"])?,
            Changed::Paths(paths) if paths.len() <= MANY && !paths.contains(&self.root) => {
                self.mark(paths)?
            }
            _ => {
                let _alone = lock(&self.writing);
                let events = self.run(&["--offline", "status", "--scan"])?;
                lock(&self.state).ignored = ignored(&self.root, &events);
                events
            }
        };
        let seen = self.keep(&events);
        let files = seen.files.iter().map(|f| FileStatus {
            path: cli::absolute(&self.root, &f.path),
            kind: f.kind,
        });
        Ok(Status {
            files: sorted(files.collect()),
            current: seen.current,
        })
    }

    fn content(&self, path: &Path, at: &Revision, limit: u64) -> Result<Content, String> {
        let (Ok(rel), Some(id)) = (self.rel(path), self.id_at(at)?) else {
            return Ok(Content::Missing);
        };
        if limit < oxide_vcs::NO_LIMIT {
            let events = self.run(&["file", "info", "--revision", &id, "--", &rel])?;
            let info = events.first("fileInfo");
            match info.filter(|i| i["isFile"] == true) {
                None => return Ok(Content::Missing),
                Some(info) => {
                    let size = info["size"].as_u64().unwrap_or(0);
                    if size > limit {
                        return Ok(Content::TooLarge(size));
                    }
                }
            }
        }
        Ok(match self.bytes(&rel, &id)? {
            None => Content::Missing,
            Some(bytes) => match oxide_text::decode(&bytes) {
                Ok((text, _)) => Content::Text(text),
                Err(_) => Content::Binary,
            },
        })
    }

    /// Lore commits what's staged: these are, whatever else was is put
    /// aside and staged again after. What a merge brought always goes.
    fn commit(
        &self,
        files: &[PathBuf],
        message: &str,
        options: &CommitOptions,
    ) -> Result<Committed, String> {
        if options.signoff {
            return Err(cant("sign off a commit"));
        }
        if options.author.is_some() {
            return Err(cant("commit as another author"));
        }
        if options.amend_target.is_some() {
            return Err(cant("amend a commit that isn't the last"));
        }
        if options.amend && !files.is_empty() {
            return Err("Lore can only change the last commit's message: untick the files".into());
        }
        let rels = self.rels(files.iter())?;
        self.write(|| {
            let seen = self.look()?;
            let events = if options.amend {
                self.run(&["revision", "amend", "--", message])?
            } else {
                self.commit_only(&seen, &rels, message)?
            };
            let made = events
                .first("revisionCommitRevision")
                .ok_or("Lore didn't say what it committed")?;
            let id = made["revision"].as_str().unwrap_or("");
            let first = message.lines().next().unwrap_or("");
            Ok(Committed {
                said: format!("[{} {}] {first}", seen.branch, &id[..id.len().min(8)]),
                before: cli::id(&made["parent"]),
            })
        })
    }

    fn revert(&self, files: &[FileStatus]) -> Result<(), String> {
        self.write(|| {
            let seen = self.look()?;
            let (mut unstage, mut reset) = (Vec::new(), Vec::new());
            for file in files {
                let rel = self.rel(&file.path)?;
                let entry = seen.files.iter().find(|f| f.path == rel);
                let from = entry.and_then(|f| f.from.clone());
                if entry.is_some_and(|f| f.staged) {
                    unstage.push(rel.clone());
                    unstage.extend(from.clone());
                }
                match file.kind {
                    StatusKind::Added | StatusKind::Untracked | StatusKind::Ignored => {}
                    StatusKind::Renamed => reset.extend(from),
                    _ => reset.push(rel),
                }
            }
            cli::run_paths(&self.root, &["unstage"], &unstage)?;
            cli::run_paths(&self.root, &["reset"], &reset)?;
            Ok(())
        })
    }

    fn log(&self, limit: usize) -> Result<Vec<Commit>, String> {
        self.commits(&self.tips()?, &[], limit)
    }

    fn search(&self, query: &LogQuery, limit: usize) -> Result<Vec<Commit>, String> {
        let tips = match query.branches.is_empty() {
            true => self.tips()?,
            false => {
                let ids = query.branches.iter().map(|b| self.resolve(b));
                ids.collect::<Result<_, _>>()?
            }
        };
        let text = regex::RegexBuilder::new(&match query.regex {
            true => query.text.clone(),
            false => regex::escape(&query.text),
        })
        .case_insensitive(!query.match_case)
        .build()
        .map_err(|e| e.to_string())?;
        let since = query.since.as_ref().map(moment).transpose()?;
        let until = query.until.as_ref().map(moment).transpose()?;
        let mut users: Vec<String> = query.users.iter().map(|u| u.to_lowercase()).collect();
        if query.me {
            let me = self.identity().ok_or("Lore doesn't say who you are here")?;
            users.push(me.to_lowercase());
        }
        let touched: Option<HashSet<String>> = match query.paths.is_empty() {
            true => None,
            false => {
                let mut ids = HashSet::new();
                for path in &query.paths {
                    let path = cli::absolute(&self.root, path);
                    ids.extend(self.file_history(&path)?.into_iter().map(|(c, _)| c.id));
                }
                Some(ids)
            }
        };
        let fits = |c: &Commit| {
            let author = c.author.to_lowercase();
            (query.text.is_empty()
                || text.is_match(&c.message)
                || !query.regex && c.id.starts_with(&query.text.to_lowercase()))
                && (users.is_empty() || users.iter().any(|u| author.contains(u)))
                && since.is_none_or(|t| c.time >= t)
                && until.is_none_or(|t| c.time <= t)
                && touched.as_ref().is_none_or(|ids| ids.contains(&c.id))
        };
        let all = self.commits(&tips, &[], SEARCHED)?;
        Ok(all.into_iter().filter(fits).take(limit).collect())
    }

    fn refs(&self) -> Result<Vec<Ref>, String> {
        let server = lock(&self.state).server.clone();
        let named = |b: branches::Branch, kind| {
            let name = match kind {
                RefKind::Remote => format!("{SERVER}/{}", b.name),
                _ => b.name,
            };
            b.tip.map(|commit| Ref { name, commit, kind })
        };
        let local = self.local()?.into_iter();
        let local = local.filter_map(|b| named(b, RefKind::Local));
        let server = server.into_iter().filter_map(|b| named(b, RefKind::Remote));
        Ok(local.chain(server).collect())
    }

    fn commit_files(&self, id: &str) -> Result<Vec<FileStatus>, String> {
        if let Some(files) = lock(&self.changed).get(id) {
            return Ok(files.clone());
        }
        let id = self.resolve(id)?;
        let events = self.run(&["revision", "info", "--delta", &id])?;
        let files = events.all("revisionInfoDelta");
        let files = files.filter(|f| f["flagFile"] == true);
        let files = sorted(files.flat_map(|f| changes(&self.root, f)).collect());
        lock(&self.changed).insert(id, files.clone());
        Ok(files)
    }

    fn files_between(&self, old: &str, new: &str) -> Result<Vec<FileStatus>, String> {
        let (old, new) = (self.resolve(old)?, self.resolve(new)?);
        let events = self.run(&["revision", "diff", &old, "--target", &new])?;
        let files = events.all("revisionDiffFile");
        let files = files.filter(|f| f["oldIsFile"] == 1 || f["newIsFile"] == 1);
        Ok(sorted(files.flat_map(|f| changes(&self.root, f)).collect()))
    }

    fn file_history(&self, path: &Path) -> Result<Vec<(Commit, PathBuf)>, String> {
        if path.is_dir() {
            let commits = self.folder_history(path)?.into_iter();
            return Ok(commits.map(|c| (c, path.to_path_buf())).collect());
        }
        let Some(current) = self.last()?.current else {
            return Ok(Vec::new());
        };
        let entries = self.history_of(&self.rel(path)?, &current)?;
        let ids: Vec<String> = entries.iter().map(|(id, _)| id.clone()).collect();
        let paths = entries.iter().map(|(_, p)| cli::absolute(&self.root, p));
        Ok(self.named(&ids)?.into_iter().zip(paths).collect())
    }

    fn log_of(
        &self,
        to: &Revision,
        without: Option<&Revision>,
        limit: usize,
    ) -> Result<Vec<Commit>, String> {
        let Some(to) = self.id_at(to)? else {
            return Ok(Vec::new());
        };
        let hide = without.map(|w| self.id_at(w)).transpose()?.flatten();
        self.commits(&[to], &Vec::from_iter(hide), limit)
    }

    fn resolve(&self, name: &str) -> Result<String, String> {
        let hex = name.bytes().all(|b| b.is_ascii_hexdigit());
        if name.len() == 64 && hex {
            return Ok(name.to_string());
        }
        let on_server = name.strip_prefix(SERVER).and_then(|n| n.strip_prefix('/'));
        let branches = match on_server {
            Some(_) => lock(&self.state).server.clone(),
            None => self.local()?,
        };
        let wanted = on_server.unwrap_or(name);
        if let Some(branch) = branches.into_iter().find(|b| b.name == wanted) {
            return branch
                .tip
                .ok_or_else(|| format!("{name} has no commits yet"));
        }
        // `main@12`, or a revision's number on this branch.
        let numbered = name.bytes().all(|b| b.is_ascii_digit()) && name.len() < 8;
        if name.contains('@') || numbered && !name.is_empty() {
            let at = match numbered {
                true => format!("@{name}"),
                false => name.to_string(),
            };
            let events = self.run(&["revision", "info", "--", &at])?;
            let id = events.first("revisionInfo");
            if let Some(id) = id.and_then(|i| cli::id(&i["revision"])) {
                return Ok(id);
            }
        }
        // Lore takes only whole ids.
        if hex && name.len() >= 4 {
            let start = name.to_lowercase();
            let all = self.commits(&self.tips()?, &[], SEARCHED)?;
            let mut found = all.into_iter().filter(|c| c.id.starts_with(&start));
            match (found.next(), found.next()) {
                (Some(commit), None) => return Ok(commit.id),
                (Some(_), Some(_)) => return Err(format!("Several revisions start with {name}")),
                _ => {}
            }
        }
        Err(format!("There's no branch or revision called {name}"))
    }

    fn changed_since(
        &self,
        at: &Revision,
        scope: Option<&Path>,
    ) -> Result<Vec<FileStatus>, String> {
        let id = self.some_id(at)?;
        let seen = self.last()?;
        // Whether each file that may differ was in the revision.
        let mut was: BTreeMap<PathBuf, bool> = BTreeMap::new();
        if let Some(current) = seen.current {
            for file in self.files_between(&id, &current)? {
                was.insert(file.path, file.kind != StatusKind::Added);
            }
        }
        for file in seen.files {
            let mut note = |path: &str, tracked| {
                let path = cli::absolute(&self.root, path);
                was.entry(path).or_insert(tracked);
            };
            if let Some(from) = &file.from {
                note(from, true);
            }
            match file.kind {
                StatusKind::Untracked => {}
                StatusKind::Added | StatusKind::Renamed => note(&file.path, false),
                _ => note(&file.path, true),
            }
        }
        was.retain(|path, _| scope.is_none_or(|s| path.starts_with(s)));
        // Changed and changed back is no change.
        let both: Vec<PathBuf> = was
            .iter()
            .filter(|(path, was)| **was && path.is_file())
            .map(|(path, _)| path.clone())
            .collect();
        let args = ["file", "info", "--revision", id.as_str()];
        let events = cli::run_paths(&self.root, &args, &self.rels(both.iter())?)?;
        let same: HashSet<PathBuf> = events
            .all("fileInfo")
            .filter(|i| i["flagModified"] == false)
            .filter_map(|i| Some(cli::absolute(&self.root, i["path"].as_str()?)))
            .collect();
        let kinds = was.into_iter().filter_map(|(path, was)| {
            let kind = match (was, path.is_file()) {
                (true, true) if same.contains(&path) => return None,
                (true, true) => StatusKind::Modified,
                (true, false) => StatusKind::Deleted,
                (false, true) => StatusKind::Added,
                (false, false) => return None,
            };
            Some(FileStatus { path, kind })
        });
        Ok(kinds.collect())
    }

    /// As the last scan found them.
    fn ignored(&self) -> Result<Vec<PathBuf>, String> {
        let mut state = lock(&self.state);
        state.ignored.sort();
        state.ignored.dedup();
        Ok(state.ignored.clone())
    }

    fn user_email(&self) -> Option<String> {
        self.identity().filter(|who| who.contains('@'))
    }

    fn branches(&self) -> Option<&dyn BranchOps> {
        Some(self)
    }

    fn merging(&self) -> Option<&dyn Merging> {
        Some(self)
    }

    fn remote(&self) -> Option<&dyn Remote> {
        Some(self)
    }

    fn annotations(&self) -> Option<&dyn Annotations> {
        Some(self)
    }

    fn locks(&self) -> Option<&dyn Locks> {
        self.served.then_some(self as &dyn Locks)
    }
}

impl Lore {
    /// Commit `files` and what a merge brought, and nothing else.
    fn commit_only(&self, seen: &Seen, files: &[String], message: &str) -> Result<Events, String> {
        // `./-x` is `-x` in a status.
        let named = |f: &Entry| {
            let path = f.path.as_str();
            files.iter().any(|x| x.trim_start_matches("./") == path)
        };
        let staged = seen.files.iter().filter(|f| f.staged && !f.merged);
        let (mut aside, mut moved) = (Vec::new(), Vec::new());
        for file in staged.filter(|f| !named(f)) {
            let path = given(&file.path);
            match file.from.as_deref().map(given) {
                Some(from) => moved.push((from, path)),
                None => aside.push(path),
            }
        }
        let out = moved.iter().flat_map(|(a, b)| [a, b]).chain(&aside);
        let out: Vec<String> = out.cloned().collect();
        cli::run_paths(&self.root, &["unstage"], &out)?;
        let made = cli::run_paths(&self.root, &["stage"], files)
            .and_then(|_| self.run(&["commit", "--", message]));
        if made.is_err() {
            // As it was: what this staged isn't.
            let before = |f: &String| {
                let was = seen
                    .files
                    .iter()
                    .find(|e| e.path == f.trim_start_matches("./"));
                was.is_some_and(|e| e.staged)
            };
            let new: Vec<String> = files.iter().filter(|f| !before(f)).cloned().collect();
            let _ = cli::run_paths(&self.root, &["unstage"], &new);
        }
        let again = cli::run_paths(&self.root, &["stage"], &aside).and_then(|_| {
            moved
                .iter()
                .try_for_each(|(from, to)| self.run(&["stage", "move", "--", from, to]).map(|_| ()))
        });
        let made = made?;
        again.map_err(|f| {
            let why = String::from(f);
            format!("Committed, but other files couldn't be staged again: {why}")
        })?;
        Ok(made)
    }
}

#[cfg(test)]
mod tests;
