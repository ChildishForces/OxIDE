//! The index on its own thread: it loads the saved index (and brings it
//! up to date) or builds one, then takes changed paths as they come,
//! merging the overlay when it's big and saving a while after changes
//! stop (and on the way out). Searches ask it through a [`Handle`] on
//! their own threads; until it's ready they get `None` and read every
//! file.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use crate::grams::Scratch;
use crate::index::Index;
use crate::plan::Q;
use crate::walk;

/// Saved this long after changes stop.
const SAVE_AFTER: Duration = Duration::from_secs(10);

/// A search's view of the index.
#[derive(Clone, Default)]
pub struct Handle(Arc<RwLock<Option<Index>>>);

impl Handle {
    /// The files that can meet `q`: `None` while there's no index yet,
    /// `Some(None)` if `q` narrows nothing.
    pub fn candidates(&self, q: &Q) -> Option<Option<Vec<PathBuf>>> {
        let index = self.0.read().ok()?;
        Some(index.as_ref()?.candidates(q))
    }

    pub fn ready(&self) -> bool {
        self.0.read().is_ok_and(|i| i.is_some())
    }
}

enum Cmd {
    Changed(Vec<PathBuf>),
    Stop,
}

/// Progress while building: files read and the total.
#[derive(Default)]
struct Progress {
    done: AtomicUsize,
    total: AtomicUsize,
    busy: AtomicBool,
}

pub struct IndexService {
    handle: Handle,
    tx: Sender<Cmd>,
    progress: Arc<Progress>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl IndexService {
    /// Index `root` (leaving out folders named in `excluded`), keeping it
    /// in `store` if given. `wake` is called (on other threads) when it's
    /// ready and now and then while it builds.
    pub fn start(
        root: PathBuf,
        excluded: Vec<String>,
        store: Option<PathBuf>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let handle = Handle::default();
        let progress = Arc::new(Progress::default());
        progress.busy.store(true, Ordering::Relaxed);
        let (tx, rx) = channel();
        let (h, p) = (handle.clone(), progress.clone());
        let thread = std::thread::Builder::new()
            .name("trigram-index".into())
            .spawn(move || run(root, excluded, store, h, p, rx, wake))
            .ok();
        Self {
            handle,
            tx,
            progress,
            thread,
        }
    }

    pub fn handle(&self) -> Handle {
        self.handle.clone()
    }

    /// These paths changed on disk (files or folders).
    pub fn changed(&self, paths: Vec<PathBuf>) {
        if !paths.is_empty() {
            let _ = self.tx.send(Cmd::Changed(paths));
        }
    }

    /// While it builds (or checks a saved index): files done, of how many.
    pub fn progress(&self) -> Option<(usize, usize)> {
        let p = &self.progress;
        p.busy.load(Ordering::Relaxed).then(|| {
            (
                p.done.load(Ordering::Relaxed),
                p.total.load(Ordering::Relaxed),
            )
        })
    }
}

impl Drop for IndexService {
    /// Stop it, saving first if it changed.
    fn drop(&mut self) {
        let _ = self.tx.send(Cmd::Stop);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn save(index: &Index, store: &Option<PathBuf>) {
    if let Some(path) = store
        && let Err(e) = index.save(path)
    {
        eprintln!("can't save the index to {}: {e}", path.display());
    }
}

fn run(
    root: PathBuf,
    excluded: Vec<String>,
    store: Option<PathBuf>,
    handle: Handle,
    progress: Arc<Progress>,
    rx: Receiver<Cmd>,
    wake: Arc<dyn Fn() + Send + Sync>,
) {
    // Wake the UI now and then while busy, for the progress bar.
    let ticker = {
        let (p, w) = (progress.clone(), wake.clone());
        std::thread::spawn(move || {
            while p.busy.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(250));
                w();
            }
        })
    };
    let started = Instant::now();
    let files = walk(&root, &excluded);
    progress.total.store(files.len(), Ordering::Relaxed);
    let mut scratch = Scratch::default();
    let cancel = AtomicBool::new(false);
    let loaded = store
        .as_deref()
        .and_then(|p| Index::load(p, &root, &excluded));
    let how = if loaded.is_some() { "loaded" } else { "built" };
    let index = match loaded {
        Some(mut index) => {
            index.reconcile(&files, &mut scratch);
            Some(index)
        }
        None => Index::build(&root, files, excluded, &progress.done, &cancel),
    };
    let Some(mut index) = index else {
        progress.busy.store(false, Ordering::Relaxed);
        return;
    };
    if index.needs_compaction() {
        index.compact();
    }
    if std::env::var_os("OXIDE_TRACE_INDEX").is_some() {
        eprintln!(
            "index {how}: {} files in {:?}",
            index.len(),
            started.elapsed()
        );
    }
    save(&index, &store);
    *handle.0.write().unwrap() = Some(index);
    progress.busy.store(false, Ordering::Relaxed);
    let _ = ticker.join();
    wake();

    let mut dirty = false;
    let mut last_change = Instant::now();
    loop {
        match rx.recv_timeout(SAVE_AFTER) {
            Ok(Cmd::Changed(mut paths)) => {
                // Take every batch waiting.
                let mut stop = false;
                while let Ok(c) = rx.try_recv() {
                    match c {
                        Cmd::Changed(more) => paths.extend(more),
                        Cmd::Stop => stop = true,
                    }
                }
                paths.sort();
                paths.dedup();
                if let Some(index) = handle.0.write().unwrap().as_mut() {
                    for p in &paths {
                        index.update(p, &mut scratch);
                    }
                    if index.needs_compaction() {
                        index.compact();
                    }
                }
                dirty = true;
                last_change = Instant::now();
                if stop {
                    break;
                }
            }
            Ok(Cmd::Stop) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                if dirty && last_change.elapsed() >= SAVE_AFTER {
                    if let Some(index) = handle.0.read().unwrap().as_ref() {
                        save(index, &store);
                    }
                    dirty = false;
                }
            }
        }
    }
    if dirty && let Some(index) = handle.0.read().unwrap().as_ref() {
        save(index, &store);
    }
}

/// Where a project's index lives under the app's data folder.
pub fn store_in(project_dir: &Path) -> PathBuf {
    project_dir.join("trigrams.idx")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::plan;

    #[test]
    fn builds_in_the_background_then_follows_changes_and_saves() {
        let root = std::env::temp_dir().join(format!("oxide-index-svc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/a.rs"), "fn fetch() {}\n").unwrap();
        let store = root.join("state/trigrams.idx");
        let wait_ready = |s: &IndexService| {
            for _ in 0..500 {
                if s.handle().ready() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("not ready");
        };
        let fetch = plan("fetch", false, false);
        {
            let s = IndexService::start(
                root.clone(),
                vec!["state".into()],
                Some(store.clone()),
                Arc::new(|| {}),
            );
            wait_ready(&s);
            assert_eq!(
                s.handle().candidates(&fetch),
                Some(Some(vec![root.join("src/a.rs")]))
            );
            std::fs::write(root.join("src/b.rs"), "fetch()\n").unwrap();
            s.changed(vec![root.join("src/b.rs")]);
            let mut got = None;
            for _ in 0..200 {
                got = s.handle().candidates(&fetch).flatten();
                if got.as_ref().is_some_and(|g| g.len() == 2) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            assert_eq!(got.unwrap().len(), 2, "the change is in");
        }
        // Dropped: saved. A new one loads it.
        assert!(store.exists());
        let s = IndexService::start(
            root.clone(),
            vec!["state".into()],
            Some(store),
            Arc::new(|| {}),
        );
        wait_ready(&s);
        assert_eq!(s.handle().candidates(&fetch).flatten().unwrap().len(), 2);
        drop(s);
        let _ = std::fs::remove_dir_all(&root);
    }
}
