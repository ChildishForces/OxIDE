//! Jujutsu (jj) as one of the version control systems the workbench's
//! shared windows use (`oxide-vcs`, ADR 0028), through the user's `jj`.
//!
//! What jj does its own way:
//!
//! - the files on disk are always part of a change, `@`; what they're
//!   compared with ([`Revision::Current`]) is the change before it;
//! - reading them adds an operation to the user's log unless it's told not
//!   to ([`How`]);
//! - bookmarks stand in for branches, and none is current
//!   ([`bookmarks`]);
//! - commits are known by their Git ids here, as they're what the log, the
//!   diffs and a server show; a change's own id is only in [`change`].

mod blame;
mod bookmarks;
mod change;
mod cli;
mod hosting;
mod merging;
mod operations;
mod patches;
mod remote;
mod remotes;
mod rewriting;

use std::collections::{BTreeMap, HashMap};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use oxide_vcs::{
    Annotations, BranchOps, Changed, Commit, CommitOptions, Committed, Content, FileStatus,
    LogChange, LogQuery, PartialCommits, Ref, Remote, Repository, Revision, Rewriting, Status,
    StatusKind, System, Tags, When, WorkingChange,
};
use serde_json::Value;

use cli::{Failure, How, Said, json, quoted};

/// The user documentation's page.
pub const DOCS: &str = include_str!("../docs/jj.md");

/// Its name, as the user reads it; `jj` is only the program's.
pub const NAME: &str = "Jujutsu";
/// The folder a repository keeps itself in.
const FOLDER: &str = ".jj";

/// The change before the current one: the first, for a merge.
const BEFORE: &str = "first_parent(@) ~ root()";
/// What the log shows. Going back past a fetch can leave a server's
/// bookmark on a commit that `all()` hasn't.
const EVERY: &str = "all() | ::remote_bookmarks()";
/// A commit's fields, in a template's JSON. Whether a merge is empty isn't
/// asked: jj would do each merge again (seconds, in a long history).
const COMMIT: &str = r#""id"=>commit_id,"parents"=>parents.map(|c| c.commit_id()),"name"=>author.name(),"email"=>author.email(),"time"=>author.timestamp().format("%s %z"),"text"=>description,"now"=>current_working_copy,"change"=>change_id,"fixed"=>immutable,"conflict"=>conflict,"empty"=>if(parents.len()>1,false,empty),"divergent"=>divergent"#;
/// A changed file, in one.
const FILE: &str = r#"json({"path"=>path,"from"=>source.path(),"status"=>status,"conflict"=>target.conflict()})++"\n""#;

/// The current change's files: [`FILE`] for each it changes, and those in
/// conflict, which may have come so from the change before.
const STATUS: &str = r#"self.diff().files().map(|e| json({"path"=>e.path(),"from"=>e.source().path(),"status"=>e.status(),"conflict"=>e.target().conflict()})++"\n").join("")++conflicted_files.map(|f| json({"path"=>f.path(),"conflict"=>true})++"\n").join("")"#;

/// jj, as one of the workbench's version control systems.
pub struct JjVcs;

/// jj, to hand to the workbench.
pub static JJ: JjVcs = JjVcs;

/// The repositories opened, by their folder.
static OPEN: Mutex<BTreeMap<PathBuf, Arc<Jj>>> = Mutex::new(BTreeMap::new());

impl System for JjVcs {
    fn name(&self) -> &'static str {
        NAME
    }

    fn about(&self) -> &'static str {
        "Every edit is in a change, conflicts can wait, and anything can be undone."
    }

    fn folder(&self) -> &'static str {
        FOLDER
    }

    /// Without `jj`, a repository that's also Git's is left to Git.
    fn find(&self, path: &Path) -> Option<Arc<dyn Repository>> {
        let path = path.canonicalize().ok()?;
        let root = path.ancestors().find(|dir| self.is_root(dir))?;
        if root.join(".git").exists() && !cli::installed() {
            return None;
        }
        let mut open = lock(&OPEN);
        let jj = open
            .entry(root.to_path_buf())
            .or_insert_with(|| Arc::new(Jj::new(root)));
        Some(jj.clone())
    }

    fn inside(&self, project: &Path) -> Vec<PathBuf> {
        let mut found = Vec::new();
        look_inside(project, 0, &mut found);
        found
    }

    fn is_root(&self, dir: &Path) -> bool {
        // In a second workspace `repo` is a file that says where it is.
        dir.join(FOLDER).join("repo").exists() && dir.join(FOLDER).join("working_copy").is_dir()
    }

    /// Every operation, a terminal's too, puts its name here; a read that
    /// isn't one doesn't.
    fn is_state(&self, root: &Path, path: &Path) -> bool {
        path.starts_with(root.join(FOLDER).join("repo").join("op_heads"))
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
        if JJ.is_root(&path) {
            found.push(path);
        } else if depth < DEEP {
            look_inside(&path, depth + 1, found);
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// A repository.
pub struct Jj {
    root: PathBuf,
    /// The current change's commit, as the log last had it: its files are
    /// read from the disk, not as jj last saw them.
    working: Mutex<Option<String>>,
    /// Where the names of the latest operations are.
    operations: PathBuf,
    answers: Mutex<Answers>,
}

/// What jj answered since its latest operation: a [`How::Seen`] read says
/// the same until there's another, and each save asks a dozen of them.
#[derive(Default)]
struct Answers {
    /// The operations they're of.
    of: Vec<OsString>,
    said: HashMap<Vec<String>, Said>,
    bytes: usize,
}

/// The most of [`Answers`] kept.
const KEPT: usize = 16 << 20;

/// The names in jj's folder of latest operations: usually one.
fn latest(folder: &Path) -> Option<Vec<OsString>> {
    let entries = std::fs::read_dir(folder).ok()?;
    let mut names: Vec<OsString> = entries.flatten().map(|e| e.file_name()).collect();
    names.sort();
    Some(names).filter(|n| !n.is_empty())
}

/// Where the repository at `root` keeps its latest operations' names: a
/// second workspace's `repo` is a file with the way to the first's.
fn operations(root: &Path) -> PathBuf {
    let folder = root.join(FOLDER);
    let repo = folder.join("repo");
    let repo = match std::fs::read_to_string(&repo) {
        Ok(way) => folder.join(way.trim_end()),
        Err(_) => repo,
    };
    repo.join("op_heads").join("heads")
}

/// An id jj printed; the root's, all zeros, is none.
fn id(value: &Value) -> Option<String> {
    let id = value.as_str()?;
    (id.bytes().any(|b| b != b'0')).then(|| id.to_string())
}

/// A commit, from [`COMMIT`]'s fields.
fn commit_of(value: &Value) -> Commit {
    let text = |name: &str| value[name].as_str().unwrap_or("").to_string();
    let message = text("text").trim_end().to_string();
    let first = message.lines().next().unwrap_or("");
    let (time, offset) = moment(&text("time"));
    let parents = value["parents"].as_array().into_iter().flatten();
    Commit {
        id: text("id"),
        parents: parents.filter_map(id).collect(),
        author: text("name"),
        email: text("email"),
        time,
        offset,
        summary: match first {
            "" => "(no description)".into(),
            first => first.to_string(),
        },
        message,
        change: Some(LogChange {
            id: text("change"),
            current: value["now"] == true,
            fixed: value["fixed"] == true,
            conflict: value["conflict"] == true,
            empty: value["empty"] == true,
            divergent: value["divergent"] == true,
        }),
    }
}

/// `1700000000 +0130`: the seconds, and the offset in seconds.
fn moment(text: &str) -> (i64, i32) {
    let (time, zone) = text.split_once(' ').unwrap_or((text, ""));
    let digits: i32 = zone.trim_start_matches(['+', '-']).parse().unwrap_or(0);
    let offset = (digits / 100 * 60 + digits % 100) * 60;
    let offset = if zone.starts_with('-') {
        -offset
    } else {
        offset
    };
    (time.parse().unwrap_or(0), offset)
}

/// The files of a diff, a moved one as one deleted and one added: that's
/// what choosing one of them can take.
fn changes(root: &Path, files: &[Value]) -> Vec<FileStatus> {
    let mut out = Vec::new();
    for file in files {
        let mut add = |name: &str, kind| {
            if let Some(path) = file[name].as_str() {
                let path = cli::absolute(root, path);
                out.push(FileStatus { path, kind });
            }
        };
        let conflict = file["conflict"] == true;
        match file["status"].as_str() {
            Some("removed") => add("path", StatusKind::Deleted),
            status => {
                if status == Some("renamed") {
                    add("from", StatusKind::Deleted);
                }
                let kind = match status {
                    _ if conflict => StatusKind::Conflicted,
                    Some("added" | "copied" | "renamed") => StatusKind::Added,
                    _ => StatusKind::Modified,
                };
                add("path", kind);
            }
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out.dedup();
    out
}

/// Any of these ids, as a revset.
fn union(ids: &[String]) -> String {
    match ids {
        [] => "none()".into(),
        ids => ids.join("|"),
    }
}

/// A name as a revset: a bookmark, a tag, an id or the start of one, or a
/// server's bookmark as the workbench writes it, `origin/main`.
fn named(name: &str) -> String {
    let plain = quoted(name);
    match name.split_once('/') {
        Some((remote, bookmark)) if !remote.is_empty() && !bookmark.is_empty() => format!(
            "coalesce(present({plain}), present({}@{}))",
            quoted(bookmark),
            quoted(remote)
        ),
        _ => plain,
    }
}

/// `when` as a time jj's revsets take.
fn time(when: &When) -> Result<String, String> {
    let at = match when {
        When::Ago(seconds) => {
            let now = jiff::Timestamp::now().as_second();
            jiff::Timestamp::from_second(now - *seconds as i64).map_err(|e| e.to_string())?
        }
        When::Local(date) => {
            let civil: jiff::civil::DateTime = date
                .parse()
                .map_err(|_| format!("{date} isn't a date and time"))?;
            let zoned = civil.to_zoned(jiff::tz::TimeZone::system());
            zoned.map_err(|e| e.to_string())?.timestamp()
        }
    };
    Ok(quoted(&at.to_string()))
}

/// What a search finds, as a revset; with `ids`, by the start of a
/// commit's or a change's id too.
fn sought(query: &LogQuery, ids: bool) -> Result<String, String> {
    let mut all = Vec::new();
    all.push(match query.branches.is_empty() {
        true => EVERY.to_string(),
        false => {
            let each: Vec<String> = query.branches.iter().map(|b| named(b)).collect();
            format!("::({})", each.join("|"))
        }
    });
    if !query.text.is_empty() {
        let kind = if query.regex { "regex" } else { "substring" };
        let case = if query.match_case { "" } else { "-i" };
        // A line at a time.
        let pattern = match query.regex {
            true => format!("(?m){}", query.text),
            false => query.text.clone(),
        };
        let mut any = vec![format!("description({kind}{case}:{})", quoted(&pattern))];
        let text = query.text.to_lowercase();
        let long = !query.regex && text.len() >= 4;
        if ids && long && text.bytes().all(|b| b.is_ascii_hexdigit()) {
            any.push(format!("commit_id({text})"));
        }
        if ids && long && text.bytes().all(|b| (b'k'..=b'z').contains(&b)) {
            any.push(format!("change_id({text})"));
        }
        all.push(any.join("|"));
    }
    let mut users: Vec<String> = query
        .users
        .iter()
        .map(|u| format!("author(substring-i:{})", quoted(u)))
        .collect();
    if query.me {
        users.push("mine()".into());
    }
    if !users.is_empty() {
        all.push(users.join("|"));
    }
    if let Some(since) = &query.since {
        all.push(format!("author_date(after:{})", time(since)?));
    }
    if let Some(until) = &query.until {
        all.push(format!("author_date(before:{})", time(until)?));
    }
    if !query.paths.is_empty() {
        let each: Vec<String> = query.paths.iter().map(|p| cli::under(p)).collect();
        all.push(format!("files({})", each.join("|")));
    }
    let all: Vec<String> = all.iter().map(|part| format!("({part})")).collect();
    Ok(all.join(" & "))
}

/// Said to what jj can't do.
fn cant(what: &str) -> String {
    format!("{NAME} can't {what}")
}

impl Jj {
    fn new(root: &Path) -> Jj {
        Jj {
            root: root.to_path_buf(),
            working: Mutex::default(),
            operations: operations(root),
            answers: Mutex::default(),
        }
    }

    fn run(&self, how: How, args: &[&str]) -> Result<Said, Failure> {
        // The settings can change with no operation.
        if how == How::Seen && args[0] != "config" {
            return self.seen(args);
        }
        let said = cli::run(&self.root, how, args);
        // A `git commit` in a repository that's Git's too (or a checkout)
        // leaves jj unable to read the files until it has taken that in,
        // which only a command that's logged does: once.
        if how == How::Fresh && said.as_ref().is_err_and(Failure::stale) {
            cli::run(&self.root, How::Write, &["status"])?;
            return cli::run(&self.root, how, args);
        }
        said
    }

    fn seen(&self, args: &[&str]) -> Result<Said, Failure> {
        let ask = || cli::run(&self.root, How::Seen, args);
        let Some(now) = latest(&self.operations) else {
            return ask();
        };
        let key: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        {
            let mut answers = lock(&self.answers);
            if answers.of != now {
                *answers = Answers {
                    of: now.clone(),
                    ..Default::default()
                };
            }
            if let Some(said) = answers.said.get(&key) {
                return Ok(said.clone());
            }
        }
        let said = ask()?;
        let mut answers = lock(&self.answers);
        let size = said.out.len();
        let same = answers.of == now && latest(&self.operations) == Some(now);
        if same && size <= KEPT / 4 {
            if answers.bytes + size > KEPT {
                answers.said.clear();
                answers.bytes = 0;
            }
            answers.bytes += size;
            answers.said.insert(key, said.clone());
        }
        Ok(said)
    }

    fn rel(&self, path: &Path) -> Result<String, String> {
        cli::relative(&self.root, path)
            .ok_or_else(|| format!("{} isn't in the repository", path.display()))
    }

    /// The commits a revset has, newest first.
    fn ids(&self, revset: &str) -> Result<Vec<String>, String> {
        let template = r#"commit_id++"\n""#;
        let said = self.run(
            How::Seen,
            &["log", "--no-graph", "-r", revset, "-T", template],
        )?;
        let text = String::from_utf8_lossy(&said.out);
        Ok(text.lines().map(str::to_string).collect())
    }

    fn commits(&self, revset: &str, limit: usize) -> Result<Vec<Commit>, String> {
        let revset = format!("({revset}) ~ root()");
        let template = format!(r#"json({{{COMMIT}}})++"\n""#);
        let limit = limit.min(i32::MAX as usize).to_string();
        let args = [
            "log",
            "--no-graph",
            "-n",
            &limit,
            "-r",
            &revset,
            "-T",
            &template,
        ];
        let found = json(&self.run(How::Seen, &args)?)?;
        if let Some(now) = found.iter().find(|c| c["now"] == true) {
            *lock(&self.working) = id(&now["id"]);
        }
        Ok(found.iter().map(commit_of).collect())
    }

    /// `at` as a revset, and how to read it: the current change as it is
    /// on disk.
    fn at(&self, at: &Revision) -> (String, How) {
        match at {
            Revision::Current => ("first_parent(@)".into(), How::Seen),
            Revision::Id(name) if lock(&self.working).as_ref() == Some(name) => {
                ("@".into(), How::Fresh)
            }
            Revision::Id(name) => (named(name), How::Seen),
        }
    }

    /// The commits before `rev` that changed a file or folder, newest first.
    /// A file is followed to where it was moved from, if that's what the
    /// oldest found did.
    fn history(
        &self,
        rel: &str,
        rev: &str,
        folder: bool,
    ) -> Result<Vec<(Commit, PathBuf)>, String> {
        let mut out: Vec<(Commit, PathBuf)> = Vec::new();
        let mut rel = rel.to_string();
        let mut from = format!("::({rev})");
        loop {
            let set = cli::under(&rel);
            let found = self.commits(&format!("({from}) & files({set})"), usize::MAX)?;
            let here = cli::absolute(&self.root, &rel);
            let oldest = found.last().map(|c| c.id.clone());
            out.extend(found.into_iter().map(|c| (c, here.clone())));
            let Some(oldest) = oldest.filter(|_| !folder) else {
                return Ok(out);
            };
            let files = json(&self.run(How::Seen, &["diff", "-r", &oldest, "-T", FILE])?)?;
            let moved = files
                .iter()
                .find(|f| f["status"] == "renamed" && f["path"] == rel.as_str());
            let Some(was) = moved.and_then(|f| f["from"].as_str()) else {
                return Ok(out);
            };
            rel = was.to_string();
            from = format!("::{oldest} ~ {oldest}");
        }
    }

    /// The files that differ between two revsets.
    fn between(
        &self,
        how: How,
        from: &str,
        to: &str,
        scope: Option<&str>,
    ) -> Result<Vec<FileStatus>, String> {
        let mut args = vec!["diff", "--from", from, "--to", to, "-T", FILE];
        args.extend(scope.iter().flat_map(|s| ["--", s]));
        Ok(changes(&self.root, &json(&self.run(how, &args)?)?))
    }
}

impl Repository for Jj {
    fn system(&self) -> &'static str {
        NAME
    }

    fn root(&self) -> &Path {
        &self.root
    }

    /// jj looks at the disk itself: `changed` isn't needed. Two reads:
    /// the second only of the change before, which doesn't move as files
    /// are saved.
    fn status(&self, _changed: &Changed) -> Result<Status, String> {
        let files = self.run(How::Fresh, &["log", "--no-graph", "-r", "@", "-T", STATUS])?;
        Ok(Status {
            current: self.before()?,
            files: changes(&self.root, &json(&files)?),
        })
    }

    fn content(&self, path: &Path, at: &Revision, limit: u64) -> Result<Content, String> {
        let Ok(rel) = self.rel(path) else {
            return Ok(Content::Missing);
        };
        let (rev, how) = self.at(at);
        let said = self.run(how, &["file", "show", "-r", &rev, "--", &cli::file(&rel)]);
        let bytes = match said {
            Ok(said) => said.out,
            Err(f) if f.no_file() => return Ok(Content::Missing),
            Err(f) => return Err(f.into()),
        };
        if bytes.len() as u64 > limit {
            return Ok(Content::TooLarge(bytes.len() as u64));
        }
        Ok(match oxide_text::decode(&bytes) {
            Ok((text, _)) => Content::Text(text),
            Err(_) => Content::Binary,
        })
    }

    /// A change of their own before the current one ([`change`]).
    fn commit(
        &self,
        files: &[PathBuf],
        message: &str,
        options: &CommitOptions,
    ) -> Result<Committed, String> {
        self.split(files, &[], message, options)
    }

    /// An added file has nothing to be put back to: it's in the change as
    /// long as it's on disk.
    fn revert(&self, files: &[FileStatus]) -> Result<(), String> {
        let back = files.iter().filter(|f| {
            !matches!(
                f.kind,
                StatusKind::Added | StatusKind::Untracked | StatusKind::Ignored
            )
        });
        let back: Vec<String> = back
            .map(|f| Ok(cli::file(&self.rel(&f.path)?)))
            .collect::<Result<_, String>>()?;
        if back.is_empty() {
            return Ok(());
        }
        let mut args = vec!["restore", "--"];
        args.extend(back.iter().map(String::as_str));
        self.run(How::Write, &args)?;
        Ok(())
    }

    fn log(&self, limit: usize) -> Result<Vec<Commit>, String> {
        self.commits(EVERY, limit)
    }

    fn search(&self, query: &LogQuery, limit: usize) -> Result<Vec<Commit>, String> {
        // The start of several ids is an error: then only by the text.
        self.commits(&sought(query, true)?, limit)
            .or_else(|_| self.commits(&sought(query, false)?, limit))
    }

    fn refs(&self) -> Result<Vec<Ref>, String> {
        self.all_refs()
    }

    fn commit_files(&self, id: &str) -> Result<Vec<FileStatus>, String> {
        let (rev, how) = self.at(&Revision::Id(id.to_string()));
        self.between(how, &format!("first_parent({rev})"), &rev, None)
    }

    fn files_between(&self, old: &str, new: &str) -> Result<Vec<FileStatus>, String> {
        let (old, a) = self.at(&Revision::Id(old.to_string()));
        let (new, b) = self.at(&Revision::Id(new.to_string()));
        let how = if a == How::Fresh { a } else { b };
        self.between(how, &old, &new, None)
    }

    fn file_history(&self, path: &Path) -> Result<Vec<(Commit, PathBuf)>, String> {
        if path == self.root {
            let all = self.commits("::first_parent(@)", usize::MAX)?;
            return Ok(all.into_iter().map(|c| (c, path.to_path_buf())).collect());
        }
        self.history(&self.rel(path)?, "first_parent(@)", path.is_dir())
    }

    fn log_of(
        &self,
        to: &Revision,
        without: Option<&Revision>,
        limit: usize,
    ) -> Result<Vec<Commit>, String> {
        let to = self.at(to).0;
        let set = match without {
            Some(without) => format!("({})..({to})", self.at(without).0),
            None => format!("::({to})"),
        };
        self.commits(&set, limit)
    }

    fn resolve(&self, name: &str) -> Result<String, String> {
        let found = self.ids(&named(name))?.into_iter().next();
        found.ok_or_else(|| format!("{NAME} has no revision called {name}"))
    }

    fn changed_since(
        &self,
        at: &Revision,
        scope: Option<&Path>,
    ) -> Result<Vec<FileStatus>, String> {
        let scope = scope.filter(|s| *s != self.root);
        let scope = scope.map(|s| Ok::<_, String>(cli::under(&self.rel(s)?)));
        let from = self.at(at).0;
        self.between(How::Fresh, &from, "@", scope.transpose()?.as_deref())
    }

    fn user_email(&self) -> Option<String> {
        self.setting("user.email")
    }

    fn branches(&self) -> Option<&dyn BranchOps> {
        Some(self)
    }

    fn remote(&self) -> Option<&dyn Remote> {
        Some(self)
    }

    fn annotations(&self) -> Option<&dyn Annotations> {
        Some(self)
    }

    fn partial(&self) -> Option<&dyn PartialCommits> {
        Some(self)
    }

    fn working_change(&self) -> Option<&dyn WorkingChange> {
        Some(self)
    }

    fn merging(&self) -> Option<&dyn oxide_vcs::merge::Merging> {
        Some(self)
    }

    fn rewriting(&self) -> Option<&dyn Rewriting> {
        Some(self)
    }

    fn patches(&self) -> Option<&dyn oxide_vcs::Patches> {
        Some(self)
    }

    fn remotes(&self) -> Option<&dyn oxide_vcs::Remotes> {
        Some(self)
    }

    fn hosting(&self) -> Option<&dyn oxide_vcs::Hosting> {
        Some(self)
    }

    fn operations(&self) -> Option<&dyn oxide_vcs::Operations> {
        Some(self)
    }

    fn tags(&self) -> Option<&dyn Tags> {
        Some(self)
    }
}

impl Jj {
    /// One of the user's jj settings.
    fn setting(&self, name: &str) -> Option<String> {
        let said = self.run(How::Seen, &["config", "get", name]).ok()?;
        let value = String::from_utf8_lossy(&said.out).trim().to_string();
        Some(value).filter(|v| !v.is_empty())
    }
}

#[cfg(test)]
mod tests;
