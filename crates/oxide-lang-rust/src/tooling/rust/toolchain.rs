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
    /// A Ferrocene toolchain CriticalUp installed for the project (S19,
    /// its `criticalup.toml`): its binaries' folder.
    pub ferrocene: Option<PathBuf>,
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
    // Ferrocene (S19, RustRover's): the project's `criticalup.toml` names
    // it; CriticalUp says where its rustc is.
    if root.join(CRITICALUP_TOML).is_file() {
        return detect_ferrocene(root);
    }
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
        ferrocene: None,
    }
}

/// CriticalUp's project manifest (Ferrocene, S19).
pub const CRITICALUP_TOML: &str = "criticalup.toml";

/// A Ferrocene toolchain: `criticalup which rustc`'s rustc, and Cargo
/// beside it. Not installed yet (`criticalup install` not run): no
/// version, as a missing toolchain.
fn detect_ferrocene(root: &Path) -> Toolchain {
    let out = |program: &Path, args: &[&str]| {
        std::process::Command::new(program)
            .args(args)
            .current_dir(root)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
    };
    let rustc = out(Path::new("criticalup"), &["which", "rustc"])
        .map(PathBuf::from)
        .filter(|p| p.is_file());
    let bin = rustc
        .as_ref()
        .and_then(|r| r.parent().map(Path::to_path_buf));
    let version = rustc.as_ref().and_then(|r| out(r, &["--version"]));
    let sysroot = rustc
        .as_ref()
        .and_then(|r| out(r, &["--print", "sysroot"]))
        .map(PathBuf::from);
    let stdlib = sysroot
        .as_ref()
        .map(|s| s.join("lib/rustlib/src/rust/library"))
        .filter(|p| p.is_dir());
    Toolchain {
        version,
        location: bin.clone(),
        sysroot,
        stdlib,
        rustup: false,
        toolchains: Vec::new(),
        active: None,
        ferrocene: bin,
    }
}

/// `criticalup.toml` with `rust-src` among its packages (S19: RustRover's
/// "Add rust-src to criticalup.toml"); `None` when it's there already
/// or the manifest has no packages list to add it to.
pub fn with_rust_src(manifest: &str) -> Option<String> {
    let mut doc: toml_edit::DocumentMut = manifest.parse().ok()?;
    let products = doc.get_mut("products")?.as_table_like_mut()?;
    let mut changed = false;
    for (_, product) in products.iter_mut() {
        let Some(packages) = product
            .as_table_like_mut()
            .and_then(|p| p.get_mut("packages"))
            .and_then(|p| p.as_array_mut())
        else {
            continue;
        };
        if !packages.iter().any(|p| p.as_str() == Some("rust-src")) {
            packages.push("rust-src");
            changed = true;
        }
    }
    changed.then(|| doc.to_string())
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
    // An install under way, or how the last one went (S19).
    if let Some(line) = wizard_state().lock().ok().and_then(|s| s.clone()) {
        return Some(vec![("Toolchain".into(), line)]);
    }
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

/// New Project's Install Rustup and Download via Rustup (S19): what's
/// under way (`Installing…`) or how it went, until the toolchain's found
/// again.
fn wizard_state() -> &'static Mutex<Option<String>> {
    static S: std::sync::OnceLock<Mutex<Option<String>>> = std::sync::OnceLock::new();
    S.get_or_init(Mutex::default)
}

/// The home folder's toolchain as found so far (never waits).
fn home_toolchain() -> Option<Toolchain> {
    get(&home(), "", None)
}

fn wizard_busy() -> bool {
    wizard_state()
        .lock()
        .ok()
        .is_some_and(|s| s.as_deref().is_some_and(|l| l.ends_with('…')))
}

/// New Project's buttons (S19), as RustRover's wizard has them.
pub fn new_project_actions() -> Vec<oxide_workbench::language::TemplateAction> {
    use oxide_workbench::language::TemplateAction;
    vec![
        TemplateAction {
            title: "Install Rustup",
            shown: || !wizard_busy() && home_toolchain().is_some_and(|t| t.version.is_none()),
            run: |wake| wizard_run("Installing rustup…", Run::Rustup, wake),
        },
        TemplateAction {
            title: "Download via Rustup",
            shown: || {
                !wizard_busy()
                    && home_toolchain()
                        .is_some_and(|t| t.version.is_some() && t.stdlib.is_none() && t.rustup)
            },
            run: |wake| {
                let (p, a) = download_stdlib_command("");
                wizard_run(
                    "Downloading the standard library…",
                    Run::Command(p, a),
                    wake,
                )
            },
        },
    ]
}

/// Run `run` for the wizard on a thread: its line says so meanwhile,
/// then how it went; the toolchain's found again.
fn wizard_run(busy: &str, run: Run, wake: Waker) {
    if let Ok(mut s) = wizard_state().lock() {
        *s = Some(busy.to_string());
    }
    wake();
    let _ = std::thread::Builder::new()
        .name("rust-new-project".into())
        .spawn(move || {
            let result = match run {
                Run::Rustup => fetch_rustup_init().and_then(|script| {
                    let (p, a) = install_rustup_command(&script);
                    let r = run_quietly(&p, &a);
                    if let Some(dir) = script.parent() {
                        let _ = std::fs::remove_dir_all(dir);
                    }
                    r
                }),
                Run::Command(p, a) => run_quietly(&p, &a),
            };
            forget();
            if let Ok(mut s) = wizard_state().lock() {
                *s = match result {
                    // Found again: its lines replace this.
                    Ok(()) => None,
                    Err(e) => Some(format!("failed: {e}")),
                };
            }
            wake();
        });
}

fn run_quietly(program: &str, args: &[String]) -> Result<(), String> {
    let o = std::process::Command::new(program)
        .args(args)
        .current_dir(home())
        .output()
        .map_err(|e| format!("can't run {program}: {e}"))?;
    if o.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&o.stderr);
        Err(err.lines().last().unwrap_or("it failed").to_string())
    }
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

/// The toolchain update notification (S19): its setting, and Update and
/// Ignore.
pub const CHECK_UPDATES: &str = "rust.toolchain.check_updates";
pub const UPDATE_TOOLCHAIN: oxide_ui::kit::Action =
    oxide_ui::kit::Action::new("rust.updateToolchain");
pub const IGNORE_UPDATE: oxide_ui::kit::Action =
    oxide_ui::kit::Action::new("rust.ignoreToolchainUpdate");
/// Ferrocene's standard library sources (S19): `rust-src` added to
/// `criticalup.toml`, then `criticalup install`.
pub const ADD_RUST_SRC: oxide_ui::kit::Action = oxide_ui::kit::Action::new("rust.addRustSrc");

/// A newer release of a toolchain, as `rustup check` says.
#[derive(Clone, Debug, PartialEq)]
pub struct Update {
    pub toolchain: String,
    pub from: String,
    pub to: String,
}

/// `rustup check`'s updates: `stable-aarch64-apple-darwin - update
/// available: 1.98.0 (… 2026-08-18) -> 1.100.1 (… 2026-11-25)`, its
/// versions without the hashes and dates; rustup's own left out.
pub fn parse_check(text: &str) -> Vec<Update> {
    text.lines()
        .filter_map(|l| {
            let (name, rest) = l.split_once(" - ")?;
            let rest = rest.trim();
            let lower = rest.to_ascii_lowercase();
            if !lower.starts_with("update available") || name.trim() == "rustup" {
                return None;
            }
            let (_, versions) = rest.split_once(':')?;
            let (from, to) = versions.split_once("->")?;
            let v = |s: &str| s.split_whitespace().next().unwrap_or("").to_string();
            Some(Update {
                toolchain: name.trim().to_string(),
                from: v(from),
                to: v(to),
            })
        })
        .collect()
}

/// What the check found this run, and the updates ignored.
#[derive(Default)]
struct Updates {
    checked: bool,
    found: Vec<Update>,
    ignored: Vec<String>,
    /// The one the notification offers now.
    offered: Option<Update>,
}

fn updates() -> &'static Mutex<Updates> {
    static U: std::sync::OnceLock<Mutex<Updates>> = std::sync::OnceLock::new();
    U.get_or_init(Mutex::default)
}

/// `rustup check`, once a run, on a thread; the notices asked again when
/// it answers.
fn check_updates_once(root: &Path) {
    let Ok(mut u) = updates().lock() else { return };
    if u.checked {
        return;
    }
    u.checked = true;
    let root = root.to_path_buf();
    let _ = std::thread::Builder::new()
        .name("rustup-check".into())
        .spawn(move || {
            let out = std::process::Command::new("rustup")
                .arg("check")
                .current_dir(&root)
                .output();
            if let Ok(o) = out {
                let found = parse_check(&String::from_utf8_lossy(&o.stdout));
                if let Ok(mut u) = updates().lock() {
                    u.found = found;
                }
                GENERATION.fetch_add(1, Ordering::Relaxed);
            }
        });
}

/// The update to offer for the project's toolchain (its active one), if
/// any and not ignored.
fn update_for(t: &Toolchain) -> Option<Update> {
    let active = t.active.as_deref()?;
    let mut u = updates().lock().ok()?;
    let found = u
        .found
        .iter()
        .find(|x| {
            x.toolchain == active && !u.ignored.contains(&format!("{}@{}", x.toolchain, x.to))
        })
        .cloned();
    u.offered = found.clone();
    found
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
    let mut env = Vec::new();
    // A Ferrocene project (S19): CriticalUp's binaries first on PATH, so
    // Cargo and rustc are Ferrocene's.
    if let Some(root) = s.root()
        && root.join(CRITICALUP_TOML).is_file()
    {
        if let Some(bin) = get(root, "", None).and_then(|t| t.ferrocene) {
            let path = std::env::var("PATH").unwrap_or_default();
            env.push(("PATH".to_string(), format!("{}:{path}", bin.display())));
        }
    } else if !t.is_empty() {
        env.push(("RUSTUP_TOOLCHAIN".to_string(), t.to_string()));
    }
    // Offline mode (S19): Cargo's `--offline` for everything it runs.
    if s.bool(OFFLINE) {
        env.push(("CARGO_NET_OFFLINE".to_string(), "true".to_string()));
    }
    env
}

/// Offline mode's setting (S19).
pub const OFFLINE: &str = "cargo.offline";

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
        // The update notification's (S19).
        if *action == UPDATE_TOOLCHAIN {
            let offered = updates().lock().ok().and_then(|u| u.offered.clone());
            if let Some(up) = offered {
                if let Ok(mut u) = updates().lock() {
                    u.found.retain(|x| x.toolchain != up.toolchain);
                }
                GENERATION.fetch_add(1, Ordering::Relaxed);
                self.spawn(
                    &format!("Update {}", up.toolchain),
                    Run::Command("rustup".into(), vec!["update".into(), up.toolchain]),
                    waker.clone(),
                );
            }
            return true;
        }
        if *action == IGNORE_UPDATE {
            if let Ok(mut u) = updates().lock()
                && let Some(up) = u.offered.take()
            {
                u.ignored.push(format!("{}@{}", up.toolchain, up.to));
            }
            GENERATION.fetch_add(1, Ordering::Relaxed);
            return true;
        }
        if *action == ADD_RUST_SRC {
            let file = self.root.join(CRITICALUP_TOML);
            let text = std::fs::read_to_string(&file).unwrap_or_default();
            if let Some(new) = with_rust_src(&text) {
                let _ = std::fs::write(&file, new);
            }
            self.spawn(
                "Install rust-src with CriticalUp",
                Run::Command("criticalup".into(), vec!["install".into()]),
                waker.clone(),
            );
            return true;
        }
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
    if t.stdlib.is_none() && t.ferrocene.is_some() {
        return Some(Notice {
            text: "Ferrocene's standard library sources aren't installed: no navigation or completion into std.".into(),
            links: vec![(
                "Add rust-src to criticalup.toml".into(),
                NoticeLink::Action(ADD_RUST_SRC),
            )],
            warning: false,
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
    // A newer release of the toolchain (S19, RustRover's).
    if t.rustup && settings.bool(CHECK_UPDATES) && !settings.bool(OFFLINE) {
        check_updates_once(root);
        if let Some(up) = update_for(&t) {
            return Some(Notice {
                text: format!(
                    "A newer Rust toolchain is available: {} {} → {}.",
                    up.toolchain.split('-').next().unwrap_or(&up.toolchain),
                    up.from,
                    up.to
                ),
                links: vec![
                    ("Update".into(), NoticeLink::Action(UPDATE_TOOLCHAIN)),
                    ("Ignore".into(), NoticeLink::Action(IGNORE_UPDATE)),
                ],
                warning: false,
            });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The update check (S19): `rustup check`'s lines as found here.
    #[test]
    fn rustup_checks_updates() {
        let text = "stable-aarch64-apple-darwin - update available: 1.98.0 (88d9e12ae 2026-08-18) -> 1.100.1 (20ddd0171 2026-11-25)\nnightly-aarch64-apple-darwin - Up to date : 1.102.0-nightly (852931e6d 2026-12-01)\nrustup - update available : 1.29.0 -> 1.29.3\n";
        assert_eq!(
            parse_check(text),
            [Update {
                toolchain: "stable-aarch64-apple-darwin".into(),
                from: "1.98.0".into(),
                to: "1.100.1".into()
            }]
        );
        let t = Toolchain {
            version: Some("rustc 1.98.0".into()),
            location: None,
            sysroot: None,
            stdlib: None,
            rustup: true,
            toolchains: Vec::new(),
            active: Some("stable-aarch64-apple-darwin".into()),
            ferrocene: None,
        };
        updates().lock().unwrap().found = parse_check(text);
        assert_eq!(update_for(&t).unwrap().to, "1.100.1");
        updates()
            .lock()
            .unwrap()
            .ignored
            .push("stable-aarch64-apple-darwin@1.100.1".into());
        assert_eq!(update_for(&t), None, "ignored");
    }

    /// New Project's buttons (S19): none while one's work goes on, its
    /// line said instead of the toolchain's.
    #[test]
    fn new_project_buttons_wait_for_their_work() {
        let actions = new_project_actions();
        assert_eq!(
            actions.iter().map(|a| a.title).collect::<Vec<_>>(),
            ["Install Rustup", "Download via Rustup"]
        );
        *wizard_state().lock().unwrap() = Some("Installing rustup…".into());
        assert!(actions.iter().all(|a| !(a.shown)()));
        let lines = new_project_details(Arc::new(|| {})).unwrap();
        assert_eq!(
            lines,
            [("Toolchain".to_string(), "Installing rustup…".to_string())]
        );
        *wizard_state().lock().unwrap() = None;
    }

    /// Ferrocene (S19): `rust-src` added to each product's packages once.
    #[test]
    fn rust_src_is_added_to_criticalup_toml() {
        let m = "manifest-version = 1\n\n[products.ferrocene]\nrelease = \"stable-25.02.0\"\npackages = [\"rustc-${rustc-host}\", \"cargo-${rustc-host}\"]\n";
        let added = with_rust_src(m).unwrap();
        assert!(
            added.contains("\"cargo-${rustc-host}\", \"rust-src\"]"),
            "{added}"
        );
        assert!(added.contains("release = \"stable-25.02.0\""));
        assert_eq!(with_rust_src(&added), None, "there already");
    }

    /// Offline mode (S19): `CARGO_NET_OFFLINE` with the toolchain's.
    #[test]
    fn offline_mode_reaches_cargo() {
        use oxide_workbench::settings::{Scope, SettingDef, Settings};
        let mut s = Settings::default();
        s.declare(vec![
            SettingDef::bool(OFFLINE, "Offline mode", "P", false),
            SettingDef::text(SETTING, "Toolchain", "P", ""),
        ]);
        assert!(run_env(&s).is_empty());
        s.set(OFFLINE, Some(serde_json::json!(true)), Scope::Global);
        s.set(SETTING, Some(serde_json::json!("nightly")), Scope::Global);
        assert_eq!(
            run_env(&s),
            [
                ("RUSTUP_TOOLCHAIN".to_string(), "nightly".to_string()),
                ("CARGO_NET_OFFLINE".to_string(), "true".to_string())
            ]
        );
    }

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
