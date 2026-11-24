//! Local History (D-219), IntelliJ's: every file's text as it was saved
//! (or first opened) in the last days, kept per project apart from version
//! control, to compare with and go back to.
//!
//! Stored in the project's state folder: `history/log.jsonl` (a line per
//! revision: file, time, the text's hash, a label) and `history/blobs/`
//! (each distinct text once, by its hash). Revisions older than
//! [`KEEP_DAYS`] go when it opens. Without a state folder (snapshots,
//! tests) it keeps them in memory.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};

/// How long revisions are kept (IntelliJ: five working days).
pub const KEEP_DAYS: u64 = 5;
/// Texts bigger than this aren't kept (generated files, data).
const MAX_TEXT: usize = 4 << 20;

/// One revision of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Revision {
    pub path: PathBuf,
    /// Seconds since the epoch.
    pub time: u64,
    pub hash: u64,
    /// Why it was kept: `Saved`, `Opened`.
    pub label: String,
}

#[derive(Default)]
pub struct History {
    dir: Option<PathBuf>,
    revisions: Vec<Revision>,
    /// Texts kept in memory (without a folder).
    blobs: HashMap<u64, String>,
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl History {
    /// The history in `dir` (made if needed), its old revisions dropped;
    /// `None`: in memory only.
    pub fn open(dir: Option<PathBuf>) -> Self {
        let Some(dir) = dir else {
            return Self::default();
        };
        let _ = std::fs::create_dir_all(dir.join("blobs"));
        let log = std::fs::read_to_string(dir.join("log.jsonl")).unwrap_or_default();
        let cutoff = now().saturating_sub(KEEP_DAYS * 86_400);
        let all: Vec<Revision> = log
            .lines()
            .filter_map(|l| {
                let v: serde_json::Value = serde_json::from_str(l).ok()?;
                Some(Revision {
                    path: PathBuf::from(v["path"].as_str()?),
                    time: v["time"].as_u64()?,
                    hash: u64::from_str_radix(v["hash"].as_str()?, 16).ok()?,
                    label: v["label"].as_str().unwrap_or("").to_string(),
                })
            })
            .collect();
        let kept: Vec<Revision> = all.iter().filter(|r| r.time >= cutoff).cloned().collect();
        let h = Self {
            dir: Some(dir),
            revisions: kept,
            blobs: HashMap::new(),
        };
        if h.revisions.len() != all.len() {
            h.rewrite();
        }
        h
    }

    /// Keep `text` as `path`'s latest revision, unless it's the same as the
    /// last one kept.
    pub fn record(&mut self, path: &Path, text: &str, label: &str) {
        if text.len() > MAX_TEXT {
            return;
        }
        let hash = oxide_text::hash_text(text);
        if self
            .revisions
            .iter()
            .rev()
            .find(|r| r.path == path)
            .is_some_and(|r| r.hash == hash)
        {
            return;
        }
        let r = Revision {
            path: path.to_path_buf(),
            time: now(),
            hash,
            label: label.to_string(),
        };
        match &self.dir {
            Some(dir) => {
                let blob = dir.join("blobs").join(format!("{hash:016x}"));
                if !blob.exists() {
                    let _ = std::fs::write(&blob, text);
                }
                if let Ok(mut f) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(dir.join("log.jsonl"))
                {
                    let _ = writeln!(f, "{}", line(&r));
                }
            }
            None => {
                self.blobs.insert(hash, text.to_string());
            }
        }
        self.revisions.push(r);
    }

    /// Files moved, (from, to) (D-251): the revisions of each file at or
    /// under `from` are kept for its new path too (in the log as well), so
    /// its history follows it. The old path's stay.
    pub fn moved(&mut self, from: &Path, to: &Path) {
        let copies: Vec<Revision> = self
            .revisions
            .iter()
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
        if let Some(dir) = &self.dir
            && !copies.is_empty()
            && let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(dir.join("log.jsonl"))
        {
            for r in &copies {
                let _ = writeln!(f, "{}", line(r));
            }
        }
        self.revisions.extend(copies);
    }

    /// `path`'s revisions, newest first.
    pub fn revisions(&self, path: &Path) -> Vec<Revision> {
        self.revisions
            .iter()
            .rev()
            .filter(|r| r.path == path)
            .cloned()
            .collect()
    }

    /// A revision's text.
    pub fn text(&self, r: &Revision) -> Option<String> {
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

fn line(r: &Revision) -> String {
    serde_json::json!({
        "path": r.path.to_string_lossy(),
        "time": r.time,
        "hash": format!("{:016x}", r.hash),
        "label": r.label,
    })
    .to_string()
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
    }

    use super::*;

    #[test]
    fn revisions_are_kept_once_each_and_old_ones_go() {
        let dir = std::env::temp_dir().join(format!("oxide-history-{}", std::process::id()));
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
        // In memory, without a folder.
        let mut m = History::open(None);
        m.record(f, "x", "Opened");
        assert_eq!(m.text(&m.revisions(f)[0]).as_deref(), Some("x"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
