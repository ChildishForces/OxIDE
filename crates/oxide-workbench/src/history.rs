//! Local History (D-219), IntelliJ's: every file's text as it was saved
//! (or first opened) in the last days, kept per project apart from version
//! control, to compare with and go back to.
//!
//! Stored in the project's state folder: `history/log.jsonl` (a line per
//! revision: file, time, the text's hash, a label, its kind) and
//! `history/blobs/` (each distinct text once, by its hash). Revisions
//! older than the retention (`local_history.days`, [`KEEP_DAYS`] by
//! default) go when it opens, and the oldest go too while the texts take
//! more than [`MAX_STORE`]. Without a state folder (snapshots, tests) it
//! keeps them in memory.
//!
//! Besides a file's texts (D-815): its deletion (a [`Kind::Deleted`]
//! revision after its last text, so a folder's history can bring it
//! back), and labels put on the whole project ([`Kind::Label`], Put
//! Label). Revisions made at once with the same label are one *change*
//! ([`History::changes`]): a save of several files, a deletion of a
//! folder; a folder's, the project's or several files' history is a list
//! of them.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};

/// How long revisions are kept by default (IntelliJ: five working days).
pub const KEEP_DAYS: u64 = 5;
/// The setting for it (Advanced Settings ▸ IDE, D-816).
pub const DAYS_KEY: &str = "local_history.days";
/// Texts bigger than this aren't kept (generated files, data).
pub const MAX_TEXT: usize = 4 << 20;
/// A deletion keeps the texts of at most this many files, and this many
/// bytes, of what it deletes (D-816): a folder of data isn't copied.
pub const MAX_DELETED_FILES: usize = 2_000;
pub const MAX_DELETED_BYTES: usize = 64 << 20;
/// The texts kept take at most this much; past it the oldest revisions
/// go when the history opens (D-816).
pub const MAX_STORE: u64 = 512 << 20;

/// What a revision records.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Kind {
    /// The file's text (by `hash`).
    #[default]
    Content,
    /// The file was deleted (or moved away).
    Deleted,
    /// A label put on the project (`path` is the project's folder).
    Label,
}

/// One revision of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Revision {
    pub path: PathBuf,
    /// Seconds since the epoch.
    pub time: u64,
    pub hash: u64,
    /// Why it was kept: `Saved`, `Opened`, `Deleting`; a label's name.
    pub label: String,
    pub kind: Kind,
}

/// A file's part in a [`Change`]: what it was before and after.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    /// Its text before the change (`None`: it didn't exist).
    pub before: Option<Revision>,
    /// Its text after (`None`: deleted).
    pub after: Option<Revision>,
}

impl Entry {
    /// `A`dded, `D`eleted or `M`odified.
    pub fn status(&self) -> char {
        match (&self.before, &self.after) {
            (None, _) => 'A',
            (_, None) => 'D',
            _ => 'M',
        }
    }
}

/// Revisions made at once with one label: a row of a folder's history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub time: u64,
    pub label: String,
    /// A label put on the project, not a change to files.
    pub is_label: bool,
    /// Where it starts in the log (what's before it is older).
    pub at: usize,
    pub entries: Vec<Entry>,
}

/// What reverting to a point needs done to one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Restore {
    /// Write this text (the file changed, or was deleted, since).
    Write(PathBuf, String),
    /// It didn't exist then: delete it (to the Trash).
    Delete(PathBuf),
}

#[derive(Default)]
pub struct History {
    dir: Option<PathBuf>,
    revisions: Vec<Revision>,
    /// Texts kept in memory (without a folder).
    blobs: HashMap<u64, String>,
    /// The time revisions are made at while one operation records many
    /// (one change), how deep pins nest (D-847), and a clock for tests.
    pinned: Option<u64>,
    pins: u32,
    pub(crate) clock: Option<u64>,
    /// Each file's last revision (not a label's), by its place in
    /// `revisions`: `latest` without a scan (D-848).
    last: HashMap<PathBuf, usize>,
}

/// Where a history keeps its texts, for workers that read files for it
/// off the UI thread (D-844, D-848): they write the texts' blobs, and the
/// history records [`ReadText`]s.
#[derive(Clone, Debug, Default)]
pub struct Blobs(Option<PathBuf>);

/// A file's text read for the history: its hash, its blob written (the
/// text itself kept only for a history without a folder).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadText {
    pub path: PathBuf,
    pub hash: u64,
    pub len: usize,
    text: Option<String>,
}

impl Blobs {
    /// Keep `text` (as `path`'s): its blob written if it isn't yet.
    pub fn keep(&self, path: &Path, text: &str) -> ReadText {
        let hash = oxide_text::hash_text(text);
        self.keep_hashed(path, text, hash)
    }

    fn keep_hashed(&self, path: &Path, text: &str, hash: u64) -> ReadText {
        let len = text.len();
        let text = match &self.0 {
            Some(dir) => {
                let blob = dir.join("blobs").join(format!("{hash:016x}"));
                if !blob.exists() {
                    let _ = std::fs::write(&blob, text);
                }
                None
            }
            None => Some(text.to_string()),
        };
        ReadText {
            path: path.to_path_buf(),
            hash,
            len,
            text,
        }
    }

    /// Read `path` and keep its text, unless it's bigger than
    /// [`MAX_TEXT`], isn't text, or its hash is `unchanged` (nothing
    /// written then).
    pub fn read(&self, path: &Path, unchanged: Option<u64>) -> Option<ReadText> {
        let meta = std::fs::metadata(path).ok()?;
        if !meta.is_file() || meta.len() as usize > MAX_TEXT {
            return None;
        }
        let (text, _) = oxide_text::read_text(path).ok()?;
        let hash = oxide_text::hash_text(&text);
        if unchanged == Some(hash) {
            return None;
        }
        Some(self.keep_hashed(path, &text, hash))
    }
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// `path` is `scope` or under it.
fn within(path: &Path, scope: &[PathBuf]) -> bool {
    scope.iter().any(|s| path.starts_with(s))
}

impl History {
    /// The history in `dir` (made if needed), revisions older than five
    /// days dropped; `None`: in memory only.
    #[cfg(test)]
    pub fn open(dir: Option<PathBuf>) -> Self {
        Self::open_keeping(dir, KEEP_DAYS)
    }

    /// [`open`](Self::open), keeping `days` of revisions (the
    /// `local_history.days` setting; 0 keeps none, as IntelliJ's).
    pub fn open_keeping(dir: Option<PathBuf>, days: u64) -> Self {
        let Some(dir) = dir else {
            return Self::default();
        };
        let _ = std::fs::create_dir_all(dir.join("blobs"));
        let log = std::fs::read_to_string(dir.join("log.jsonl")).unwrap_or_default();
        // 0 days: none kept (Local History off, as IntelliJ's).
        let cutoff = if days == 0 {
            u64::MAX
        } else {
            now().saturating_sub(days * 86_400)
        };
        let all: Vec<Revision> = log.lines().filter_map(parse_line).collect();
        // The texts' size, past the limit: the oldest revisions go.
        let sizes: HashMap<String, u64> = std::fs::read_dir(dir.join("blobs"))
            .map(|d| {
                d.flatten()
                    .filter_map(|e| {
                        Some((
                            e.file_name().to_string_lossy().into_owned(),
                            e.metadata().ok()?.len(),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let kept = retain(&all, cutoff, &sizes, MAX_STORE);
        let mut h = Self {
            dir: Some(dir),
            ..Default::default()
        };
        h.extend(kept);
        if h.revisions.len() != all.len() {
            h.rewrite();
        }
        h
    }

    fn now(&self) -> u64 {
        self.pinned.or(self.clock).unwrap_or_else(now)
    }

    /// Make the revisions recorded until [`unpin`](Self::unpin) one change
    /// (one time), however long recording them takes. Pins nest (D-847):
    /// an operation inside another (a revert's deletion) stays in the
    /// outer one's change.
    pub fn pin(&mut self) {
        if self.pins == 0 {
            self.pinned = Some(self.clock.unwrap_or_else(now));
        }
        self.pins += 1;
    }

    pub fn unpin(&mut self) {
        self.pins = self.pins.saturating_sub(1);
        if self.pins == 0 {
            self.pinned = None;
        }
    }

    /// Where its texts are kept, for workers (D-844).
    pub fn blobs(&self) -> Blobs {
        Blobs(self.dir.clone())
    }

    /// The last revision kept of `path` (any kind but labels).
    pub fn latest(&self, path: &Path) -> Option<&Revision> {
        self.last.get(path).map(|&i| &self.revisions[i])
    }

    /// Every file with a revision, and its last one (D-848).
    pub fn files(&self) -> impl Iterator<Item = (&Path, &Revision)> {
        self.last
            .iter()
            .map(|(p, &i)| (p.as_path(), &self.revisions[i]))
    }

    /// Keep `text` as `path`'s latest revision, unless it's the same as the
    /// last one kept.
    pub fn record(&mut self, path: &Path, text: &str, label: &str) {
        if text.len() > MAX_TEXT {
            return;
        }
        let read = self.blobs().keep(path, text);
        self.record_read(read, label);
    }

    /// Keep a text read (off the UI thread, its blob written) as its
    /// file's latest revision, unless it's the same as the last one kept.
    pub fn record_read(&mut self, read: ReadText, label: &str) {
        self.record_reads(vec![read], label);
    }

    /// [`record_read`](Self::record_read) for many, the log written once
    /// (D-848).
    pub fn record_reads(&mut self, reads: Vec<ReadText>, label: &str) {
        let time = self.now();
        let mut rs: Vec<Revision> = Vec::new();
        // The batch's own last hash of each file.
        let mut batch: HashMap<PathBuf, u64> = HashMap::new();
        for ReadText {
            path, hash, text, ..
        } in reads
        {
            let same = match batch.get(&path) {
                Some(&h) => h == hash,
                None => self
                    .latest(&path)
                    .is_some_and(|r| r.kind == Kind::Content && r.hash == hash),
            };
            if same {
                continue;
            }
            batch.insert(path.clone(), hash);
            if let Some(text) = text {
                self.blobs.insert(hash, text);
            }
            rs.push(Revision {
                path,
                time,
                hash,
                label: label.to_string(),
                kind: Kind::Content,
            });
        }
        self.append(rs);
    }

    /// `path` was deleted (D-815): kept as a revision after its last text,
    /// if it has any and isn't already deleted.
    pub fn deleted(&mut self, path: &Path, label: &str) {
        if self.latest(path).is_none_or(|r| r.kind == Kind::Deleted) {
            return;
        }
        let r = Revision {
            path: path.to_path_buf(),
            time: self.now(),
            hash: 0,
            label: label.to_string(),
            kind: Kind::Deleted,
        };
        self.append(vec![r]);
    }

    /// The files with a revision at or under `path` that aren't deleted.
    pub fn live_under(&self, path: &Path) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = self
            .files()
            .filter(|(p, r)| r.kind == Kind::Content && p.starts_with(path))
            .map(|(p, _)| p.to_path_buf())
            .collect();
        out.sort();
        out
    }

    /// Put a label on the project at `root` (Put Label, D-817).
    pub fn put_label(&mut self, root: &Path, name: &str) {
        let r = Revision {
            path: root.to_path_buf(),
            time: self.now(),
            hash: 0,
            label: name.to_string(),
            kind: Kind::Label,
        };
        self.append(vec![r]);
    }

    fn append(&mut self, rs: Vec<Revision>) {
        if let Some(dir) = &self.dir
            && !rs.is_empty()
            && let Ok(f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(dir.join("log.jsonl"))
        {
            // One write for the lot (D-848).
            let mut f = std::io::BufWriter::new(f);
            for r in &rs {
                let _ = writeln!(f, "{}", line(r));
            }
            let _ = f.flush();
        }
        self.extend(rs);
    }

    /// `rs` added in memory, the index of each file's last revision kept.
    fn extend(&mut self, rs: Vec<Revision>) {
        for r in rs {
            if r.kind != Kind::Label {
                self.last.insert(r.path.clone(), self.revisions.len());
            }
            self.revisions.push(r);
        }
    }

    /// Files moved, (from, to) (D-251): the revisions of each file at or
    /// under `from` are kept for its new path too (in the log as well), so
    /// its history follows it. The old path's stay, and end with its
    /// deletion ("Moved", D-815).
    pub fn moved(&mut self, from: &Path, to: &Path) {
        let copies: Vec<Revision> = self
            .revisions
            .iter()
            .filter(|r| r.kind != Kind::Label)
            .filter_map(|r| {
                let rest = r.path.strip_prefix(from).ok()?;
                let path = if rest.as_os_str().is_empty() {
                    to.to_path_buf()
                } else {
                    to.join(rest)
                };
                Some(Revision { path, ..r.clone() })
            })
            .collect();
        let gone = self.live_under(from);
        self.append(copies);
        let time = self.now();
        let marks: Vec<Revision> = gone
            .into_iter()
            .map(|path| Revision {
                path,
                time,
                hash: 0,
                label: "Moved".into(),
                kind: Kind::Deleted,
            })
            .collect();
        self.append(marks);
    }

    /// `path`'s texts, newest first.
    pub fn revisions(&self, path: &Path) -> Vec<Revision> {
        self.revisions
            .iter()
            .rev()
            .filter(|r| r.path == path && r.kind == Kind::Content)
            .cloned()
            .collect()
    }

    /// The labels on the project at `root` (or a folder above it), newest
    /// first.
    pub fn labels(&self, path: &Path) -> Vec<Revision> {
        self.revisions
            .iter()
            .rev()
            .filter(|r| r.kind == Kind::Label && path.starts_with(&r.path))
            .cloned()
            .collect()
    }

    /// `path`'s text as it was at `time` (its last text then; `None` if it
    /// had none or was deleted).
    pub fn at_time(&self, path: &Path, time: u64) -> Option<Revision> {
        self.revisions
            .iter()
            .rev()
            .filter(|r| r.time <= time)
            .find(|r| r.path == path && r.kind != Kind::Label)
            .filter(|r| r.kind == Kind::Content)
            .cloned()
    }

    /// The changes to files at or under any of `scope` (a folder, the
    /// project, several files), newest first, and the labels put on them.
    /// A file's first text, with nothing kept before it, isn't a change
    /// (it's where its history starts) and isn't listed.
    pub fn changes(&self, scope: &[PathBuf]) -> Vec<Change> {
        let mut out: Vec<Change> = Vec::new();
        // Each file's last revision so far.
        let mut last: HashMap<&Path, &Revision> = HashMap::new();
        for (i, r) in self.revisions.iter().enumerate() {
            if r.kind == Kind::Label {
                if scope.iter().any(|s| s.starts_with(&r.path)) {
                    out.push(Change {
                        time: r.time,
                        label: r.label.clone(),
                        is_label: true,
                        at: i,
                        entries: Vec::new(),
                    });
                }
                continue;
            }
            if !within(&r.path, scope) {
                continue;
            }
            let prev = last.insert(&r.path, r);
            let entry = match (prev, r.kind) {
                // Its first text: where its history starts.
                (None, _) => None,
                (Some(p), Kind::Content) => Some(Entry {
                    path: r.path.clone(),
                    before: (p.kind == Kind::Content).then(|| p.clone()),
                    after: Some(r.clone()),
                }),
                (Some(p), Kind::Deleted) if p.kind == Kind::Content => Some(Entry {
                    path: r.path.clone(),
                    before: Some(p.clone()),
                    after: None,
                }),
                _ => None,
            };
            let Some(entry) = entry else { continue };
            match out.last_mut() {
                Some(c) if !c.is_label && c.time == r.time && c.label == r.label => {
                    c.entries.retain(|e| e.path != entry.path);
                    c.entries.push(entry);
                }
                _ => out.push(Change {
                    time: r.time,
                    label: r.label.clone(),
                    is_label: false,
                    at: i,
                    entries: vec![entry],
                }),
            }
        }
        for c in &mut out {
            c.entries.sort_by(|a, b| a.path.cmp(&b.path));
        }
        out.reverse();
        out
    }

    /// What going back to before `change` takes, for the files in `scope`
    /// (IntelliJ's Revert Selected and Later Changes): each file the
    /// change, or a later one, touched gets its text from before it, or is
    /// deleted if it didn't exist then. `only`: just these files (Revert
    /// Selection). A label goes back to the files as they were when it was
    /// put.
    pub fn revert_plan(
        &self,
        change: &Change,
        scope: &[PathBuf],
        only: Option<&[PathBuf]>,
    ) -> Vec<Restore> {
        // The files touched since (from the change on; after a label).
        let from = if change.is_label {
            change.at + 1
        } else {
            change.at
        };
        let mut touched: Vec<&Path> = Vec::new();
        for r in &self.revisions[from.min(self.revisions.len())..] {
            if r.kind != Kind::Label
                && within(&r.path, scope)
                && only.is_none_or(|o| o.contains(&r.path))
                && !touched.contains(&r.path.as_path())
            {
                touched.push(&r.path);
            }
        }
        let mut out = Vec::new();
        for path in touched {
            let then = self.revisions[..from.min(self.revisions.len())]
                .iter()
                .rev()
                .find(|r| r.path == path && r.kind != Kind::Label);
            match then {
                Some(r) if r.kind == Kind::Content => {
                    if let Some(text) = self.text(r) {
                        out.push(Restore::Write(path.to_path_buf(), text));
                    }
                }
                Some(_) => out.push(Restore::Delete(path.to_path_buf())),
                // Nothing kept before: it's left as it is.
                None => {}
            }
        }
        out
    }

    /// A revision's text.
    pub fn text(&self, r: &Revision) -> Option<String> {
        if r.kind != Kind::Content {
            return None;
        }
        match &self.dir {
            Some(dir) => {
                std::fs::read_to_string(dir.join("blobs").join(format!("{:016x}", r.hash))).ok()
            }
            None => self.blobs.get(&r.hash).cloned(),
        }
    }

    /// Write the log again (after dropping old revisions) and delete texts
    /// no revision uses.
    fn rewrite(&self) {
        let Some(dir) = &self.dir else { return };
        let body: String = self.revisions.iter().map(|r| line(r) + "\n").collect();
        let _ = std::fs::write(dir.join("log.jsonl"), body);
        let used: std::collections::HashSet<String> = self
            .revisions
            .iter()
            .filter(|r| r.kind == Kind::Content)
            .map(|r| format!("{:016x}", r.hash))
            .collect();
        if let Ok(entries) = std::fs::read_dir(dir.join("blobs")) {
            for e in entries.flatten() {
                if !used.contains(&e.file_name().to_string_lossy().into_owned()) {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
    }
}

/// The revisions kept of `all` when the history opens (D-816, D-843):
/// those since `cutoff`, without the oldest while their texts take more
/// than `cap`, and, for each deletion kept, the file's last text before
/// it, however old: it may be the deleted file's only copy (a file deleted
/// unchanged adds only its deletion), and without it the deletion isn't
/// listed and the file can't come back.
fn retain(all: &[Revision], cutoff: u64, sizes: &HashMap<String, u64>, cap: u64) -> Vec<Revision> {
    let recent: Vec<usize> = (0..all.len()).filter(|&i| all[i].time >= cutoff).collect();
    let trimmed = trim_to(recent.iter().map(|&i| all[i].clone()).collect(), sizes, cap);
    let mut keep = vec![false; all.len()];
    for &i in &recent[recent.len() - trimmed.len()..] {
        keep[i] = true;
    }
    // Each kept deletion's text before it.
    let mut before: HashMap<&Path, usize> = HashMap::new();
    let mut extra = Vec::new();
    for (i, r) in all.iter().enumerate() {
        match r.kind {
            Kind::Label => {}
            Kind::Content => {
                before.insert(&r.path, i);
            }
            Kind::Deleted => {
                if keep[i]
                    && let Some(&j) = before.get(r.path.as_path())
                {
                    extra.push(j);
                }
                before.remove(r.path.as_path());
            }
        }
    }
    for j in extra {
        keep[j] = true;
    }
    all.iter()
        .zip(keep)
        .filter(|(_, k)| *k)
        .map(|(r, _)| r.clone())
        .collect()
}

/// `revisions` without the oldest while the texts they use take more than
/// `cap` bytes (`sizes`: each text's, by its file name).
fn trim_to(revisions: Vec<Revision>, sizes: &HashMap<String, u64>, cap: u64) -> Vec<Revision> {
    let name = |r: &Revision| format!("{:016x}", r.hash);
    let mut users: HashMap<String, usize> = HashMap::new();
    for r in revisions.iter().filter(|r| r.kind == Kind::Content) {
        *users.entry(name(r)).or_default() += 1;
    }
    let mut total: u64 = users.keys().filter_map(|n| sizes.get(n)).sum();
    if total <= cap {
        return revisions;
    }
    let mut drop = 0;
    for r in &revisions {
        if total <= cap {
            break;
        }
        drop += 1;
        if r.kind == Kind::Content {
            let n = name(r);
            if let Some(u) = users.get_mut(&n) {
                *u -= 1;
                if *u == 0 {
                    total -= sizes.get(&n).copied().unwrap_or(0);
                }
            }
        }
    }
    revisions.into_iter().skip(drop).collect()
}

fn parse_line(l: &str) -> Option<Revision> {
    let v: serde_json::Value = serde_json::from_str(l).ok()?;
    let kind = match v["kind"].as_str() {
        Some("deleted") => Kind::Deleted,
        Some("label") => Kind::Label,
        _ => Kind::Content,
    };
    Some(Revision {
        path: PathBuf::from(v["path"].as_str()?),
        time: v["time"].as_u64()?,
        hash: u64::from_str_radix(v["hash"].as_str()?, 16).ok()?,
        label: v["label"].as_str().unwrap_or("").to_string(),
        kind,
    })
}

fn line(r: &Revision) -> String {
    let mut v = serde_json::json!({
        "path": r.path.to_string_lossy(),
        "time": r.time,
        "hash": format!("{:016x}", r.hash),
        "label": r.label,
    });
    match r.kind {
        Kind::Content => {}
        Kind::Deleted => v["kind"] = "deleted".into(),
        Kind::Label => v["kind"] = "label".into(),
    }
    v.to_string()
}

#[cfg(test)]
mod tests {
    /// A moved file's revisions follow it (D-251); the old path's stay.
    #[test]
    fn revisions_follow_a_move() {
        let mut h = History::open(None);
        h.record(Path::new("/p/src/a.rs"), "one", "Saved");
        h.record(Path::new("/p/src/a.rs"), "two", "Saved");
        h.record(Path::new("/p/b.rs"), "b", "Saved");
        h.moved(Path::new("/p/src"), Path::new("/p/lib"));
        let moved = h.revisions(Path::new("/p/lib/a.rs"));
        assert_eq!(moved.len(), 2);
        assert_eq!(h.text(&moved[0]).as_deref(), Some("two"));
        assert_eq!(h.revisions(Path::new("/p/src/a.rs")).len(), 2);
        assert!(h.revisions(Path::new("/p/lib/b.rs")).is_empty());
        // The old path is deleted ("Moved"), the new one isn't.
        assert_eq!(
            h.latest(Path::new("/p/src/a.rs")).map(|r| r.kind),
            Some(Kind::Deleted)
        );
        assert_eq!(
            h.live_under(Path::new("/p/lib")),
            [PathBuf::from("/p/lib/a.rs")]
        );
    }

    use super::*;

    #[test]
    fn revisions_are_kept_once_each_and_old_ones_go() {
        // Not `oxide-history-<pid>`: the Git Show History test uses it.
        let dir = std::env::temp_dir().join(format!("oxide-history-store-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let f = Path::new("/p/a.rs");
        {
            let mut h = History::open(Some(dir.clone()));
            h.record(f, "one", "Opened");
            h.record(f, "one", "Saved");
            h.record(f, "two", "Saved");
            h.record(Path::new("/p/b.rs"), "one", "Opened");
            let revs = h.revisions(f);
            assert_eq!(revs.len(), 2, "the same text isn't kept twice");
            assert_eq!(h.text(&revs[0]).as_deref(), Some("two"), "newest first");
            assert_eq!(h.text(&revs[1]).as_deref(), Some("one"));
        }
        // Reopened: still there. An old one (made by hand) goes.
        let log = dir.join("log.jsonl");
        let mut text = std::fs::read_to_string(&log).unwrap();
        text.push_str(&line(&Revision {
            path: f.to_path_buf(),
            time: 1_000,
            hash: 7,
            label: "Saved".into(),
            kind: Kind::Content,
        }));
        text.push('\n');
        std::fs::write(&log, text).unwrap();
        std::fs::write(dir.join("blobs").join(format!("{:016x}", 7)), "ancient").unwrap();
        let h = History::open(Some(dir.clone()));
        assert_eq!(h.revisions(f).len(), 2);
        assert!(
            !dir.join("blobs").join(format!("{:016x}", 7)).exists(),
            "its text deleted"
        );
        // Kept none (0 days): everything goes, texts too.
        let h = History::open_keeping(Some(dir.clone()), 0);
        assert!(h.revisions(f).is_empty());
        assert_eq!(std::fs::read_dir(dir.join("blobs")).unwrap().count(), 0);
        // In memory, without a folder.
        let mut m = History::open(None);
        m.record(f, "x", "Opened");
        assert_eq!(m.text(&m.revisions(f)[0]).as_deref(), Some("x"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Deletions and labels are kept in the log and read back (D-815).
    #[test]
    fn deletions_and_labels_survive_reopening() {
        let dir = std::env::temp_dir().join(format!("oxide-history-del-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = Path::new("/p");
        let f = Path::new("/p/a.rs");
        {
            let mut h = History::open(Some(dir.clone()));
            h.record(f, "one", "Opened");
            h.put_label(root, "before");
            h.deleted(f, "Deleting");
            h.deleted(f, "Deleting");
        }
        let h = History::open(Some(dir.clone()));
        assert_eq!(h.latest(f).map(|r| r.kind), Some(Kind::Deleted));
        assert_eq!(h.labels(f).len(), 1);
        assert_eq!(h.labels(f)[0].label, "before");
        let changes = h.changes(&[root.to_path_buf()]);
        // Newest first: the deletion, then the label.
        assert_eq!(changes.len(), 2, "{changes:?}");
        assert_eq!(changes[0].entries[0].status(), 'D');
        assert!(changes[1].is_label);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A folder's history: changes grouped, the first text of each file
    /// not listed, deleted files restored by reverting (D-815).
    #[test]
    fn a_folders_changes_and_reverting_them() {
        let mut h = History::open(None);
        let (a, b, c) = (
            PathBuf::from("/p/src/a.rs"),
            PathBuf::from("/p/src/b.rs"),
            PathBuf::from("/p/c.rs"),
        );
        h.clock = Some(100);
        h.record(&a, "a1", "Opened");
        h.record(&b, "b1", "Opened");
        h.record(&c, "c1", "Opened");
        h.clock = Some(200);
        h.record(&a, "a2", "Saved");
        h.record(&b, "b2", "Saved");
        h.record(&c, "c2", "Saved");
        h.clock = Some(250);
        h.put_label(Path::new("/p"), "Checkpoint");
        h.clock = Some(300);
        h.pin();
        h.deleted(&a, "Deleting");
        h.deleted(&b, "Deleting");
        h.unpin();
        let src = vec![PathBuf::from("/p/src")];
        let changes = h.changes(&src);
        let shape: Vec<(String, Vec<char>)> = changes
            .iter()
            .map(|c| {
                (
                    c.label.clone(),
                    c.entries.iter().map(Entry::status).collect(),
                )
            })
            .collect();
        assert_eq!(
            shape,
            [
                ("Deleting".to_string(), vec!['D', 'D']),
                ("Checkpoint".to_string(), vec![]),
                ("Saved".to_string(), vec!['M', 'M']),
            ],
            "c.rs is outside src; first texts aren't changes"
        );
        // Reverting the deletion brings both back as they were.
        let plan = h.revert_plan(&changes[0], &src, None);
        assert_eq!(
            plan,
            [
                Restore::Write(a.clone(), "a2".into()),
                Restore::Write(b.clone(), "b2".into())
            ]
        );
        // Revert Selection: only one of them.
        let plan = h.revert_plan(&changes[0], &src, Some(std::slice::from_ref(&b)));
        assert_eq!(plan, [Restore::Write(b.clone(), "b2".into())]);
        // Reverting the save (and what came later): the first texts.
        let plan = h.revert_plan(&changes[2], &src, None);
        assert_eq!(
            plan,
            [
                Restore::Write(a.clone(), "a1".into()),
                Restore::Write(b.clone(), "b1".into())
            ]
        );
        // Back to the label: as it was then.
        let plan = h.revert_plan(&changes[1], &src, None);
        assert_eq!(
            plan,
            [
                Restore::Write(a.clone(), "a2".into()),
                Restore::Write(b.clone(), "b2".into())
            ]
        );
        // A file back after its deletion: added again; reverting to before
        // that deletes it.
        h.clock = Some(400);
        h.record(&a, "a3", "Saved");
        let changes = h.changes(&src);
        assert_eq!(changes[0].entries[0].status(), 'A');
        assert_eq!(
            h.revert_plan(&changes[0], &src, None),
            [Restore::Delete(a.clone())]
        );
        // Its text at a time, and none while deleted.
        assert_eq!(
            h.at_time(&a, 220).map(|r| r.hash),
            Some(oxide_text::hash_text("a2"))
        );
        assert_eq!(h.at_time(&a, 350), None);
        // Several files: the scope is them.
        let both = vec![a.clone(), c.clone()];
        let n: usize = h.changes(&both).iter().map(|c| c.entries.len()).sum();
        assert_eq!(n, 4, "a: saved, deleted, back; c: saved");
    }

    /// A file deleted unchanged has only its deletion after its text; when
    /// the text is older than the retention, or the oldest past the
    /// store's limit, it stays while the deletion does (D-843), so the
    /// file can still come back after a restart.
    #[test]
    fn a_deleted_files_last_text_outlives_retention() {
        let dir = std::env::temp_dir().join(format!("oxide-history-keep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (f, g) = (Path::new("/p/a.rs"), Path::new("/p/b.rs"));
        let day = 86_400;
        let t = now();
        {
            let mut h = History::open(Some(dir.clone()));
            h.clock = Some(t - 10 * day);
            h.record(f, "only copy", "Opened");
            h.record(g, "old", "Opened");
            h.clock = Some(t - day);
            h.deleted(f, "External deletion");
            h.record(g, "new", "Saved");
        }
        let h = History::open(Some(dir.clone()));
        let p = vec![PathBuf::from("/p")];
        let changes = h.changes(&p);
        assert_eq!(changes.len(), 1, "the deletion is listed: {changes:?}");
        assert_eq!(changes[0].entries[0].status(), 'D');
        assert_eq!(
            h.revert_plan(&changes[0], &p, None),
            [Restore::Write(f.to_path_buf(), "only copy".into())]
        );
        // A text replaced since (b.rs's old one) still goes.
        assert_eq!(h.revisions(g).len(), 1);
        // The store's limit spares it too.
        let rev = |path: &str, hash: u64, kind: Kind| Revision {
            path: PathBuf::from(path),
            time: hash,
            hash,
            label: String::new(),
            kind,
        };
        let sizes: HashMap<String, u64> = (1..=3).map(|h| (format!("{h:016x}"), 10)).collect();
        let all = [
            rev("/p/a", 1, Kind::Content),
            rev("/p/b", 2, Kind::Content),
            rev("/p/b", 3, Kind::Content),
            rev("/p/a", 4, Kind::Deleted),
        ];
        let kept = retain(&all, 0, &sizes, 15);
        assert_eq!(
            kept.iter().map(|r| r.hash).collect::<Vec<_>>(),
            [1, 3, 4],
            "b's old text goes, a's last one stays"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Pins nest (D-847): what's recorded inside an inner pin, and after
    /// it, is still the outer one's change.
    #[test]
    fn pins_nest() {
        let mut h = History::open(None);
        h.clock = Some(100);
        h.pin();
        h.clock = Some(200);
        h.pin();
        h.record(Path::new("/p/a"), "a", "X");
        h.unpin();
        h.clock = Some(300);
        h.record(Path::new("/p/b"), "b", "X");
        h.unpin();
        h.record(Path::new("/p/c"), "c", "X");
        let times: Vec<u64> = ["a", "b", "c"]
            .iter()
            .map(|n| h.latest(&Path::new("/p").join(n)).unwrap().time)
            .collect();
        assert_eq!(times, [100, 100, 300]);
    }

    /// Past the store's limit, the oldest revisions go (D-816).
    #[test]
    fn the_store_is_trimmed_oldest_first() {
        let rev = |hash: u64| Revision {
            path: PathBuf::from("/p/a"),
            time: hash,
            hash,
            label: String::new(),
            kind: Kind::Content,
        };
        let sizes: HashMap<String, u64> = (1..=4).map(|h| (format!("{h:016x}"), 10)).collect();
        let kept = trim_to(vec![rev(1), rev(2), rev(3), rev(4)], &sizes, 25);
        assert_eq!(kept.iter().map(|r| r.hash).collect::<Vec<_>>(), [3, 4]);
        // A text two revisions use goes only with both.
        let kept = trim_to(vec![rev(1), rev(1), rev(2), rev(3)], &sizes, 20);
        assert_eq!(kept.iter().map(|r| r.hash).collect::<Vec<_>>(), [2, 3]);
    }
}
