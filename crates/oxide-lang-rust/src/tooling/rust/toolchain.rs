//! The Rust toolchain (D-754), as RustRover's Settings ▸ Rust shows it:
//! the toolchain's version and location, the standard library's sources,
//! the toolchains rustup has installed (one can be chosen for the
//! project: `RUSTUP_TOOLCHAIN` for everything run for it), and Install
//! Rustup / Download via Rustup when they're missing. Found off the UI
//! thread, once per project and choice, and kept (`get`); a page or the
//! New Project dialog asks again as it draws and is woken when it's found.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// What's found of a toolchain.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Toolchain {
    /// `rustc --version`, e.g. `rustc 1.97.0 (… 2026-…)`; `None`: no
    /// toolchain runs.
    pub version: Option<String>,
    /// Where `cargo` is (its folder).
    pub location: Option<PathBuf>,
    /// `rustc --print sysroot`.
    pub sysroot: Option<PathBuf>,
    /// The standard library's sources, if installed (`rust-src`).
    pub stdlib: Option<PathBuf>,
    /// rustup is installed.
    pub rustup: bool,
    /// rustup's toolchains, and the one active in the project.
    pub toolchains: Vec<String>,
    pub active: Option<String>,
}

type Waker = Arc<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct Cache {
    found: HashMap<(PathBuf, String), Option<Toolchain>>,
    waiting: Vec<Waker>,
}

fn cache() -> &'static Mutex<Cache> {
    static CACHE: std::sync::OnceLock<Mutex<Cache>> = std::sync::OnceLock::new();
    CACHE.get_or_init(Mutex::default)
}

/// Bumped whenever a toolchain is found (or forgotten): what shows it
/// asks again.
static GENERATION: AtomicU64 = AtomicU64::new(0);

pub fn generation() -> u64 {
    GENERATION.load(Ordering::Relaxed)
}

/// The project's toolchain choice (the `rust.toolchain` setting), by its
/// folder, as the profile last saw it: for the settings page's lines,
/// which are given only the folder.
fn chosen() -> &'static Mutex<HashMap<PathBuf, String>> {
    static CHOSEN: std::sync::OnceLock<Mutex<HashMap<PathBuf, String>>> =
        std::sync::OnceLock::new();
    CHOSEN.get_or_init(Mutex::default)
}

pub fn set_chosen(root: &Path, toolchain: &str) {
    if let Ok(mut c) = chosen().lock() {
        c.insert(root.to_path_buf(), toolchain.to_string());
    }
}

fn chosen_for(root: &Path) -> String {
    chosen()
        .lock()
        .ok()
        .and_then(|c| c.get(root).cloned())
        .unwrap_or_default()
}

/// The toolchain for `root` with `choice` (empty: rustup's own choice),
/// if found yet; else it's looked for on a thread and `wake` called when
/// it's found.
pub fn get(root: &Path, choice: &str, wake: Option<Waker>) -> Option<Toolchain> {
    let key = (root.to_path_buf(), choice.to_string());
    let mut c = cache().lock().ok()?;
    match c.found.get(&key) {
        Some(Some(t)) => return Some(t.clone()),
        Some(None) => {
            c.waiting.extend(wake);
            return None;
        }
        None => {}
    }
    c.found.insert(key.clone(), None);
    c.waiting.extend(wake);
    drop(c);
    let _ = std::thread::Builder::new()
        .name("rust-toolchain".into())
        .spawn(move || {
            let t = detect(&key.0, &key.1);
            let waiting = match cache().lock() {
                Ok(mut c) => {
                    c.found.insert(key, Some(t));
                    std::mem::take(&mut c.waiting)
                }
                Err(_) => Vec::new(),
            };
            GENERATION.fetch_add(1, Ordering::Relaxed);
            for w in waiting {
                w();
            }
        });
    None
}

/// Forget what was found (after an install): looked for again when next
/// asked.
pub fn forget() {
    if let Ok(mut c) = cache().lock() {
        c.found.clear();
    }
    GENERATION.fetch_add(1, Ordering::Relaxed);
}

/// Find the toolchain for `root` (running rustc and rustup there, with
/// `RUSTUP_TOOLCHAIN` if `choice` names one).
pub fn detect(root: &Path, choice: &str) -> Toolchain {
    let run = |cmd: &str, args: &[&str]| {
        let mut c = std::process::Command::new(cmd);
        c.args(args).current_dir(root);
        if !choice.is_empty() {
            c.env("RUSTUP_TOOLCHAIN", choice);
        }
        c.output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
    };
    let version = run("rustc", &["--version"]);
    let sysroot = run("rustc", &["--print", "sysroot"]).map(PathBuf::from);
    let stdlib = sysroot
        .as_ref()
        .map(|s| s.join("lib/rustlib/src/rust/library"))
        .filter(|p| p.is_dir());
    let rustup_version = run("rustup", &["--version"]);
    let location = run("rustup", &["which", "cargo"])
        .map(PathBuf::from)
        .or_else(|| oxide_workbench::agents::find_program("cargo"))
        .and_then(|p| p.parent().map(Path::to_path_buf));
    let toolchains = run("rustup", &["toolchain", "list"])
        .map(|t| parse_toolchains(&t))
        .unwrap_or_default();
    let active = run("rustup", &["show", "active-toolchain"])
        .and_then(|t| t.split_whitespace().next().map(str::to_string));
    Toolchain {
        version,
        location,
        sysroot,
        stdlib,
        rustup: rustup_version.is_some(),
        toolchains,
        active,
    }
}

/// `rustup toolchain list`'s names: `stable-aarch64-apple-darwin
/// (active, default)` is `stable-aarch64-apple-darwin`.
pub fn parse_toolchains(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|l| l.split_whitespace().next())
        .filter(|n| !n.is_empty() && *n != "no" && !n.starts_with("info:"))
        .map(str::to_string)
        .collect()
}

/// A folder as shown: `~/…` under the home folder.
fn shown(p: &Path) -> String {
    oxide_workbench::trust::display(p)
}

/// Settings ▸ Rust's Toolchain version line.
pub fn version_line(root: Option<&Path>) -> String {
    let root = root.map_or_else(home, Path::to_path_buf);
    match get(&root, &chosen_for(&root), None) {
        None => "Looking…".into(),
        Some(Toolchain { version: None, .. }) => "N/A: no Rust toolchain found".into(),
        Some(t) => {
            let v = t.version.unwrap_or_default();
            match &t.active {
                Some(a) => format!("{v} ({a})"),
                None => v,
            }
        }
    }
}

/// Settings ▸ Rust's Toolchain location line.
pub fn location_line(root: Option<&Path>) -> String {
    let root = root.map_or_else(home, Path::to_path_buf);
    match get(&root, &chosen_for(&root), None) {
        None => "Looking…".into(),
        Some(t) => t
            .location
            .map_or_else(|| "N/A: Cargo isn't on the PATH".into(), |p| shown(&p)),
    }
}

/// Settings ▸ Rust's Standard library line.
pub fn stdlib_line(root: Option<&Path>) -> String {
    let root = root.map_or_else(home, Path::to_path_buf);
    match get(&root, &chosen_for(&root), None) {
        None => "Looking…".into(),
        Some(Toolchain { version: None, .. }) => "N/A".into(),
        Some(t) => t.stdlib.map_or_else(
            || "Not installed (rustup's rust-src component): Download via Rustup".into(),
            |p| shown(&p),
        ),
    }
}

/// The toolchain choices for `root`: rustup's own choice, then each
/// installed toolchain.
pub fn choices(root: Option<&Path>) -> Vec<(String, String)> {
    let root = root.map_or_else(home, Path::to_path_buf);
    let mut v = vec![(
        String::new(),
        "Default (rust-toolchain.toml, else rustup's default)".to_string(),
    )];
    if let Some(t) = get(&root, "", None) {
        v.extend(t.toolchains.iter().map(|n| (n.clone(), n.clone())));
    }
    v
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from)
}

/// New Project's lines for Rust's templates (D-755): the toolchain and the
/// standard library, once found (`wake` is called then).
pub fn new_project_details(wake: Waker) -> Option<Vec<(String, String)>> {
    let t = get(&home(), "", Some(wake))?;
    Some(match t.version {
        None => vec![
            ("Toolchain".into(), "N/A: no Rust toolchain found".into()),
            (
                "To install it".into(),
                "rustup.rs, or Settings ▸ Rust ▸ Install Rustup".into(),
            ),
        ],
        Some(v) => {
            let mut lines = vec![("Toolchain".to_string(), v)];
            if let Some(l) = &t.location {
                lines.push(("Location".into(), shown(l)));
            }
            lines.push((
                "Standard library".into(),
                if t.stdlib.is_some() {
                    "installed (rust-src)".into()
                } else {
                    "not installed: rustup component add rust-src".into()
                },
            ));
            lines
        }
    })
}

/// rustup's installer, as RustRover fetches it: downloaded over HTTPS
/// through OxIDE's HTTP client (D-767; RustRover's command pipes `curl`
/// into `sh`), then run.
pub const RUSTUP_INIT: &str = "https://sh.rustup.rs";

/// The commands Install Rustup and Download via Rustup run, as RustRover's:
/// the installer `script` downloaded, with `sh`, without its questions.
pub fn install_rustup_command(script: &std::path::Path) -> (String, Vec<String>) {
    ("sh".into(), vec![script.display().to_string(), "-y".into()])
}

/// Download rustup's installer into a file of its own (on a worker).
fn fetch_rustup_init() -> Result<std::path::PathBuf, String> {
    let dir = std::env::temp_dir().join(format!("oxide-rustup-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let script = dir.join("rustup-init.sh");
    oxide_net::Request::get(RUSTUP_INIT)
        .https_only(true)
        .max_bytes(4 << 20)
        .download(&script, &mut |_| {})
        .map_err(|e| e.to_string())?;
    Ok(script)
}

pub fn download_stdlib_command(choice: &str) -> (String, Vec<String>) {
    let mut args: Vec<String> = vec!["component".into(), "add".into(), "rust-src".into()];
    if !choice.is_empty() {
        args.push("--toolchain".into());
        args.push(choice.into());
    }
    ("rustup".into(), args)
}

/// Settings ▸ Rust's Install Rustup.
pub const INSTALL_RUSTUP: oxide_ui::kit::Action = oxide_ui::kit::Action::new("rust.installRustup");
/// Settings ▸ Rust's Download via Rustup (the standard library's sources).
pub const DOWNLOAD_STDLIB: oxide_ui::kit::Action =
    oxide_ui::kit::Action::new("rust.downloadStdlib");

/// The toolchain setting's key.
pub const SETTING: &str = "rust.toolchain";

/// The profile's environment (D-754): the toolchain chosen for the
/// project, for everything run for it.
pub fn run_env(s: &oxide_workbench::settings::Settings) -> Vec<(String, String)> {
    let t = s.text(SETTING);
    let t = t.trim();
    if t.is_empty() {
        Vec::new()
    } else {
        vec![("RUSTUP_TOOLCHAIN".to_string(), t.to_string())]
    }
}

/// What a [`ToolchainTask`] runs.
enum Run {
    Command(String, Vec<String>),
    /// rustup's installer, downloaded first.
    Rustup,
}

/// Runs Install Rustup and Download via Rustup (D-754) in the Build
/// window's Toolchain tab, then finds the toolchain again.
pub struct ToolchainTask {
    root: PathBuf,
    choice: String,
    rx: Option<std::sync::mpsc::Receiver<oxide_workbench::profile::BuildEvent>>,
    events: Vec<oxide_workbench::profile::BuildEvent>,
}

impl ToolchainTask {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            choice: String::new(),
            rx: None,
            events: Vec::new(),
        }
    }

    /// Run `command` in the Build window; `Run::Rustup`: rustup's
    /// installer downloaded first, then run.
    fn spawn(&mut self, title: &str, run: Run, waker: oxide_ui::Waker) {
        use oxide_workbench::profile::{BuildEvent, OutputKind};
        let (tx, rx) = std::sync::mpsc::channel();
        let root = self.root.clone();
        let title = title.to_string();
        let _ = std::thread::Builder::new()
            .name("rust-toolchain-install".into())
            .spawn(move || {
                let send = |e: BuildEvent| {
                    let _ = tx.send(e);
                    waker.wake();
                };
                send(BuildEvent::Started {
                    view: "Toolchain".into(),
                    title: title.clone(),
                    rerun: None,
                    stop: None,
                });
                send(BuildEvent::Step { id: 1, title });
                let t = std::time::Instant::now();
                let (program, args, script) = match run {
                    Run::Command(program, args) => (program, args, None),
                    Run::Rustup => {
                        send(BuildEvent::Output {
                            text: format!("Downloading {RUSTUP_INIT}\n"),
                            kind: OutputKind::Command,
                        });
                        match fetch_rustup_init() {
                            Ok(script) => {
                                let (program, args) = install_rustup_command(&script);
                                (program, args, Some(script))
                            }
                            Err(e) => {
                                send(BuildEvent::Output {
                                    text: format!("{e}\n"),
                                    kind: OutputKind::Err,
                                });
                                send(BuildEvent::StepDone {
                                    id: 1,
                                    ok: false,
                                    ms: t.elapsed().as_secs_f32() * 1000.0,
                                });
                                send(BuildEvent::Finished {
                                    ok: false,
                                    message: Some("Downloading rustup failed".into()),
                                });
                                return;
                            }
                        }
                    }
                };
                send(BuildEvent::Output {
                    text: format!("{program} {}\n", args.join(" ")),
                    kind: OutputKind::Command,
                });
                let out = std::process::Command::new(&program)
                    .args(&args)
                    .current_dir(&root)
                    .output();
                if let Some(dir) = script.as_deref().and_then(std::path::Path::parent) {
                    let _ = std::fs::remove_dir_all(dir);
                }
                let ok = matches!(&out, Ok(o) if o.status.success());
                match &out {
                    Ok(o) => {
                        for (bytes, kind) in
                            [(&o.stdout, OutputKind::Out), (&o.stderr, OutputKind::Err)]
                        {
                            let text = String::from_utf8_lossy(bytes);
                            if !text.is_empty() {
                                send(BuildEvent::Output {
                                    text: text.into_owned(),
                                    kind,
                                });
                            }
                        }
                    }
                    Err(e) => send(BuildEvent::Output {
                        text: format!("can't run {program}: {e}\n"),
                        kind: OutputKind::Err,
                    }),
                }
                send(BuildEvent::StepDone {
                    id: 1,
                    ok,
                    ms: t.elapsed().as_secs_f32() * 1000.0,
                });
                // Found again with what's installed now.
                forget();
                send(BuildEvent::Finished {
                    ok,
                    message: (!ok).then(|| format!("{program} failed")),
                });
            });
        self.rx = Some(rx);
    }
}

impl oxide_workbench::profile::BackgroundTask for ToolchainTask {
    fn start(&mut self, _waker: oxide_ui::Waker) {}

    fn poll(&mut self, _tree: &mut oxide_ui::kit::WidgetTree) -> Option<String> {
        while let Some(e) = self.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            let done = matches!(e, oxide_workbench::profile::BuildEvent::Finished { .. });
            self.events.push(e);
            if done {
                self.rx = None;
            }
        }
        None
    }

    fn build_events(&mut self) -> Vec<oxide_workbench::profile::BuildEvent> {
        std::mem::take(&mut self.events)
    }

    fn settings_changed(&mut self, settings: &oxide_workbench::settings::Settings) {
        self.choice = settings.text(SETTING).trim().to_string();
        set_chosen(&self.root, &self.choice);
    }

    fn perform(&mut self, action: &oxide_ui::kit::Action, waker: &oxide_ui::Waker) -> bool {
        if *action == INSTALL_RUSTUP {
            self.spawn("Install Rustup", Run::Rustup, waker.clone());
            return true;
        }
        if *action == DOWNLOAD_STDLIB {
            let cmd = download_stdlib_command(&self.choice);
            self.spawn(
                "Download the standard library",
                Run::Command(cmd.0, cmd.1),
                waker.clone(),
            );
            return true;
        }
        false
    }
}

/// The notification over a Rust file's editor when the toolchain is
/// missing (RustRover's "Set up toolchain") or the standard library is.
pub fn notice(
    root: &Path,
    file: &Path,
    settings: &oxide_workbench::settings::Settings,
) -> Option<oxide_workbench::profile::Notice> {
    use oxide_workbench::profile::{Notice, NoticeLink};
    if file.extension().is_none_or(|e| e != "rs") {
        return None;
    }
    let t = get(root, settings.text(SETTING).trim(), None)?;
    if t.version.is_none() {
        return Some(Notice {
            text: "No Rust toolchain found: OxIDE can't run Cargo, rustc or rust-analyzer.".into(),
            links: vec![(
                "Set up toolchain".into(),
                NoticeLink::Settings("Languages & Frameworks/Rust"),
            )],
            warning: true,
        });
    }
    if t.stdlib.is_none() && t.rustup {
        return Some(Notice {
            text: "The standard library's sources aren't installed: no navigation or completion into std.".into(),
            links: vec![(
                "Download via Rustup".into(),
                NoticeLink::Action(DOWNLOAD_STDLIB),
            )],
            warning: false,
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toolchain_names() {
        assert_eq!(
            parse_toolchains(
                "stable-aarch64-apple-darwin (active, default)\nnightly-aarch64-apple-darwin\n1.98.0-aarch64-apple-darwin\n"
            ),
            vec![
                "stable-aarch64-apple-darwin",
                "nightly-aarch64-apple-darwin",
                "1.98.0-aarch64-apple-darwin"
            ]
        );
        assert!(parse_toolchains("no installed toolchains\n").is_empty());
        assert_eq!(
            download_stdlib_command("nightly").1,
            ["component", "add", "rust-src", "--toolchain", "nightly"]
        );
    }

    /// The machine's own toolchain, found on a thread and kept (read-only:
    /// rustc and rustup asked, nothing installed).
    #[test]
    fn found_once_and_kept() {
        let root = std::env::temp_dir();
        let (tx, rx) = std::sync::mpsc::channel();
        let tx = Mutex::new(tx);
        let first = get(
            &root,
            "",
            Some(Arc::new(move || {
                let _ = tx.lock().map(|t| t.send(()));
            })),
        );
        if first.is_none() {
            rx.recv_timeout(std::time::Duration::from_secs(30)).unwrap();
        }
        let t = get(&root, "", None).expect("found");
        // Whatever this machine has: a version means a sysroot.
        assert_eq!(t.version.is_some(), t.sysroot.is_some());
    }
}
