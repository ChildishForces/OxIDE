//! Watching the project on disk (D-117), as IntelliJ's VFS refresh does:
//! changes made by other apps (git, `cargo fmt`, another editor) reach
//! open editors, the Project view, the file index and profiles.
//!
//! `notify` (FSEvents on macOS, inotify on Linux, ReadDirectoryChangesW on
//! Windows) reports into a debounce thread. Once events stop for
//! [`QUIET`], it sends one [`Batch`] and wakes the UI. If files or folders
//! came or went, it also rescans the tree and the file list there, so the
//! UI thread only swaps them in. Paths in excluded folders (build output,
//! `.git`) are ignored.
//!
//! Language servers aren't told, unless they ask
//! (`LanguageServer::watch_files`, D-478): rust-analyzer watches the disk
//! itself when the client doesn't offer to. A server that registers
//! watchers (D-1122) is told of changes its globs match in folders the
//! project excludes too (`node_modules`, as VS Code does): while one has,
//! they're collected for it ([`Batch::hidden`]), and nowhere else.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use notify::{EventKind, RecursiveMode, Watcher as _};
use oxide_ui::tree::FileTree;

/// How long events must stop before a batch goes out: a `git checkout`
/// or a build arrives as one batch, not hundreds.
const QUIET: Duration = Duration::from_millis(100);

/// Changes, after a quiet spell.
pub struct Batch {
    /// Every path that changed (files and folders; deduplicated, sorted).
    pub paths: Vec<PathBuf>,
    /// When something was created, removed or renamed: the project
    /// rescanned, for the Project view and the file index.
    pub rescan: Option<(FileTree, Vec<String>)>,
    /// Paths that were created or renamed into place (among `paths` and
    /// `hidden`; sorted): a language server tells a new file from a
    /// changed one (D-1122).
    pub created: Vec<PathBuf>,
    /// Paths inside excluded folders that a language server asked to
    /// hear about ([`Watch::start`]'s `wanted`; D-1122), sorted.
    pub hidden: Vec<PathBuf>,
    /// Paths that are gone (among `paths` and `hidden`; sorted), found
    /// here rather than on the UI thread.
    pub deleted: Vec<PathBuf>,
    /// Nothing but `hidden` changed (an install into `node_modules`): no
    /// one but the servers that asked needs to hear of it.
    pub hidden_only: bool,
}

/// What batches changed, for language servers (D-478, D-1122): each list
/// sorted.
#[derive(Debug, Default)]
pub struct Changes {
    pub paths: Vec<PathBuf>,
    pub hidden: Vec<PathBuf>,
    pub created: Vec<PathBuf>,
    pub deleted: Vec<PathBuf>,
}

impl Changes {
    /// Batches merged: what only language servers need is taken from
    /// them (an install's tens of thousands of paths aren't copied), the
    /// project's own paths copied. Usually there's one batch.
    pub fn take(batches: &mut [Batch]) -> Self {
        let mut c = Self::default();
        let last_deleted = batches
            .last()
            .map(|b| b.deleted.clone())
            .unwrap_or_default();
        for b in batches.iter_mut() {
            c.paths.extend(b.paths.iter().cloned());
            c.hidden.append(&mut b.hidden);
            c.created.append(&mut b.created);
            c.deleted.append(&mut b.deleted);
        }
        if batches.len() > 1 {
            for v in [&mut c.paths, &mut c.hidden, &mut c.created, &mut c.deleted] {
                v.sort();
                v.dedup();
            }
            // Created in one batch and deleted in a later one: gone;
            // deleted and created again: there, as created.
            c.deleted.retain(|p| {
                last_deleted.binary_search(p).is_ok() || c.created.binary_search(p).is_err()
            });
        }
        c
    }

    /// Every change with what happened, the project's then the excluded
    /// folders', for a server that registered watchers (on a worker: there
    /// may be many, and it asks the disk). A created folder as created,
    /// files as changed, new or not: FSEvents keeps a file's "created"
    /// on its later changes, and TypeScript 7 ignores "created" for a file
    /// it has, where "changed" brings in new files and changes alike
    /// (measured; D-1122).
    pub fn all(&self) -> Vec<(PathBuf, oxide_lsp::DiskChange)> {
        use oxide_lsp::DiskChange::*;
        self.paths
            .iter()
            .chain(&self.hidden)
            .map(|p| {
                let kind = match self.kind(p) {
                    Created if !p.is_dir() => Changed,
                    k => k,
                };
                (p.clone(), kind)
            })
            .collect()
    }

    /// What happened to `path`.
    pub fn kind(&self, path: &Path) -> oxide_lsp::DiskChange {
        if self
            .deleted
            .binary_search_by(|p| p.as_path().cmp(path))
            .is_ok()
        {
            oxide_lsp::DiskChange::Deleted
        } else if self
            .created
            .binary_search_by(|p| p.as_path().cmp(path))
            .is_ok()
        {
            oxide_lsp::DiskChange::Created
        } else {
            oxide_lsp::DiskChange::Changed
        }
    }
}

/// Folders language servers want watched (D-1122), shared with the
/// watcher's thread.
pub type Wanted = Arc<RwLock<Vec<PathBuf>>>;

/// Whether `path`, inside an excluded folder, is wanted: a folder in
/// `wanted` (where a server's watchers start) holds it. TypeScript 7
/// learns of installs through its project's `**/*`, so the root counts.
/// Version control's own folders never (as VS Code's default exclusions).
fn wanted_hidden(root: &Path, path: &Path, wanted: &[PathBuf]) -> bool {
    let vcs = path.strip_prefix(root).is_ok_and(|rel| {
        rel.components().any(|c| {
            matches!(
                c.as_os_str().to_str(),
                Some(".git" | ".hg" | ".svn" | ".jj")
            )
        })
    });
    !vcs && wanted.iter().any(|w| oxide_lsp::path_within(path, w))
}

/// Is `path` Git's state for the repository at `root` (its `HEAD`,
/// index or refs)?
fn is_git_state(root: &Path, path: &Path) -> bool {
    let Ok(rel) = path.strip_prefix(root.join(".git")) else {
        return false;
    };
    let first = rel
        .components()
        .next()
        .map(|c| c.as_os_str().to_string_lossy());
    matches!(
        first.as_deref(),
        Some("HEAD" | "index" | "refs" | "packed-refs" | "FETCH_HEAD" | "ORIG_HEAD" | "MERGE_HEAD")
    )
}

pub struct Watch {
    /// Dropping it stops watching (and ends the debounce thread).
    _watcher: notify::RecommendedWatcher,
    rx: Receiver<Batch>,
}

impl Watch {
    /// Watch `root`, ignoring excluded folders (`oxide_index::is_excluded`'s
    /// form) but for what's `wanted` in them; a rescan reads the tree with
    /// `rules` (D-382). `wake` is called (on the debounce thread) when a
    /// batch is ready.
    pub fn start(
        root: &Path,
        excluded: Vec<String>,
        rules: oxide_ui::tree::ScanRules,
        wanted: Wanted,
        wake: impl Fn() + Send + 'static,
    ) -> notify::Result<Self> {
        let (raw_tx, raw) = channel::<notify::Result<notify::Event>>();
        let mut watcher = notify::recommended_watcher(raw_tx)?;
        watcher.watch(root, RecursiveMode::Recursive)?;
        let (tx, rx) = channel();
        let root = root.to_path_buf();
        std::thread::Builder::new()
            .name("file-watch".into())
            .spawn(move || {
                // Ends when the watcher (and its sender) is dropped.
                while let Ok(first) = raw.recv() {
                    let mut paths = Vec::new();
                    let mut created = Vec::new();
                    let mut hidden = Vec::new();
                    let mut structural = false;
                    let mut vcs = false;
                    let mut take = |e: notify::Result<notify::Event>| {
                        let Ok(e) = e else {
                            // Events were lost (e.g. an overflow): rescan.
                            structural = true;
                            return;
                        };
                        if matches!(e.kind, EventKind::Access(_)) {
                            return;
                        }
                        // Git's own state (`HEAD`, the index, a ref: a
                        // commit or a branch switch, perhaps from a
                        // terminal; D-152) makes a batch, though `.git` is
                        // otherwise left out.
                        vcs |= e.paths.iter().any(|p| is_git_state(&root, p));
                        let new = matches!(
                            e.kind,
                            EventKind::Create(_)
                                | EventKind::Modify(notify::event::ModifyKind::Name(_))
                        );
                        if new {
                            created.extend(e.paths.iter().cloned());
                        }
                        let (kept, out): (Vec<PathBuf>, Vec<PathBuf>) = e
                            .paths
                            .into_iter()
                            .partition(|p| !is_excluded(&root, p, &excluded));
                        if !out.is_empty() {
                            let wanted = wanted.read().unwrap_or_else(|e| e.into_inner());
                            if !wanted.is_empty() {
                                hidden.extend(
                                    out.into_iter().filter(|p| wanted_hidden(&root, p, &wanted)),
                                );
                            }
                        }
                        if kept.is_empty() {
                            return;
                        }
                        structural |= !matches!(
                            e.kind,
                            EventKind::Modify(
                                notify::event::ModifyKind::Data(_)
                                    | notify::event::ModifyKind::Metadata(_)
                            )
                        );
                        paths.extend(kept);
                    };
                    take(first);
                    loop {
                        match raw.recv_timeout(QUIET) {
                            Ok(e) => take(e),
                            Err(RecvTimeoutError::Timeout) => break,
                            Err(RecvTimeoutError::Disconnected) => return,
                        }
                    }
                    if paths.is_empty() && hidden.is_empty() && !structural && !vcs {
                        continue;
                    }
                    paths.sort();
                    paths.dedup();
                    hidden.sort();
                    hidden.dedup();
                    created.sort();
                    created.dedup();
                    created.retain(|p| {
                        paths.binary_search(p).is_ok() || hidden.binary_search(p).is_ok()
                    });
                    let deleted: Vec<PathBuf> = paths
                        .iter()
                        .chain(&hidden)
                        .filter(|p| !p.exists())
                        .cloned()
                        .collect::<std::collections::BTreeSet<_>>()
                        .into_iter()
                        .collect();
                    created.retain(|p| deleted.binary_search(p).is_err());
                    let rescan = structural.then(|| {
                        let tree = FileTree::scan_rules(&root, &rules).unwrap_or_else(|_| {
                            FileTree::scan_with(&root, &[]).unwrap_or(empty(&root))
                        });
                        (tree, crate::search::walk(&root, &excluded))
                    });
                    let hidden_only = paths.is_empty() && !structural && !vcs;
                    let batch = Batch {
                        paths,
                        rescan,
                        created,
                        hidden,
                        deleted,
                        hidden_only,
                    };
                    if tx.send(batch).is_err() {
                        return;
                    }
                    wake();
                }
            })
            .map_err(notify::Error::io)?;
        Ok(Self {
            _watcher: watcher,
            rx,
        })
    }

    /// The batches that arrived since the last call.
    pub fn take(&self) -> Vec<Batch> {
        self.rx.try_iter().collect()
    }
}

/// Is `path` inside an excluded folder (below `root`; names anywhere,
/// `/paths` from the root, D-382)?
fn is_excluded(root: &Path, path: &Path, excluded: &[String]) -> bool {
    path.strip_prefix(root).is_ok_and(|rel| {
        oxide_index::in_excluded(&rel.to_string_lossy().replace('\\', "/"), excluded)
    })
}

/// A tree with only the root, if scanning fails.
fn empty(root: &Path) -> FileTree {
    FileTree {
        root: root.to_path_buf(),
        nodes: vec![oxide_ui::tree::Node {
            name: root
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
                .into(),
            parent: 0,
            children: Vec::new(),
            is_dir: true,
            depth: 0,
            kind: None,
            unloaded: false,
            member: None,
            nested: false,
        }],
        mounts: Vec::new(),
    }
}

/// The single edit that turns `old` into `new`: the char range of `old`
/// that differs (after the common prefix and suffix) and its replacement.
/// Reloading a file this way keeps carets, markers and undo history
/// around the change, and sends the language server a small `didChange`.
pub fn splice(old: &str, new: &str) -> (std::ops::Range<usize>, String) {
    let prefix: usize = old
        .chars()
        .zip(new.chars())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    let (old_rest, new_rest) = (&old[prefix..], &new[prefix..]);
    let suffix: usize = old_rest
        .chars()
        .rev()
        .zip(new_rest.chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    let suffix = suffix.min(old_rest.len()).min(new_rest.len());
    let start = old[..prefix].chars().count();
    let removed = old_rest[..old_rest.len() - suffix].chars().count();
    (
        start..start + removed,
        new_rest[..new_rest.len() - suffix].to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(old: &str, (r, t): (std::ops::Range<usize>, String)) -> String {
        let mut chars: Vec<char> = old.chars().collect();
        chars.splice(r, t.chars());
        chars.into_iter().collect()
    }

    #[test]
    fn splice_is_the_smallest_single_edit() {
        for (old, new) in [
            ("fn a() {}\n", "fn ab() {}\n"),
            ("aaa", "aa"),
            ("aa", "aaa"),
            ("é😀x", "é😀yx"),
            ("same", "same"),
            ("", "new"),
            ("old", ""),
        ] {
            let s = splice(old, new);
            assert_eq!(apply(old, s.clone()), new, "{old:?} → {new:?}");
            assert!(s.1.chars().count() <= new.chars().count());
        }
        assert_eq!(splice("fn a() {}", "fn ab() {}"), (4..4, "b".into()));
        assert_eq!(splice("same", "same"), (4..4, String::new()));
    }

    #[test]
    fn git_state_is_noticed() {
        let root = Path::new("/p");
        assert!(is_git_state(root, Path::new("/p/.git/HEAD")));
        assert!(is_git_state(root, Path::new("/p/.git/refs/heads/main")));
        assert!(is_git_state(root, Path::new("/p/.git/index")));
        assert!(!is_git_state(root, Path::new("/p/.git/objects/ab/cd")));
        assert!(!is_git_state(root, Path::new("/p/src/HEAD")));
    }

    #[test]
    fn excluded_folders_are_ignored_anywhere_below_the_root() {
        let ex = vec!["target".to_string(), ".git".to_string()];
        let root = Path::new("/p");
        assert!(is_excluded(root, Path::new("/p/target/debug/x"), &ex));
        assert!(is_excluded(root, Path::new("/p/sub/target/x"), &ex));
        assert!(!is_excluded(root, Path::new("/p/src/target.rs"), &ex));
        assert!(!is_excluded(root, Path::new("/p/README.md"), &ex));
    }

    /// Excluded folders' changes go to a server where its watchers'
    /// folders hold them (D-1122), version control's own never.
    #[test]
    fn excluded_changes_are_wanted_where_a_servers_watchers_reach() {
        let root = Path::new("/p");
        let lib = Path::new("/p/node_modules/lib/index.d.ts");
        let at = |w: &str| [PathBuf::from(w)];
        assert!(wanted_hidden(root, lib, &at("/p")), "the root's `**/*`");
        assert!(wanted_hidden(root, lib, &at("/p/node_modules")));
        assert!(!wanted_hidden(root, lib, &at("/p/src")));
        assert!(!wanted_hidden(root, lib, &[]));
        assert!(!wanted_hidden(root, Path::new("/p/.git/index"), &at("/p")));
    }

    #[test]
    fn reports_wanted_changes_in_excluded_folders_and_new_files() {
        let root = std::env::temp_dir().join(format!("oxide-watch-hidden-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::create_dir_all(root.join("node_modules")).unwrap();
        std::fs::create_dir_all(root.join("target")).unwrap();
        let root = root.canonicalize().unwrap();
        let wanted = Wanted::default();
        *wanted.write().unwrap() = vec![root.join("node_modules")];
        let (wake_tx, woken) = channel();
        let watch = Watch::start(
            &root,
            vec!["node_modules".into(), "target".into()],
            Default::default(),
            wanted,
            move || {
                let _ = wake_tx.send(());
            },
        )
        .unwrap();
        std::thread::sleep(Duration::from_millis(300));
        while woken.try_recv().is_ok() {}
        let _ = watch.take();
        std::fs::create_dir_all(root.join("node_modules/lib")).unwrap();
        std::fs::write(root.join("node_modules/lib/index.d.ts"), "x").unwrap();
        std::fs::write(root.join("target/out"), "x").unwrap();
        std::fs::write(root.join("src/new.ts"), "x").unwrap();
        let typings = root.join("node_modules/lib/index.d.ts");
        let new = root.join("src/new.ts");
        let mut got = Vec::new();
        for _ in 0..50 {
            if woken.recv_timeout(Duration::from_millis(100)).is_ok() {
                got.extend(watch.take());
                let has = |p: &PathBuf| {
                    got.iter()
                        .any(|b| b.hidden.contains(p) || b.paths.contains(p))
                };
                if has(&typings) && has(&new) {
                    break;
                }
            }
        }
        assert!(
            got.iter()
                .any(|b| b.hidden.contains(&typings) && b.created.contains(&typings))
        );
        assert!(
            got.iter()
                .any(|b| b.paths.contains(&new) && b.created.contains(&new))
        );
        assert!(
            got.iter().all(|b| {
                b.paths
                    .iter()
                    .chain(&b.hidden)
                    .all(|p| !p.starts_with(root.join("target")))
            }),
            "no server's watchers reach it"
        );
        assert!(
            got.iter().all(|b| b
                .paths
                .iter()
                .all(|p| !p.starts_with(root.join("node_modules")))),
            "the Project view and the index still ignore them"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn reports_changes_and_rescans_when_files_come_and_go() {
        let root = std::env::temp_dir().join(format!("oxide-watch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::create_dir_all(root.join("target")).unwrap();
        std::fs::write(root.join("src/a.rs"), "a").unwrap();
        // FSEvents reports canonical paths (/private/var/… on macOS).
        let root = root.canonicalize().unwrap();
        let (wake_tx, woken) = channel();
        let watch = Watch::start(
            &root,
            vec!["target".into()],
            Default::default(),
            Wanted::default(),
            move || {
                let _ = wake_tx.send(());
            },
        )
        .unwrap();
        // FSEvents may report events from just before the stream started.
        std::thread::sleep(Duration::from_millis(300));
        while woken.try_recv().is_ok() {}
        let _ = watch.take();
        std::fs::write(root.join("src/b.rs"), "b").unwrap();
        std::fs::write(root.join("target/out"), "x").unwrap();
        let mut got = Vec::new();
        for _ in 0..50 {
            if woken.recv_timeout(Duration::from_millis(100)).is_ok() {
                got.extend(watch.take());
                if got.iter().any(|b| b.paths.contains(&root.join("src/b.rs"))) {
                    break;
                }
            }
        }
        let b = got
            .iter()
            .find(|b| b.paths.contains(&root.join("src/b.rs")))
            .expect("a batch with the new file");
        let (tree, files) = b.rescan.as_ref().expect("a new file rescans");
        assert!(files.contains(&"src/b.rs".to_string()));
        assert!(tree.nodes.iter().any(|n| &*n.name == "b.rs"));
        assert!(
            got.iter()
                .all(|b| b.paths.iter().all(|p| !p.starts_with(root.join("target")))),
            "excluded folders are ignored"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
