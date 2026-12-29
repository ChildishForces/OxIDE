//! What OxIDE remembers between launches (D-105), in the app's data
//! folder, never in the project:
//! - `projects/<hash>/workspace.json`: a project's open tabs (with each
//!   caret and scroll position), the active tab, and the tool-window
//!   layout (which is open in each area, and the areas' sizes);
//! - `projects/<hash>/window.json`: where its window was, and its size;
//! - `recent.json`: recently opened projects, newest first.
//!
//! Files are written whole to a temporary name and renamed into place, so
//! a crash mid-write never leaves half a file. Anything unreadable is
//! ignored (the IDE opens as if fresh).

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// How many recent projects to keep.
const RECENT_MAX: usize = 20;

/// The app's data folder: macOS `~/Library/Application Support/OxIDE`,
/// Linux `$XDG_DATA_HOME/oxide` (or `~/.local/share/oxide`), Windows
/// `%APPDATA%\OxIDE`. `OXIDE_STATE_DIR` overrides it (tests, snapshots).
pub fn data_dir() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(d) = TEST_DATA_DIR.with(|d| d.borrow().clone()) {
        return Some(d);
    }
    if let Some(d) = std::env::var_os("OXIDE_STATE_DIR") {
        return Some(PathBuf::from(d));
    }
    // The workbench's tests never write the real data folder (the
    // workspace state of their scratch projects, the docs' index).
    if cfg!(test) {
        return Some(std::env::temp_dir().join(format!("oxide-test-state-{}", std::process::id())));
    }
    platform_dir()
}

#[cfg(test)]
thread_local! {
    /// A test's own data folder, for this thread only: setting
    /// `OXIDE_STATE_DIR` instead would move every test's that runs
    /// meanwhile (a save landing in one folder, its read in another).
    static TEST_DATA_DIR: std::cell::RefCell<Option<PathBuf>> = const {
        std::cell::RefCell::new(None)
    };
}

/// Run `f` with the data folder an empty `dir` of this test's own
/// (removed before and after), on this thread only.
#[cfg(test)]
pub(crate) fn with_test_data_dir<T>(dir: &Path, f: impl FnOnce() -> T) -> T {
    let _ = std::fs::remove_dir_all(dir);
    TEST_DATA_DIR.with(|d| *d.borrow_mut() = Some(dir.to_path_buf()));
    let out = f();
    TEST_DATA_DIR.with(|d| *d.borrow_mut() = None);
    let _ = std::fs::remove_dir_all(dir);
    out
}

static EPHEMERAL_CACHE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Keep caches (downloaded answers) in a temporary folder of this run's,
/// not the data folder: a headless snapshot without `OXIDE_STATE_DIR`
/// (D-728).
pub fn use_ephemeral_cache() {
    let _ = EPHEMERAL_CACHE
        .set(std::env::temp_dir().join(format!("oxide-cache-{}", std::process::id())));
}

/// Where caches go: the data folder's `cache/` (a temporary folder after
/// [`use_ephemeral_cache`]).
pub fn cache_dir() -> Option<PathBuf> {
    if let Some(d) = EPHEMERAL_CACHE.get() {
        return Some(d.clone());
    }
    data_dir().map(|d| d.join("cache"))
}

/// A folder of a project's own in the data folder (D-801: a request
/// file's responses), outside the project; a temporary one after
/// [`use_ephemeral_cache`] (a snapshot never writes the real one).
pub fn project_files_dir(root: &Path, name: &str) -> Option<PathBuf> {
    if EPHEMERAL_CACHE.get().is_some() {
        return Some(
            std::env::temp_dir()
                .join(format!("oxide-project-files-{}", std::process::id()))
                .join(format!("{:016x}", fnv(&root.to_string_lossy())))
                .join(name),
        );
    }
    project_dir(root).map(|d| d.join(name))
}

/// Where scratch files are kept (S12): the data folder's `scratches/`,
/// outside every project and shared by all of them, as IntelliJ keeps
/// them in its configuration folder; a temporary folder of this run's
/// after [`use_ephemeral_cache`] (a headless snapshot without
/// `OXIDE_STATE_DIR`), so a snapshot never writes the real one.
///
/// Made if missing, and its real path (no symbolic links: `/tmp` is
/// `/private/tmp` on macOS), as files opened are named.
pub fn scratches_dir() -> Option<PathBuf> {
    let d = if EPHEMERAL_CACHE.get().is_some() {
        std::env::temp_dir().join(format!("oxide-scratches-{}", std::process::id()))
    } else {
        data_dir()?.join("scratches")
    };
    let _ = std::fs::create_dir_all(&d);
    Some(std::fs::canonicalize(&d).unwrap_or(d))
}

/// Where scratch files are, without making the folder (to ask whether a
/// file is one: nothing is written to answer it).
pub fn scratches_path() -> Option<PathBuf> {
    let d = if EPHEMERAL_CACHE.get().is_some() {
        std::env::temp_dir().join(format!("oxide-scratches-{}", std::process::id()))
    } else {
        data_dir()?.join("scratches")
    };
    Some(std::fs::canonicalize(&d).unwrap_or(d))
}

#[cfg(target_os = "macos")]
fn platform_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join("Library/Application Support/OxIDE"))
}

#[cfg(target_os = "windows")]
fn platform_dir() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("OxIDE"))
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn platform_dir() -> Option<PathBuf> {
    match std::env::var_os("XDG_DATA_HOME") {
        Some(d) if !d.is_empty() => Some(PathBuf::from(d).join("oxide")),
        _ => Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/share/oxide")),
    }
}

/// FNV-1a: a stable name for a project's folder (std's hasher may change
/// between Rust releases).
fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf29ce484222325, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100000001b3)
    })
}

fn workspace_file(dir: &Path, root: &Path) -> PathBuf {
    project_dir_in(dir, root).join("workspace.json")
}

fn project_dir_in(dir: &Path, root: &Path) -> PathBuf {
    dir.join("projects")
        .join(format!("{:016x}", fnv(&root.to_string_lossy())))
}

/// A project's stable key: its folder's FNV hash, as its folder in the
/// app's data is named (the mobile companion's project id, ADR 0026).
pub fn project_key(root: &Path) -> String {
    format!("{:016x}", fnv(&root.to_string_lossy()))
}

/// A project's own folder in the app's data (its workspace, its index).
pub fn project_dir(root: &Path) -> Option<PathBuf> {
    Some(project_dir_in(&data_dir()?, root))
}

/// Write `value` to `path` atomically.
fn write(path: &Path, value: &Value) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(value)?)?;
    std::fs::rename(tmp, path)
}

fn read(path: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// One open tab: its file and where you were in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Tab {
    pub path: PathBuf,
    /// The caret: line, UTF-16 column (an LSP position: survives
    /// re-encoding and matches `go_to`).
    pub caret: (u32, u32),
    /// Vertical scroll, logical px.
    pub scroll_y: f32,
}

/// A project's remembered state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Workspace {
    pub tabs: Vec<Tab>,
    pub active: Option<usize>,
    /// Per area (left, bottom, right, left split, right split, bottom
    /// right; D-394): the tool window shown, if any.
    pub shown: [Option<String>; 6],
    /// Per area: the pane's size when open (logical px); the left split's
    /// is its share of the column (0 to 1, D-222).
    pub sizes: [Option<f32>; 6],
    /// Each tool window's own size when open (logical px), by its id
    /// without `toolwindow.` (D-1142): what its area takes when it shows.
    pub window_sizes: std::collections::BTreeMap<String, f32>,
    /// The editors' minimap was hidden (D-147), from before it became a
    /// setting (D-160): read once to carry it over, no longer written.
    pub minimap: Option<bool>,
    /// The project's setting overrides (ADR 0008).
    pub settings: std::collections::BTreeMap<String, Value>,
    /// What they were when last shared, while a change to them couldn't be
    /// written to the project's shared file (D-1798565681).
    pub settings_shared: Option<std::collections::BTreeMap<String, Value>>,
    /// Run configurations not shared with the project, the temporary ones
    /// and the selection (ADR 0010).
    pub run: Value,
    /// Breakpoints and watches (D-180).
    pub debug: Value,
    /// Secondary windows' frames by name (`[x, y, w, h]`, screen logical
    /// px; ADR 0013): where the user last put them.
    pub windows: Value,
    /// Collapsed folds per file (D-214), (first line, last line).
    pub folds: std::collections::BTreeMap<PathBuf, Vec<(usize, usize)>>,
    /// Tool windows moved from where they start (D-241): id → side
    /// (`left`, `left_split`, `bottom`, `right`).
    pub anchors: std::collections::BTreeMap<String, String>,
    /// Tool windows' view modes (D-917): `modes` (id → mode), `frames`
    /// (id → `[x, y, w, h]`, window px) and `shown` (the floating ones
    /// showing).
    pub view_modes: Value,
    /// Files shown lately, most recent first (D-251).
    pub recent: Vec<PathBuf>,
    /// Bookmarked lines (D-251), (file, 0-based line).
    pub bookmarks: Vec<(PathBuf, usize)>,
    /// Their mnemonics (D-905), (character, file, line).
    pub mnemonics: Vec<(char, PathBuf, usize)>,
    /// Their descriptions (S19), (file, line, text).
    pub bookmark_notes: Vec<(PathBuf, usize, String)>,
    /// The Branches popup's favorites, recent branches, options and
    /// expansion (D-318).
    pub branches: Value,
    /// Folders marked (Mark Directory as, D-382): path from the root →
    /// kind, or `none`.
    pub folders: Value,
    /// Tool windows' ids in stripe order (D-383): left stripe top to
    /// bottom, then the right.
    pub stripes: Vec<String>,
    /// Files' highlighting levels (S19): path → `all`, `errors` or `off`;
    /// files not listed show all.
    pub problem_levels: Value,
    /// The Project view's (S13): local scopes and file colours, file type
    /// overrides.
    pub project_view: Value,
    /// The Terminal's sessions (S12): their names, shells and folders,
    /// started again when it next shows.
    pub terminal: Value,
    /// The editor groups' arrangement (S23): splits and each group's
    /// files; and editor windows, their frames and arrangements.
    pub editor_layout: Value,
    pub editor_windows: Value,
    /// Bookmark lists (S23): their names, and which list each bookmark not
    /// in the default one is in.
    pub bookmark_lists: Value,
}

/// Bookmarks as the workspace keeps them: file and line, and the
/// mnemonic and description of those that have them.
pub type Bookmarks = (
    Vec<(PathBuf, usize)>,
    Vec<(char, PathBuf, usize)>,
    Vec<(PathBuf, usize, String)>,
);

/// The bookmarks as JSON (also a branch's, S19).
pub fn bookmarks_json(
    bookmarks: &[(PathBuf, usize)],
    mnemonics: &[(char, PathBuf, usize)],
    notes: &[(PathBuf, usize, String)],
) -> Value {
    bookmarks
        .iter()
        .map(|(p, l)| {
            let mut b = json!({ "path": p.to_string_lossy(), "line": l });
            if let Some((c, ..)) = mnemonics.iter().find(|(_, q, m)| q == p && m == l) {
                b["mnemonic"] = json!(c.to_string());
            }
            if let Some((.., d)) = notes.iter().find(|(q, m, _)| q == p && m == l) {
                b["description"] = json!(d);
            }
            b
        })
        .collect()
}

/// [`bookmarks_json`]'s bookmarks back.
pub fn bookmarks_from_json(v: &Value) -> Bookmarks {
    let mut out: Bookmarks = Default::default();
    for b in v.as_array().into_iter().flatten() {
        let (Some(p), Some(l)) = (b["path"].as_str(), b["line"].as_u64()) else {
            continue;
        };
        let (p, l) = (PathBuf::from(p), l as usize);
        if let Some(c) = b["mnemonic"].as_str().and_then(|m| m.chars().next()) {
            out.1.push((c, p.clone(), l));
        }
        if let Some(d) = b["description"].as_str() {
            out.2.push((p.clone(), l, d.to_string()));
        }
        out.0.push((p, l));
    }
    out
}

impl Workspace {
    pub fn to_json(&self, root: &Path) -> Value {
        json!({
            "version": 1,
            "root": root.to_string_lossy(),
            "tabs": self.tabs.iter().map(|t| json!({
                "path": t.path.to_string_lossy(),
                "line": t.caret.0,
                "column": t.caret.1,
                "scroll_y": t.scroll_y,
            })).collect::<Vec<_>>(),
            "active": self.active,
            "tool_windows": {
                "shown": self.shown,
                "sizes": self.sizes,
                "anchors": self.anchors,
                "view_modes": self.view_modes,
                "window_sizes": self.window_sizes,
            },
            "settings": self.settings,
            "settings_shared": self.settings_shared,
            "run": self.run,
            "debug": self.debug,
            "windows": self.windows,
            "folds": self.folds.iter().map(|(p, f)| {
                (p.to_string_lossy().into_owned(), json!(f))
            }).collect::<serde_json::Map<_, _>>(),
            "recent": self.recent.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>(),
            "bookmarks": bookmarks_json(&self.bookmarks, &self.mnemonics, &self.bookmark_notes),
            "branches": self.branches,
            "folders": self.folders,
            "stripes": self.stripes,
            "problem_levels": self.problem_levels,
            "project_view": self.project_view,
            "terminal": self.terminal,
            "editor_layout": self.editor_layout,
            "editor_windows": self.editor_windows,
            "bookmark_lists": self.bookmark_lists,
        })
    }

    /// From saved JSON; `None` if it's for another folder (a hash
    /// collision) or not ours.
    pub fn from_json(v: &Value, root: &Path) -> Option<Self> {
        if v["root"].as_str()? != root.to_string_lossy() {
            return None;
        }
        let marks = bookmarks_from_json(&v["bookmarks"]);
        let tabs = v["tabs"]
            .as_array()?
            .iter()
            .filter_map(|t| {
                Some(Tab {
                    path: PathBuf::from(t["path"].as_str()?),
                    caret: (t["line"].as_u64()? as u32, t["column"].as_u64()? as u32),
                    scroll_y: t["scroll_y"].as_f64().unwrap_or(0.0) as f32,
                })
            })
            .collect();
        let map = |v: &Value| {
            let all = v.as_object()?.iter();
            Some(all.map(|(k, v)| (k.clone(), v.clone())).collect())
        };
        let tw = &v["tool_windows"];
        // Four areas before D-394: the two new ones read as none.
        let areas = |key: &str| -> [Value; 6] {
            let a = tw[key].as_array();
            [0, 1, 2, 3, 4, 5].map(|i| a.and_then(|a| a.get(i)).cloned().unwrap_or(Value::Null))
        };
        Some(Self {
            tabs,
            active: v["active"].as_u64().map(|a| a as usize),
            shown: areas("shown").map(|s| s.as_str().map(str::to_string)),
            sizes: areas("sizes").map(|s| s.as_f64().map(|f| f as f32)),
            minimap: v["editor"]["minimap"].as_bool(),
            settings: map(&v["settings"]).unwrap_or_default(),
            settings_shared: map(&v["settings_shared"]),
            run: v["run"].clone(),
            windows: v["windows"].clone(),
            folds: v["folds"]
                .as_object()
                .map(|m| {
                    m.iter()
                        .filter_map(|(p, f)| {
                            let folds: Vec<(usize, usize)> =
                                serde_json::from_value(f.clone()).ok()?;
                            Some((PathBuf::from(p), folds))
                        })
                        .collect()
                })
                .unwrap_or_default(),
            debug: v["debug"].clone(),
            branches: v["branches"].clone(),
            folders: v["folders"].clone(),
            project_view: v["project_view"].clone(),
            terminal: v["terminal"].clone(),
            editor_layout: v["editor_layout"].clone(),
            editor_windows: v["editor_windows"].clone(),
            bookmark_lists: v["bookmark_lists"].clone(),
            problem_levels: v["problem_levels"].clone(),
            stripes: v["stripes"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|s| s.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default(),
            recent: v["recent"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|p| Some(PathBuf::from(p.as_str()?)))
                        .collect()
                })
                .unwrap_or_default(),
            bookmarks: marks.0,
            mnemonics: marks.1,
            bookmark_notes: marks.2,
            view_modes: tw["view_modes"].clone(),
            window_sizes: tw["window_sizes"]
                .as_object()
                .map(|m| {
                    m.iter()
                        .filter_map(|(k, v)| Some((k.clone(), v.as_f64()? as f32)))
                        .collect()
                })
                .unwrap_or_default(),
            anchors: tw["anchors"]
                .as_object()
                .map(|m| {
                    m.iter()
                        .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
                        .collect()
                })
                .unwrap_or_default(),
        })
    }

    pub fn load(root: &Path) -> Option<Self> {
        Self::from_json(&read(&workspace_file(&data_dir()?, root))?, root)
    }

    pub fn save(&self, root: &Path) -> std::io::Result<()> {
        let Some(dir) = data_dir() else {
            return Ok(());
        };
        write(&workspace_file(&dir, root), &self.to_json(root))
    }
}

/// Where `root`'s window was when it last closed.
pub fn window_frame(root: &Path) -> Option<oxide_ui::TopFrame> {
    let v = read(&project_dir_in(&data_dir()?, root).join("window.json"))?;
    // Another project's with the same hash, or not a window's size.
    if v["root"].as_str() != Some(&*root.to_string_lossy()) {
        return None;
    }
    let size = (v["width"].as_f64()?, v["height"].as_f64()?);
    if size.0 < 200.0 || size.1 < 200.0 {
        return None;
    }
    Some(oxide_ui::TopFrame {
        position: v["x"].as_f64().zip(v["y"].as_f64()),
        size,
        fullscreen: v["fullscreen"] == true,
        maximized: v["maximized"] == true,
    })
}

/// Remember where `root`'s window is as it closes.
pub fn remember_window_frame(root: &Path, frame: oxide_ui::TopFrame) {
    if let Some(d) = data_dir() {
        let _ = write(
            &project_dir_in(&d, root).join("window.json"),
            &json!({
                "root": root.to_string_lossy(),
                "x": frame.position.map(|p| p.0),
                "y": frame.position.map(|p| p.1),
                "width": frame.size.0,
                "height": frame.size.1,
                "fullscreen": frame.fullscreen,
                "maximized": frame.maximized,
            }),
        );
    }
}

/// The projects open when the app last quit, in their windows' order
/// (ADR 0022), to open again.
pub fn open_projects() -> Vec<PathBuf> {
    data_dir()
        .and_then(|d| read(&d.join("open-projects.json")))
        .and_then(|v| {
            v["projects"].as_array().map(|a| {
                a.iter()
                    .filter_map(|p| p.as_str().map(PathBuf::from))
                    .collect()
            })
        })
        .unwrap_or_default()
}

/// Remember the projects open as the app quits.
pub fn remember_open_projects(projects: &[PathBuf]) {
    if let Some(d) = data_dir() {
        let list: Vec<String> = projects
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        let _ = write(
            &d.join("open-projects.json"),
            &serde_json::json!({ "projects": list }),
        );
    }
}

/// Where a launch hands its arguments to the running app (ADR 0022): one
/// per program (by its path), so a development build run from OxIDE runs
/// on its own rather than handing over to the OxIDE it was run from.
pub fn instance_socket() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
    // FNV-1a: the same name from one build to the next.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in exe.to_string_lossy().bytes() {
        h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
    data_dir().map(|d| d.join(format!("instance-{h:016x}.sock")))
}

/// Recent projects, newest first.
pub fn recent() -> Vec<PathBuf> {
    data_dir()
        .and_then(|d| read(&d.join("recent.json")))
        .and_then(|v| {
            v["projects"].as_array().map(|a| {
                a.iter()
                    .filter_map(|p| p.as_str().map(PathBuf::from))
                    .collect()
            })
        })
        .unwrap_or_default()
}

/// Take `root` out of the recent projects (the welcome screen's Remove
/// from Recent Projects, D-376).
pub fn forget(root: &Path) -> std::io::Result<()> {
    let Some(dir) = data_dir() else {
        return Ok(());
    };
    let list: Vec<String> = recent()
        .iter()
        .filter(|p| p.as_path() != root)
        .map(|p| p.to_string_lossy().into())
        .collect();
    write(
        &dir.join("recent.json"),
        &json!({ "version": 1, "projects": list }),
    )
}

/// Put `root` first in the recent projects.
pub fn opened(root: &Path) -> std::io::Result<()> {
    let Some(dir) = data_dir() else {
        return Ok(());
    };
    let mut list = recent();
    list.retain(|p| p != root);
    list.insert(0, root.to_path_buf());
    list.truncate(RECENT_MAX);
    let projects: Vec<String> = list.iter().map(|p| p.to_string_lossy().into()).collect();
    write(
        &dir.join("recent.json"),
        &json!({ "version": 1, "projects": projects }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_round_trips_and_ignores_other_folders() {
        let root = Path::new("/p/app");
        let ws = Workspace {
            tabs: vec![
                Tab {
                    path: PathBuf::from("/p/app/src/main.rs"),
                    caret: (12, 4),
                    scroll_y: 180.0,
                },
                Tab {
                    path: PathBuf::from("/p/app/src/lib.rs"),
                    caret: (0, 0),
                    scroll_y: 0.0,
                },
            ],
            active: Some(1),
            shown: [
                Some("project".into()),
                None,
                Some("problems".into()),
                Some("structure".into()),
                None,
                Some("terminal".into()),
            ],
            sizes: [
                Some(300.0),
                None,
                Some(240.0),
                Some(0.5),
                Some(0.4),
                Some(0.6),
            ],
            minimap: None,
            settings: [("editor.indent.size".to_string(), Value::from(2))].into(),
            settings_shared: Some([("editor.indent.size".to_string(), Value::from(4))].into()),
            run: json!({ "selected": "Test adds", "configurations": [] }),
            debug: json!({ "breakpoints": [], "watches": ["count"] }),
            windows: json!({ "find_in_files": [300.0, 200.0, 680.0, 560.0] }),
            problem_levels: json!({ "/p/src/a.rs": "errors" }),
            view_modes: json!({ "modes": { "terminal": "float" }, "frames": { "terminal": [10.0, 20.0, 500.0, 300.0] }, "shown": ["terminal"] }),
            folds: [(PathBuf::from("/p/app/src/lib.rs"), vec![(3, 9), (20, 41)])].into(),
            anchors: [("structure".to_string(), "right".to_string())].into(),
            window_sizes: [
                ("project".to_string(), 320.0),
                ("terminal".to_string(), 180.0),
            ]
            .into(),
            recent: vec![
                PathBuf::from("/p/app/src/lib.rs"),
                PathBuf::from("/p/app/src/main.rs"),
            ],
            bookmarks: vec![
                (PathBuf::from("/p/app/src/main.rs"), 41),
                (PathBuf::from("/p/app/src/main.rs"), 7),
            ],
            mnemonics: vec![('3', PathBuf::from("/p/app/src/main.rs"), 7)],
            bookmark_notes: vec![(PathBuf::from("/p/app/src/main.rs"), 7, "entry".into())],
            branches: json!({ "recent": ["main"] }),
            folders: Value::Null,
            stripes: Vec::new(),
            project_view: Value::Null,
            terminal: json!({ "sessions": [{ "name": "Server", "shell": null, "dir": "/p/app" }], "selected": 0 }),
            editor_layout: json!({ "axis": "row", "size": 400.0, "sized": "trailing", "a": { "files": ["src/lib.rs"], "active": "src/lib.rs" }, "b": { "files": ["src/main.rs"], "active": null } }),
            editor_windows: json!([{ "frame": [10.0, 20.0, 700.0, 500.0], "layout": { "files": ["README.md"], "active": "README.md" } }]),
            bookmark_lists: json!({ "lists": ["Bookmarks", "Parsing"], "groups": [{ "path": "/p/app/src/main.rs", "line": 7, "list": "Parsing" }] }),
        };
        let v = ws.to_json(root);
        assert_eq!(Workspace::from_json(&v, root), Some(ws));
        assert_eq!(Workspace::from_json(&v, Path::new("/p/other")), None);
        assert_eq!(Workspace::from_json(&json!({"junk": 1}), root), None);
        assert_ne!(
            workspace_file(Path::new("/d"), root),
            workspace_file(Path::new("/d"), Path::new("/p/other"))
        );
    }

    #[test]
    fn recent_projects_newest_first_without_repeats() {
        let dir = std::env::temp_dir().join(format!("oxide-state-{}", std::process::id()));
        with_test_data_dir(&dir, || {
            opened(Path::new("/a")).unwrap();
            opened(Path::new("/b")).unwrap();
            opened(Path::new("/a")).unwrap();
            assert_eq!(recent(), [PathBuf::from("/a"), PathBuf::from("/b")]);
            let ws = Workspace {
                active: Some(0),
                ..Default::default()
            };
            ws.save(Path::new("/a")).unwrap();
            assert_eq!(Workspace::load(Path::new("/a")), Some(ws));
        });
    }

    #[test]
    fn a_windows_frame_is_kept_per_project() {
        let dir = std::env::temp_dir().join(format!("oxide-frames-{}", std::process::id()));
        with_test_data_dir(&dir, || {
            let a = oxide_ui::TopFrame {
                position: Some((-1200.5, 40.0)),
                size: (1100.0, 700.0),
                fullscreen: true,
                maximized: false,
            };
            // Where the system doesn't say where windows are.
            let b = oxide_ui::TopFrame {
                position: None,
                size: (900.0, 600.0),
                ..Default::default()
            };
            assert_eq!(window_frame(Path::new("/a")), None);
            remember_window_frame(Path::new("/a"), a);
            remember_window_frame(Path::new("/b"), b);
            assert_eq!(window_frame(Path::new("/a")), Some(a));
            assert_eq!(window_frame(Path::new("/b")), Some(b));
            // Not a window's size: as if there were none.
            let none = oxide_ui::TopFrame::default();
            remember_window_frame(Path::new("/b"), none);
            assert_eq!(window_frame(Path::new("/b")), None);
        });
    }
}
