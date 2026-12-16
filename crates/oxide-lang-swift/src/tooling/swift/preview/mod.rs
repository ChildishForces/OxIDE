//! SwiftUI previews on macOS (D-334, ADR 0015): the Swift profile's
//! `PreviewSession`.
//!
//! A build (on a worker thread, cancelled by a newer one):
//! 1. the preview host, once per toolchain (`host.swift`, cached under the
//!    user's cache folder);
//! 2. `swift build --target <T>` for the file's target (its other files
//!    and dependencies; about 1 s when nothing changed);
//! 3. the thunk (`crate::previews::thunk`: the file copied
//!    beside its previews' entries) compiled as a library against the
//!    target's module and static libraries;
//! 4. a new host process loading it, on the preview chosen.
//!
//! In a window on macOS the host shows its preview's own layer (D-347):
//! it puts the view's layer in a Core Animation context of its own and
//! says its id, and the pane shows it through the compositor (every frame
//! it draws, at no cost here). Elsewhere (headless snapshots) it sends
//! frames (RGBA, its points at its scale) on its standard output; a reader
//! thread puts them in the session's `Surface` and wakes the UI. Input
//! goes to the host as JSON lines. Through a rebuild the old host stays
//! until the new one shows something, so there's no blank flash.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use oxide_render::{Frame, Surface, SurfaceId};
use oxide_ui::kit::widgets::SurfaceInput;
use oxide_workbench::live_preview::{
    LivePreviewContribution, PreviewEvent, PreviewMarker, PreviewRequest, PreviewSession, Wake,
};

const HOST_SOURCE: &str = include_str!("host.swift");
const IOS_HOST_SOURCE: &str = include_str!("host_ios.swift");
const BRIDGE_SOURCE: &str = include_str!("bridge.swift");
/// The iOS host app's bundle identifier.
const IOS_HOST_ID: &str = "dev.oxide.preview-host";

/// The contribution: `.swift` files' `#Preview`s, in the package at
/// `root`.
pub fn contribution(root: PathBuf) -> LivePreviewContribution {
    LivePreviewContribution {
        extensions: vec!["swift"],
        find: markers,
        devices: Some(devices),
        start: std::rc::Rc::new(move |req| Box::new(SwiftPreview::start(&root, req))),
    }
}

/// Where previews show (D-343): My Mac, then the simulators, named
/// without their OS where the name is unique (the pane's toolbar is
/// narrow).
fn devices(root: &Path) -> Vec<(String, String)> {
    short_names(crate::run::destinations(root))
}

fn short_names(list: Vec<(String, String)>) -> Vec<(String, String)> {
    let short = |l: &str| l.rsplit_once(" (").map(|(n, _)| n.to_string());
    let names: Vec<Option<String>> = list.iter().map(|(_, l)| short(l)).collect();
    list.iter()
        .zip(&names)
        .map(|((id, label), name)| match name {
            Some(n) if names.iter().filter(|m| m.as_ref() == Some(n)).count() == 1 => {
                (id.clone(), n.clone())
            }
            _ => (id.clone(), label.clone()),
        })
        .collect()
}

fn markers(_: &Path, text: &str) -> Vec<PreviewMarker> {
    let blocks = crate::previews::find(text);
    let names = crate::previews::names(&blocks);
    blocks
        .iter()
        .zip(names)
        .map(|(b, name)| PreviewMarker { line: b.line, name })
        .collect()
}

/// What the build and reader threads share with the session.
struct Shared {
    surface: Surface,
    events: Mutex<Vec<PreviewEvent>>,
    wake: Wake,
    /// The host now showing, and its generation (a newer build's host
    /// replaces it).
    host: Mutex<Option<Host>>,
    /// The host it replaced, kept showing until the new one shows (its
    /// layer goes with its process).
    previous: Mutex<Option<Host>>,
    generation: AtomicU64,
    /// Whether to ask hosts for their layers rather than frames.
    layers: bool,
    /// Its layer is what shows (it sends no frames).
    layered: AtomicBool,
    /// The pane's room for the preview (points), for a host showing its
    /// layer to lay out in (D-348).
    canvas: Mutex<Option<(f32, f32)>>,
    /// The previews' names (the window round a macOS preview shows them,
    /// D-353), and the size its window was dragged to, kept through
    /// rebuilds.
    titles: Mutex<Vec<String>>,
    window: Mutex<Option<(f64, f64)>>,
    /// The last recipe, with the sources' stamp and the device it was
    /// made for (D-357).
    recipe: Mutex<Option<(u64, Device, Recipe)>>,
    /// Where the host's previews are: index and appearance, for a new host.
    index: Mutex<usize>,
    dark: AtomicBool,
    /// The last build: the host program, the library and its generation
    /// (a crashed host is started again from it for another preview).
    built: Mutex<Option<(Program, PathBuf, u64)>>,
}

/// What shows a preview library: the macOS host, or the bridge to the iOS
/// host on a simulator (D-343). Both speak `host.swift`'s protocol.
#[derive(Clone, Debug)]
struct Program {
    path: PathBuf,
    args: Vec<std::ffi::OsString>,
}

/// Where a preview shows: on the Mac, or on a simulator (its UDID).
#[derive(Clone, Debug, PartialEq)]
enum Device {
    Mac,
    Simulator(String),
}

impl Device {
    fn of(id: Option<&str>) -> Self {
        match id.and_then(|d| d.strip_prefix("sim:")) {
            Some(udid) => Device::Simulator(udid.to_string()),
            None => Device::Mac,
        }
    }
}

impl Shared {
    fn event(&self, e: PreviewEvent) {
        self.events.lock().unwrap().push(e);
        (self.wake)();
    }
}

struct Host {
    /// Taken when it's stopped.
    child: Option<Child>,
    /// Lines for its standard input, written by a thread of their own.
    tx: Sender<String>,
    /// The build it was started for: it's the host showing while it's
    /// this (later builds are loaded into it, D-357).
    generation: u64,
    /// What it runs (a later build for the same loads into it).
    program: PathBuf,
}

impl Drop for Host {
    /// Its input closed first, so it can tidy up (the bridge turns the
    /// simulator's display off, D-358), then stopped if it hasn't gone
    /// within 300 ms: on a thread of its own, not to hold up the UI.
    fn drop(&mut self) {
        let (tx, _) = channel();
        drop(std::mem::replace(&mut self.tx, tx));
        let Some(mut child) = self.child.take() else {
            return;
        };
        std::thread::spawn(move || {
            let until = Instant::now() + std::time::Duration::from_millis(300);
            while Instant::now() < until {
                if matches!(child.try_wait(), Ok(Some(_))) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            let _ = child.kill();
            let _ = child.wait();
        });
    }
}

pub struct SwiftPreview {
    shared: Arc<Shared>,
    root: PathBuf,
    file: PathBuf,
    device: Device,
    /// The build under way stops when this is set.
    cancel: Arc<AtomicBool>,
}

impl SwiftPreview {
    pub fn start(root: &Path, req: PreviewRequest) -> Self {
        let shared = Arc::new(Shared {
            surface: Surface::new(),
            events: Mutex::default(),
            wake: req.wake.clone(),
            host: Mutex::default(),
            previous: Mutex::default(),
            generation: AtomicU64::new(0),
            layers: req.layers,
            layered: AtomicBool::new(false),
            canvas: Mutex::default(),
            titles: Mutex::default(),
            window: Mutex::default(),
            recipe: Mutex::default(),
            index: Mutex::new(req.index),
            dark: AtomicBool::new(req.dark),
            built: Mutex::default(),
        });
        let mut s = Self {
            shared,
            root: root.to_path_buf(),
            file: req.file.clone(),
            device: Device::of(req.device.as_deref()),
            cancel: Arc::default(),
        };
        if let Device::Simulator(udid) = &s.device {
            prepare_simulator(udid.clone(), s.root.clone());
        }
        s.build(req.text, false);
        s
    }

    fn send(&self, json: serde_json::Value) {
        if let Some(h) = self.shared.host.lock().unwrap().as_ref() {
            let _ = h.tx.send(json.to_string());
        }
    }

    /// Build again for `text`, on a worker; a build under way stops.
    /// Unless `full` (Refresh) or something else changed, only the
    /// previewed file is compiled again, and the running host loads it
    /// (D-357).
    fn build(&mut self, text: String, full: bool) {
        let blocks = crate::previews::find(&text);
        *self.shared.titles.lock().unwrap() = crate::previews::names(&blocks);
        self.cancel.store(true, Ordering::Relaxed);
        let cancel: Arc<AtomicBool> = Arc::default();
        self.cancel = cancel.clone();
        let generation = self.shared.generation.fetch_add(1, Ordering::Relaxed) + 1;
        let shared = self.shared.clone();
        let (root, file, device) = (self.root.clone(), self.file.clone(), self.device.clone());
        shared.event(PreviewEvent::Working(match device {
            Device::Mac => "Building…".into(),
            Device::Simulator(_) => "Building for the simulator…".into(),
        }));
        std::thread::Builder::new()
            .name("swift-preview-build".into())
            .spawn(move || {
                let t = Instant::now();
                // Its steps to the pane (D-355), while it's the newest.
                let s = shared.clone();
                PROGRESS.with(|p| {
                    *p.borrow_mut() = Some((
                        Box::new(move |step| {
                            if s.generation.load(Ordering::Relaxed) == generation {
                                s.event(PreviewEvent::Working(step));
                            }
                        }),
                        String::new(),
                    ))
                });
                // The target built (by the tools) only when something but
                // the previewed file changed, or when asked (D-357).
                let stamp = sources_stamp(&root, &file);
                let cached = shared
                    .recipe
                    .lock()
                    .unwrap()
                    .clone()
                    .filter(|(s, d, _)| !full && *s == stamp && *d == device)
                    .map(|(_, _, r)| r);
                let made = match cached {
                    Some(r) => Ok(r),
                    None => prepare(&root, &file, &device, &cancel).inspect(|r| {
                        *shared.recipe.lock().unwrap() = Some((stamp, device.clone(), r.clone()));
                    }),
                }
                .and_then(|r| {
                    let lib = compile(&r, &file, &text, generation, &cancel)?;
                    Ok((lib, r.program))
                });
                match made {
                    Ok((lib, host)) if !cancel.load(Ordering::Relaxed) => {
                        *shared.built.lock().unwrap() =
                            Some((host.clone(), lib.clone(), generation));
                        if let Err(e) = show_built(&shared, &host, &lib, generation) {
                            shared.event(PreviewEvent::Failed(e));
                        } else if std::env::var_os("OXIDE_TRACE_PREVIEW").is_some() {
                            eprintln!("preview: built in {} ms", t.elapsed().as_millis());
                        }
                    }
                    Ok(_) => {}
                    Err(e) if !cancel.load(Ordering::Relaxed) => {
                        shared.event(PreviewEvent::Failed(e));
                    }
                    Err(_) => {}
                }
            })
            .expect("spawn swift-preview-build");
    }
}

impl Drop for SwiftPreview {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.shared.host.lock().unwrap().take();
        self.shared.previous.lock().unwrap().take();
    }
}

impl PreviewSession for SwiftPreview {
    fn surface(&self) -> SurfaceId {
        self.shared.surface.id()
    }

    fn poll(&mut self) -> Vec<PreviewEvent> {
        std::mem::take(&mut *self.shared.events.lock().unwrap())
    }

    fn input(&mut self, input: &SurfaceInput) {
        use serde_json::json;
        let msg = match input {
            SurfaceInput::MouseDown {
                x,
                y,
                button,
                clicks,
            } => {
                json!({ "cmd": "mouse", "kind": "down", "x": x, "y": y, "button": button, "clicks": clicks })
            }
            SurfaceInput::MouseUp { x, y, button } => {
                json!({ "cmd": "mouse", "kind": "up", "x": x, "y": y, "button": button })
            }
            SurfaceInput::MouseDragged { x, y } => {
                json!({ "cmd": "mouse", "kind": "drag", "x": x, "y": y })
            }
            SurfaceInput::MouseMoved { x, y } => {
                json!({ "cmd": "mouse", "kind": "move", "x": x, "y": y })
            }
            SurfaceInput::Scroll { x, y, dx, dy, .. } => {
                json!({ "cmd": "scroll", "x": x, "y": y, "dx": dx, "dy": dy })
            }
            SurfaceInput::Key {
                key,
                text,
                modifiers,
            } => json!({ "cmd": "key", "key": key, "text": text, "mods": modifiers }),
            SurfaceInput::Text(t) => json!({ "cmd": "text", "text": t }),
            // The preview's window is key (caret, focus ring) while the
            // canvas has the focus.
            SurfaceInput::Focus(on) => json!({ "cmd": "focus", "on": on }),
            // Gone from the canvas: nothing hovered there (D-358).
            SurfaceInput::MouseExited => {
                json!({ "cmd": "mouse", "kind": "exit", "x": -1, "y": -1 })
            }
        };
        self.send(msg);
    }

    fn refresh(&mut self, text: &str) {
        self.build(text.to_string(), false);
    }

    fn rebuild(&mut self, text: &str) {
        self.build(text.to_string(), true);
    }

    fn select(&mut self, index: usize) {
        *self.shared.index.lock().unwrap() = index;
        let alive = self.shared.host.lock().unwrap().is_some();
        let built = self.shared.built.lock().unwrap().clone();
        match built {
            // It crashed: a new host on the same library.
            Some((host, lib, generation)) if !alive => {
                if let Err(e) = launch(&self.shared, &host, &lib, generation) {
                    self.shared.event(PreviewEvent::Failed(e));
                }
            }
            _ => self.send(serde_json::json!({ "cmd": "show", "index": index })),
        }
    }

    fn set_canvas(&mut self, width: f32, height: f32) {
        *self.shared.canvas.lock().unwrap() = Some((width, height));
        self.send(serde_json::json!({ "cmd": "canvas", "w": width, "h": height }));
    }

    fn picture(&mut self) {
        if self.shared.layered.load(Ordering::Relaxed) {
            // Its layer is the system's to draw: the host draws one.
            self.send(serde_json::json!({ "cmd": "picture" }));
        } else if let Some(f) = oxide_render::surface_frame(self.shared.surface.id()) {
            self.shared.event(PreviewEvent::Picture {
                width: f.width,
                height: f.height,
                pixels: f.pixels,
            });
        }
    }

    fn set_dark(&mut self, dark: bool) {
        self.shared.dark.store(dark, Ordering::Relaxed);
        self.send(serde_json::json!({ "cmd": "dark", "on": dark }));
    }
}

/// A build thread's progress sink and the last step it was told.
type ProgressSink = Option<(Box<dyn Fn(String)>, String)>;

thread_local! {
    /// Where a build thread's steps go (D-355): the pane's progress line.
    static PROGRESS: std::cell::RefCell<ProgressSink> = const { std::cell::RefCell::new(None) };
}

/// Report `step` (once, if it's new) to this thread's progress sink.
fn progress(step: &str) {
    PROGRESS.with(|p| {
        if let Some((sink, last)) = p.borrow_mut().as_mut()
            && last != step
        {
            *last = step.to_string();
            sink(step.to_string());
        }
    });
}

/// What a build tool's output line says it's doing, briefly (D-355):
/// `swift build`'s `[2 / 6] Greeter`, `xcodebuild`'s tasks (`SwiftCompile`,
/// `Ld`, `CodeSign`…). `None` for lines that aren't steps.
fn step_of(line: &str) -> Option<String> {
    let line = line.trim();
    let target = line
        .split("(in target '")
        .nth(1)
        .and_then(|t| t.split('\'').next())
        .map(|t| format!(" · {t}"))
        .unwrap_or_default();
    let file = |p: &str| p.rsplit('/').next().unwrap_or(p).to_string();
    if let Some(rest) = line.strip_prefix('[') {
        // `[2 / 6] Greeter` (or `[2/6] Compiling Greeter File.swift`).
        let (count, what) = rest.split_once(']')?;
        let count: String = count.chars().filter(|c| !c.is_whitespace()).collect();
        let what = what.trim();
        return Some(if what.is_empty() {
            format!("Building ({count})")
        } else {
            format!("Building {what} ({count})")
        });
    }
    let word = line.split_whitespace().next()?;
    let words: Vec<&str> = line.split_whitespace().collect();
    match word {
        "Building" if line.starts_with("Building for") => Some("Building".into()),
        "Fetching" | "Cloning" | "Resolving" | "Computing" => Some(line.to_string()),
        "Resolve" if line.starts_with("Resolve Package Graph") => Some("Resolving packages".into()),
        "CreateBuildDescription" | "ComputeTargetDependencyGraph" => {
            Some("Planning the build".into())
        }
        "SwiftCompile" => {
            // `SwiftCompile normal arm64 /path/File.swift (in target …)`.
            let f = words.iter().find(|w| w.ends_with(".swift"))?;
            Some(format!("Compiling {}{target}", file(f)))
        }
        "SwiftEmitModule" => Some(format!("Emitting the module{target}")),
        "CompileC" => {
            let f = words
                .iter()
                .find(|w| [".c", ".m", ".mm", ".cpp"].iter().any(|x| w.ends_with(x)))?;
            Some(format!("Compiling {}{target}", file(f)))
        }
        "CompileAssetCatalog" | "CompileAssetCatalogVariant" => {
            Some(format!("Compiling assets{target}"))
        }
        "CompileStoryboard" | "CompileXIB" => Some(format!("Compiling interfaces{target}")),
        "Ld" => Some(format!("Linking {}{target}", file(words.get(1)?))),
        "CodeSign" => Some(format!("Signing {}{target}", file(words.get(1)?))),
        "ProcessInfoPlistFile" => Some(format!("Writing Info.plist{target}")),
        _ => None,
    }
}

/// Run `cmd`, killed if `cancel` is set; its output, or its first error
/// line (else the end of what it said) as the failure.
fn run(cmd: &mut Command, cancel: &AtomicBool, what: &str) -> Result<std::process::Output, String> {
    let t = Instant::now();
    let out = run_streaming(cmd, cancel).map_err(|e| format!("Can't run {what}: {e}"))?;
    if std::env::var_os("OXIDE_TRACE_PREVIEW").is_some() {
        eprintln!("preview: {what} took {} ms", t.elapsed().as_millis());
    }
    if out.status.success() {
        return Ok(out);
    }
    if std::env::var_os("OXIDE_TRACE_PREVIEW").is_some() {
        eprintln!(
            "preview: {what} failed: {cmd:?}\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    // Another build rewrote an input meanwhile: said so, for a retry.
    if text.contains("was modified during the build") {
        return Err("An input was modified during the build".into());
    }
    // A file's diagnostic (`path:line:col: error: …`) before a summary
    // (`error: SwiftCompile normal …`).
    let first = text
        .lines()
        .find(|l| l.contains(": error: "))
        .or_else(|| text.lines().find(|l| l.contains("error:")))
        .or_else(|| text.lines().rev().find(|l| !l.trim().is_empty()))
        .unwrap_or("failed")
        .trim();
    Err(short_error(first))
}

/// A `swift`/`swiftc` named by its path in a toolchain (D-361) isn't
/// xcrun's shim: nothing tells it the SDK, where Apple platforms keep the
/// standard library ("unable to load standard library for target"). Given
/// none (`SDKROOT` or `-sdk`), it gets the macOS SDK of the Xcode it comes
/// from, else xcrun's (D-363).
fn with_mac_sdk(cmd: &mut Command) {
    let exe = Path::new(cmd.get_program());
    let tool = exe
        .file_name()
        .is_some_and(|n| n == "swift" || n == "swiftc");
    let named = cmd.get_envs().any(|(k, _)| k == "SDKROOT")
        || cmd.get_args().any(|a| a == "-sdk" || a == "--sdk");
    if !tool || named || std::env::var_os("SDKROOT").is_some() {
        return;
    }
    if let Some(sdk) = mac_sdk_for(exe) {
        cmd.env("SDKROOT", sdk);
    }
}

/// The macOS SDK matching the compiler at `exe`: its Xcode's
/// (`….app/Contents/Developer/Toolchains/…`), else xcrun's.
fn mac_sdk_for(exe: &Path) -> Option<PathBuf> {
    let own = exe
        .ancestors()
        .find(|a| a.file_name().is_some_and(|n| n == "Developer"))
        .map(|d| d.join("Platforms/MacOSX.platform/Developer/SDKs/MacOSX.sdk"))
        .filter(|p| p.is_dir());
    if own.is_some() {
        return own;
    }
    static XCRUN: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    XCRUN
        .get_or_init(|| {
            let out = Command::new("xcrun")
                .args(["--sdk", "macosx", "--show-sdk-path"])
                .output()
                .ok()?;
            let p = String::from_utf8_lossy(&out.stdout).trim().to_string();
            (out.status.success() && !p.is_empty()).then(|| PathBuf::from(p))
        })
        .clone()
}

/// `cmd`, cancellable, its output read line by line as it comes: each
/// line's step (`step_of`) goes to the thread's progress sink.
fn run_streaming(cmd: &mut Command, cancel: &AtomicBool) -> std::io::Result<std::process::Output> {
    use std::sync::mpsc;
    with_mac_sdk(cmd);
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let (tx, rx) = mpsc::channel::<(bool, String)>();
    let reader =
        |pipe: Option<Box<dyn Read + Send>>, err: bool, tx: mpsc::Sender<(bool, String)>| {
            std::thread::spawn(move || {
                if let Some(p) = pipe {
                    let mut r = BufReader::new(p);
                    let mut line = Vec::new();
                    while matches!(r.read_until(b'\n', &mut line), Ok(n) if n > 0) {
                        let _ = tx.send((err, String::from_utf8_lossy(&line).into_owned()));
                        line.clear();
                    }
                }
            })
        };
    let a = reader(
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
        false,
        tx.clone(),
    );
    let b = reader(
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
        true,
        tx,
    );
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let mut take = |(err, line): (bool, String)| {
        if let Some(step) = step_of(&line) {
            progress(&step);
        }
        if err { &mut stderr } else { &mut stdout }.extend_from_slice(line.as_bytes());
    };
    let status = loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            break child.wait()?;
        }
        match rx.recv_timeout(std::time::Duration::from_millis(10)) {
            Ok(l) => take(l),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if let Some(status) = child.try_wait()? {
                    break status;
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break child.wait()?,
        }
    };
    let _ = (a.join(), b.join());
    for l in rx.try_iter() {
        take(l);
    }
    Ok(std::process::Output {
        status,
        stdout,
        stderr,
    })
}

/// A compiler's `path:line:col: error: message` as `Line 38: message`
/// (the pane's status has little room); else as it is.
fn short_error(line: &str) -> String {
    let Some((place, message)) = line.split_once(": error: ") else {
        return line.to_string();
    };
    let mut parts = place.rsplitn(3, ':');
    let (_col, row) = (parts.next(), parts.next());
    match row.and_then(|r| r.parse::<u32>().ok()) {
        Some(row) => format!("Line {row}: {message}"),
        None => message.to_string(),
    }
}

/// Steps 1 to 3: the host (cached), the target, the thunk library.
/// Returns the library's path and the host's.
fn prepare(
    root: &Path,
    file: &Path,
    device: &Device,
    cancel: &AtomicBool,
) -> Result<Recipe, String> {
    if !cfg!(target_os = "macos") {
        return Err("Previews run on macOS".into());
    }
    let Some((pkg, target)) = crate::run::locate(file) else {
        // In an Xcode project (D-342; on a simulator, D-350).
        return prepare_xcode(root, file, device, cancel);
    };
    let swift = crate::sdk_tool_for("swift", root);
    let swiftc = crate::sdk_tool_for("swiftc", root);
    // On a simulator: the package built for it, with its SDK (D-343).
    let sim = match device {
        Device::Mac => None,
        Device::Simulator(udid) => {
            let sdk = simulator_sdk(cancel)?;
            let triple = format!("arm64-apple-ios{}-simulator", minimum_ios(&pkg));
            Some((udid.clone(), sdk, triple))
        }
    };
    let program = match &sim {
        None => Program {
            path: host_program(&swiftc, cancel)?,
            args: Vec::new(),
        },
        Some((udid, sdk, _)) => {
            let app = ios_host_app(&swiftc, sdk, cancel)?;
            Program {
                path: bridge_program(&swiftc, cancel)?,
                args: vec![udid.into(), app.into_os_string(), IOS_HOST_ID.into()],
            }
        }
    };
    let platform: Vec<String> = match &sim {
        None => Vec::new(),
        Some((_, sdk, triple)) => vec![
            "--triple".into(),
            triple.clone(),
            "--sdk".into(),
            sdk.to_string_lossy().into_owned(),
        ],
    };
    run(
        Command::new(&swift)
            .args(["build", "--target", &target])
            .args(&platform)
            .current_dir(&pkg),
        cancel,
        "swift build",
    )?;
    let bin = run(
        Command::new(&swift)
            .args(["build", "--show-bin-path"])
            .args(&platform)
            .current_dir(&pkg),
        cancel,
        "swift build",
    )?;
    let bin = PathBuf::from(String::from_utf8_lossy(&bin.stdout).trim());
    // What the target is built of and depends on: every module object
    // and static library the build made, but the package's tests and
    // programs (their `main`, their test frameworks).
    let skip = programs_and_tests(&swift, &pkg, cancel);
    let mut libs: Vec<std::ffi::OsString> = Vec::new();
    for e in std::fs::read_dir(&bin).into_iter().flatten().flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if let Some(module) = n.strip_suffix(".o") {
            if !skip.iter().any(|s| s == module) {
                libs.push(e.path().into_os_string());
            }
        } else if let Some(lib) = n.strip_prefix("lib").and_then(|n| n.strip_suffix(".a"))
            && !skip.iter().any(|s| s == lib)
        {
            libs.push(format!("-l{lib}").into());
        }
    }
    libs.sort();
    let target_triple = match &sim {
        None => format!(
            "{}-apple-macosx{}",
            std::env::consts::ARCH,
            minimum_macos(&pkg)
        ),
        Some((_, _, triple)) => triple.clone(),
    };
    let mut args: Vec<std::ffi::OsString> = Vec::new();
    let mut env = Vec::new();
    if let Some((_, sdk, _)) = &sim {
        env.push(("SDKROOT".to_string(), sdk.clone().into_os_string()));
        args.extend(["-sdk".into(), sdk.clone().into_os_string()]);
    }
    args.extend(
        [
            "-emit-library",
            "-module-name",
            MODULE,
            "-parse-as-library",
            "-Onone",
        ]
        .map(std::ffi::OsString::from),
    );
    args.extend([
        "-I".into(),
        bin.clone().into_os_string(),
        "-L".into(),
        bin.into_os_string(),
    ]);
    args.extend(libs);
    args.extend(["-target".into(), target_triple.into()]);
    args.extend([THUNK.into(), "-o".into(), LIB.into()]);
    Ok(Recipe {
        program,
        out: pkg.join(".build/oxide-previews"),
        thunk_suffix: "",
        target,
        cwd: pkg,
        steps: vec![Step {
            what: "Compiling the preview",
            exe: PathBuf::from(&swiftc),
            args,
            env,
        }],
    })
}

/// Steps 1 to 3 for a file in an Xcode project (D-342): the host, the
/// scheme that builds the file's target (for My Mac, into the DerivedData
/// Run and the build server use), then the thunk compiled with the file's
/// own arguments (the build server's index: SDK, target, search paths;
/// its module's sources and name left out) against the target's objects
/// and everything the build made (package objects, frameworks).
fn prepare_xcode(
    root: &Path,
    file: &Path,
    device: &Device,
    cancel: &AtomicBool,
) -> Result<Recipe, String> {
    let project = crate::xcode::project_root(file)
        .ok_or("Previews are for files in a package or an Xcode project")?;
    let container =
        crate::xcode::active_now(&project).ok_or("No Xcode workspace or project here")?;
    let dir = container.path.parent().unwrap_or(&project).to_path_buf();
    let swiftc = crate::sdk_tool_for("swiftc", root);
    // On a simulator (D-350): the scheme built for it, the file's
    // arguments (the index's are this Mac's) moved to its SDK and build
    // folders, and the bridge to show it.
    let sim = match device {
        Device::Mac => None,
        Device::Simulator(udid) => Some((udid.clone(), simulator_sdk(cancel)?)),
    };
    let program = match &sim {
        None => Program {
            path: host_program(&swiftc, cancel)?,
            args: Vec::new(),
        },
        Some((udid, sdk)) => {
            let app = ios_host_app(&swiftc, sdk, cancel)?;
            Program {
                path: bridge_program(&swiftc, cancel)?,
                args: vec![udid.into(), app.into_os_string(), IOS_HOST_ID.into()],
            }
        }
    };
    let config = if sim.is_some() {
        "Debug-iphonesimulator"
    } else {
        "Debug"
    };
    let index = crate::tooling::swift::bsp::load_index(&dir, &container.path);
    let canonical = std::fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
    let (target, args) = index
        .files
        .get(&canonical)
        .cloned()
        .ok_or("No scheme builds this file (its target isn't in a scheme)")?;
    let scheme = index
        .schemes
        .iter()
        .find(|(_, ts)| ts.contains(&target))
        .map(|(s, _)| s.clone())
        .ok_or("No scheme builds this file's target")?;
    let dd = crate::run::derived_data(&dir);
    let destination = match &sim {
        None => "platform=macOS".to_string(),
        Some((udid, _)) => format!("platform=iOS Simulator,id={udid}"),
    };
    run(
        Command::new("xcodebuild")
            .args(crate::tooling::swift::bsp::xcodebuild_container(&container.path))
            .args(["-scheme", &scheme, "-configuration", "Debug"])
            .args(["-destination", &destination])
            .arg("-derivedDataPath")
            .arg(&dd)
            .arg("build")
            .current_dir(&dir),
        cancel,
        "xcodebuild",
    )
    .map_err(|e| match &sim {
        Some(_) if e.contains("Unable to find a destination") || e.contains("does not support") => {
            format!("\"{scheme}\" doesn't build for the iOS Simulator (its targets are for other platforms)")
        }
        _ => e,
    })?;
    let products = dd.join("Build/Products").join(config);
    let out = dd.join("OxIDEPreviews");
    // Compiled, then linked, in two steps: in one, the driver plans the
    // thunk's object under one temporary name and links another with the
    // indexer's arguments (D-342).
    let mut flags = xcode_flags(&args);
    if let Some((_, sdk)) = &sim {
        let version = sdk_version(sdk, cancel)?;
        flags = for_simulator(&flags, sdk, &version, &dd);
    }
    let env: Vec<(String, std::ffi::OsString)> = sim
        .as_ref()
        .map(|(_, sdk)| ("SDKROOT".to_string(), sdk.clone().into_os_string()))
        .into_iter()
        .collect();
    let mut compile: Vec<std::ffi::OsString> = flags.iter().map(Into::into).collect();
    compile.extend(
        [
            "-module-name",
            MODULE,
            "-parse-as-library",
            "-Onone",
            "-c",
            THUNK,
            "-o",
            OBJECT,
        ]
        .map(std::ffi::OsString::from),
    );
    let mut link: Vec<std::ffi::OsString> = Vec::new();
    // Only what the link needs: the SDK and the target.
    for (i, a) in flags.iter().enumerate() {
        if (a == "-sdk" || a == "-target") && i + 1 < flags.len() {
            link.extend([a.into(), (&flags[i + 1]).into()]);
        }
    }
    link.extend(["-emit-library", "-module-name", MODULE, OBJECT].map(std::ffi::OsString::from));
    // The target's objects, and what the build made beside them.
    link.extend(
        target_objects(&dd, &target, config)
            .into_iter()
            .map(PathBuf::into_os_string),
    );
    for e in std::fs::read_dir(&products).into_iter().flatten().flatten() {
        let p = e.path();
        match p.extension().and_then(|x| x.to_str()) {
            Some("o") => link.push(p.into_os_string()),
            Some("framework") => {
                if let Some(name) = p.file_stem() {
                    link.extend(["-framework".into(), name.to_os_string()]);
                }
            }
            _ => {}
        }
    }
    link.extend([
        "-L".into(),
        products.clone().into_os_string(),
        "-F".into(),
        products.clone().into_os_string(),
        "-Xlinker".into(),
        "-rpath".into(),
        "-Xlinker".into(),
        products.into_os_string(),
        "-o".into(),
        LIB.into(),
    ]);
    Ok(Recipe {
        program,
        out,
        // Not the file's own name: the driver names temporary objects
        // after inputs, and the target's object of that name is linked.
        thunk_suffix: "Preview",
        target,
        cwd: dir,
        steps: vec![
            Step {
                what: "Compiling the preview",
                exe: PathBuf::from(&swiftc),
                args: compile,
                env: env.clone(),
            },
            Step {
                what: "Linking the preview",
                exe: PathBuf::from(&swiftc),
                args: link,
                env,
            },
        ],
    })
}

/// Placeholders in a recipe's arguments (D-357): the thunk, its object,
/// the library and the module, which are a build's own.
const THUNK: &str = "{thunk}";
const OBJECT: &str = "{object}";
const LIB: &str = "{lib}";
const MODULE: &str = "{module}";

/// How a preview library is made once the tools have built the target
/// (D-357): kept by the session and run again for an edit to the
/// previewed file alone (it's compiled into the thunk, so the target
/// needn't be built again), with what shows it.
#[derive(Clone)]
struct Recipe {
    program: Program,
    /// Where thunks and libraries go, and the commands' folder.
    out: PathBuf,
    cwd: PathBuf,
    thunk_suffix: &'static str,
    /// The target the thunk imports.
    target: String,
    steps: Vec<Step>,
}

#[derive(Clone)]
struct Step {
    what: &'static str,
    exe: PathBuf,
    args: Vec<std::ffi::OsString>,
    env: Vec<(String, std::ffi::OsString)>,
}

/// Step 3: the thunk of `text` compiled into a library of its own (its
/// module named for the build, so libraries loaded into one host don't
/// clash).
fn compile(
    recipe: &Recipe,
    file: &Path,
    text: &str,
    generation: u64,
    cancel: &AtomicBool,
) -> Result<PathBuf, String> {
    let out = &recipe.out;
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let stem = file
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let thunk = out.join(format!("{stem}{}.swift", recipe.thunk_suffix));
    std::fs::write(
        &thunk,
        crate::previews::thunk(text, &file.to_string_lossy(), &recipe.target),
    )
    .map_err(|e| e.to_string())?;
    // Older libraries of this file go (a host keeps what it mapped).
    for e in std::fs::read_dir(out).into_iter().flatten().flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if n.starts_with(&format!("{stem}-")) && n.ends_with(".dylib") {
            let _ = std::fs::remove_file(e.path());
        }
    }
    let lib = out.join(format!("{stem}-{generation}.dylib"));
    let object = out.join(format!("{stem}Preview.o"));
    let module = format!("OxidePreview{generation}");
    let fill = |a: &std::ffi::OsString| -> std::ffi::OsString {
        match a.to_str() {
            Some(THUNK) => thunk.clone().into_os_string(),
            Some(OBJECT) => object.clone().into_os_string(),
            Some(LIB) => lib.clone().into_os_string(),
            Some(MODULE) => module.clone().into(),
            _ => a.clone(),
        }
    };
    for step in &recipe.steps {
        progress(step.what);
        let mut cmd = Command::new(&step.exe);
        cmd.args(step.args.iter().map(fill))
            .current_dir(&recipe.cwd);
        for (k, v) in &step.env {
            cmd.env(k, v);
        }
        // The build server's prepare builds into the same DerivedData
        // (D-341): an input it rewrote while this read it is read again.
        let mut tries = 0;
        loop {
            match run(&mut cmd, cancel, "swiftc") {
                Err(e) if e.contains("modified during the build") && tries < 3 => {
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(500));
                }
                r => {
                    r?;
                    break;
                }
            }
        }
    }
    Ok(lib)
}

/// What the target's build depends on besides the previewed file: its
/// project's other sources and manifests, by path and modification time
/// (D-357). Unchanged, an edit to the previewed file needs no new build.
fn sources_stamp(root: &Path, file: &Path) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let mut stack = vec![root.to_path_buf()];
    let mut seen = 0;
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let name = e.file_name().to_string_lossy().into_owned();
            let path = e.path();
            let Ok(meta) = e.metadata() else { continue };
            if meta.is_dir() {
                let skip = name.starts_with('.')
                    || matches!(name.as_str(), "DerivedData" | "build" | "Build");
                if !skip {
                    stack.push(path);
                }
                continue;
            }
            let wanted = [".swift", ".h", ".m", ".mm", ".c", ".cpp", ".pbxproj"]
                .iter()
                .any(|x| name.ends_with(x))
                || name == "Package.swift"
                || name == "Package.resolved";
            if !wanted || path == file {
                continue;
            }
            seen += 1;
            if seen > 50_000 {
                return 0;
            }
            path.hash(&mut h);
            meta.modified().ok().hash(&mut h);
        }
    }
    h.finish()
}

/// The simulator SDK's version ("27.2"), for the thunk's target.
fn sdk_version(sdk: &Path, cancel: &AtomicBool) -> Result<String, String> {
    let out = run(
        Command::new("xcrun")
            .args(["--sdk"])
            .arg(sdk)
            .arg("--show-sdk-version"),
        cancel,
        "xcrun",
    )?;
    let v = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if v.is_empty() {
        return Err("Can't read the iOS Simulator SDK's version".into());
    }
    Ok(v)
}

/// A file's arguments for this Mac (the index's) for the simulator
/// instead (D-350): its SDK, an iOS simulator target (the SDK's version,
/// at least what the build was for), the build's folders for its
/// configuration (`Debug` → `Debug-iphonesimulator`) and the platform's
/// (`MacOSX.platform` → `iPhoneSimulator.platform`).
fn for_simulator(flags: &[String], sdk: &Path, version: &str, dd: &Path) -> Vec<String> {
    let dd = dd.to_string_lossy();
    // xcodebuild may spell it without the `/private` a symlinked folder's
    // real path has (`/var/folders/…` for `/private/var/folders/…`): a
    // home folder there (D-1067).
    let short = dd.strip_prefix("/private").filter(|s| s.starts_with('/'));
    let ours = |a: &str| a.contains(dd.as_ref()) || short.is_some_and(|s| a.contains(s));
    let mut out = Vec::new();
    let mut next: Option<String> = None;
    let mut i = 0;
    while i < flags.len() {
        let a = &flags[i];
        i += 1;
        if let Some(v) = next.take() {
            out.push(v);
            continue;
        }
        // The macOS SDK's stat cache (`-Xcc -ivfsstatcache -Xcc <file>`).
        if a == "-Xcc" && flags.get(i).is_some_and(|f| f == "-ivfsstatcache") {
            i += 3;
            continue;
        }
        match a.as_str() {
            "-sdk" => {
                out.push(a.clone());
                next = Some(sdk.to_string_lossy().into_owned());
                continue;
            }
            "-target" => {
                out.push(a.clone());
                next = Some(format!("arm64-apple-ios{version}-simulator"));
                continue;
            }
            _ => {}
        }
        let mut a = a.clone();
        if ours(&a) {
            a = a.replace("/Debug/", "/Debug-iphonesimulator/");
            if a.ends_with("/Debug") {
                a.push_str("-iphonesimulator");
            }
        }
        if a.contains("MacOSX.platform") {
            a = a.replace("MacOSX.platform", "iPhoneSimulator.platform");
        }
        // The headers' overlay folder is named with a hash per platform
        // (`<project>-<hash>-VFS`): the simulator's, beside it.
        if a.contains("-VFS/") && !Path::new(&a).exists() {
            a = other_vfs(&a).unwrap_or(a);
        }
        out.push(a);
    }
    out
}

/// `…/<config>/<project>-<hash>-VFS/<file>` where the folder is named
/// otherwise for the simulator (`…-VFS-iphonesimulator`): the folder of
/// that kind beside it that has the file.
fn other_vfs(path: &str) -> Option<String> {
    let p = Path::new(path);
    let file = p.file_name()?;
    let vfs = p.parent()?;
    let dir = vfs.parent()?;
    let name = vfs.file_name()?.to_string_lossy();
    let project = name.rsplitn(3, '-').nth(2)?.to_string();
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|d| {
            d.file_name().is_some_and(|n| {
                let n = n.to_string_lossy();
                n.starts_with(&format!("{project}-")) && n.contains("-VFS")
            }) && d.join(file).exists()
        })
        .map(|d| d.join(file).to_string_lossy().into_owned())
}

/// A file's index arguments for compiling the thunk: its module's name
/// and sources left out (the thunk is its own module, the target's code
/// linked in), and what sets outputs or stops before linking (`-c`, index
/// and dependency outputs), which the indexer's arguments carry.
fn xcode_flags(args: &[String]) -> Vec<String> {
    const WITH_VALUE: &[&str] = &[
        "-module-name",
        "-index-store-path",
        "-output-file-map",
        "-emit-module-path",
        "-emit-objc-header-path",
        "-emit-dependencies-path",
        "-const-gather-protocols-file",
    ];
    const ALONE: &[&str] = &[
        "-c",
        "-emit-const-values",
        "-emit-module",
        "-emit-dependencies",
        "-emit-objc-header",
        "-incremental",
        "-parseable-output",
        "-index-system-modules",
    ];
    let mut out = Vec::new();
    let mut skip = false;
    for a in args {
        if skip {
            skip = false;
            continue;
        }
        if WITH_VALUE.contains(&a.as_str()) {
            skip = true;
            continue;
        }
        if ALONE.contains(&a.as_str()) {
            continue;
        }
        if a.ends_with(".swift") && Path::new(a).is_absolute() {
            continue;
        }
        out.push(a.clone());
    }
    out
}

/// The object files `xcodebuild` compiled `target`'s sources into for
/// `config` (`Debug`, `Debug-iphonesimulator`):
/// `Intermediates.noindex/…/<config>/<target>.build/Objects-normal/<arch>`.
fn target_objects(dd: &Path, target: &str, config: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![(dd.join("Build/Intermediates.noindex"), 0)];
    let want = format!("{target}.build");
    while let Some((d, depth)) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if !p.is_dir() {
                continue;
            }
            // The target's folder holds `Objects-normal` (a project named
            // as its target has a `<name>.build` above it too).
            if e.file_name().to_string_lossy() == want
                && p.join("Objects-normal").is_dir()
                && p.parent()
                    .and_then(|d| d.file_name())
                    .is_some_and(|d| d == config)
            {
                // Xcode's names for the architectures.
                let arch = match std::env::consts::ARCH {
                    "aarch64" => "arm64",
                    a => a,
                };
                let objects = p.join("Objects-normal").join(arch);
                out.extend(
                    std::fs::read_dir(&objects)
                        .into_iter()
                        .flatten()
                        .flatten()
                        .map(|o| o.path())
                        .filter(|o| o.extension().is_some_and(|x| x == "o")),
                );
            } else if depth < 4 {
                stack.push((p, depth + 1));
            }
        }
    }
    out
}

/// The package's test and executable targets (left out of a preview's
/// library), from `swift package describe`.
fn programs_and_tests(swift: &str, pkg: &Path, cancel: &AtomicBool) -> Vec<String> {
    let Ok(out) = run(
        Command::new(swift)
            .args(["package", "describe", "--type", "json"])
            .current_dir(pkg),
        cancel,
        "swift package describe",
    ) else {
        return Vec::new();
    };
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
    v["targets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| matches!(t["type"].as_str(), Some("test" | "executable" | "snippet")))
        .filter_map(|t| t["name"].as_str().map(str::to_string))
        .collect()
}

/// The package's macOS deployment target (`platforms:`), at least 14 (the
/// thunk's SwiftUI).
fn minimum_macos(pkg: &Path) -> String {
    platform_version(pkg, ".macOS(", 14)
}

/// A platform's version in the package's `platforms:` (`call` is
/// `.macOS(`), at least `least`.
fn platform_version(pkg: &Path, call: &str, least: u32) -> String {
    let manifest = std::fs::read_to_string(pkg.join("Package.swift")).unwrap_or_default();
    let found = manifest
        .split(call)
        .nth(1)
        .and_then(|r| r.split(')').next())
        .map(|v| {
            v.trim()
                .trim_start_matches(".v")
                .trim_matches('"')
                .replace('_', ".")
        });
    match found.and_then(|v| {
        v.split('.')
            .next()
            .and_then(|m| m.parse::<u32>().ok())
            .map(|m| (m, v))
    }) {
        Some((major, v)) if major >= least => v,
        _ => format!("{least}.0"),
    }
}

/// A folder in the cache for a program built from `source` with
/// `swiftc` (keyed by both), and whether it's there already (`made`
/// exists in it).
fn cache_dir(source: &str, swiftc: &str, made: &str) -> Result<(PathBuf, bool), String> {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    source.hash(&mut h);
    swiftc.hash(&mut h);
    let home = std::env::var_os("HOME").ok_or("no home folder")?;
    let dir = PathBuf::from(home)
        .join("Library/Caches/OxIDE/preview-host")
        .join(format!("{:016x}", h.finish()));
    let ready = dir.join(made).exists();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok((dir, ready))
}

/// A macOS program from `source`, built once and kept in the cache
/// folder.
fn mac_program(
    source: &str,
    name: &str,
    swiftc: &str,
    cancel: &AtomicBool,
) -> Result<PathBuf, String> {
    let (dir, ready) = cache_dir(source, swiftc, name)?;
    let program = dir.join(name);
    if ready {
        return Ok(program);
    }
    let src = dir.join(format!("{name}.swift"));
    std::fs::write(&src, source).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!("{name}.tmp"));
    run(
        Command::new(swiftc)
            .args(["-O", "-parse-as-library"])
            .arg(&src)
            .arg("-o")
            .arg(&tmp),
        cancel,
        "swiftc (the preview host)",
    )?;
    std::fs::rename(&tmp, &program).map_err(|e| e.to_string())?;
    Ok(program)
}

/// The preview host for `swiftc`'s toolchain.
fn host_program(swiftc: &str, cancel: &AtomicBool) -> Result<PathBuf, String> {
    mac_program(HOST_SOURCE, "oxide-preview-host", swiftc, cancel)
}

/// The bridge to the iOS host on a simulator (D-343).
fn bridge_program(swiftc: &str, cancel: &AtomicBool) -> Result<PathBuf, String> {
    // A script, not a library: no `-parse-as-library`.
    let (dir, ready) = cache_dir(BRIDGE_SOURCE, swiftc, "oxide-sim-bridge")?;
    let program = dir.join("oxide-sim-bridge");
    if ready {
        return Ok(program);
    }
    let src = dir.join("main.swift");
    std::fs::write(&src, BRIDGE_SOURCE).map_err(|e| e.to_string())?;
    let tmp = dir.join("oxide-sim-bridge.tmp");
    run(
        Command::new(swiftc).arg("-O").arg(&src).arg("-o").arg(&tmp),
        cancel,
        "swiftc (the simulator bridge)",
    )?;
    std::fs::rename(&tmp, &program).map_err(|e| e.to_string())?;
    Ok(program)
}

/// The simulator's SDK (from the selected Xcode).
fn simulator_sdk(cancel: &AtomicBool) -> Result<PathBuf, String> {
    let out = run(
        Command::new("xcrun").args(["--sdk", "iphonesimulator", "--show-sdk-path"]),
        cancel,
        "xcrun",
    )
    .map_err(|_| "No iOS Simulator SDK: install Xcode's iOS platform".to_string())?;
    Ok(PathBuf::from(String::from_utf8_lossy(&out.stdout).trim()))
}

/// The iOS host app for the simulator (`host_ios.swift`), built once per
/// toolchain and SDK and signed ad hoc, as the simulator wants.
/// A simulator readied while the preview builds (D-357): booted (a cold
/// boot's services take 8–10 s to settle, which the build overlaps) and,
/// if the preview app is built already, installed. Booted devices stay
/// booted; a running one costs nothing here.
fn prepare_simulator(udid: String, root: PathBuf) {
    let _ = std::thread::Builder::new()
        .name("swift-preview-simulator".into())
        .spawn(move || {
            let simctl = |args: &[&str]| {
                Command::new("xcrun")
                    .arg("simctl")
                    .args(args)
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
            };
            let _ = simctl(&["boot", &udid]);
            let _ = simctl(&["bootstatus", &udid, "-b"]);
            let cancel = AtomicBool::new(false);
            let swiftc = crate::sdk_tool_for("swiftc", &root);
            if let Ok(sdk) = simulator_sdk(&cancel) {
                let key = format!("{swiftc}\n{}", sdk.display());
                if let Ok((dir, true)) =
                    cache_dir(IOS_HOST_SOURCE, &key, "OxidePreviewHost.app/Info.plist")
                {
                    let app = dir.join("OxidePreviewHost.app");
                    let _ = simctl(&["install", &udid, &app.to_string_lossy()]);
                }
            }
        });
}

fn ios_host_app(swiftc: &str, sdk: &Path, cancel: &AtomicBool) -> Result<PathBuf, String> {
    let key = format!("{swiftc}\n{}", sdk.display());
    let (dir, ready) = cache_dir(IOS_HOST_SOURCE, &key, "OxidePreviewHost.app/Info.plist")?;
    let app = dir.join("OxidePreviewHost.app");
    if ready {
        return Ok(app);
    }
    let tmp = dir.join("OxidePreviewHost.tmp.app");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let src = dir.join("host_ios.swift");
    std::fs::write(&src, IOS_HOST_SOURCE).map_err(|e| e.to_string())?;
    run(
        Command::new(swiftc)
            .env("SDKROOT", sdk)
            .args([
                "-O",
                "-parse-as-library",
                "-module-name",
                "OxidePreviewHost",
            ])
            .arg("-sdk")
            .arg(sdk)
            .args(["-target", "arm64-apple-ios17.0-simulator"])
            .arg(&src)
            .arg("-o")
            .arg(tmp.join("OxidePreviewHost")),
        cancel,
        "swiftc (the iOS preview host)",
    )?;
    std::fs::write(tmp.join("Info.plist"), ios_info_plist()).map_err(|e| e.to_string())?;
    run(
        Command::new("codesign")
            .args(["-s", "-", "--force"])
            .arg(&tmp),
        cancel,
        "codesign",
    )?;
    let _ = std::fs::remove_dir_all(&app);
    std::fs::rename(&tmp, &app).map_err(|e| e.to_string())?;
    Ok(app)
}

fn ios_info_plist() -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>{IOS_HOST_ID}</string>
<key>CFBundleExecutable</key><string>OxidePreviewHost</string>
<key>CFBundleName</key><string>OxIDE Preview</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>1.0</string>
<key>CFBundleVersion</key><string>1</string>
<key>MinimumOSVersion</key><string>17.0</string>
<key>UIDeviceFamily</key><array><integer>1</integer><integer>2</integer></array>
<key>UILaunchScreen</key><dict/>
<key>UIApplicationSceneManifest</key><dict><key>UIApplicationSupportsMultipleScenes</key><false/></dict>
</dict></plist>
"#
    )
}

/// The package's iOS deployment target (`platforms:`), at least 17 (the
/// host app's).
fn minimum_ios(pkg: &Path) -> String {
    platform_version(pkg, ".iOS(", 17)
}

/// Step 4: a host for `lib`, replacing the one showing; its frames into
/// the surface as they come.
/// Step 4, for a new build: loaded into the host showing if it runs the
/// same program (no new process: its window, size and simulator app
/// stay, D-357), else a new one.
fn show_built(
    shared: &Arc<Shared>,
    program: &Program,
    lib: &Path,
    generation: u64,
) -> Result<(), String> {
    if let Some(h) = shared.host.lock().unwrap().as_mut()
        && h.program == program.path
        && h.child
            .as_mut()
            .is_some_and(|c| matches!(c.try_wait(), Ok(None)))
        && h.tx.send(load_message(shared, lib).to_string()).is_ok()
    {
        return Ok(());
    }
    launch(shared, program, lib, generation)
}

/// The `load` command for `lib`, with where and how it shows.
fn load_message(shared: &Shared, lib: &Path) -> serde_json::Value {
    let index = *shared.index.lock().unwrap();
    let dark = shared.dark.load(Ordering::Relaxed);
    let layers = shared.layers;
    let canvas = *shared.canvas.lock().unwrap();
    let mut load = serde_json::json!({ "cmd": "load", "lib": lib, "index": index, "dark": dark, "layers": layers });
    if let Some((w, h)) = canvas {
        load["canvas"] = serde_json::json!({ "w": w, "h": h });
    }
    load["titles"] = serde_json::json!(*shared.titles.lock().unwrap());
    if let Some((w, h)) = *shared.window.lock().unwrap() {
        load["window"] = serde_json::json!({ "w": w, "h": h });
    }
    load
}

fn launch(
    shared: &Arc<Shared>,
    program: &Program,
    lib: &Path,
    generation: u64,
) -> Result<(), String> {
    let mut child = Command::new(&program.path)
        .args(&program.args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Can't start the preview host: {e}"))?;
    let mut stdin: ChildStdin = child.stdin.take().ok_or("no stdin")?;
    let stdout = child.stdout.take().ok_or("no stdout")?;
    let mut stderr = child.stderr.take().ok_or("no stderr")?;
    let (tx, rx) = channel::<String>();
    std::thread::spawn(move || {
        for line in rx {
            if stdin.write_all(line.as_bytes()).is_err() || stdin.write_all(b"\n").is_err() {
                break;
            }
            let _ = stdin.flush();
        }
    });
    let err_tail: Arc<Mutex<String>> = Arc::default();
    let tail = err_tail.clone();
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while let Ok(n) = stderr.read(&mut buf) {
            if n == 0 {
                break;
            }
            let mut t = tail.lock().unwrap();
            t.push_str(&String::from_utf8_lossy(&buf[..n]));
            if t.len() > 4000 {
                let cut = t.len() - 4000;
                t.replace_range(..cut, "");
            }
        }
    });
    let _ = tx.send(load_message(shared, lib).to_string());
    // It replaces the one showing, which stays until it shows something
    // (the surface keeps its frame, a layer its process).
    let old = shared.host.lock().unwrap().replace(Host {
        child: Some(child),
        tx,
        generation,
        program: program.path.clone(),
    });
    if let Some(old) = old {
        *shared.previous.lock().unwrap() = Some(old);
    }
    let shared = shared.clone();
    std::thread::Builder::new()
        .name("swift-preview-frames".into())
        .spawn(move || {
            let launched = Instant::now();
            read_frames(&shared, stdout, generation, &err_tail, launched)
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn read_frames(
    shared: &Arc<Shared>,
    stdout: std::process::ChildStdout,
    generation: u64,
    err_tail: &Mutex<String>,
    launched: Instant,
) {
    let mut first = true;
    let mut shown = |what: &str| {
        if std::mem::take(&mut first) && std::env::var_os("OXIDE_TRACE_PREVIEW").is_some() {
            eprintln!(
                "preview: host showed its first {what} {} ms after starting",
                launched.elapsed().as_millis()
            );
        }
    };
    let mut r = BufReader::new(stdout);
    let mut line = String::new();
    let current = |shared: &Shared| {
        shared
            .host
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|h| h.generation == generation)
    };
    loop {
        line.clear();
        match r.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else {
            continue;
        };
        match v["event"].as_str() {
            Some(event @ ("frame" | "picture")) => {
                let picture = event == "picture";
                let (w, h) = (
                    v["w"].as_u64().unwrap_or(0) as u32,
                    v["h"].as_u64().unwrap_or(0) as u32,
                );
                let n = v["bytes"].as_u64().unwrap_or(0) as usize;
                let mut pixels = vec![0u8; n];
                if r.read_exact(&mut pixels).is_err() {
                    break;
                }
                if !current(shared) || n != (w * h * 4) as usize || w == 0 || h == 0 {
                    continue;
                }
                if picture {
                    shared.event(PreviewEvent::Picture {
                        width: w,
                        height: h,
                        pixels: pixels.into(),
                    });
                    continue;
                }
                shared.layered.store(false, Ordering::Relaxed);
                shared.surface.set_frame(Frame {
                    width: w,
                    height: h,
                    pixels: pixels.into(),
                    dirty: None,
                });
                shared.previous.lock().unwrap().take();
                shown("frame");
                let mut ev = shared.events.lock().unwrap();
                ev.push(PreviewEvent::Frame {
                    width: w,
                    height: h,
                    scale: v["scale"].as_f64().unwrap_or(2.0) as f32,
                    staged: v["staged"].as_bool().unwrap_or(false),
                });
                ev.push(PreviewEvent::Ready);
                drop(ev);
                (shared.wake)();
            }
            Some("screen") => {
                let corner_radius = v["corner"].as_f64().unwrap_or(0.0) as f32;
                shared
                    .events
                    .lock()
                    .unwrap()
                    .push(PreviewEvent::Screen { corner_radius });
                (shared.wake)();
            }
            Some("layer") if current(shared) => {
                shown("layer");
                let (Some(id), Some(w), Some(h)) =
                    (v["context"].as_u64(), v["w"].as_f64(), v["h"].as_f64())
                else {
                    continue;
                };
                shared.layered.store(true, Ordering::Relaxed);
                if std::env::var_os("OXIDE_TRACE_PREVIEW").is_some() {
                    eprintln!("preview: layer {id}, {w}×{h} pt");
                }
                {
                    let mut ev = shared.events.lock().unwrap();
                    ev.push(PreviewEvent::Layer {
                        id: id as u32,
                        width: w as f32,
                        height: h as f32,
                    });
                    ev.push(PreviewEvent::Ready);
                }
                (shared.wake)();
                // Shown: the old host can go (once the pane has its new
                // layer: a little later, so the two don't flash between).
                let shared = shared.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(250));
                    let mut p = shared.previous.lock().unwrap();
                    if p.as_ref().is_some_and(|h| h.generation < generation) {
                        p.take();
                    }
                });
            }
            // A stage of starting (the simulator's bridge, D-355).
            Some("progress") if current(shared) => {
                if let Some(m) = v["message"].as_str() {
                    shared.event(PreviewEvent::Working(m.to_string()));
                }
            }
            // Its window dragged to a size, or back to the view's own.
            Some("window") if current(shared) => {
                *shared.window.lock().unwrap() = v["w"].as_f64().zip(v["h"].as_f64());
            }
            Some("error") if current(shared) => {
                shared.event(PreviewEvent::Failed(
                    v["message"].as_str().unwrap_or("error").to_string(),
                ));
            }
            _ => {}
        }
    }
    // Ended: say so if it's still the one showing (it crashed), and let
    // it go (choosing a preview starts another).
    if current(shared) {
        shared.host.lock().unwrap().take();
        let tail = err_tail.lock().unwrap().clone();
        let why = tail
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .map(|l| format!("The preview stopped: {}", l.trim()))
            .unwrap_or_else(|| "The preview stopped".to_string());
        shared.event(PreviewEvent::Failed(why));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only another source changing needs the tools' build (D-357).
    #[test]
    fn the_stamp_follows_other_sources_not_the_previewed_file() {
        let dir = std::env::temp_dir().join(format!("oxide-stamp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Sources/A")).unwrap();
        std::fs::create_dir_all(dir.join(".build")).unwrap();
        let file = dir.join("Sources/A/View.swift");
        let other = dir.join("Sources/A/Model.swift");
        std::fs::write(&file, "struct V {}").unwrap();
        std::fs::write(&other, "struct M {}").unwrap();
        std::fs::write(dir.join("Package.swift"), "// p").unwrap();
        let stamp = sources_stamp(&dir, &file);
        let touch = |p: &Path, secs: u64| {
            let f = std::fs::File::options().write(true).open(p).unwrap();
            f.set_modified(
                std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(secs),
            )
            .unwrap();
        };
        // The previewed file, and what the build makes: no change.
        touch(&file, 1_000_000);
        std::fs::write(dir.join(".build/x.swift"), "").unwrap();
        assert_eq!(sources_stamp(&dir, &file), stamp);
        // Another source, or a new one: a change.
        touch(&other, 1_000_000);
        let after = sources_stamp(&dir, &file);
        assert_ne!(after, stamp);
        std::fs::write(dir.join("Sources/A/New.swift"), "").unwrap();
        assert_ne!(sources_stamp(&dir, &file), after);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Build tools' lines as the pane's steps (D-355).
    #[test]
    fn build_lines_are_steps() {
        let cases = [
            ("Building for debugging...", Some("Building")),
            ("[2 / 6] Greeter", Some("Building Greeter (2/6)")),
            ("[1 / 1]", Some("Building (1/1)")),
            (
                "SwiftCompile normal arm64 /p/Notes/ContentView.swift (in target 'Notes' from project 'Notes')",
                Some("Compiling ContentView.swift · Notes"),
            ),
            (
                "SwiftEmitModule normal arm64 Emitting\\ module\\ for\\ Notes (in target 'Notes' from project 'Notes')",
                Some("Emitting the module · Notes"),
            ),
            (
                "Ld /dd/Build/Products/Debug/Notes.app/Contents/MacOS/Notes normal (in target 'Notes' from project 'Notes')",
                Some("Linking Notes · Notes"),
            ),
            ("Resolve Package Graph", Some("Resolving packages")),
            (
                "SwiftCompile normal arm64 (in target 'Notes' from project 'Notes')",
                None,
            ),
            ("note: Building targets in dependency order", None),
            ("Build complete! (0.78 secs)", None),
        ];
        for (line, want) in cases {
            assert_eq!(step_of(line).as_deref(), want, "{line}");
        }
    }

    #[test]
    fn build_folders_move_to_the_simulator_however_spelled() {
        // The index's `/var/folders/…`, OxIDE's `/private/var/folders/…`.
        let dd = Path::new("/private/var/folders/xy/T/home/DerivedData/notes-1");
        let args = vec![
            "-I".to_string(),
            "/var/folders/xy/T/home/DerivedData/notes-1/Build/Products/Debug".into(),
            "-I".into(),
            "/elsewhere/Debug".into(),
        ];
        let out = for_simulator(&args, Path::new("/SIM.sdk"), "27.2", dd);
        assert_eq!(
            out,
            [
                "-I",
                "/var/folders/xy/T/home/DerivedData/notes-1/Build/Products/Debug-iphonesimulator",
                "-I",
                "/elsewhere/Debug",
            ]
        );
    }

    #[test]
    fn mac_arguments_move_to_the_simulator() {
        let dd = std::env::temp_dir().join(format!("oxide-sim-flags-{}", std::process::id()));
        let vfs = dd.join(
            "Build/Intermediates.noindex/P.build/Debug-iphonesimulator/P-abc-VFS-iphonesimulator",
        );
        std::fs::create_dir_all(&vfs).unwrap();
        std::fs::write(vfs.join("all-product-headers.yaml"), "").unwrap();
        let d = dd.to_string_lossy();
        let args: Vec<String> = [
            "-sdk".to_string(),
            "/X/MacOSX.platform/Developer/SDKs/MacOSX27.2.sdk".into(),
            "-target".into(),
            "arm64-apple-macos14.0".into(),
            "-I".into(),
            format!("{d}/Build/Products/Debug"),
            "-Xcc".into(),
            format!("-I{d}/Build/Intermediates.noindex/P.build/Debug/P.build/x.hmap"),
            "-Xcc".into(),
            "-ivfsstatcache".into(),
            "-Xcc".into(),
            "/cache/macosx27.2.sdkstatcache".into(),
            "-Xcc".into(),
            format!(
                "{d}/Build/Intermediates.noindex/P.build/Debug/P-abc-VFS/all-product-headers.yaml"
            ),
            "-F".into(),
            "/X/MacOSX.platform/Developer/Library/Frameworks".into(),
        ]
        .into();
        let out = for_simulator(&args, Path::new("/SIM.sdk"), "27.2", &dd);
        assert_eq!(
            out,
            [
                "-sdk".to_string(),
                "/SIM.sdk".into(),
                "-target".into(),
                "arm64-apple-ios27.2-simulator".into(),
                "-I".into(),
                format!("{d}/Build/Products/Debug-iphonesimulator"),
                "-Xcc".into(),
                format!(
                    "-I{d}/Build/Intermediates.noindex/P.build/Debug-iphonesimulator/P.build/x.hmap"
                ),
                "-Xcc".into(),
                vfs.join("all-product-headers.yaml")
                    .to_string_lossy()
                    .into_owned(),
                "-F".into(),
                "/X/iPhoneSimulator.platform/Developer/Library/Frameworks".into(),
            ]
        );
        let _ = std::fs::remove_dir_all(&dd);
    }

    #[test]
    fn xcode_flags_drop_the_module() {
        let args: Vec<String> = [
            "-module-name",
            "Notes",
            "-Onone",
            "/w/Notes/A.swift",
            "-c",
            "-index-store-path",
            "/I",
            "-sdk",
            "/SDK",
            "-F",
            "/P",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(xcode_flags(&args), ["-Onone", "-sdk", "/SDK", "-F", "/P"]);
    }

    #[test]
    fn errors_are_shortened() {
        assert_eq!(
            short_error(
                "/p/Sources/A/Card.swift:38:43: error: consecutive statements on a line must be separated by ';'"
            ),
            "Line 38: consecutive statements on a line must be separated by ';'"
        );
        assert_eq!(
            short_error("error: link command failed"),
            "error: link command failed"
        );
    }

    #[test]
    fn device_names_drop_the_os_when_unique() {
        let list = |v: &[(&str, &str)]| -> Vec<(String, String)> {
            v.iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect()
        };
        assert_eq!(
            short_names(list(&[
                ("macos", "My Mac"),
                ("sim:A", "iPhone 18 Pro (iOS 27.2)"),
                ("sim:B", "iPad mini (A20 Pro) (iOS 27.2)"),
                ("sim:C", "iPhone 16 (iOS 27.2)"),
                ("sim:D", "iPhone 16 (iOS 18.6)"),
            ])),
            list(&[
                ("macos", "My Mac"),
                ("sim:A", "iPhone 18 Pro"),
                ("sim:B", "iPad mini (A20 Pro)"),
                ("sim:C", "iPhone 16 (iOS 27.2)"),
                ("sim:D", "iPhone 16 (iOS 18.6)"),
            ])
        );
    }

    #[test]
    fn markers_name_previews() {
        let m = markers(
            Path::new("/p/A.swift"),
            "import SwiftUI\n#Preview(\"Card\") { Text(\"a\") }\n#Preview { Text(\"b\") }\n",
        );
        assert_eq!(
            m,
            [
                PreviewMarker {
                    line: 1,
                    name: "Card".into()
                },
                PreviewMarker {
                    line: 2,
                    name: "Preview".into()
                },
            ]
        );
    }

    #[test]
    fn deployment_target_from_the_manifest() {
        let dir = std::env::temp_dir().join(format!(
            "oxide-swift-macos-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("Package.swift"),
            "platforms: [.macOS(.v15), .iOS(.v17)]",
        )
        .unwrap();
        assert_eq!(minimum_macos(&dir), "15");
        assert_eq!(minimum_ios(&dir), "17");
        std::fs::write(dir.join("Package.swift"), "platforms: [.macOS(.v12)]").unwrap();
        assert_eq!(minimum_macos(&dir), "14.0");
        std::fs::write(dir.join("Package.swift"), "no platforms").unwrap();
        assert_eq!(minimum_macos(&dir), "14.0");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
