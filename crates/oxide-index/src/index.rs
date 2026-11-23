//! The index: the project's files (by id), each trigram's files, and an
//! overlay for files changed since.
//!
//! - **Base:** trigram → posting (file ids). Built once, on every core:
//!   each thread indexes a contiguous run of ids, and the runs' lists
//!   join in order.
//! - **Overlay:** a changed or new file's trigrams, kept apart; its base
//!   entries (if any) are marked stale. A query asks the base, drops
//!   stale and deleted files, and adds the overlay's files that qualify.
//! - **Compaction:** once the overlay is big, it's merged into the base
//!   in memory (no file is read again).
//! - **Disk:** saved as one file; on load, each file's modification time
//!   and size are checked and changed ones indexed again.

use std::collections::HashMap;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::grams::{Gram, Scratch};
use crate::plan::{Q, meets};
use crate::posting::Posting;
use crate::{MAX_FILE, walk};

/// A file's place in the base.
const IN_BASE: u8 = 1;
/// Its base entries are out of date (it changed, or went).
const STALE: u8 = 2;
/// It's gone.
const DEAD: u8 = 4;

const MAGIC: &[u8; 8] = b"OXTRI\x01\0\0";

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// Relative to the root, `/`-separated.
    pub rel: String,
    /// Modification time (ns since the epoch) and size, when indexed.
    pub stamp: (u64, u64),
    flags: u8,
}

pub struct Index {
    pub root: PathBuf,
    files: Vec<Entry>,
    ids: HashMap<String, u32>,
    base: HashMap<Gram, Posting>,
    overlay: HashMap<u32, Vec<Gram>>,
    /// Files whose base entries are stale.
    stale: usize,
    /// Folder names never indexed.
    excluded: Vec<String>,
}

/// A file's modification time and size.
fn stamp(m: &std::fs::Metadata) -> (u64, u64) {
    let t = m
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos() as u64);
    (t, m.len())
}

/// A file's modification time and size, and its trigrams (none if it's
/// too big, binary or not text).
type Indexed = ((u64, u64), Option<Vec<Gram>>);

/// A file indexed, or None if it can't be read.
fn index_file(path: &Path, scratch: &mut Scratch) -> Option<Indexed> {
    let m = std::fs::metadata(path).ok()?;
    if !m.is_file() {
        return None;
    }
    let s = stamp(&m);
    if m.len() > MAX_FILE {
        return Some((s, None));
    }
    // UTF-8 or UTF-16, as the search reads it (D-150).
    let grams = oxide_text::read_text(path)
        .ok()
        .map(|(text, _)| scratch.distinct(text.as_bytes()));
    Some((s, grams))
}

/// Ascending ids in both.
fn intersect(a: &[u32], b: &[u32]) -> Vec<u32> {
    let (mut i, mut j, mut out) = (0, 0, Vec::new());
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                out.push(a[i]);
                i += 1;
                j += 1;
            }
        }
    }
    out
}

fn union(a: &[u32], b: &[u32]) -> Vec<u32> {
    let (mut i, mut j, mut out) = (0, 0, Vec::with_capacity(a.len() + b.len()));
    while i < a.len() || j < b.len() {
        if j >= b.len() || (i < a.len() && a[i] < b[j]) {
            out.push(a[i]);
            i += 1;
        } else if i >= a.len() || b[j] < a[i] {
            out.push(b[j]);
            j += 1;
        } else {
            out.push(a[i]);
            i += 1;
            j += 1;
        }
    }
    out
}

impl Index {
    /// Index `files` (relative to `root`) on every core. `done` counts
    /// files as they're read; `cancel` stops it (None then).
    pub fn build(
        root: &Path,
        files: Vec<String>,
        excluded: Vec<String>,
        done: &AtomicUsize,
        cancel: &AtomicBool,
    ) -> Option<Index> {
        let n = files.len();
        let threads = std::thread::available_parallelism()
            .map_or(4, |c| c.get())
            .clamp(1, 16)
            .min(n.max(1));
        let chunk = n.div_ceil(threads).max(1);
        let parts: Vec<_> = std::thread::scope(|s| {
            let handles: Vec<_> = files
                .chunks(chunk)
                .enumerate()
                .map(|(k, rels)| {
                    s.spawn(move || {
                        let mut scratch = Scratch::default();
                        let mut base: HashMap<Gram, Posting> = HashMap::new();
                        let mut entries = Vec::with_capacity(rels.len());
                        for (i, rel) in rels.iter().enumerate() {
                            if cancel.load(Ordering::Relaxed) {
                                return None;
                            }
                            let id = (k * chunk + i) as u32;
                            let (stamp, flags) = match index_file(&root.join(rel), &mut scratch) {
                                Some((st, Some(grams))) => {
                                    for g in grams {
                                        base.entry(g).or_default().push(id);
                                    }
                                    (st, IN_BASE)
                                }
                                Some((st, None)) => (st, 0),
                                None => ((0, 0), DEAD),
                            };
                            entries.push(Entry {
                                rel: rel.clone(),
                                stamp,
                                flags,
                            });
                            done.fetch_add(1, Ordering::Relaxed);
                        }
                        Some((base, entries))
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().ok().flatten())
                .collect()
        });
        let mut index = Index {
            root: root.to_path_buf(),
            files: Vec::with_capacity(n),
            ids: HashMap::with_capacity(n),
            base: HashMap::new(),
            overlay: HashMap::new(),
            stale: 0,
            excluded,
        };
        for part in parts {
            let (base, entries) = part?;
            for (g, p) in base {
                index.base.entry(g).or_default().append(&p);
            }
            for e in entries {
                index.ids.insert(e.rel.clone(), index.files.len() as u32);
                index.files.push(e);
            }
        }
        Some(index)
    }

    pub fn len(&self) -> usize {
        self.files.iter().filter(|e| e.flags & DEAD == 0).count()
    }

    /// Files, distinct trigrams, and the postings' bytes.
    pub fn stats(&self) -> (usize, usize, usize) {
        (
            self.len(),
            self.base.len(),
            self.base.values().map(|p| p.bytes.len()).sum(),
        )
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The files that can meet `q` (absolute paths, in id order), or None
    /// if it narrows nothing (every file can).
    pub fn candidates(&self, q: &Q) -> Option<Vec<PathBuf>> {
        let base = self.eval(q)?;
        let current = |id: &u32| {
            let f = self.files[*id as usize].flags;
            f & IN_BASE != 0 && f & (STALE | DEAD) == 0
        };
        let mut ids: Vec<u32> = base.into_iter().filter(current).collect();
        let mut extra: Vec<u32> = self
            .overlay
            .iter()
            .filter(|(_, g)| meets(q, g))
            .map(|(id, _)| *id)
            .collect();
        extra.sort_unstable();
        ids = union(&ids, &extra);
        Some(
            ids.into_iter()
                .map(|id| self.root.join(&self.files[id as usize].rel))
                .collect(),
        )
    }

    /// The base's files for `q` (stale ones included), or None for all.
    fn eval(&self, q: &Q) -> Option<Vec<u32>> {
        match q {
            Q::All => None,
            Q::Grams(grams) => {
                let mut lists: Vec<&Posting> = Vec::with_capacity(grams.len());
                for g in grams {
                    match self.base.get(g) {
                        Some(p) => lists.push(p),
                        None => return Some(Vec::new()),
                    }
                }
                lists.sort_by_key(|p| p.len);
                let mut ids: Vec<u32> = lists.first().map_or(Vec::new(), |p| p.iter().collect());
                for p in &lists[1.min(lists.len())..] {
                    if ids.is_empty() {
                        break;
                    }
                    ids = intersect(&ids, &p.iter().collect::<Vec<_>>());
                }
                Some(ids)
            }
            Q::And(parts) => {
                let mut acc: Option<Vec<u32>> = None;
                for p in parts {
                    if let Some(ids) = self.eval(p) {
                        acc = Some(match acc {
                            Some(a) => intersect(&a, &ids),
                            None => ids,
                        });
                    }
                }
                acc
            }
            Q::Or(parts) => {
                let mut acc = Vec::new();
                for p in parts {
                    acc = union(&acc, &self.eval(p)?);
                }
                Some(acc)
            }
        }
    }

    /// The file at `path` changed (or came, or went): index it again. A
    /// folder: everything in (or that was in) it.
    pub fn update(&mut self, path: &Path, scratch: &mut Scratch) {
        let Ok(rel) = path.strip_prefix(&self.root) else {
            return;
        };
        let rel = rel.to_string_lossy().replace('\\', "/");
        if rel.is_empty() {
            return;
        }
        if rel
            .split('/')
            .any(|part| self.excluded.iter().any(|x| x == part))
        {
            return;
        }
        match std::fs::metadata(path) {
            Ok(m) if m.is_dir() => {
                for f in walk(path, &self.excluded) {
                    self.update(&path.join(f), scratch);
                }
            }
            Ok(m) if m.is_file() => {
                let id = self.ids.get(&rel).copied();
                if let Some(id) = id {
                    let e = &self.files[id as usize];
                    if e.flags & DEAD == 0 && e.stamp == stamp(&m) {
                        return; // unchanged
                    }
                }
                let Some((st, grams)) = index_file(path, scratch) else {
                    return;
                };
                let id = id.unwrap_or_else(|| {
                    let id = self.files.len() as u32;
                    self.files.push(Entry {
                        rel: rel.clone(),
                        stamp: st,
                        flags: 0,
                    });
                    self.ids.insert(rel.clone(), id);
                    id
                });
                let e = &mut self.files[id as usize];
                e.stamp = st;
                e.flags &= !DEAD;
                if e.flags & IN_BASE != 0 && e.flags & STALE == 0 {
                    e.flags |= STALE;
                    self.stale += 1;
                }
                match grams {
                    Some(g) => {
                        self.overlay.insert(id, g);
                    }
                    None => {
                        self.overlay.remove(&id);
                    }
                }
            }
            // Gone: the file, or everything that was under the folder.
            _ => {
                let prefix = format!("{rel}/");
                let gone: Vec<u32> = self
                    .files
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| {
                        e.flags & DEAD == 0 && (e.rel == rel || e.rel.starts_with(&prefix))
                    })
                    .map(|(i, _)| i as u32)
                    .collect();
                for id in gone {
                    self.kill(id);
                }
            }
        }
    }

    fn kill(&mut self, id: u32) {
        let e = &mut self.files[id as usize];
        e.flags |= DEAD;
        if e.flags & IN_BASE != 0 && e.flags & STALE == 0 {
            e.flags |= STALE;
            self.stale += 1;
        }
        self.overlay.remove(&id);
    }

    /// Bring a loaded index up to date with `files` on disk now: new and
    /// changed ones indexed, missing ones dropped.
    pub fn reconcile(&mut self, files: &[String], scratch: &mut Scratch) {
        let present: std::collections::HashSet<&str> = files.iter().map(String::as_str).collect();
        let gone: Vec<u32> = self
            .files
            .iter()
            .enumerate()
            .filter(|(_, e)| e.flags & DEAD == 0 && !present.contains(e.rel.as_str()))
            .map(|(i, _)| i as u32)
            .collect();
        for id in gone {
            self.kill(id);
        }
        for rel in files {
            let path = self.root.join(rel);
            self.update(&path, scratch);
        }
    }

    /// The overlay (and stale entries) are big enough to merge.
    pub fn needs_compaction(&self) -> bool {
        let changed = self.overlay.len() + self.stale;
        changed > 2_000 || (changed > 200 && changed * 20 > self.files.len())
    }

    /// Merge the overlay into the base, dropping stale entries.
    pub fn compact(&mut self) {
        // The overlay by trigram.
        let mut ids: Vec<u32> = self.overlay.keys().copied().collect();
        ids.sort_unstable();
        let mut added: HashMap<Gram, Vec<u32>> = HashMap::new();
        for id in &ids {
            for g in &self.overlay[id] {
                added.entry(*g).or_default().push(*id);
            }
        }
        let files = &self.files;
        let current = |id: u32| {
            let f = files[id as usize].flags;
            f & IN_BASE != 0 && f & (STALE | DEAD) == 0
        };
        let mut base: HashMap<Gram, Posting> = HashMap::with_capacity(self.base.len());
        for (g, p) in std::mem::take(&mut self.base) {
            let kept: Vec<u32> = p.iter().filter(|id| current(*id)).collect();
            let merged = match added.remove(&g) {
                Some(more) => union(&kept, &more),
                None => kept,
            };
            if !merged.is_empty() {
                base.insert(g, Posting::from_ids(merged));
            }
        }
        for (g, more) in added {
            base.insert(g, Posting::from_ids(more));
        }
        self.base = base;
        // Stale and dead files left the base; the overlay's joined it
        // (a stale file now binary or too big stays out).
        for e in &mut self.files {
            if e.flags & (STALE | DEAD) != 0 {
                e.flags &= !(IN_BASE | STALE);
            }
        }
        for (id, _) in self.overlay.drain() {
            self.files[id as usize].flags |= IN_BASE;
        }
        self.stale = 0;
    }

    /// Write it to `path` (atomically).
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("tmp");
        {
            let mut w = BufWriter::new(std::fs::File::create(&tmp)?);
            let u32_ = |w: &mut BufWriter<std::fs::File>, v: u32| w.write_all(&v.to_le_bytes());
            let bytes = |w: &mut BufWriter<std::fs::File>, b: &[u8]| -> std::io::Result<()> {
                w.write_all(&(b.len() as u32).to_le_bytes())?;
                w.write_all(b)
            };
            w.write_all(MAGIC)?;
            bytes(&mut w, self.root.to_string_lossy().as_bytes())?;
            u32_(&mut w, self.excluded.len() as u32)?;
            for x in &self.excluded {
                bytes(&mut w, x.as_bytes())?;
            }
            u32_(&mut w, self.files.len() as u32)?;
            for e in &self.files {
                bytes(&mut w, e.rel.as_bytes())?;
                w.write_all(&e.stamp.0.to_le_bytes())?;
                w.write_all(&e.stamp.1.to_le_bytes())?;
                w.write_all(&[e.flags])?;
            }
            u32_(&mut w, self.base.len() as u32)?;
            for (g, p) in &self.base {
                u32_(&mut w, *g)?;
                u32_(&mut w, p.len)?;
                u32_(&mut w, p.last)?;
                bytes(&mut w, &p.bytes)?;
            }
            u32_(&mut w, self.overlay.len() as u32)?;
            for (id, grams) in &self.overlay {
                u32_(&mut w, *id)?;
                u32_(&mut w, grams.len() as u32)?;
                for g in grams {
                    u32_(&mut w, *g)?;
                }
            }
            w.flush()?;
        }
        std::fs::rename(tmp, path)
    }

    /// Read one saved for `root` with these `excluded` folders (None if
    /// it's missing, damaged, or for something else).
    pub fn load(path: &Path, root: &Path, excluded: &[String]) -> Option<Index> {
        let mut r = BufReader::new(std::fs::File::open(path).ok()?);
        let mut magic = [0u8; 8];
        r.read_exact(&mut magic).ok()?;
        if &magic != MAGIC {
            return None;
        }
        fn u32_(r: &mut impl Read) -> Option<u32> {
            let mut b = [0u8; 4];
            r.read_exact(&mut b).ok()?;
            Some(u32::from_le_bytes(b))
        }
        fn u64_(r: &mut impl Read) -> Option<u64> {
            let mut b = [0u8; 8];
            r.read_exact(&mut b).ok()?;
            Some(u64::from_le_bytes(b))
        }
        fn bytes(r: &mut impl Read) -> Option<Vec<u8>> {
            let n = u32_(r)? as usize;
            let mut b = vec![0u8; n];
            r.read_exact(&mut b).ok()?;
            Some(b)
        }
        let saved_root = String::from_utf8(bytes(&mut r)?).ok()?;
        if Path::new(&saved_root) != root {
            return None;
        }
        let mut saved_excluded = Vec::new();
        for _ in 0..u32_(&mut r)? {
            saved_excluded.push(String::from_utf8(bytes(&mut r)?).ok()?);
        }
        if saved_excluded != excluded {
            return None;
        }
        let n = u32_(&mut r)? as usize;
        let mut files = Vec::with_capacity(n);
        let mut ids = HashMap::with_capacity(n);
        let mut stale = 0;
        for i in 0..n {
            let rel = String::from_utf8(bytes(&mut r)?).ok()?;
            let stamp = (u64_(&mut r)?, u64_(&mut r)?);
            let mut f = [0u8; 1];
            r.read_exact(&mut f).ok()?;
            if f[0] & STALE != 0 {
                stale += 1;
            }
            ids.insert(rel.clone(), i as u32);
            files.push(Entry {
                rel,
                stamp,
                flags: f[0],
            });
        }
        let nb = u32_(&mut r)? as usize;
        let mut base = HashMap::with_capacity(nb);
        for _ in 0..nb {
            let g = u32_(&mut r)?;
            let len = u32_(&mut r)?;
            let last = u32_(&mut r)?;
            let bytes = bytes(&mut r)?;
            base.insert(g, Posting { bytes, last, len });
        }
        let no = u32_(&mut r)? as usize;
        let mut overlay = HashMap::with_capacity(no);
        for _ in 0..no {
            let id = u32_(&mut r)?;
            let k = u32_(&mut r)? as usize;
            let mut grams = Vec::with_capacity(k);
            for _ in 0..k {
                grams.push(u32_(&mut r)?);
            }
            if id as usize >= files.len() {
                return None;
            }
            overlay.insert(id, grams);
        }
        Some(Index {
            root: root.to_path_buf(),
            files,
            ids,
            base,
            overlay,
            stale,
            excluded: excluded.to_vec(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::plan;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("oxide-index-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn build(root: &Path) -> Index {
        let files = walk(root, &["skip".to_string()]);
        Index::build(
            root,
            files,
            vec!["skip".into()],
            &AtomicUsize::new(0),
            &AtomicBool::new(false),
        )
        .unwrap()
    }

    fn names(c: Option<Vec<PathBuf>>) -> Vec<String> {
        c.expect("narrowed")
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect()
    }

    /// Every file whose lines match `pattern` is a candidate: compare
    /// with matching every file.
    fn superset(index: &Index, root: &Path, pattern: &str, regex: bool, case: bool) {
        let q = plan(pattern, regex, case);
        let Some(cands) = index.candidates(&q) else {
            return;
        };
        let re = regex::RegexBuilder::new(&if regex {
            pattern.to_string()
        } else {
            regex::escape(pattern)
        })
        .case_insensitive(!case)
        .build()
        .unwrap();
        for rel in walk(root, &["skip".to_string()]) {
            let text = std::fs::read_to_string(root.join(&rel)).unwrap_or_default();
            if text.lines().any(|l| re.is_match(l)) {
                assert!(
                    cands.contains(&root.join(&rel)),
                    "{rel} matches {pattern:?} but isn't a candidate ({q:?})"
                );
            }
        }
    }

    #[test]
    fn candidates_are_the_files_that_can_match() {
        let root = temp("cands");
        std::fs::write(root.join("a.rs"), "fn fetch() {}\nlet Store = 1;\n").unwrap();
        std::fs::write(root.join("b.rs"), "fn store_it() {}\n").unwrap();
        std::fs::write(root.join("c.txt"), "nothing here\nfet\nch\n").unwrap();
        std::fs::create_dir_all(root.join("skip")).unwrap();
        std::fs::write(root.join("skip/d.rs"), "fetch\n").unwrap();
        std::fs::write(root.join("e.bin"), [0xffu8, 0xfe, 0x00, 0x01]).unwrap();
        let index = build(&root);
        assert_eq!(
            names(index.candidates(&plan("fetch", false, false))),
            ["a.rs"]
        );
        assert_eq!(
            names(index.candidates(&plan("store", false, false))),
            ["a.rs", "b.rs"],
            "case-insensitive: Store too"
        );
        assert_eq!(
            names(index.candidates(&plan("fetch|store_", true, true))),
            ["a.rs", "b.rs"]
        );
        assert_eq!(
            names(index.candidates(&plan("absent", false, true))),
            Vec::<String>::new()
        );
        assert!(
            index.candidates(&plan(r"\w+", true, true)).is_none(),
            "narrows nothing"
        );
        for (p, regex, case) in [
            ("fetch", false, false),
            ("Store", false, true),
            ("fn [a-z_]+\\(", true, true),
            ("ch", false, false),
            ("store|nothing", true, false),
        ] {
            superset(&index, &root, p, regex, case);
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn changes_go_to_the_overlay_and_compact_into_the_base() {
        let root = temp("update");
        std::fs::write(root.join("a.rs"), "alpha\n").unwrap();
        std::fs::write(root.join("b.rs"), "beta\n").unwrap();
        let mut index = build(&root);
        let mut scratch = Scratch::default();
        let alpha = plan("alpha", false, false);
        let gamma = plan("gamma", false, false);
        assert_eq!(names(index.candidates(&alpha)), ["a.rs"]);
        // a.rs changes; c.rs comes; b.rs goes.
        std::thread::sleep(std::time::Duration::from_millis(5));
        std::fs::write(root.join("a.rs"), "gamma\n").unwrap();
        std::fs::write(root.join("c.rs"), "alpha gamma\n").unwrap();
        std::fs::remove_file(root.join("b.rs")).unwrap();
        for f in ["a.rs", "b.rs", "c.rs"] {
            index.update(&root.join(f), &mut scratch);
        }
        assert_eq!(
            names(index.candidates(&alpha)),
            ["c.rs"],
            "a.rs's old text is gone"
        );
        assert_eq!(names(index.candidates(&gamma)), ["a.rs", "c.rs"]);
        assert!(names(index.candidates(&plan("beta", false, false))).is_empty());
        // Merged: the same answers.
        index.compact();
        assert!(index.overlay.is_empty());
        assert_eq!(names(index.candidates(&alpha)), ["c.rs"]);
        assert_eq!(names(index.candidates(&gamma)), ["a.rs", "c.rs"]);
        assert_eq!(index.len(), 2);
        // A folder that goes takes its files with it.
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("sub/x.rs"), "gamma\n").unwrap();
        index.update(&root.join("sub"), &mut scratch);
        assert_eq!(names(index.candidates(&gamma)), ["a.rs", "c.rs", "x.rs"]);
        std::fs::remove_dir_all(root.join("sub")).unwrap();
        index.update(&root.join("sub"), &mut scratch);
        assert_eq!(names(index.candidates(&gamma)), ["a.rs", "c.rs"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn saved_and_loaded_then_brought_up_to_date() {
        let root = temp("disk");
        std::fs::write(root.join("a.rs"), "alpha\n").unwrap();
        std::fs::write(root.join("b.rs"), "beta\n").unwrap();
        let mut index = build(&root);
        let mut scratch = Scratch::default();
        std::fs::write(root.join("c.rs"), "alpha\n").unwrap();
        index.update(&root.join("c.rs"), &mut scratch);
        let file = root.join("saved.idx");
        index.save(&file).unwrap();
        let excluded = vec!["skip".to_string()];
        assert!(Index::load(&file, Path::new("/elsewhere"), &excluded).is_none());
        assert!(Index::load(&file, &root, &[]).is_none(), "other exclusions");
        let mut loaded = Index::load(&file, &root, &excluded).unwrap();
        let alpha = plan("alpha", false, false);
        assert_eq!(names(loaded.candidates(&alpha)), ["a.rs", "c.rs"]);
        // Changed while closed.
        std::thread::sleep(std::time::Duration::from_millis(5));
        std::fs::write(root.join("b.rs"), "alpha\n").unwrap();
        std::fs::remove_file(root.join("a.rs")).unwrap();
        std::fs::remove_file(&file).unwrap();
        let now = walk(&root, &excluded);
        loaded.reconcile(&now, &mut scratch);
        assert_eq!(names(loaded.candidates(&alpha)), ["b.rs", "c.rs"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Build, query and save timings for a folder (ignored: run by hand
    /// with `OXIDE_INDEX_ROOT`).
    #[test]
    #[ignore]
    fn measure_index() {
        let root = PathBuf::from(std::env::var("OXIDE_INDEX_ROOT").unwrap());
        // Folders to leave out: `EXCLUDE`, comma-separated (`.git` by default).
        let excluded: Vec<String> = std::env::var("EXCLUDE")
            .unwrap_or_else(|_| ".git".into())
            .split(',')
            .map(String::from)
            .collect();
        let t = std::time::Instant::now();
        let files = walk(&root, &excluded);
        let walked = t.elapsed();
        let t = std::time::Instant::now();
        let index = Index::build(
            &root,
            files,
            excluded.clone(),
            &AtomicUsize::new(0),
            &AtomicBool::new(false),
        )
        .unwrap();
        let (n, grams, bytes) = index.stats();
        eprintln!(
            "walk {walked:?}; build {:?}: {n} files, {grams} trigrams, {:.1} MB of postings",
            t.elapsed(),
            bytes as f64 / 1e6
        );
        for (q, regex) in [
            ("set_needs_display_in", false),
            ("zzqqxx_none", false),
            ("fetch", false),
            ("fn [a-z]+_damage", true),
            ("impl", false),
            ("HashMap<String, Vec<u8>>", false),
        ] {
            let p = plan(q, regex, false);
            let t = std::time::Instant::now();
            let c = index.candidates(&p);
            eprintln!(
                "{q:>26}: {:>6} candidates in {:?}",
                c.map_or("all".into(), |c| c.len().to_string()),
                t.elapsed()
            );
        }
        let file = std::env::temp_dir().join("oxide-measure.idx");
        let t = std::time::Instant::now();
        index.save(&file).unwrap();
        let saved = t.elapsed();
        let size = std::fs::metadata(&file).unwrap().len();
        let t = std::time::Instant::now();
        let loaded = Index::load(&file, &root, &excluded).unwrap();
        eprintln!(
            "save {saved:?}, {:.1} MB on disk; load {:?}",
            size as f64 / 1e6,
            t.elapsed()
        );
        let t = std::time::Instant::now();
        let mut loaded = loaded;
        loaded.reconcile(&walk(&root, &excluded), &mut Scratch::default());
        eprintln!("check against the disk: {:?}", t.elapsed());
        let _ = std::fs::remove_file(file);
    }
}
