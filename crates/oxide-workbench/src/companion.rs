//! The mobile companion's bridge (ADR 0026, milestones 3 and 4): turns
//! `oxide-companion` on and off as Settings ▸ Tools ▸ Mobile Devices
//! says, gives it every window's agent sessions and the transcripts a
//! phone has open, hands each phone's act to the window whose session it
//! is (`Agents::remote_act`, the chat tab's own paths), and shows pairing,
//! the devices, the title bar's phone button and the notices.
//!
//! One companion serves every project window (it listens on one port);
//! each window registers, publishes its sessions, and takes the acts for
//! them. The companion's own threads never wait on a window: they only
//! wake them (through `WAKERS`, a lock of its own, so a window holding
//! `BRIDGE` while it calls the companion can't deadlock with a companion
//! thread waking it).

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use oxide_companion::proto::act::{Act, ActKind};
use oxide_companion::proto::msg::{
    AgentChoice, Ask, AskDetail, Choices, Entry, EntryBody, MAX_ASK, MAX_FILES, MAX_NAME,
    MAX_TITLE, OpenedFile, Preview, ProjectSummary, Refusal, Scopes, SessionRef, SessionSummary,
};
use oxide_companion::proto::pairing::format_code;
use oxide_companion::{
    Companion, Config, Device, DeviceId, Event, FileText, KeychainKey, Limits, PairingClosed,
    ProjectScope, RevocationState,
};
use oxide_ui::kit::taffy::{LengthPercentage, Style};
use oxide_ui::kit::widgets::{Button, ButtonSize, Dialog, Label, Panel, Toggle};
use oxide_ui::kit::{Action, WidgetId, WidgetTree, WinId};
use oxide_ui::theme;

use crate::Workbench;
use crate::mcp_pages::{column, row};
use crate::pair_dialog::{self, Badge, Chosen, ScopeField};
use crate::phone_button::{PhoneButton, PhoneStatus};
use crate::settings::{Scope, SettingDef};

/// Settings ▸ Tools ▸ Mobile Devices.
pub const PAGE: &str = "Tools/Mobile Devices";
pub const ENABLED_KEY: &str = "companion.enabled";
/// The addresses to listen on, comma-separated; empty: this Mac's
/// address on its local network.
pub const ADDRESSES_KEY: &str = "companion.addresses";
pub const PORT_KEY: &str = "companion.port";
/// `24h`, `8h`, `1h` or `never`.
pub const AUTO_OFF_KEY: &str = "companion.auto_off";
/// Closed sessions a phone opens load without a tab here (D-1797501492).
pub const NO_TAB_KEY: &str = "companion.load_without_tab";
/// What [`Want::parse`] reads, and Turn On and Pair applies.
const KEYS: [&str; 4] = [ENABLED_KEY, ADDRESSES_KEY, PORT_KEY, AUTO_OFF_KEY];
pub const DEFAULT_PORT: u16 = 47_800;

/// Pair a Device… (the dialog with the QR code).
pub const PAIR: Action = Action::new("ide.companionPair");
/// Manage Devices… (the paired devices, their scopes, revoking).
pub const DEVICES: Action = Action::new("ide.companionDevices");

pub fn settings() -> Vec<SettingDef> {
    vec![
        SettingDef {
            help: "Lets the OxIDE app on your phone list your agent sessions, show their transcripts, answer their questions and permission requests, and send prompts, over your local network or VPN. Only phones you pair here can connect; each approval on the phone needs Face ID or Touch ID.",
            ..SettingDef::bool(ENABLED_KEY, "Allow paired phones to connect", PAGE, false)
        },
        SettingDef {
            help: "The addresses OxIDE listens on, comma-separated (a VPN's address, say). Empty: this Mac's address on its local network.",
            ..SettingDef::text(ADDRESSES_KEY, "Listen on", PAGE, "")
        },
        SettingDef::int(PORT_KEY, "Port", PAGE, DEFAULT_PORT as i64, 1024, 65535),
        SettingDef {
            help: "Stop listening when no phone has connected for this long.",
            ..SettingDef::choice(
                AUTO_OFF_KEY,
                "Turn off after",
                PAGE,
                &[
                    ("1h", "1 hour without a phone"),
                    ("8h", "8 hours without a phone"),
                    ("24h", "24 hours without a phone"),
                    ("never", "Never"),
                ],
                "24h",
            )
        },
        SettingDef {
            help: "When you open a closed session on your phone, its agent loads it without adding a tab here. Open it from Agent Sessions to see it on this Mac. Off: it opens in a tab behind the one you're working in.",
            ..SettingDef::bool(
                NO_TAB_KEY,
                "Load sessions opened on a phone without a tab",
                PAGE,
                true,
            )
        },
        SettingDef::button("companion.pair", "Pair a Device…", PAGE, PAIR),
        SettingDef::button("companion.devices", "Manage Devices…", PAGE, DEVICES),
    ]
}

/// What the settings ask for: listening (where, how long) or not.
#[derive(Clone, Debug, PartialEq)]
pub struct Want {
    /// Empty: the local network's address, found when starting.
    pub addrs: Vec<IpAddr>,
    pub port: u16,
    pub auto_off: Option<Duration>,
}

impl Want {
    /// From the settings' values; `Err` names an address that isn't one.
    pub fn parse(addresses: &str, port: i64, auto_off: &str) -> Result<Self, String> {
        let addrs = addresses
            .split(',')
            .map(str::trim)
            .filter(|a| !a.is_empty())
            .map(|a| {
                a.parse::<IpAddr>()
                    .map_err(|_| format!("“{a}” isn't an IP address"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        if let Some(a) = addrs.iter().find(|a| a.is_unspecified()) {
            return Err(format!("{a} isn't one address: name the interface's"));
        }
        let hours = |h: u64| Some(Duration::from_secs(h * 3600));
        Ok(Self {
            addrs,
            port: port.clamp(1024, 65535) as u16,
            auto_off: match auto_off {
                "never" => None,
                "1h" => hours(1),
                "8h" => hours(8),
                _ => hours(24),
            },
        })
    }
}

/// Where the pairing window stands, for the dialog.
#[derive(Clone, Debug, PartialEq)]
pub enum Pairing {
    /// Showing the QR code (its text).
    Showing(String),
    /// A phone proved it scanned it: compare the code and approve.
    Asking {
        pairing: u64,
        name: String,
        code: u32,
    },
    Closed(PairingClosed),
}

struct Win {
    key: u64,
    /// Its project's id, for new sessions.
    project: String,
    /// Its project as phones see it, with the agents a new session there
    /// may use (`None` until the window first runs).
    summary: Option<ProjectSummary>,
    /// The sessions open in it.
    sessions: Vec<SessionSummary>,
    /// Every session it remembers, its project's and the other recent
    /// projects', open or not: shown idle where no window has it open.
    remembered: Vec<SessionSummary>,
    /// The other recent projects a phone may start a session in, with
    /// their folders (never sent): offered where no window has them open.
    closed: Vec<(ProjectSummary, PathBuf)>,
    /// What it's asking before it does something for an agent.
    asks: Vec<Ask>,
    /// What its Preview window shows, and its picture.
    preview: Option<(Preview, Option<Arc<[u8]>>)>,
    /// The last files agents opened in it, oldest first.
    files: Vec<(OpenedFile, FileText)>,
}

type Offered = (Option<Choices>, Option<Choices>);

/// An act for a window: its ticket, the device's name and scopes.
#[derive(Clone, Debug)]
pub struct ActIn {
    pub ticket: u64,
    pub device: String,
    pub scopes: Scopes,
    pub act: Act,
    /// A prompt's pictures and videos, where the companion keeps them.
    pub media: Vec<std::path::PathBuf>,
}

#[derive(Default)]
struct Bridge {
    companion: Option<Arc<Companion>>,
    /// What was last asked for (`None`: off), and whether a start or stop
    /// is under way on a worker.
    want: Option<Want>,
    busy: bool,
    error: Option<String>,
    /// Auto-off stopped it: not started again until the settings change.
    turned_off: bool,
    windows: Vec<Win>,
    /// What the companion was last given.
    published: Vec<SessionSummary>,
    published_projects: Vec<ProjectSummary>,
    published_asks: Vec<Ask>,
    published_previews: Vec<Preview>,
    published_files: Vec<OpenedFile>,
    /// What each session phones have had open offers: its models, modes.
    choices: HashMap<SessionRef, Offered>,
    /// The ids of the prompts waiting in each, as last given.
    queues: HashMap<SessionRef, Vec<u64>>,
    interest: Vec<SessionRef>,
    /// Transcripts the companion asked for whole again, until a window
    /// whose session it is takes the ask.
    wanted: Vec<SessionRef>,
    /// Messages' pictures phones asked for, and videos they want to play,
    /// until the window whose session it is takes the ask.
    thumbnails: Vec<(SessionRef, u64, MediaAsk)>,
    acts: Vec<ActIn>,
    /// Projects opening for a phone's new session there, and since when:
    /// its act waits for their window.
    opening: Vec<(String, Instant)>,
    notices: Vec<String>,
    pairing: Option<Pairing>,
    connected: HashMap<DeviceId, usize>,
    devices: Vec<Device>,
}

/// What a phone asked of a message's media.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MediaAsk {
    /// Its picture ([`Event::ThumbnailWanted`]).
    Thumbnail,
    /// Its file, to play a video ([`Event::MediaWanted`]).
    Video,
}

static BRIDGE: LazyLock<Mutex<Bridge>> = LazyLock::new(Mutex::default);
type Wake = Arc<dyn Fn() + Send + Sync>;
/// Forget's confirmation: its overlay, its choice, the device.
type Confirm = (WidgetId, Rc<Cell<Option<usize>>>, DeviceId);

static WAKERS: LazyLock<Mutex<Vec<(u64, Wake)>>> = LazyLock::new(Mutex::default);
static NEXT: AtomicU64 = AtomicU64::new(1);
/// Bumped whenever what the dialogs and the title bar's button show
/// changes.
static VERSION: AtomicU64 = AtomicU64::new(0);
/// A companion is running (checked each frame without a lock).
static RUNNING: AtomicBool = AtomicBool::new(false);
/// Some phone is showing a preview.
static WATCHED: AtomicBool = AtomicBool::new(false);

fn bridge() -> MutexGuard<'static, Bridge> {
    BRIDGE.lock().unwrap_or_else(|e| e.into_inner())
}

fn wake_all() {
    let wakers: Vec<_> = WAKERS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .map(|(_, w)| w.clone())
        .collect();
    for w in wakers {
        w();
    }
}

fn changed() {
    VERSION.fetch_add(1, Ordering::SeqCst);
}

pub fn version() -> u64 {
    VERSION.load(Ordering::SeqCst)
}

/// A project's id as phones see it: stable for its folder, and naming
/// nothing in it.
pub fn project_id(root: &Path) -> String {
    crate::state::project_key(root)
}

/// A project window's place in the bridge: dropped with the window.
pub struct Registration(u64);

impl Drop for Registration {
    fn drop(&mut self) {
        WAKERS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|(k, _)| *k != self.0);
        let mut b = bridge();
        b.windows.retain(|w| w.key != self.0);
        republish(&mut b);
    }
}

pub fn register(root: &Path, wake: Wake) -> Registration {
    let key = NEXT.fetch_add(1, Ordering::SeqCst);
    WAKERS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push((key, wake));
    let project = project_id(root);
    let mut b = bridge();
    // A project opened for a phone's new session: the act is its now.
    b.opening.retain(|(p, _)| *p != project);
    b.windows.push(Win {
        key,
        project,
        summary: None,
        sessions: Vec::new(),
        remembered: Vec::new(),
        closed: Vec::new(),
        asks: Vec::new(),
        preview: None,
        files: Vec::new(),
    });
    Registration(key)
}

impl Win {
    fn has_open(&self, s: &SessionRef) -> bool {
        self.sessions.iter().any(|x| x.id == *s)
    }
}

/// The sessions phones list: the open ones, then those closed, the last
/// used first (so what a limit cuts is the oldest).
fn listed(windows: &[Win]) -> Vec<SessionSummary> {
    let mut seen: HashSet<&SessionRef> = HashSet::new();
    let mut all: Vec<SessionSummary> = windows
        .iter()
        .flat_map(|w| &w.sessions)
        .filter(|s| seen.insert(&s.id))
        .cloned()
        .collect();
    // Each window remembers every project's: one of each.
    let mut closed: Vec<&SessionSummary> = windows
        .iter()
        .flat_map(|w| &w.remembered)
        .filter(|s| seen.insert(&s.id))
        .collect();
    closed.sort_by_key(|s| std::cmp::Reverse(s.updated));
    all.extend(closed.into_iter().cloned());
    all
}

/// The window to open the closed session `s` in, by its key: its
/// project's, else (none is open) the first that lists it. `None` when
/// it's open somewhere, or no window knows it.
fn opener(windows: &[Win], s: &SessionRef) -> Option<u64> {
    if windows.iter().any(|w| w.has_open(s)) {
        return None;
    }
    let knows = |w: &&Win| w.remembered.iter().any(|x| x.id == *s);
    windows
        .iter()
        .filter(knows)
        .find(|w| w.project == s.project)
        .or_else(|| windows.iter().find(knows))
        .map(|w| w.key)
}

/// The projects phones may start a session in: the open ones, then the
/// other recent ones no window has open (one of each), which open when a
/// phone starts a session there.
fn offered(windows: &[Win]) -> Vec<ProjectSummary> {
    let mut seen: HashSet<&str> = windows.iter().map(|w| w.project.as_str()).collect();
    let open = windows.iter().filter_map(|w| w.summary.clone());
    let closed = windows
        .iter()
        .flat_map(|w| &w.closed)
        .filter(|(p, _)| seen.insert(&p.id))
        .map(|(p, _)| p.clone())
        .collect::<Vec<_>>();
    open.chain(closed).collect()
}

/// The window to open closed project `project` from, by its key, and the
/// project's folder: the first that offers it. `None` when none does.
fn closed_opener<'a>(windows: &'a [Win], project: &str) -> Option<(u64, &'a Path)> {
    windows.iter().find_map(|w| {
        w.closed
            .iter()
            .find(|(p, _)| p.id == project)
            .map(|(_, root)| (w.key, root.as_path()))
    })
}

/// How long a project opened for a phone's new session may take to open
/// its window before the phone is told it didn't.
const OPEN_WAIT: Duration = Duration::from_secs(60);

/// What becomes of a phone's new session in a project no window has open.
#[derive(Debug, PartialEq)]
enum ClosedStart {
    /// It waits: its project's window is opening, or another window is to
    /// open it.
    Wait,
    /// This window opens the project (at this folder), and it waits.
    Open(PathBuf),
    Refuse(Refusal),
}

/// Where a new session in `project`, which no window has open, goes in
/// the pass of window `key`. Marks the project opening when it's this
/// window's to open; `trusted` checks a folder only then.
fn closed_start(
    b: &mut Bridge,
    project: &str,
    key: u64,
    now: Instant,
    trusted: impl Fn(&Path) -> bool,
) -> ClosedStart {
    if let Some(k) = b.opening.iter().position(|(p, _)| p == project) {
        if now.saturating_duration_since(b.opening[k].1) < OPEN_WAIT {
            return ClosedStart::Wait;
        }
        b.opening.remove(k);
        return ClosedStart::Refuse(Refusal::Failed {
            message: "The project didn't open on the Mac.".into(),
        });
    }
    match closed_opener(&b.windows, project) {
        None => ClosedStart::Refuse(Refusal::Failed {
            message: "That project isn't on the Mac any more.".into(),
        }),
        Some((k, _)) if k != key => ClosedStart::Wait,
        // Trust may have been taken back since the list was read.
        Some((_, root)) if !trusted(root) => ClosedStart::Refuse(Refusal::Failed {
            message: "The Mac doesn't trust this project: open it there first.".into(),
        }),
        Some((_, root)) => {
            let root = root.to_path_buf();
            b.opening.push((project.to_string(), now));
            ClosedStart::Open(root)
        }
    }
}

/// Every window's sessions and projects to the companion, if they
/// changed.
fn republish(b: &mut Bridge) {
    let projects = offered(&b.windows);
    if projects != b.published_projects {
        if let Some(c) = &b.companion {
            c.set_projects(projects.clone());
        }
        b.published_projects = projects;
    }
    let all = listed(&b.windows);
    if all != b.published {
        if let Some(c) = &b.companion {
            c.set_sessions(all.clone());
        }
        let windows = &b.windows;
        b.choices
            .retain(|s, _| windows.iter().any(|w| w.has_open(s)));
        // A closed session's queue went with it.
        let companion = &b.companion;
        b.queues.retain(|s, _| {
            let open = windows.iter().any(|w| w.has_open(s));
            if !open && let Some(c) = companion {
                c.set_queue(s.clone(), Vec::new(), 0);
            }
            open
        });
        b.published = all;
    }
    let asks: Vec<Ask> = b.windows.iter().flat_map(|w| w.asks.clone()).collect();
    if asks != b.published_asks {
        if let Some(c) = &b.companion {
            c.set_asks(asks.clone());
        }
        b.published_asks = asks;
    }
    let previews = previews(b);
    if previews != b.published_previews {
        if let Some(c) = &b.companion {
            c.set_previews(previews.clone(), pictures(b));
        }
        b.published_previews = previews;
    }
    let files = files(b);
    if files != b.published_files {
        if let Some(c) = &b.companion {
            c.set_files(files.clone(), file_texts(b));
        }
        b.published_files = files;
    }
}

/// What every window's Preview window shows, and the pictures of it.
fn previews(b: &Bridge) -> Vec<Preview> {
    b.windows
        .iter()
        .filter_map(|w| Some(w.preview.as_ref()?.0.clone()))
        .collect()
}

fn pictures(b: &Bridge) -> HashMap<u64, Arc<[u8]>> {
    b.windows
        .iter()
        .filter_map(|w| {
            let (p, bytes) = w.preview.as_ref()?;
            Some((p.picture?.id, bytes.clone()?))
        })
        .collect()
}

/// The files agents opened in every window, oldest first.
fn files(b: &Bridge) -> Vec<OpenedFile> {
    let mut all: Vec<OpenedFile> = b
        .windows
        .iter()
        .flat_map(|w| w.files.iter().map(|(f, _)| f.clone()))
        .collect();
    all.sort_by_key(|f| f.id);
    all.split_off(all.len().saturating_sub(MAX_FILES))
}

fn file_texts(b: &Bridge) -> HashMap<u64, FileText> {
    b.windows
        .iter()
        .flat_map(|w| w.files.iter().map(|(f, t)| (f.id, t.clone())))
        .collect()
}

/// Files a window keeps for phones.
const FILES_KEPT: usize = 8;

/// An agent opened `file` in window `key`, to phones. Opened again, it
/// takes its earlier place.
pub(crate) fn publish_opened(key: u64, file: OpenedFile, text: FileText) {
    let mut b = bridge();
    if let Some(w) = b.windows.iter_mut().find(|w| w.key == key) {
        w.files
            .retain(|(f, _)| f.path != file.path || f.session != file.session);
        w.files.push((file, text));
        let extra = w.files.len().saturating_sub(FILES_KEPT);
        w.files.drain(..extra);
        republish(&mut b);
    }
}

/// What window `key`'s Preview window shows now, to phones.
pub(crate) fn publish_preview(key: u64, preview: Option<(Preview, Option<Arc<[u8]>>)>) {
    let mut b = bridge();
    if let Some(w) = b.windows.iter_mut().find(|w| w.key == key) {
        w.preview = preview;
        republish(&mut b);
    }
}

/// Some phone is showing a preview (checked each wake without a lock).
pub(crate) fn previews_watched() -> bool {
    WATCHED.load(Ordering::SeqCst)
}

/// The companion's events, sorted: acts to their windows, the rest to
/// the dialogs, the title bar's button and the notices.
fn pump(b: &mut Bridge) {
    let Some(c) = b.companion.clone() else {
        return;
    };
    let events = c.take_events();
    if events.is_empty() {
        return;
    }
    let name = |b: &Bridge, d: &DeviceId| {
        b.devices
            .iter()
            .find(|x| x.id == *d)
            .map_or_else(|| "A phone".to_string(), |x| x.name.clone())
    };
    let mut devices_changed = false;
    for e in events {
        match e {
            Event::Act {
                ticket,
                device,
                scopes,
                act,
                media,
            } => {
                let device = name(b, &device);
                b.acts.push(ActIn {
                    ticket,
                    device,
                    scopes,
                    act,
                    media: media.into_iter().map(|m| m.path).collect(),
                });
            }
            Event::Interest { sessions } => b.interest = sessions,
            Event::ThumbnailWanted { session, media } => {
                b.thumbnails.push((session, media, MediaAsk::Thumbnail))
            }
            Event::MediaWanted { session, media } => {
                b.thumbnails.push((session, media, MediaAsk::Video))
            }
            Event::WatchingPreviews { on } => WATCHED.store(on, Ordering::SeqCst),
            Event::TranscriptWanted { session } => {
                if !b.wanted.contains(&session) {
                    b.wanted.push(session);
                }
            }
            Event::PairingRequest {
                pairing,
                name,
                code,
            } => {
                b.pairing = Some(Pairing::Asking {
                    pairing,
                    name,
                    code,
                })
            }
            Event::PairingClosed { why } => b.pairing = Some(Pairing::Closed(why)),
            Event::Paired { .. } | Event::DevicesChanged => devices_changed = true,
            Event::Connected {
                device,
                address,
                new_address,
            } => {
                *b.connected.entry(device).or_default() += 1;
                devices_changed = true;
                if new_address {
                    b.devices = c.devices();
                    let n = name(b, &device);
                    b.notices.push(format!(
                        "{n} connected to OxIDE from {address}, an address it hasn't used before."
                    ));
                }
            }
            Event::Disconnected { device } => {
                b.connected.remove(&device);
            }
            Event::TurnedOff { .. } => {
                b.turned_off = true;
                b.notices.push(
                    "OxIDE stopped listening for phones: none connected for a while. Turn it on again in Settings ▸ Tools ▸ Mobile Devices.".into(),
                );
                let old = b.companion.take();
                RUNNING.store(false, Ordering::SeqCst);
                WATCHED.store(false, Ordering::SeqCst);
                b.connected.clear();
                stop_later(old);
            }
            Event::Problem { message } => b.notices.push(message),
        }
    }
    if devices_changed {
        b.devices = b
            .companion
            .as_ref()
            .map(|c| c.devices())
            .unwrap_or_default();
    }
    changed();
    wake_all();
}

/// Drops a companion on a worker: stopping joins its threads.
fn stop_later(c: Option<Arc<Companion>>) {
    if let Some(c) = c {
        let _ = std::thread::Builder::new()
            .name("companion-stop".into())
            .spawn(move || drop(c));
    }
}

/// Starts, restarts or stops the companion as `want` says, on a worker.
pub fn ensure(want: Option<Want>, mac_name: Option<String>) {
    let mut b = bridge();
    if b.want == want && (b.companion.is_some() || b.busy || b.turned_off || b.error.is_some()) {
        return;
    }
    if b.want == want && want.is_none() {
        return;
    }
    b.want = want;
    b.turned_off = false;
    b.error = None;
    if b.busy {
        // The worker under way looks again when it's done.
        return;
    }
    b.busy = true;
    drop(b);
    changed();
    let _ = std::thread::Builder::new()
        .name("companion-start".into())
        .spawn(move || {
            loop {
                let (target, old) = {
                    let mut b = bridge();
                    RUNNING.store(false, Ordering::SeqCst);
                    WATCHED.store(false, Ordering::SeqCst);
                    b.connected.clear();
                    (b.want.clone(), b.companion.take())
                };
                drop(old);
                let started = target.clone().map(|w| start(&w, mac_name.clone()));
                let mut b = bridge();
                if b.want != target {
                    drop(b);
                    continue;
                }
                b.busy = false;
                match started {
                    Some(Ok(c)) => {
                        let c = Arc::new(c);
                        c.set_projects(b.published_projects.clone());
                        c.set_sessions(b.published.clone());
                        c.set_asks(b.published_asks.clone());
                        c.set_previews(b.published_previews.clone(), pictures(&b));
                        c.set_files(b.published_files.clone(), file_texts(&b));
                        for (s, (model, mode)) in &b.choices {
                            c.set_choices(s.clone(), model.clone(), mode.clone());
                        }
                        // Given again as each window next looks.
                        b.queues.clear();
                        b.devices = c.devices();
                        b.companion = Some(c);
                        RUNNING.store(true, Ordering::SeqCst);
                    }
                    Some(Err(e)) => b.error = Some(e),
                    None => {}
                }
                drop(b);
                changed();
                wake_all();
                return;
            }
        });
}

fn start(want: &Want, mac_name: Option<String>) -> Result<Companion, String> {
    let addrs = if want.addrs.is_empty() {
        vec![platform::local_address().ok_or(
            "this Mac has no address on a network: connect to one, or name an address in Settings ▸ Tools ▸ Mobile Devices",
        )?]
    } else {
        want.addrs.clone()
    };
    let data_dir = crate::state::data_dir().ok_or("there's no data folder")?;
    let name = mac_name.unwrap_or_else(platform::computer_name);
    Companion::start(
        Config {
            mac_name: name_for_phones(&name),
            listen: addrs
                .into_iter()
                .map(|a| SocketAddr::new(a, want.port))
                .collect(),
            data_dir,
            limits: Limits {
                auto_off: want.auto_off,
                ..Limits::default()
            },
        },
        &KeychainKey::new(),
        wake_all,
    )
}

/// A name a phone accepts: no control characters, at most
/// [`MAX_NAME`] characters, never empty.
pub(crate) fn name_for_phones(s: &str) -> String {
    let clean: String = s
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}'))
        .take(MAX_NAME)
        .collect();
    if clean.trim().is_empty() {
        "OxIDE".into()
    } else {
        clean
    }
}

/// What the devices' dialog says of it.
pub fn state_text() -> String {
    let b = bridge();
    if let Some(e) = &b.error {
        return format!("Not listening: {e}");
    }
    if b.busy {
        return "Starting…".into();
    }
    if b.turned_off {
        return "Turned off: no phone connected for a while.".into();
    }
    match &b.companion {
        Some(c) => format!(
            "Listening on {}",
            c.local_addrs()
                .iter()
                .map(|a| a.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        ),
        None => "Off".into(),
    }
}

/// How the companion stands, for the title bar's button.
fn phone_status(b: &Bridge) -> PhoneStatus {
    if let Some(e) = &b.error {
        return PhoneStatus::Stopped(format!("Not listening: {e}"));
    }
    if b.turned_off {
        return PhoneStatus::Stopped("Turned off: no phone connected for a while.".into());
    }
    if b.busy || b.companion.is_none() {
        return PhoneStatus::Starting;
    }
    if b.connected.is_empty() {
        return PhoneStatus::Waiting {
            paired: b.devices.iter().any(|d| !d.is_revoked()),
        };
    }
    let mut names: Vec<String> = b
        .connected
        .keys()
        .map(|id| {
            b.devices
                .iter()
                .find(|d| d.id == *id)
                .map_or_else(|| "A phone".to_string(), |d| d.name.clone())
        })
        .collect();
    names.sort();
    PhoneStatus::Connected(names)
}

pub fn running() -> bool {
    RUNNING.load(Ordering::SeqCst)
}

fn companion() -> Option<Arc<Companion>> {
    bridge().companion.clone()
}

// --- A window's part --------------------------------------------------------

/// What a window's settings made of the companion, when they turn it on.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum TurnedOn {
    Listening,
    /// They can't be followed: why.
    Failed(String),
    /// A snapshot's (`OXIDE_SNAPSHOT_PHONE`): nothing listens.
    StandIn(PhoneStatus),
}

/// A window's link to the bridge: its registration, and what it last
/// sent of each transcript a phone has open.
#[derive(Default)]
pub struct Link {
    pub(crate) reg: Option<Registration>,
    /// `None`: off in Settings, or a window that doesn't run it.
    pub(crate) turned_on: Option<TurnedOn>,
    /// What the title bar's button was last worked out from.
    button_shown: Option<(u64, Option<TurnedOn>)>,
    sent: Vec<SessionSummary>,
    /// The sessions remembered as last given, by their revision
    /// ([`crate::agents::Agents::records_rev`]).
    remembered: Option<u64>,
    /// Per open session: the log's version sent, the entries, when.
    transcripts: HashMap<SessionRef, (u64, Vec<Entry>, Instant)>,
    /// A wake asked for, for a transcript held back by the rate.
    wake_due: Option<Instant>,
    /// A wake asked for, to let go of sessions phones have left.
    release_due: Option<Instant>,
    /// The pairing dialog and the devices' dialog, when this window shows
    /// them, and the window each is over.
    pairing: Option<(Over, PairDialog)>,
    devices: Option<(Over, DevicesDialog)>,
    /// What was last given of what this window asks.
    asks: Vec<Ask>,
    /// What phones are shown of its Preview window.
    pub(crate) preview: crate::companion_preview::PhonePreview,
    /// What was last given of this window's project.
    project: Option<ProjectSummary>,
    /// Sessions phones started, until their agent opens them: the act's
    /// ticket, the chat, and when it was asked.
    starting: Vec<(u64, WidgetId, Instant)>,
}

impl Link {
    /// This window's key in the bridge, once it's registered.
    pub(crate) fn key(&self) -> Option<u64> {
        self.reg.as_ref().map(|r| r.0)
    }
}

impl Drop for Link {
    /// Sessions still starting are answered: the window that would have
    /// told the phone is closing.
    fn drop(&mut self) {
        if self.starting.is_empty() {
            return;
        }
        if let Some(c) = companion() {
            for (ticket, ..) in self.starting.drain(..) {
                c.session_started(
                    ticket,
                    Err(Refusal::Failed {
                        message: "The project was closed on the Mac.".into(),
                    }),
                );
            }
        }
    }
}

/// The window a dialog is shown over: the IDE's (`None`), or the Settings
/// window its button is in (which has a widget tree of its own).
type Over = Option<WinId>;

/// The tree of the window a dialog is over; `None` once it's closed.
fn tree_over(tree: &mut WidgetTree, over: Over) -> Option<&mut WidgetTree> {
    match over {
        None => Some(tree),
        Some(w) => tree.window_tree(w),
    }
}

/// How an act went for the window: answered now, or a session starting
/// (answered once its agent has opened it).
enum Applied {
    Now(Result<(), Refusal>),
    Starting(WidgetId),
}

/// A transcript is sent again at most this often while it changes (a
/// reply streaming in changes it every frame).
const TRANSCRIPT_EVERY: Duration = Duration::from_millis(200);

/// `waker` woken at `due`.
fn wake_at(waker: oxide_ui::Waker, due: Instant) {
    let wait = due.saturating_duration_since(Instant::now());
    let _ = std::thread::Builder::new()
        .name("companion-later".into())
        .spawn(move || {
            std::thread::sleep(wait);
            waker.wake();
        });
}

/// How long a session a phone started may take to open (an agent fetched
/// by its package manager the first time takes a while) before the phone
/// is told it didn't.
const START_WAIT: Duration = Duration::from_secs(120);

/// A window's project as phones see it: its id, its folder's name, and
/// the agents a phone may start a session with there, and whether it may
/// work in a worktree.
fn project_summary(root: &Path, agents: Vec<(String, String)>, worktrees: bool) -> ProjectSummary {
    let name = root
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| root.display().to_string());
    ProjectSummary {
        id: project_id(root),
        name: name_for_phones(&name),
        agents: agents
            .into_iter()
            .map(|(id, name)| AgentChoice {
                id,
                name: name_for_phones(&name),
            })
            .collect(),
        worktrees,
    }
}

fn summary(s: &crate::agents::RemoteSession) -> SessionSummary {
    let project_name = s
        .home
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| s.home.display().to_string());
    SessionSummary {
        id: SessionRef {
            project: project_id(&s.home),
            session: s.id.clone(),
        },
        project_name: name_for_phones(&project_name),
        agent: name_for_phones(&s.agent),
        title: s.title.chars().take(MAX_TITLE / 4).collect(),
        state: s.state,
        waiting: s.waiting,
        updated: s.updated,
    }
}

impl Workbench {
    /// The companion turned on or off as the settings say. Only a window
    /// that keeps its state runs it (not a headless snapshot's).
    pub(crate) fn apply_companion_settings(&mut self) {
        if let Ok(name) = std::env::var("OXIDE_SNAPSHOT_PHONE") {
            self.companion.turned_on = PhoneStatus::stand_in(&name).map(TurnedOn::StandIn);
            return;
        }
        if !self.persist || self.waker.is_none() {
            return;
        }
        self.companion.turned_on = None;
        let want = if self.settings.bool(ENABLED_KEY) {
            match Want::parse(
                &self.settings.text(ADDRESSES_KEY),
                self.settings.int(PORT_KEY),
                &self.settings.text(AUTO_OFF_KEY),
            ) {
                Ok(w) => {
                    self.companion.turned_on = Some(TurnedOn::Listening);
                    Some(w)
                }
                Err(e) => {
                    self.companion.turned_on = Some(TurnedOn::Failed(e.clone()));
                    self.notice = Some(format!("Mobile Devices: {e}"));
                    None
                }
            }
        } else {
            None
        };
        ensure(want, None);
    }

    /// Each frame and wake: the sessions published, open transcripts
    /// sent, phones' acts applied, the dialogs kept current. Nothing when
    /// no companion runs (one atomic load).
    pub(crate) fn run_companion(&mut self, tree: &mut WidgetTree) {
        if self.companion.reg.is_none()
            && self.persist
            && let Some(w) = &self.waker
        {
            let w = w.clone();
            self.companion.reg = Some(register(&self.root_dir, Arc::new(move || w.wake())));
        }
        self.run_pair_dialog(tree);
        self.run_devices_dialog(tree);
        self.agents.set_for_phones(running());
        if !running() {
            if !self.companion.sent.is_empty() || !self.companion.transcripts.is_empty() {
                self.companion.sent.clear();
                self.companion.transcripts.clear();
            }
            self.companion.remembered = None;
            self.companion.asks.clear();
            self.companion.preview = Default::default();
            // Their phone was told the connection closed.
            self.companion.starting.clear();
            self.companion.project = None;
            self.release_left(tree, &[]);
            return;
        }
        let Some(key) = self.companion.reg.as_ref().map(|r| r.0) else {
            return;
        };
        let mut remote = self.agents.remote_sessions();
        let asks = self.phone_asks();
        // A session whose agent waits on one waits for the user.
        for s in asks.iter().filter_map(|a| a.session.as_ref()) {
            if let Some(r) = remote
                .iter_mut()
                .find(|r| r.id == s.session && project_id(&r.home) == s.project)
            {
                r.waiting += 1;
                r.state = oxide_companion::proto::msg::SessionState::Waiting;
            }
        }
        let sessions: Vec<SessionSummary> = remote.iter().map(summary).collect();
        let project = project_summary(
            &self.root_dir,
            self.agents.phone_agents(),
            self.agents.can_make_worktrees(),
        );
        // Worked out again only when one changed: there may be hundreds.
        let rev = self.agents.records_rev();
        let fresh = self.companion.remembered != Some(rev);
        let remembered: Option<Vec<SessionSummary>> =
            fresh.then(|| self.agents.remote_records().iter().map(summary).collect());
        // The recent projects not open here, offered with this window's
        // agents: again when either changes.
        let agents_changed =
            self.companion.project.as_ref().map(|p| &p.agents) != Some(&project.agents);
        let closed: Option<Vec<(ProjectSummary, PathBuf)>> = (fresh || agents_changed).then(|| {
            let agents = self.agents.phone_agents();
            self.agents
                .remote_projects()
                .iter()
                .map(|p| {
                    let summary = project_summary(&p.root, agents.clone(), p.repository);
                    (summary, p.root.clone())
                })
                .collect()
        });
        self.companion.remembered = Some(rev);
        let (acts, interest, wanted, thumbnails, reopen, notices, companion) = {
            let mut b = bridge();
            pump(&mut b);
            let project_changed = self.companion.project.as_ref() != Some(&project);
            if (sessions != self.companion.sent
                || project_changed
                || asks != self.companion.asks
                || remembered.is_some())
                && let Some(w) = b.windows.iter_mut().find(|w| w.key == key)
            {
                if let Some(r) = remembered {
                    w.remembered = r;
                }
                if let Some(c) = closed {
                    w.closed = c;
                }
                w.sessions = sessions.clone();
                w.summary = Some(project.clone());
                w.asks = asks.clone();
                republish(&mut b);
            }
            let own = project_id(&self.root_dir);
            let (mine, others): (Vec<ActIn>, Vec<ActIn>) = std::mem::take(&mut b.acts)
                .into_iter()
                .partition(|a| for_window(a, &sessions, &own));
            // An act no window takes is refused rather than left waiting.
            // On a session closed meanwhile, that session opens again.
            let (others, orphans): (Vec<ActIn>, Vec<ActIn>) = others.into_iter().partition(|a| {
                b.windows
                    .iter()
                    .any(|w| w.key != key && for_window(a, &w.sessions, &w.project))
            });
            b.acts = others;
            let mut reopen: Vec<SessionRef> = Vec::new();
            for a in orphans {
                // A new session in a recent project no window has open:
                // its window opens, and takes the act once it's there.
                if let (None, ActKind::NewSession { project, .. }) = (&a.act.session, &a.act.kind) {
                    let refusal = match closed_start(
                        &mut b,
                        project,
                        key,
                        Instant::now(),
                        crate::trust::is_trusted,
                    ) {
                        ClosedStart::Wait => {
                            b.acts.push(a);
                            continue;
                        }
                        ClosedStart::Open(root) => {
                            b.acts.push(a);
                            self.windows_asked
                                .push(vec![root.to_string_lossy().into_owned()]);
                            // Told it didn't open if it hasn't by then.
                            if let Some(w) = &self.waker {
                                wake_at(w.clone(), Instant::now() + OPEN_WAIT);
                            }
                            continue;
                        }
                        ClosedStart::Refuse(r) => r,
                    };
                    if let Some(c) = &b.companion {
                        c.act_done(a.ticket, Err(refusal));
                    }
                    continue;
                }
                let closed = a.act.session.as_ref().map(|s| (s, opener(&b.windows, s)));
                let refusal = match closed {
                    Some((s, Some(k))) if k == key => {
                        reopen.push(s.clone());
                        Refusal::Failed {
                            message: "The session was closed on the Mac. It's opening again: try again in a moment."
                                .into(),
                        }
                    }
                    Some((_, Some(_))) => {
                        b.acts.push(a);
                        continue;
                    }
                    _ => Refusal::UnknownSession {},
                };
                if let Some(c) = &b.companion {
                    c.act_done(a.ticket, Err(refusal));
                }
            }
            // Messages' pictures, of this window's sessions; one whose
            // session was closed meanwhile has none.
            let (thumbnails, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut b.thumbnails)
                .into_iter()
                .partition(|(s, ..)| sessions.iter().any(|x| x.id == *s));
            let (rest, gone): (Vec<_>, Vec<_>) = rest
                .into_iter()
                .partition(|(s, ..)| b.windows.iter().any(|w| w.key != key && w.has_open(s)));
            b.thumbnails = rest;
            if let Some(c) = &b.companion {
                for (s, media, ask) in gone {
                    match ask {
                        MediaAsk::Thumbnail => c.set_thumbnail(s, media, Vec::new()),
                        MediaAsk::Video => c.set_media_file(s, media, None),
                    }
                }
            }
            // Whole transcripts asked for again, of this window's sessions.
            let (wanted, rest): (Vec<SessionRef>, Vec<SessionRef>) = std::mem::take(&mut b.wanted)
                .into_iter()
                .partition(|s| sessions.iter().any(|x| x.id == *s));
            // A closed one's is its agent's to replay: it's opened for it.
            let (closed, rest): (Vec<SessionRef>, Vec<SessionRef>) = rest
                .into_iter()
                .partition(|s| opener(&b.windows, s) == Some(key));
            reopen.extend(closed);
            // (An ask for a session no window has any more is dropped.)
            b.wanted = rest
                .into_iter()
                .filter(|s| b.published.iter().any(|x| x.id == *s))
                .collect();
            (
                mine,
                b.interest.clone(),
                wanted,
                thumbnails,
                reopen,
                std::mem::take(&mut b.notices),
                b.companion.clone(),
            )
        };
        self.companion.sent = sessions;
        self.companion.project = Some(project);
        self.companion.asks = asks;
        for n in notices {
            self.notice = Some(n);
        }
        let Some(companion) = companion else {
            return;
        };
        let now = Instant::now();
        let mut answered = false;
        for a in acts {
            answered |= matches!(a.act.kind, ActKind::AnswerAsk { .. });
            match self.apply_remote_act(tree, &a) {
                Applied::Now(result) => companion.act_done(a.ticket, result),
                Applied::Starting(chat) => self.companion.starting.push((a.ticket, chat, now)),
            }
        }
        self.follow_starts(&companion);
        for (s, media, ask) in thumbnails {
            if ask == MediaAsk::Video {
                // Its file only: the companion reads what the phone asks.
                let file = self.agents.remote_video(&s.session, media);
                companion.set_media_file(s, media, file);
                continue;
            }
            // Only weakly: the worker mustn't keep a companion turned off.
            let (to, of) = (Arc::downgrade(&companion), s.clone());
            let reply = Box::new(move |picture: Option<Vec<u8>>| {
                if let Some(c) = to.upgrade() {
                    c.set_thumbnail(of, media, picture.unwrap_or_default());
                }
            });
            if !self.agents.remote_thumbnail(&s.session, media, reply) {
                companion.set_thumbnail(s, media, Vec::new());
            }
        }
        // Given whole on this pass, as if never sent.
        for s in &wanted {
            self.companion.transcripts.remove(s);
        }
        for s in &reopen {
            self.reopen_for_phone(tree, &companion, s);
        }
        self.release_left(tree, &interest);
        self.send_transcripts(&companion, &remote, &interest);
        self.send_choices(&companion, &interest);
        self.send_queues(&companion, &interest);
        if answered {
            self.tell_phones_asks(tree);
        }
    }

    /// Lets go of the sessions without a tab that phones have left
    /// (`interest`: those they have open), or gives them one if the
    /// setting now says so.
    fn release_left(&mut self, tree: &mut WidgetTree, interest: &[SessionRef]) {
        if !self.agents.any_without_tab() {
            return;
        }
        if !self.settings.bool(NO_TAB_KEY) {
            for e in self.agents.remote_give_tabs() {
                self.agent_effect(tree, e);
            }
        }
        let now = Instant::now();
        let due = self.agents.release_left(tree, now, |root, id| {
            interest
                .iter()
                .any(|s| s.session == id && s.project == project_id(root))
        });
        let Some(due) = due else {
            return;
        };
        // One at a time: a transcript's wakes come and go meanwhile.
        let coming = self.companion.release_due;
        if coming.is_none_or(|d| d <= now || d > due)
            && let Some(w) = &self.waker
        {
            self.companion.release_due = Some(due);
            wake_at(w.clone(), due);
        }
    }

    /// Opens a closed session a phone opened, without a tab or behind the
    /// one shown, as the setting says; or tells the phone why not, in the
    /// transcript's place.
    fn reopen_for_phone(&mut self, tree: &mut WidgetTree, c: &Companion, s: &SessionRef) {
        let opened = match self.agents.root_by(|r| project_id(r) == s.project) {
            None => Err("This session isn't on the Mac any more.".to_string()),
            // An agent runs what its project's settings say (D-750), and no
            // one at the Mac is asked here.
            Some(r) if r != self.root_dir && !crate::trust::is_trusted(&r) => Err(
                "The Mac doesn't trust this session's project: open the project there first."
                    .into(),
            ),
            Some(r) => {
                let tab = !self.settings.bool(NO_TAB_KEY);
                self.agents.remote_open(tree, &r, &s.session, tab)
            }
        };
        match opened {
            Ok(effects) => {
                for e in effects {
                    self.agent_effect(tree, e);
                }
                // Its agent starts on the next pass, frame or not.
                if let Some(w) = &self.waker {
                    w.wake();
                }
            }
            Err(text) => c.set_transcript(
                s.clone(),
                vec![Entry {
                    id: 0,
                    body: EntryBody::Notice { text },
                }],
            ),
        }
    }

    /// Publishes what's asked if it changed since phones were last told,
    /// without waiting for a frame (a locked Mac draws none).
    pub(crate) fn tell_phones_asks(&mut self, tree: &mut WidgetTree) {
        if running() && self.companion.reg.is_some() && self.phone_asks() != self.companion.asks {
            self.run_companion(tree);
        }
    }

    fn apply_remote_act(&mut self, tree: &mut WidgetTree, a: &ActIn) -> Applied {
        match (&a.act.session, &a.act.kind) {
            (
                None,
                ActKind::NewSession {
                    agent, worktree, ..
                },
            ) => {
                match self
                    .agents
                    .remote_new_session(tree, agent, *worktree, &a.scopes, &a.device)
                {
                    Ok((chat, effects)) => {
                        for e in effects {
                            self.agent_effect(tree, e);
                        }
                        Applied::Starting(chat)
                    }
                    Err(r) => Applied::Now(Err(r)),
                }
            }
            (Some(s), kind) => Applied::Now(
                self.agents
                    .remote_act_with(&s.session, kind, &a.media, &a.scopes, &a.device),
            ),
            (None, ActKind::AnswerAsk { ask, allow, .. }) => {
                let r = self.answer_phone_ask(ask, *allow, &a.scopes, &a.device);
                if r.is_ok() {
                    // The dialog closes and what was allowed starts now.
                    self.run_tool_waits(tree);
                }
                Applied::Now(r)
            }
            (None, ActKind::ChangePreview { file, change, .. }) => {
                Applied::Now(self.change_phone_preview(tree, file, change, &a.scopes))
            }
            (None, _) => Applied::Now(Err(Refusal::UnknownSession {})),
        }
    }

    /// The consent dialogs open now, each with its tool call.
    fn open_consents(
        &self,
    ) -> impl Iterator<Item = (&crate::agent_tools::ToolCall, OpenConsent<'_>)> {
        use crate::ide_tools::Wait;
        self.tool_waits.iter().filter_map(|w| {
            let (call, choice, shown) = match w {
                Wait::Confirm {
                    call,
                    choice,
                    shown,
                    ..
                } => (call, choice, shown),
                Wait::Problems {
                    call,
                    ask: Some((_, choice, _, shown)),
                    ..
                } => (call, choice, shown),
                _ => return None,
            };
            choice
                .get()
                .is_none()
                .then_some((call, OpenConsent { choice, shown }))
        })
    }

    /// What phones are shown of what this window asks before it does
    /// something for an agent: its consent dialogs, with their buttons, and
    /// the tools Safe Mode holds, which only trusting the project on the
    /// Mac lets go.
    pub(crate) fn phone_asks(&self) -> Vec<Ask> {
        if self.safe.held.is_empty() && self.open_consents().next().is_none() {
            return Vec::new();
        }
        let held = self.safe.held.iter().filter_map(|h| match h {
            crate::safe_mode::Held::Tool(call) => Some(call),
            _ => None,
        });
        let project = project_id(&self.root_dir);
        let name = || {
            name_for_phones(&self.root_dir.file_name().map_or_else(
                || self.root_dir.display().to_string(),
                |n| n.to_string_lossy().to_string(),
            ))
        };
        let session = |call: &crate::agent_tools::ToolCall| {
            let id = call.session.clone()?;
            Some(SessionRef {
                project: project_id(&self.agents.remote_home(&id)?),
                session: id,
            })
        };
        let mut out: Vec<Ask> = self
            .open_consents()
            .map(|(call, c)| {
                let button = |i: usize| c.shown.buttons.get(i).cloned();
                fit(Ask {
                    id: c.shown.id.clone(),
                    project: project.clone(),
                    project_name: name(),
                    session: session(call),
                    title: c.shown.title.clone(),
                    text: c.shown.first.clone(),
                    details: c
                        .shown
                        .rows
                        .iter()
                        .map(|(label, text)| AskDetail {
                            label: label.clone(),
                            text: text.clone(),
                        })
                        .collect(),
                    allow: button(0).filter(|_| checkable(call)),
                    refuse: button(1),
                })
            })
            .collect();
        for (k, call) in held.enumerate() {
            let session = session(call);
            let id = format!("safe-mode-{project}-{k}");
            // One for a session, however many of its calls wait.
            if out
                .iter()
                .any(|a| a.id.starts_with("safe-mode-") && a.session == session)
            {
                continue;
            }
            out.push(Ask {
                id,
                project: project.clone(),
                project_name: name(),
                session,
                title: "Waiting in Safe Mode".into(),
                text: format!(
                    "{} wants to use \u{201c}{}\u{201d}, which runs the project\u{2019}s code. It waits until you trust the project in OxIDE on your Mac.",
                    self.caller_who(call.from),
                    call.name
                ),
                details: Vec::new(),
                allow: None,
                refuse: None,
            });
        }
        out
    }

    /// A phone's answer to the consent dialog `id`: its button clicked.
    /// Allowing for a session's agent needs the session in a mode the phone
    /// may answer in; refusing never does. "Don't ask again" isn't a
    /// phone's to choose.
    pub(crate) fn answer_phone_ask(
        &mut self,
        id: &str,
        allow: bool,
        scopes: &Scopes,
        device: &str,
    ) -> Result<(), Refusal> {
        if !scopes.answer {
            return Err(Refusal::Scope {
                needed: oxide_companion::proto::act::Scope::Answer,
            });
        }
        let (session, what) = {
            let (call, c) = self
                .open_consents()
                .find(|(_, c)| c.shown.id == id)
                .ok_or(Refusal::UnknownRequest {})?;
            if allow {
                if size_of(c.shown) > MAX_ASK || !checkable(call) {
                    return Err(Refusal::NotAllowed {});
                }
                if let Some(s) = &call.session {
                    self.agents.phone_may_allow(s, scopes)?;
                }
            }
            c.choice.set(Some(usize::from(!allow)));
            let button = c.shown.buttons.get(usize::from(!allow));
            (call.session.clone(), button.cloned().unwrap_or_default())
        };
        if let Some(s) = session {
            self.agents
                .remote_note(&s, format!("Answered \u{201c}{what}\u{201d} from {device}"));
        }
        Ok(())
    }

    /// Sessions phones started: answered with the session once its agent
    /// has opened it and it's in the list published (so the phone has its
    /// summary first), or with why not; given up after [`START_WAIT`].
    fn follow_starts(&mut self, companion: &Companion) {
        if self.companion.starting.is_empty() {
            return;
        }
        let own = project_id(&self.root_dir);
        let now = Instant::now();
        let mut due: Option<Instant> = None;
        let mut keep = Vec::new();
        for (ticket, chat, asked) in std::mem::take(&mut self.companion.starting) {
            let session = |id: String| SessionRef {
                project: own.clone(),
                session: id,
            };
            match self.agents.remote_start(chat) {
                crate::agents::RemoteStart::Open(id)
                    if self
                        .companion
                        .sent
                        .iter()
                        .any(|s| s.id == session(id.clone())) =>
                {
                    companion.session_started(ticket, Ok(session(id)));
                }
                crate::agents::RemoteStart::Failed(message) => {
                    companion.session_started(ticket, Err(Refusal::Failed { message }));
                }
                _ if now.duration_since(asked) >= START_WAIT => {
                    companion.session_started(
                        ticket,
                        Err(Refusal::Failed {
                            message: "The agent didn't open the session in time.".into(),
                        }),
                    );
                }
                _ => {
                    let at = asked + START_WAIT;
                    due = Some(due.map_or(at, |d| d.min(at)));
                    keep.push((ticket, chat, asked));
                }
            }
        }
        self.companion.starting = keep;
        if let Some(due) = due {
            self.wake_later(due);
        }
    }

    /// The transcripts a phone has open, of this window's sessions: whole
    /// the first time (or when entries went), else the entries that
    /// changed, at most every [`TRANSCRIPT_EVERY`] while they change.
    fn send_transcripts(
        &mut self,
        companion: &Companion,
        remote: &[crate::agents::RemoteSession],
        interest: &[SessionRef],
    ) {
        let now = Instant::now();
        let link = &mut self.companion;
        // Not a closed one's: open again, its log counts from the start.
        let open: HashSet<&SessionRef> = link.sent.iter().map(|s| &s.id).collect();
        link.transcripts
            .retain(|s, _| interest.contains(s) && open.contains(s));
        let mut later: Option<Instant> = None;
        for s in remote {
            let r = SessionRef {
                project: project_id(&s.home),
                session: s.id.clone(),
            };
            // Being replayed: given whole once it has been, not as it grows
            // over what the phone kept of it.
            if !interest.contains(&r) || s.loading {
                continue;
            }
            let prev = link.transcripts.get(&r);
            if prev.is_some_and(|(v, _, _)| *v == s.version) {
                continue;
            }
            if let Some((_, _, at)) = prev
                && now.duration_since(*at) < TRANSCRIPT_EVERY
            {
                let due = *at + TRANSCRIPT_EVERY;
                later = Some(later.map_or(due, |l| l.min(due)));
                continue;
            }
            let Some(entries) = self.agents.remote_transcript(&s.id) else {
                continue;
            };
            match link.transcripts.get(&r) {
                Some((_, old, _)) if crate::agents::transcript_grew(old, &entries) => {
                    for (k, e) in entries.iter().enumerate() {
                        if old.get(k) != Some(e) {
                            companion.put_entry(r.clone(), e.clone());
                        }
                    }
                }
                _ => companion.set_transcript(r.clone(), entries.clone()),
            }
            link.transcripts.insert(r, (s.version, entries, now));
        }
        // Held back: a wake when it's due.
        if let Some(due) = later {
            self.wake_later(due);
        }
    }

    /// What this window's open sessions offer, where it changed.
    fn send_choices(&self, companion: &Companion, interest: &[SessionRef]) {
        for s in interest {
            let own = self.companion.sent.iter().any(|x| x.id == *s);
            if !own {
                continue;
            }
            let now = self.agents.remote_choices(&s.session);
            let mut b = bridge();
            if b.choices.get(s) != Some(&now) {
                companion.set_choices(s.clone(), now.0.clone(), now.1.clone());
                b.choices.insert(s.clone(), now);
            }
        }
    }

    /// The prompts waiting in this window's open sessions, where they
    /// changed.
    fn send_queues(&self, companion: &Companion, interest: &[SessionRef]) {
        for s in interest {
            if !self.companion.sent.iter().any(|x| x.id == *s) {
                continue;
            }
            let ids = self.agents.remote_queue_ids(&s.session);
            let mut b = bridge();
            if b.queues.get(s).map_or(&[][..], Vec::as_slice) != ids {
                let (prompts, more) = self.agents.remote_queue(&s.session);
                companion.set_queue(s.clone(), prompts, more);
                b.queues.insert(s.clone(), ids);
            }
        }
    }

    /// A wake at `due`, unless one is already coming before it.
    fn wake_later(&mut self, due: Instant) {
        let now = Instant::now();
        let link = &mut self.companion;
        if link.wake_due.is_some_and(|d| d > now && d <= due) {
            return;
        }
        let Some(w) = self.waker.clone() else {
            return;
        };
        link.wake_due = Some(due);
        wake_at(w, due);
    }

    /// The title bar's phone button: shown while the companion is on in
    /// Settings, as it stands now; a click opens the devices. Worked out
    /// again only when something changed.
    pub(crate) fn run_phone_button(&mut self, tree: &mut WidgetTree) {
        if self.phone_clicked.take() {
            self.show_devices_dialog(tree);
        }
        let key = (version(), self.companion.turned_on.clone());
        if self.companion.button_shown.as_ref() == Some(&key) {
            return;
        }
        let status = match &key.1 {
            None => None,
            Some(TurnedOn::Listening) => Some(phone_status(&bridge())),
            Some(TurnedOn::Failed(e)) => Some(PhoneStatus::Stopped(format!("Not listening: {e}"))),
            Some(TurnedOn::StandIn(s)) => Some(s.clone()),
        };
        self.companion.button_shown = Some(key);
        tree.set_hidden(self.phone_button, status.is_none());
        if let Some(status) = status
            && tree
                .get_mut_quiet::<PhoneButton>(self.phone_button)
                .is_some_and(|b| *b.status() != status)
            && let Some(b) = tree.get_mut::<PhoneButton>(self.phone_button)
        {
            b.set_status(status);
        }
    }

    // --- Pairing ------------------------------------------------------------

    /// The window a dialog asked for now goes over: Settings when one of
    /// its page's buttons asked, else the IDE's.
    fn companion_over(&self) -> Over {
        self.asked_in_settings
            .then(|| self.settings_dialog.window())
            .flatten()
    }

    /// Pair a Device…: the QR code, then the phone's code to compare and
    /// its scopes. When OxIDE isn't listening, it offers to first.
    pub(crate) fn show_pair_dialog(&mut self, tree: &mut WidgetTree) {
        let over = self.companion_over();
        match &self.companion.pairing {
            Some((o, _)) if *o == over => return,
            // Open over the other window, maybe behind this one: it moves
            // here, as a new pairing.
            Some((o, d)) => {
                let overlay = d.overlay();
                if let Some(t) = tree_over(tree, *o) {
                    t.close_overlay(overlay);
                }
                self.companion.pairing = None;
                self.end_pairing();
            }
            None => {}
        }
        let Some(t) = tree_over(tree, over) else {
            return;
        };
        let d = if running() {
            PairDialog::show_code(t, Rc::new(RefCell::new(Scopes::DEFAULT)))
        } else if bridge().busy {
            PairDialog::starting(t)
        } else {
            PairDialog::off(t)
        };
        self.companion.pairing = Some((over, d));
    }

    /// Turn On and Pair: the setting on, with the page's other values as
    /// they're shown when Settings is open, saved and applied now; tried
    /// again after it failed or turned itself off.
    fn turn_on_companion(&mut self) -> Result<(), String> {
        if !self.persist || self.waker.is_none() {
            return Err("this window doesn't run it".into());
        }
        let draft = self.settings_dialog.draft();
        let value = |key: &str| match &draft {
            Some(d) => d.borrow().get(key),
            None => self.settings.get(key),
        };
        let text = |key: &str| value(key).as_str().unwrap_or_default().to_string();
        let want = Want::parse(
            &text(ADDRESSES_KEY),
            value(PORT_KEY).as_i64().unwrap_or(DEFAULT_PORT.into()),
            &text(AUTO_OFF_KEY),
        )?;
        let values = KEYS.map(|k| (k, value(k)));
        for (key, v) in values {
            let v = if key == ENABLED_KEY { true.into() } else { v };
            self.settings.set(key, Some(v), Scope::Global);
        }
        self.save_settings();
        self.settings_dialog.applied(&self.settings, &KEYS);
        {
            let mut b = bridge();
            b.turned_off = false;
            b.error = None;
        }
        ensure(Some(want), None);
        Ok(())
    }

    fn run_pair_dialog(&mut self, tree: &mut WidgetTree) {
        let Some((over, d)) = self.companion.pairing.take() else {
            return;
        };
        let next = match tree_over(tree, over) {
            Some(t) => self.next_pair_dialog(t, d),
            // Settings closed with it.
            None => {
                self.end_pairing();
                None
            }
        };
        self.companion.pairing = next.map(|d| (over, d));
    }

    /// The dialog after this frame, in its window's tree.
    fn next_pair_dialog(&mut self, tree: &mut WidgetTree, d: PairDialog) -> Option<PairDialog> {
        let state = bridge().pairing.clone();
        let overlay = d.overlay();
        let gone = !tree.is_overlay(overlay);
        match d {
            PairDialog::Info { ref choice, .. } => {
                if choice.get().is_some() || gone {
                    tree.close_overlay(overlay);
                    return None;
                }
                Some(d)
            }
            PairDialog::Off { ref choice, .. } => match choice.get() {
                Some(0) => {
                    tree.close_overlay(overlay);
                    Some(match self.turn_on_companion() {
                        Ok(()) => PairDialog::starting(tree),
                        Err(e) => PairDialog::failed(tree, "OxIDE can't listen", &e),
                    })
                }
                Some(_) => {
                    tree.close_overlay(overlay);
                    None
                }
                None => (!gone).then_some(d),
            },
            PairDialog::Starting { ref choice, .. } => {
                if choice.get().is_some() || gone {
                    tree.close_overlay(overlay);
                    return None;
                }
                let (busy, error) = {
                    let b = bridge();
                    (b.busy, b.error.clone())
                };
                if busy {
                    return Some(d);
                }
                tree.close_overlay(overlay);
                match error {
                    Some(e) => Some(PairDialog::failed(tree, "OxIDE can't listen", &e)),
                    None if running() => Some(PairDialog::show_code(
                        tree,
                        Rc::new(RefCell::new(Scopes::DEFAULT)),
                    )),
                    // Turned off again meanwhile.
                    None => None,
                }
            }
            PairDialog::Showing {
                ref choice,
                ref text,
                ref chosen,
                ..
            } => match (choice.get(), state) {
                (Some(_), _) => {
                    tree.close_overlay(overlay);
                    self.end_pairing();
                    None
                }
                _ if gone => {
                    self.end_pairing();
                    None
                }
                (
                    None,
                    Some(Pairing::Asking {
                        pairing,
                        name,
                        code,
                    }),
                ) => {
                    tree.close_overlay(overlay);
                    Some(PairDialog::ask(
                        tree,
                        pairing,
                        &name,
                        code,
                        text.clone(),
                        chosen.clone(),
                    ))
                }
                (None, Some(Pairing::Closed(why))) => {
                    tree.close_overlay(overlay);
                    bridge().pairing = None;
                    Some(PairDialog::ended(tree, why, text, chosen.clone()))
                }
                (None, _) => Some(d),
            },
            PairDialog::Ended {
                ref choice,
                ref chosen,
                ..
            } => match choice.get() {
                Some(0) => {
                    tree.close_overlay(overlay);
                    Some(PairDialog::show_code(tree, chosen.clone()))
                }
                Some(_) => {
                    tree.close_overlay(overlay);
                    None
                }
                None => (!gone).then_some(d),
            },
            PairDialog::Asking {
                ref choice,
                pairing,
                ref text,
                ref chosen,
                ref name,
                ..
            } => {
                let closed = match &state {
                    Some(Pairing::Closed(why)) => Some(*why),
                    _ => None,
                };
                match choice.get() {
                    Some(0) if closed.is_none() => {
                        tree.close_overlay(overlay);
                        bridge().pairing = None;
                        let scopes = *chosen.borrow();
                        match companion()
                            .map(|c| c.approve_pairing(pairing, scopes, ProjectScope::All))
                        {
                            Some(Ok(_)) => Some(PairDialog::paired(tree, name)),
                            Some(Err(e)) => Some(PairDialog::failed(tree, "Not paired", &e)),
                            None => None,
                        }
                    }
                    Some(1) => {
                        tree.close_overlay(overlay);
                        self.end_pairing_refused(pairing);
                        None
                    }
                    _ if gone => {
                        self.end_pairing_refused(pairing);
                        None
                    }
                    _ => match closed {
                        Some(why) => {
                            tree.close_overlay(overlay);
                            bridge().pairing = None;
                            Some(PairDialog::ended(tree, why, text, chosen.clone()))
                        }
                        None => Some(d),
                    },
                }
            }
        }
    }

    fn end_pairing(&mut self) {
        bridge().pairing = None;
        if let Some(c) = companion() {
            c.cancel_pairing();
        }
    }

    fn end_pairing_refused(&mut self, pairing: u64) {
        bridge().pairing = None;
        if let Some(c) = companion() {
            c.refuse_pairing(pairing);
        }
    }

    // --- Devices ------------------------------------------------------------

    pub(crate) fn show_devices_dialog(&mut self, tree: &mut WidgetTree) {
        let over = self.companion_over();
        if let Some((o, d)) = &self.companion.devices {
            if *o == over {
                return;
            }
            // Open over the other window: it moves here.
            let overlay = d.overlay;
            if let Some(t) = tree_over(tree, *o) {
                t.close_overlay(overlay);
            }
            self.companion.devices = None;
        }
        let Some(tree) = tree_over(tree, over) else {
            return;
        };
        let body: Rc<Cell<Option<WidgetId>>> = Rc::default();
        let b = body.clone();
        let (overlay, choice) = Dialog::show_with(
            tree,
            "Mobile Devices",
            &[],
            Some(Box::new(move |tree: &mut WidgetTree, parent: WidgetId| {
                b.set(Some(tree.add_child(parent, Panel::new(column(12.0)))));
            })),
            &["Open Audit Log", "Close"],
            1,
            1,
        );
        self.companion.devices = Some((
            over,
            DevicesDialog {
                overlay,
                choice,
                body,
                reqs: Rc::default(),
                shown: None,
                confirm: None,
            },
        ));
    }

    fn run_devices_dialog(&mut self, main: &mut WidgetTree) {
        let Some((over, mut d)) = self.companion.devices.take() else {
            return;
        };
        let mut open_log = None;
        // Settings closed with it: nothing more to do.
        let Some(tree) = tree_over(main, over) else {
            return;
        };
        if !tree.is_overlay(d.overlay) {
            if let Some((o, _, _)) = d.confirm.take() {
                tree.close_overlay(o);
            }
            return;
        }
        match d.choice.get() {
            Some(0) => {
                d.choice.set(None);
                if let Some(c) = companion() {
                    let path = c.audit_path();
                    if path.exists() {
                        open_log = Some(path);
                    } else {
                        self.notice =
                            Some("No phone has acted yet: the audit log is empty.".into());
                    }
                }
            }
            Some(_) => {
                tree.close_overlay(d.overlay);
                return;
            }
            None => {}
        }
        // A forgetting being confirmed.
        if let Some((o, choice, id)) = d.confirm.take() {
            match choice.get() {
                Some(0) => {
                    tree.close_overlay(o);
                    if let Some(c) = companion() {
                        c.forget(id);
                    }
                }
                Some(_) => tree.close_overlay(o),
                None if tree.is_overlay(o) => d.confirm = Some((o, choice, id)),
                None => {}
            }
        }
        let reqs: Vec<DeviceReq> = d.reqs.borrow_mut().drain(..).collect();
        let c = companion();
        for r in reqs {
            let Some(c) = &c else { continue };
            match r {
                DeviceReq::Scopes(id, scopes) => {
                    let projects = c
                        .devices()
                        .into_iter()
                        .find(|x| x.id == id)
                        .map(|x| x.projects)
                        .unwrap_or_default();
                    c.set_scopes(id, scopes, projects);
                }
                DeviceReq::Revoke(id) => c.revoke(id),
                DeviceReq::Forget(id) => {
                    let pending = c
                        .devices()
                        .into_iter()
                        .find(|x| x.id == id)
                        .is_some_and(|x| {
                            matches!(
                                x.revocation.map(|r| r.state),
                                None | Some(
                                    RevocationState::Pending | RevocationState::Sent { .. }
                                )
                            )
                        });
                    if pending {
                        let (o, choice) = Dialog::show(
                            tree,
                            "Forget This Device?",
                            &[
                                "The phone hasn't confirmed it got the revocation. Once it's forgotten, OxIDE can't tell the phone to erase what it keeps of your sessions: only the app's own 30-day expiry will.",
                            ],
                            &["Forget", "Cancel"],
                            1,
                            1,
                        );
                        d.confirm = Some((o, choice, id));
                    } else {
                        c.forget(id);
                    }
                }
            }
        }
        let key = (version(), running());
        if d.shown != Some(key)
            && let Some(body) = d.body.get()
        {
            d.shown = Some(key);
            let devices = c
                .as_ref()
                .map(|c| c.devices())
                .unwrap_or_else(|| bridge().devices.clone());
            let connected: Vec<DeviceId> = bridge().connected.keys().copied().collect();
            // Not listening: what to do about it, after the line saying why.
            let (state, off) = match &self.companion.turned_on {
                Some(TurnedOn::Failed(e)) => (
                    format!("Not listening: {e}"),
                    Some("Correct it in Settings ▸ Tools ▸ Mobile Devices."),
                ),
                _ if c.is_some() => (state_text(), None),
                Some(_) => (
                    state_text(),
                    Some(
                        "To start it again, turn it off and on in Settings ▸ Tools ▸ Mobile Devices, with Apply after each.",
                    ),
                ),
                None => (
                    state_text(),
                    Some("Turn on Mobile Devices in Settings to manage the paired phones."),
                ),
            };
            build_devices(tree, body, &devices, &connected, &d.reqs, &state, off);
        }
        self.companion.devices = Some((over, d));
        if let Some(path) = open_log {
            self.open_and_focus(main, &path, None);
            // Asked from Settings: the IDE's window comes forward with it.
            if over.is_some()
                && let Some(w) = main.native_window()
            {
                w.focus_window();
            }
        }
    }
}

/// A consent dialog waiting for its answer.
struct OpenConsent<'a> {
    choice: &'a Cell<Option<usize>>,
    shown: &'a crate::ide_tools::Shown,
}

/// Whether a phone may be let allow `call`: not when it's one of OxIDE's
/// own agents' without saying which session, whose mode can't be checked.
/// (Another MCP client has no session here.)
fn checkable(call: &crate::agent_tools::ToolCall) -> bool {
    call.session.is_some() || matches!(call.from, crate::agent_tools::Caller::Remote(_))
}

/// A dialog's texts' length, as [`Ask::size`] counts it.
fn size_of(s: &crate::ide_tools::Shown) -> usize {
    s.first.len() + s.rows.iter().map(|(l, t)| l.len() + t.len()).sum::<usize>()
}

/// An ask too long for a phone isn't cut, which could hide what would run:
/// it can be refused there, and allowed only on the Mac.
fn fit(mut a: Ask) -> Ask {
    if a.size() > MAX_ASK {
        a.details.clear();
        a.allow = None;
        a.text = "An agent wants OxIDE to do something too long to show here. See all of it, and allow it, on your Mac.".into();
    }
    a
}

/// Whether act `a` is for the window with these sessions and project.
fn for_window(a: &ActIn, sessions: &[SessionSummary], project: &str) -> bool {
    match (&a.act.session, &a.act.kind) {
        (Some(s), _) => sessions.iter().any(|x| x.id == *s),
        (
            None,
            ActKind::NewSession { project: p, .. }
            | ActKind::AnswerAsk { project: p, .. }
            | ActKind::ChangePreview { project: p, .. },
        ) => p == project,
        _ => false,
    }
}

type Choice = Rc<Cell<Option<usize>>>;

/// Where the pairing dialog is. What each step shows is in
/// `pair_dialog.rs`.
pub(crate) enum PairDialog {
    /// How it went: paired, or why it can't be.
    Info { overlay: WidgetId, choice: Choice },
    /// Not listening: turn it on?
    Off { overlay: WidgetId, choice: Choice },
    /// Starting to listen; the code next.
    Starting { overlay: WidgetId, choice: Choice },
    /// The QR code to scan (its text), and what the phone may do.
    Showing {
        overlay: WidgetId,
        choice: Choice,
        text: String,
        chosen: Chosen,
    },
    /// The code is no longer good: a new one?
    Ended {
        overlay: WidgetId,
        choice: Choice,
        chosen: Chosen,
    },
    /// A phone scanned it: the digits to compare.
    Asking {
        overlay: WidgetId,
        choice: Choice,
        pairing: u64,
        text: String,
        chosen: Chosen,
        name: String,
    },
}

/// Its title, at every step.
const PAIR_TITLE: &str = "Pair a Device";

impl PairDialog {
    fn overlay(&self) -> WidgetId {
        match self {
            PairDialog::Info { overlay, .. }
            | PairDialog::Off { overlay, .. }
            | PairDialog::Starting { overlay, .. }
            | PairDialog::Showing { overlay, .. }
            | PairDialog::Ended { overlay, .. }
            | PairDialog::Asking { overlay, .. } => *overlay,
        }
    }

    /// One step shown: `content` over `buttons`.
    fn step(
        tree: &mut WidgetTree,
        buttons: &[&str],
        default: usize,
        content: impl FnOnce(&mut WidgetTree, WidgetId),
    ) -> (WidgetId, Choice) {
        Dialog::show_with(
            tree,
            PAIR_TITLE,
            &[],
            Some(Box::new(|tree: &mut WidgetTree, body: WidgetId| {
                // Some room under the title.
                let mut style = column(0.0);
                style.padding.top = LengthPercentage::length(6.0);
                let inner = tree.add_child(body, Panel::new(style));
                content(tree, inner);
            })),
            buttons,
            default,
            buttons.len() - 1,
        )
    }

    fn off(tree: &mut WidgetTree) -> Self {
        let (overlay, choice) = Self::step(tree, &["Turn On and Pair", "Cancel"], 0, |t, body| {
            pair_dialog::message(
                t,
                body,
                Badge::new(oxide_ui::icons::phone(), theme::CHECKED),
                "Let your phone connect?",
                "OxIDE isn't listening for phones yet. Turn it on to follow and answer your agents' sessions from the OxIDE app, over your local network or VPN. Only phones you pair here can connect.",
            );
        });
        PairDialog::Off { overlay, choice }
    }

    fn failed(tree: &mut WidgetTree, title: &str, why: &str) -> Self {
        // Errors start small and end bare: a sentence here.
        let mut chars = why.trim_end_matches('.').chars();
        let why = chars.next().map_or_else(String::new, |c| {
            format!("{}{}.", c.to_uppercase(), chars.as_str())
        });
        let (overlay, choice) = Self::step(tree, &["OK"], 0, |t, body| {
            let icon = Badge::new(oxide_ui::icons::status_warning(), theme::WARNING);
            pair_dialog::message(t, body, icon, title, &why);
        });
        PairDialog::Info { overlay, choice }
    }

    fn paired(tree: &mut WidgetTree, name: &str) -> Self {
        let (overlay, choice) = Self::step(tree, &["Done"], 0, |t, body| {
            pair_dialog::message(
                t,
                body,
                Badge::new(oxide_ui::icons::phone(), theme::SUCCESS),
                &format!("“{name}” is paired"),
                "Manage Devices… changes what it may do, or revokes it.",
            );
        });
        PairDialog::Info { overlay, choice }
    }

    fn starting(tree: &mut WidgetTree) -> Self {
        let (overlay, choice) = Self::step(tree, &["Cancel"], 0, pair_dialog::starting);
        PairDialog::Starting { overlay, choice }
    }

    /// A new pairing's QR code.
    fn show_code(tree: &mut WidgetTree, chosen: Chosen) -> Self {
        let invite = match companion().map(|c| c.start_pairing()) {
            Some(Ok(i)) => i,
            Some(Err(e)) => return Self::failed(tree, "Can't pair a device", &e),
            None => return Self::failed(tree, "Can't pair a device", &state_text()),
        };
        let until = Instant::now() + pair_dialog::VALID;
        let text = invite.to_text();
        bridge().pairing = Some(Pairing::Showing(text.clone()));
        let (overlay, choice) = Self::step(tree, &["Cancel"], 0, |t, body| {
            pair_dialog::scan(t, body, &text, None, until, &chosen);
        });
        Dialog::plain_default(tree, overlay);
        PairDialog::Showing {
            overlay,
            choice,
            text,
            chosen,
        }
    }

    /// The code is no longer good, `why` in its place.
    fn ended(tree: &mut WidgetTree, why: PairingClosed, text: &str, chosen: Chosen) -> Self {
        let (overlay, choice) = Self::step(tree, &["New Code", "Cancel"], 0, |t, body| {
            pair_dialog::scan(t, body, text, Some(why), Instant::now(), &chosen);
        });
        PairDialog::Ended {
            overlay,
            choice,
            chosen,
        }
    }

    /// "Pair My iPhone?": the code to compare, and what it may do.
    fn ask(
        tree: &mut WidgetTree,
        pairing: u64,
        name: &str,
        code: u32,
        text: String,
        chosen: Chosen,
    ) -> Self {
        let code = format_code(code);
        // Enter doesn't pair: comparing the code is the point.
        let (overlay, choice) = Self::step(tree, &["Pair", "Don't Pair"], 1, |t, body| {
            pair_dialog::compare(t, body, name, &code, &chosen);
        });
        Dialog::plain_default(tree, overlay);
        PairDialog::Asking {
            overlay,
            choice,
            pairing,
            text,
            chosen,
            name: name.to_string(),
        }
    }
}

#[derive(Clone, Debug)]
enum DeviceReq {
    Scopes(DeviceId, Scopes),
    Revoke(DeviceId),
    Forget(DeviceId),
}

pub(crate) struct DevicesDialog {
    overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    body: Rc<Cell<Option<WidgetId>>>,
    reqs: Rc<RefCell<Vec<DeviceReq>>>,
    shown: Option<(u64, bool)>,
    confirm: Option<Confirm>,
}

/// When `t` (seconds since the epoch) was, roughly.
fn ago(t: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let s = now.saturating_sub(t);
    match s {
        0..60 => "moments ago".into(),
        60..3600 => format!("{} min ago", s / 60),
        3600..86400 => format!("{} h ago", s / 3600),
        _ => format!("{} days ago", s / 86400),
    }
}

/// A device's state in words: never "wiped" (D-1797200935).
pub fn device_state(d: &Device, connected: bool) -> String {
    match d.revocation.map(|r| r.state) {
        Some(RevocationState::Pending) => {
            "Revocation pending: the phone hasn't connected since".into()
        }
        Some(RevocationState::Sent { at }) => format!("Revocation sent {}", ago(at)),
        Some(RevocationState::Received { at }) => {
            format!("Revocation received by the phone {}", ago(at))
        }
        None if connected => "Connected".into(),
        None => match d.last_seen {
            Some(t) => format!("Last connected {}", ago(t)),
            None => "Not connected yet".into(),
        },
    }
}

fn build_devices(
    tree: &mut WidgetTree,
    body: WidgetId,
    devices: &[Device],
    connected: &[DeviceId],
    reqs: &Rc<RefCell<Vec<DeviceReq>>>,
    state: &str,
    off: Option<&str>,
) {
    for c in tree.children(body).to_vec() {
        tree.remove(c);
    }
    tree.add_child(body, Label::new(state).color(theme::UI_TEXT_SECONDARY));
    if let Some(hint) = off {
        tree.add_child(body, Label::new(hint).color(theme::UI_TEXT_SECONDARY));
        return;
    }
    if devices.is_empty() {
        tree.add_child(
            body,
            Label::new("No phone is paired. Add one with Pair a Device… in Settings ▸ Tools ▸ Mobile Devices."),
        );
    }
    for d in devices {
        let card = tree.add_child(body, Panel::new(column(6.0)));
        let line = tree.add_child(card, Panel::new(row(10.0)));
        tree.add_child(
            line,
            Label::new(&d.name).bold().with_style(Style {
                flex_grow: 1.0,
                ..Default::default()
            }),
        );
        let id = d.id;
        if !d.is_revoked() {
            let r = reqs.clone();
            tree.add_child(
                line,
                Button::new("Revoke")
                    .size(ButtonSize::Compact)
                    .outlined()
                    .on_click(move |_| r.borrow_mut().push(DeviceReq::Revoke(id))),
            );
        }
        let r = reqs.clone();
        tree.add_child(
            line,
            Button::new("Forget")
                .size(ButtonSize::Compact)
                .outlined()
                .on_click(move |_| r.borrow_mut().push(DeviceReq::Forget(id))),
        );
        tree.add_child(
            card,
            Label::new(device_state(d, connected.contains(&d.id))).color(theme::UI_TEXT_SECONDARY),
        );
        if d.is_revoked() {
            continue;
        }
        let toggles: [(&str, ScopeField); 5] = [
            ("Watch", |s| &mut s.watch),
            ("Answer", |s| &mut s.answer),
            ("Prompt", |s| &mut s.prompt),
            ("Modes", |s| &mut s.modes),
            ("Allow Always", |s| &mut s.always),
        ];
        let line = tree.add_child(card, Panel::new(row(12.0)));
        for (title, field) in toggles {
            let mut s = d.scopes;
            let on = *field(&mut s);
            let r = reqs.clone();
            tree.add_child(
                line,
                Toggle::new(title, on).on_change(move |_, v| {
                    let mut s = s;
                    *field(&mut s) = v;
                    r.borrow_mut().push(DeviceReq::Scopes(id, s));
                }),
            );
        }
    }
}

mod platform {
    use std::net::{IpAddr, UdpSocket};

    /// This Mac's address on its local network: the one a packet to the
    /// internet would leave from (no packet is sent).
    pub fn local_address() -> Option<IpAddr> {
        let s = UdpSocket::bind("0.0.0.0:0").ok()?;
        s.connect("192.0.2.1:9").ok()?;
        let ip = s.local_addr().ok()?.ip();
        (!ip.is_unspecified() && !ip.is_loopback()).then_some(ip)
    }

    /// The computer's name, as phones show it ("Chris's MacBook Pro").
    /// On a worker: it may run a command.
    pub fn computer_name() -> String {
        #[cfg(target_os = "macos")]
        if let Ok(o) = std::process::Command::new("/usr/sbin/scutil")
            .args(["--get", "ComputerName"])
            .output()
            && o.status.success()
        {
            let name = String::from_utf8_lossy(&o.stdout).trim().to_string();
            if !name.is_empty() {
                return name;
            }
        }
        #[cfg(target_os = "linux")]
        if let Ok(n) = std::fs::read_to_string("/etc/hostname") {
            let n = n.trim();
            if !n.is_empty() {
                return n.to_string();
            }
        }
        std::env::var("COMPUTERNAME").unwrap_or_else(|_| "OxIDE".into())
    }
}

/// Runs `c` as the companion, asked for `session`'s transcript with `acts`
/// waiting, without a phone.
#[cfg(test)]
pub(crate) fn ask_for_tests(
    c: Option<Arc<Companion>>,
    session: Option<SessionRef>,
    acts: Vec<ActIn>,
) {
    let mut b = bridge();
    RUNNING.store(c.is_some(), Ordering::SeqCst);
    b.companion = c;
    b.interest = session.iter().cloned().collect();
    b.wanted = session.into_iter().collect();
    b.acts = acts;
}

#[cfg(test)]
pub(crate) fn take_for_tests() -> Option<Arc<Companion>> {
    bridge().companion.take()
}

/// What phones are told is there, by its ids.
#[cfg(test)]
pub(crate) fn published_for_tests() -> Vec<SessionRef> {
    bridge().published.iter().map(|s| s.id.clone()).collect()
}

#[cfg(test)]
mod tests {
    use oxide_companion::proto::msg::SessionState;

    use super::*;

    #[test]
    fn settings_read_as_what_to_listen_on() {
        let w = Want::parse("", 47800, "24h").unwrap();
        assert!(w.addrs.is_empty());
        assert_eq!(w.auto_off, Some(Duration::from_secs(24 * 3600)));
        let w = Want::parse("100.64.0.1, fd7a::1", 0, "never").unwrap();
        assert_eq!(w.addrs.len(), 2);
        assert_eq!(w.port, 1024);
        assert_eq!(w.auto_off, None);
        assert!(Want::parse("not an address", 47800, "1h").is_err());
        assert!(Want::parse("0.0.0.0", 47800, "1h").is_err());
    }

    #[test]
    fn names_shown_on_phones_hold_no_control_or_bidi_characters() {
        assert_eq!(name_for_phones("Mac\u{202E}kooB"), "MackooB");
        assert_eq!(name_for_phones(" \n"), "OxIDE");
        assert_eq!(name_for_phones(&"x".repeat(500)).chars().count(), MAX_NAME);
    }

    fn listed_as(project: &str, id: &str, state: SessionState, updated: u64) -> SessionSummary {
        SessionSummary {
            id: SessionRef {
                project: project.into(),
                session: id.into(),
            },
            project_name: project.into(),
            agent: "Agent".into(),
            title: id.into(),
            state,
            waiting: 0,
            updated,
        }
    }

    fn window(key: u64, project: &str, open: &[SessionSummary], all: &[SessionSummary]) -> Win {
        Win {
            key,
            project: project.into(),
            summary: None,
            sessions: open.to_vec(),
            remembered: all.to_vec(),
            closed: Vec::new(),
            asks: Vec::new(),
            preview: None,
            files: Vec::new(),
        }
    }

    fn project(id: &str) -> ProjectSummary {
        ProjectSummary {
            id: id.into(),
            name: id.into(),
            agents: vec![AgentChoice {
                id: "agent".into(),
                name: "Agent".into(),
            }],
            worktrees: false,
        }
    }

    /// Window `key` of project `id` that offers the closed projects
    /// `closed`.
    fn offering(key: u64, id: &str, closed: &[&str]) -> Win {
        let mut w = window(key, id, &[], &[]);
        w.summary = Some(project(id));
        w.closed = closed
            .iter()
            .map(|p| (project(p), PathBuf::from(format!("/work/{p}"))))
            .collect();
        w
    }

    /// Phones are offered the open projects first, then the recent ones
    /// no window has open, each once.
    #[test]
    fn phones_are_offered_open_projects_then_closed_ones_once() {
        let windows = [
            offering(1, "p1", &["p2", "p3"]),
            offering(2, "p2", &["p1", "p3", "p4"]),
        ];
        let ids: Vec<String> = offered(&windows).into_iter().map(|p| p.id).collect();
        assert_eq!(ids, ["p1", "p2", "p3", "p4"]);
        // A window not yet run is open all the same: never offered closed.
        let mut w = offering(3, "p4", &[]);
        w.summary = None;
        let windows = [offering(1, "p1", &["p4"]), w];
        let ids: Vec<String> = offered(&windows).into_iter().map(|p| p.id).collect();
        assert_eq!(ids, ["p1"]);
    }

    /// A phone's new session in a closed recent project: the first window
    /// offering it opens it, once, and the act waits for its window; it's
    /// refused when the project isn't offered, isn't trusted any more, or
    /// doesn't open in time.
    #[test]
    fn a_new_session_in_a_closed_project_opens_it_once() {
        let mut b = Bridge {
            windows: vec![offering(1, "p1", &["p3"]), offering(2, "p2", &["p3"])],
            ..Default::default()
        };
        let t0 = Instant::now();
        let yes = |_: &Path| true;
        // Window 2's pass first: window 1 opens it.
        assert_eq!(closed_start(&mut b, "p3", 2, t0, yes), ClosedStart::Wait);
        assert!(b.opening.is_empty());
        assert_eq!(
            closed_start(&mut b, "p3", 1, t0, yes),
            ClosedStart::Open(PathBuf::from("/work/p3"))
        );
        // Opening: neither window opens it again.
        for key in [1, 2] {
            let later = t0 + Duration::from_secs(5);
            assert_eq!(
                closed_start(&mut b, "p3", key, later, yes),
                ClosedStart::Wait
            );
        }
        // Not open in time: refused, and a later one may try again.
        let late = t0 + OPEN_WAIT;
        assert!(matches!(
            closed_start(&mut b, "p3", 1, late, yes),
            ClosedStart::Refuse(Refusal::Failed { message }) if message.contains("didn't open")
        ));
        assert!(b.opening.is_empty());
        // Not offered: refused, nothing opened.
        assert!(matches!(
            closed_start(&mut b, "elsewhere", 1, t0, yes),
            ClosedStart::Refuse(Refusal::Failed { .. })
        ));
        // Trust taken back since the list was read.
        assert!(matches!(
            closed_start(&mut b, "p3", 1, t0, |_: &Path| false),
            ClosedStart::Refuse(Refusal::Failed { message }) if message.contains("trust")
        ));
        assert!(b.opening.is_empty());
    }

    /// The window of a project opened for a phone takes the act: the
    /// wait for it ends as it registers.
    #[test]
    fn a_project_opened_for_a_phone_stops_waiting_as_its_window_registers() {
        let root = Path::new("/work/opened-for-a-phone");
        let id = project_id(root);
        bridge().opening.push((id.clone(), Instant::now()));
        let reg = register(root, Arc::new(|| {}));
        assert!(!bridge().opening.iter().any(|(p, _)| *p == id));
        drop(reg);
    }

    /// Phones list every remembered session once, though each window
    /// remembers every project's: the open ones first, as they are, then
    /// those closed, the last used first.
    #[test]
    fn phones_list_open_and_closed_sessions_once() {
        use SessionState::{Idle, Working};
        let remembered = [
            listed_as("p1", "old", Idle, 10),
            listed_as("p1", "busy", Idle, 20),
            listed_as("p2", "other", Idle, 30),
        ];
        let busy = listed_as("p1", "busy", Working, 20);
        let windows = [
            window(1, "p3", &[], &remembered),
            window(2, "p1", std::slice::from_ref(&busy), &remembered),
        ];
        assert_eq!(
            listed(&windows),
            [busy, remembered[2].clone(), remembered[0].clone()]
        );
        assert!(listed(&[]).is_empty());
    }

    /// A closed session opens in its project's window, else in one that
    /// lists it; an open one, or one no window knows, in none.
    #[test]
    fn a_closed_session_opens_in_its_projects_window() {
        use SessionState::Idle;
        let remembered = [
            listed_as("p1", "a", Idle, 1),
            listed_as("p1", "open", Idle, 2),
            listed_as("p9", "away", Idle, 3),
        ];
        let windows = [
            window(1, "p3", &remembered[1..2], &remembered),
            window(2, "p1", &[], &remembered),
        ];
        assert_eq!(opener(&windows, &remembered[0].id), Some(2));
        assert_eq!(opener(&windows, &remembered[1].id), None, "open already");
        assert_eq!(opener(&windows, &remembered[2].id), Some(1));
        let gone = listed_as("p1", "gone", Idle, 1);
        assert_eq!(opener(&windows, &gone.id), None);
    }

    #[test]
    fn the_button_says_how_the_companion_stands() {
        let mut b = Bridge {
            busy: true,
            ..Default::default()
        };
        assert_eq!(phone_status(&b), PhoneStatus::Starting);
        b.busy = false;
        b.turned_off = true;
        assert!(matches!(phone_status(&b), PhoneStatus::Stopped(w) if w.starts_with("Turned off")));
        b.error = Some("the port is taken".into());
        assert_eq!(
            phone_status(&b),
            PhoneStatus::Stopped("Not listening: the port is taken".into())
        );
        let names = |n: &[&str]| PhoneStatus::Connected(n.iter().map(|s| s.to_string()).collect());
        assert_eq!(names(&["A"]).text(), "A is connected");
        assert_eq!(names(&["A", "B"]).text(), "A and B are connected");
        assert_eq!(names(&["A", "B", "C"]).text(), "3 phones are connected");
    }

    #[test]
    fn a_device_state_never_says_wiped() {
        let mut d = Device {
            id: DeviceId([1; 32]),
            name: "Phone".into(),
            act_key: vec![],
            scopes: Scopes::DEFAULT,
            projects: ProjectScope::All,
            paired: 0,
            last_seen: None,
            addresses: vec![],
            revocation: None,
        };
        assert_eq!(device_state(&d, true), "Connected");
        for state in [
            RevocationState::Pending,
            RevocationState::Sent { at: 0 },
            RevocationState::Received { at: 0 },
        ] {
            d.revocation = Some(oxide_companion::Revocation { revoked: 0, state });
            let s = device_state(&d, false);
            assert!(s.starts_with("Revocation"), "{s}");
            assert!(!s.to_lowercase().contains("wipe"), "{s}");
        }
    }
}
