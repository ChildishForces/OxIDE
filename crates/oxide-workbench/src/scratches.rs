//! Scratch files (S12), as IntelliJ's: File ▸ New ▸ Scratch File (⇧⌘N)
//! asks for a language (those used lately first) and opens a new file of
//! it, `scratch.<ext>`, then `scratch_1.<ext>`, `scratch_2.<ext>`…
//!
//! - **Where:** the data folder's `scratches/` (`state::scratches_dir`),
//!   outside every project and shared by all of them, as IntelliJ keeps
//!   them in its configuration folder; a headless snapshot without
//!   `OXIDE_STATE_DIR` gets a temporary folder, never the real one.
//! - **The Project view** shows them after the project as IntelliJ's
//!   **Scratches and Consoles ▸ Scratches** (`FileTree::mount`): open,
//!   rename, delete, move, copy them as any file; a folder made there
//!   groups them. Mounted again when the folder changes (a watcher) and
//!   whenever the project's tree is replaced (a rescan), never per frame.
//! - **A scratch is a file of its language:** its highlighting, its
//!   commands, and its language server where one is running (servers
//!   serve files outside their project, D-082).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use notify::Watcher as _;
use oxide_ui::kit::Action;
use oxide_ui::kit::WidgetTree;
use oxide_ui::tree::{FileTree, ScanRules, TreeView};

/// File ▸ New ▸ Scratch File (⇧⌘N).
pub const NEW_SCRATCH: Action = Action::new("ide.newScratchFile");

/// The Project view's node, and the folder in it.
pub const TOP: &str = "Scratches and Consoles";
/// The Project view's node of the project's libraries (S25).
pub const LIBRARIES: &str = "External Libraries";
pub const SCRATCHES: &str = "Scratches";

/// Plain text, always offered.
pub const PLAIN_TEXT: (&str, &str) = ("Plain Text", "txt");

/// How many languages are remembered as used lately.
const RECENT_MAX: usize = 5;

/// The name of the next scratch of extension `ext` in `dir`: IntelliJ's
/// `scratch.ext`, then `scratch_1.ext`, `scratch_2.ext`…
pub fn next_path(dir: &Path, ext: &str) -> PathBuf {
    let name = |n: usize| {
        let stem = if n == 0 {
            "scratch".to_string()
        } else {
            format!("scratch_{n}")
        };
        if ext.is_empty() {
            stem
        } else {
            format!("{stem}.{ext}")
        }
    };
    (0..)
        .map(|n| dir.join(name(n)))
        .find(|p| !p.exists())
        .expect("a free name")
}

/// Make a new scratch of extension `ext` with `text` in `dir` (made if
/// missing). Its path.
pub fn create(dir: &Path, ext: &str, text: &str) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let path = next_path(dir, ext);
    std::fs::write(&path, text)?;
    Ok(path)
}

/// Show `dir`'s scratches in a project's tree, after the project:
/// Scratches and Consoles ▸ Scratches ▸ the files.
pub fn mount(t: &mut FileTree, dir: &Path, rules: &ScanRules) {
    let top = t.mount(TOP, dir, None, false, rules);
    t.mount(SCRATCHES, dir, Some(top), true, rules);
}

/// The languages New Scratch File offers: those used lately first (by
/// extension, newest first), then every other by title; Plain Text among
/// them. Titles and extensions.
pub fn choices(types: &[(String, &'static str)], recent: &[String]) -> Vec<(String, String)> {
    let mut all: Vec<(String, String)> = types
        .iter()
        .map(|(t, e)| (t.clone(), e.to_string()))
        .collect();
    if !all.iter().any(|(_, e)| e == PLAIN_TEXT.1) {
        all.push((PLAIN_TEXT.0.to_string(), PLAIN_TEXT.1.to_string()));
    }
    all.sort_by_key(|(t, _)| t.to_lowercase());
    let mut out: Vec<(String, String)> = recent
        .iter()
        .filter_map(|r| all.iter().find(|(_, e)| e == r).cloned())
        .collect();
    out.extend(all.into_iter().filter(|(_, e)| !recent.contains(e)));
    out
}

/// `ext` used now: first of the recent ones.
pub fn used(recent: &mut Vec<String>, ext: &str) {
    recent.retain(|e| e != ext);
    recent.insert(0, ext.to_string());
    recent.truncate(RECENT_MAX);
}

/// Where the languages used lately are kept: beside the scratches.
fn recent_file(dir: &Path) -> Option<PathBuf> {
    Some(dir.parent()?.join("scratches.json"))
}

pub fn load_recent(dir: &Path) -> Vec<String> {
    recent_file(dir)
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| {
            v["recent"].as_array().map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect()
            })
        })
        .unwrap_or_default()
}

pub fn save_recent(dir: &Path, recent: &[String]) {
    if let Some(f) = recent_file(dir) {
        let _ = std::fs::write(f, serde_json::json!({ "recent": recent }).to_string());
    }
}

/// Watches the scratches' folder: a change (another window's new
/// scratch, a file manager's rename) mounts it again.
pub struct Watch {
    _watcher: notify::RecommendedWatcher,
    changed: Arc<AtomicBool>,
}

impl Watch {
    pub fn new(dir: &Path, wake: Box<dyn Fn() + Send>) -> Option<Self> {
        std::fs::create_dir_all(dir).ok()?;
        let changed = Arc::new(AtomicBool::new(false));
        let flag = changed.clone();
        let mut w = notify::recommended_watcher(move |e: notify::Result<notify::Event>| {
            if let Ok(e) = e
                && !matches!(e.kind, notify::EventKind::Access(_))
                && !flag.swap(true, Ordering::AcqRel)
            {
                wake();
            }
        })
        .ok()?;
        w.watch(dir, notify::RecursiveMode::Recursive).ok()?;
        Some(Self {
            _watcher: w,
            changed,
        })
    }

    /// Whether the folder changed since last asked.
    pub fn take(&self) -> bool {
        self.changed.swap(false, Ordering::AcqRel)
    }
}

/// The workbench's scratch state.
#[derive(Default)]
pub struct Scratches {
    /// The folder, where not the data folder's (tests).
    pub dir_override: Option<PathBuf>,
    /// Bumped when the folder's contents change.
    pub generation: u64,
    /// What the Project view's mount was made for: the generation, the
    /// project tree's, and the scope shown.
    pub mounted_for: Option<(u64, u64, Option<String>, u64)>,
    /// Bumped when the profiles' libraries may have changed (S25).
    pub libraries_gen: u64,
    /// New Scratch File's popup: its rows' titles and extensions.
    pub popup: Option<(crate::list_popup::ListPopup, Vec<(String, String)>)>,
    /// Extensions used lately, newest first.
    pub recent: Option<Vec<String>>,
    /// The folder, found once (it asks the disk).
    found: std::cell::OnceCell<Option<PathBuf>>,
    pub watch: Option<Watch>,
}

impl Scratches {
    /// The folder scratches go in (none in tests unless set).
    pub fn dir(&self) -> Option<PathBuf> {
        if self.dir_override.is_some() {
            return self.dir_override.clone();
        }
        if cfg!(test) {
            return None;
        }
        self.found.get_or_init(crate::state::scratches_dir).clone()
    }

    /// Whether `path` is a scratch (or the folder of them).
    pub fn holds(&self, path: &Path) -> bool {
        self.dir().is_some_and(|d| path.starts_with(d))
    }

    pub fn recent(&mut self) -> &mut Vec<String> {
        let dir = self.dir();
        self.recent
            .get_or_insert_with(|| dir.map(|d| load_recent(&d)).unwrap_or_default())
    }
}

// ── The workbench's side ────────────────────────────────────────────────

impl crate::Workbench {
    /// New Scratch File (⇧⌘N): the languages to choose from, those used
    /// lately first.
    pub(crate) fn show_new_scratch(&mut self, tree: &mut WidgetTree) {
        if self.scratches.dir().is_none() {
            return;
        }
        if let Some((p, _)) = self.scratches.popup.take() {
            p.close(tree);
        }
        let types = crate::language::file_type_choices();
        let recent = self.scratches.recent().clone();
        let kinds = choices(&types, &recent);
        let rows = kinds
            .iter()
            .map(|(title, ext)| crate::list_popup::Row {
                name: title.clone(),
                detail: String::new(),
                icon: Some(self.file_icon(Path::new(&format!("scratch.{ext}")))),
            })
            .collect();
        let width = tree.root().map_or(1200.0, |r| tree.frame(r).w);
        let popup = crate::list_popup::ListPopup::show(tree, "New Scratch File", rows, 0, width);
        self.scratches.popup = Some((popup, kinds));
    }

    /// New Scratch File's choice: a new scratch of that language, opened.
    pub(crate) fn run_scratch_popup(&mut self, tree: &mut WidgetTree) {
        let Some((popup, kinds)) = &mut self.scratches.popup else {
            return;
        };
        match popup.take(tree) {
            Ok(None) => {}
            Err(()) => self.scratches.popup = None,
            Ok(Some(i)) => {
                let ext = kinds.get(i).map(|(_, e)| e.clone());
                self.scratches.popup = None;
                if let Some(ext) = ext {
                    self.new_scratch(tree, &ext, "");
                }
            }
        }
    }

    /// Make a scratch of extension `ext` holding `text` and open it (a
    /// language's own New ▸ … scratch too). Its path.
    pub fn new_scratch(&mut self, tree: &mut WidgetTree, ext: &str, text: &str) -> Option<PathBuf> {
        let dir = self.scratches.dir()?;
        match create(&dir, ext, text) {
            Ok(path) => {
                used(self.scratches.recent(), ext);
                let recent = self.scratches.recent().clone();
                save_recent(&dir, &recent);
                self.scratches.generation += 1;
                if let Err(e) = self.open(tree, &path) {
                    self.notice = Some(format!("Can't open {}: {e}", path.display()));
                }
                Some(path)
            }
            Err(e) => {
                self.notice = Some(format!("Couldn't make a scratch file: {e}"));
                None
            }
        }
    }

    /// The Project view's Scratches and Consoles: mounted again when the
    /// folder changed or the project's tree was replaced; not in a
    /// scope's view. Nothing asked of the disk unless one of those did.
    pub(crate) fn sync_scratches(&mut self, tree: &mut WidgetTree) {
        let Some(dir) = self.scratches.dir() else {
            return;
        };
        if self.scratches.watch.is_none()
            && let Some(w) = &self.waker
        {
            let w = w.clone();
            self.scratches.watch = Watch::new(&dir, Box::new(move || w.wake()));
        }
        if self.scratches.watch.as_ref().is_some_and(Watch::take) {
            self.scratches.generation += 1;
        }
        let key = (
            self.scratches.generation,
            self.pv.generation,
            self.pv.scope_view.clone(),
            self.scratches.libraries_gen,
        );
        if self.scratches.mounted_for.as_ref() == Some(&key) {
            return;
        }
        self.scratches.mounted_for = Some(key);
        if self.pv.scope_view.is_some() {
            return;
        }
        let rules = self.folders.rules();
        // The project's libraries (S25), read now (the project's tree or
        // its profiles changed).
        let libraries: Vec<(String, PathBuf)> = self
            .library_sources
            .iter()
            .flat_map(|f| f(&self.settings))
            .filter(|(_, p)| p.is_dir())
            .collect();
        for v in self.project_trees(tree) {
            if let Some(t) = tree.get_mut_quiet::<TreeView>(v) {
                let mut new = t.tree.pruned(&|_, _| false);
                mount(&mut new, &dir, &rules);
                if let Some((_, first)) = libraries.first() {
                    let top = new.mount(
                        LIBRARIES,
                        first.parent().unwrap_or(first),
                        None,
                        false,
                        &rules,
                    );
                    for (name, path) in &libraries {
                        new.mount_unloaded(name, path, Some(top), &rules);
                    }
                }
                t.set_mount_icon(Some(oxide_ui::icons::scratches().clone()));
                t.set_tree(new);
                let f = tree.frame(v);
                tree.invalidate(f);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_count_up_as_intellij_does() {
        let dir = std::env::temp_dir().join(format!("oxide-scratch-names-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let a = create(&dir, "http", "").unwrap();
        let b = create(&dir, "http", "GET x").unwrap();
        let c = create(&dir, "rs", "").unwrap();
        assert_eq!(a.file_name().unwrap(), "scratch.http");
        assert_eq!(b.file_name().unwrap(), "scratch_1.http");
        assert_eq!(c.file_name().unwrap(), "scratch.rs");
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "GET x");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn recent_languages_come_first() {
        let types = vec![
            ("Rust".to_string(), "rs"),
            ("HTTP Request".to_string(), "http"),
            ("JSON".to_string(), "json"),
        ];
        let mut recent = Vec::new();
        used(&mut recent, "json");
        used(&mut recent, "http");
        let c = choices(&types, &recent);
        let exts: Vec<&str> = c.iter().map(|(_, e)| e.as_str()).collect();
        assert_eq!(exts, ["http", "json", "txt", "rs"]);
        assert_eq!(c[2].0, "Plain Text");
    }
}
