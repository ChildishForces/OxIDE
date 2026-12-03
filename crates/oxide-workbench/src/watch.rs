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
//! itself when the client doesn't offer to.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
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
    /// form); a rescan reads the tree with `rules` (D-382). `wake` is
    /// called (on the debounce thread) when a batch is ready.
    pub fn start(
        root: &Path,
        excluded: Vec<String>,
        rules: oxide_ui::tree::ScanRules,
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
                        let kept: Vec<PathBuf> = e
                            .paths
                            .into_iter()
                            .filter(|p| !is_excluded(&root, p, &excluded))
                            .collect();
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
                    if paths.is_empty() && !structural && !vcs {
                        continue;
                    }
                    paths.sort();
                    paths.dedup();
                    let rescan = structural.then(|| {
                        let tree = FileTree::scan_rules(&root, &rules).unwrap_or_else(|_| {
                            FileTree::scan_with(&root, &[]).unwrap_or(empty(&root))
                        });
                        (tree, crate::search::walk(&root, &excluded))
                    });
                    if tx.send(Batch { paths, rescan }).is_err() {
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
