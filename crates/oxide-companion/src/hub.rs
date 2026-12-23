//! The companion's shared state: the devices, the pairing window, the
//! connections, the workbench's projection, and every check an act
//! passes before the workbench sees it. Connection threads and the
//! workbench's calls meet here, under one lock held only briefly: no I/O
//! under it (the devices' file and the audit log are written by the
//! background thread).

use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use oxide_companion_proto::act::{self, Scope, SignedAct};
use oxide_companion_proto::msg::{
    Ask, ByeReason, ChoiceKind, Choices, Entry, EntryBody, MAX_CHUNK, MAX_THUMBNAIL, OpenedFile,
    Preview, ProjectSummary, QueuedPrompt, Refusal, Scopes, SessionRef, SessionSummary, ToMac,
    ToPhone, Validate,
};
use oxide_companion_proto::pairing::{Invite, verify_proof};
use oxide_companion_proto::tls::{self, P256Key, Peer, SoftwareKey};
use ring::rand::{SecureRandom, SystemRandom};
use rustls::ServerConfig;

use crate::audit::{Audit, Record};
use crate::conn::Input;
use crate::limits::{Bucket, Limits, Throttle};
use crate::media::Uploads;
use crate::store::{
    Device, DeviceFile, DeviceId, MAX_ADDRESSES, MacKeyStore, ProjectScope, Revocation,
    RevocationState,
};
use crate::{Config, Event, PairingClosed, TurnedOff};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Work for the background thread.
pub(crate) enum Job {
    Audit(Box<Record>),
    Save,
    /// Something changed a deadline.
    Poke,
}

/// What a connection does with the answer to a message.
pub(crate) enum Out {
    Msg(ToPhone),
    /// A transcript to send in pages (paged on the connection's thread).
    Pages(SessionRef, Arc<Vec<Entry>>),
    /// A video's bytes to read and send (on the connection's thread).
    Range(MediaRange),
}

/// A range of a video a phone asked for ([`ToMac::GetMedia`]), and the
/// file it's read from.
#[derive(Clone, Debug)]
pub(crate) struct MediaRange {
    pub session: SessionRef,
    pub media: u64,
    pub offset: u64,
    pub len: u32,
    pub file: Arc<PathBuf>,
}

/// A video's file, as the workbench named it ([`Event::MediaWanted`]).
enum MediaFile {
    /// Asked for: the connections waiting, with the ranges they want.
    Asked(Vec<(u64, u64, u32)>),
    /// `None`: there's none to give.
    Known(Option<Arc<PathBuf>>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    Handshaking,
    /// An unpinned key while the pairing window is open: nothing but the
    /// pairing exchange.
    Pairing,
    Device(DeviceId),
    /// A revoked device's key: `Hello`, the notice, its acknowledgment.
    Revoked(DeviceId),
}

/// A file's text as it was when an agent opened it, for a phone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileText {
    /// The number of its first line, from 1.
    pub first_line: u32,
    /// `None`: it isn't text.
    pub text: Option<Arc<str>>,
    /// There's more of the file than this.
    pub truncated: bool,
}

pub(crate) struct Conn {
    tx: SyncSender<Input>,
    socket: TcpStream,
    ip: IpAddr,
    role: Role,
    /// The device whose `Connected` was announced, for `Disconnected`.
    announced: Option<DeviceId>,
    /// The session ids last sent in `Sessions`, once the phone asked.
    subscribed: Option<Vec<SessionRef>>,
    /// The projects last sent in `Projects` (once subscribed).
    projects: Vec<ProjectSummary>,
    /// The asks it was last sent (none until some are).
    asks: Vec<Ask>,
    /// The previews it was last sent, likewise, and whether it shows one.
    previews: Vec<Preview>,
    watching: bool,
    /// The opened files it was last sent.
    files: Vec<OpenedFile>,
    /// Sessions open, and whether their transcript has been sent.
    open: HashMap<SessionRef, bool>,
    nonces: Vec<([u8; 16], Instant)>,
    messages: Bucket,
}

impl Conn {
    fn push(&self, input: Input) {
        // Never block the caller (the UI thread, maybe): a connection too
        // far behind is closed.
        if self.tx.try_send(input).is_err() {
            let _ = self.socket.shutdown(Shutdown::Both);
        }
    }
}

struct Window {
    id: u64,
    secret: [u8; 16],
    deadline: Instant,
    wrong: u32,
    proven: Option<Proven>,
}

struct Proven {
    conn: u64,
    name: String,
    device: DeviceId,
    act_key: Vec<u8>,
    deadline: Instant,
}

struct Ticket {
    conn: u64,
    device: DeviceId,
    name: String,
    act: act::Act,
    /// The ask it answers, as it was shown.
    ask: Option<Ask>,
}

pub(crate) struct State {
    devices: Vec<Device>,
    pairing: Option<Window>,
    next_id: u64,
    conns: HashMap<u64, Conn>,
    sessions: Vec<SessionSummary>,
    projects: Vec<ProjectSummary>,
    transcripts: HashMap<SessionRef, Arc<Vec<Entry>>>,
    interest: Vec<SessionRef>,
    /// Sessions open on a phone whose transcript was asked for again
    /// ([`Event::TranscriptWanted`]), until it's given.
    wanted: HashSet<SessionRef>,
    /// Messages' pictures asked of the workbench, and the connections
    /// waiting for each.
    thumbnails: HashMap<(SessionRef, u64), Vec<u64>>,
    /// Messages' videos' files, while their session is open on a phone.
    media: HashMap<(SessionRef, u64), MediaFile>,
    tickets: HashMap<u64, Ticket>,
    throttle: Throttle,
    acts: HashMap<DeviceId, Bucket>,
    /// When a device last connected or left (for auto-off).
    last_device: Instant,
    /// What OxIDE is asking, oldest first.
    asks: Vec<Ask>,
    /// What the projects' Preview windows show, their pictures by id, and
    /// whether some phone shows one.
    previews: Vec<Preview>,
    pictures: HashMap<u64, Arc<[u8]>>,
    watched: bool,
    /// The files agents opened, oldest first, and their text by id.
    files: Vec<OpenedFile>,
    texts: HashMap<u64, FileText>,
    /// What the sessions offer (their last [`ToPhone::Choices`]).
    choices: HashMap<SessionRef, ToPhone>,
    /// The prompts waiting in the sessions that have some (their last
    /// [`ToPhone::Queue`]).
    queues: HashMap<SessionRef, ToPhone>,
}

impl State {
    fn id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    fn device(&self, id: DeviceId) -> Option<&Device> {
        self.devices.iter().find(|d| d.id == id)
    }

    fn device_mut(&mut self, id: DeviceId) -> Option<&mut Device> {
        self.devices.iter_mut().find(|d| d.id == id)
    }

    fn window_open(&self, now: Instant) -> bool {
        self.pairing
            .as_ref()
            .is_some_and(|w| w.proven.is_none() && now < w.deadline)
    }

    fn visible(&self, dev: &Device) -> Vec<SessionSummary> {
        if !dev.scopes.watch {
            return Vec::new();
        }
        self.sessions
            .iter()
            .filter(|s| dev.projects.allows(&s.id.project))
            .take(oxide_companion_proto::msg::MAX_ITEMS)
            .cloned()
            .collect()
    }

    fn visible_projects(&self, dev: &Device) -> Vec<ProjectSummary> {
        if !dev.scopes.watch {
            return Vec::new();
        }
        self.projects
            .iter()
            .filter(|p| dev.projects.allows(&p.id))
            .take(oxide_companion_proto::msg::MAX_ITEMS)
            .cloned()
            .collect()
    }

    /// What's asked that a device may see: in its projects, and of its
    /// projects' sessions.
    fn visible_asks(&self, dev: &Device) -> Vec<Ask> {
        if !dev.scopes.watch {
            return Vec::new();
        }
        self.asks
            .iter()
            .filter(|a| {
                dev.projects.allows(&a.project)
                    && a.session
                        .as_ref()
                        .is_none_or(|s| dev.projects.allows(&s.project))
            })
            .take(oxide_companion_proto::msg::MAX_ASKS)
            .cloned()
            .collect()
    }

    fn visible_previews(&self, dev: &Device) -> Vec<Preview> {
        if !dev.scopes.watch {
            return Vec::new();
        }
        self.previews
            .iter()
            .filter(|p| dev.projects.allows(&p.project))
            .take(oxide_companion_proto::msg::MAX_PREVIEWS)
            .cloned()
            .collect()
    }

    /// Every following connection whose previews changed is sent them.
    fn send_previews(&mut self) {
        let mut sends = Vec::new();
        for (id, c) in &self.conns {
            let (Role::Device(d), Some(_)) = (c.role, &c.subscribed) else {
                continue;
            };
            let Some(dev) = self.device(d) else {
                continue;
            };
            let seen = self.visible_previews(dev);
            if seen != c.previews {
                sends.push((*id, seen));
            }
        }
        for (id, seen) in sends {
            if let Some(c) = self.conns.get_mut(&id) {
                c.previews = seen.clone();
                c.push(Input::Send(ToPhone::Previews { previews: seen }));
            }
        }
    }

    fn visible_files(&self, dev: &Device) -> Vec<OpenedFile> {
        if !dev.scopes.watch {
            return Vec::new();
        }
        self.files
            .iter()
            .filter(|f| {
                dev.projects.allows(&f.project)
                    && f.session
                        .as_ref()
                        .is_none_or(|s| dev.projects.allows(&s.project))
            })
            .take(oxide_companion_proto::msg::MAX_FILES)
            .cloned()
            .collect()
    }

    /// Every following connection whose opened files changed is sent them.
    fn send_files(&mut self) {
        let mut sends = Vec::new();
        for (id, c) in &self.conns {
            let (Role::Device(d), Some(_)) = (c.role, &c.subscribed) else {
                continue;
            };
            let Some(dev) = self.device(d) else {
                continue;
            };
            let seen = self.visible_files(dev);
            if seen != c.files {
                sends.push((*id, seen));
            }
        }
        for (id, seen) in sends {
            if let Some(c) = self.conns.get_mut(&id) {
                c.files = seen.clone();
                c.push(Input::Send(ToPhone::Files { files: seen }));
            }
        }
    }

    /// Every following connection whose asks changed is sent them.
    fn send_asks(&mut self) {
        let mut sends = Vec::new();
        for (id, c) in &self.conns {
            let (Role::Device(d), Some(_)) = (c.role, &c.subscribed) else {
                continue;
            };
            let Some(dev) = self.device(d) else {
                continue;
            };
            let seen = self.visible_asks(dev);
            if seen != c.asks {
                sends.push((*id, seen));
            }
        }
        for (id, seen) in sends {
            if let Some(c) = self.conns.get_mut(&id) {
                c.asks = seen.clone();
                c.push(Input::Send(ToPhone::Asks { asks: seen }));
            }
        }
    }

    fn sees(&self, dev: &Device, session: &SessionRef) -> bool {
        dev.projects.allows(&session.project) && self.sessions.iter().any(|s| &s.id == session)
    }

    /// Ends every pairing connection (but `except`) with `PairingRefused`.
    fn close_pairing_conns(&self, except: Option<u64>) {
        for (id, c) in &self.conns {
            if c.role == Role::Pairing && Some(*id) != except {
                c.push(Input::Bye(ByeReason::PairingRefused));
            }
        }
    }
}

fn has(scopes: &Scopes, s: Scope) -> bool {
    match s {
        Scope::Watch => scopes.watch,
        Scope::Answer => scopes.answer,
        Scope::Prompt => scopes.prompt,
        Scope::Modes => scopes.modes,
        Scope::Always => scopes.always,
    }
}

pub(crate) struct Hub {
    pub(crate) limits: Limits,
    pub(crate) mac_name: String,
    pub(crate) key: Arc<dyn P256Key>,
    pub(crate) mac_fp: [u8; 32],
    /// The data folder's `media`: phones' pictures and videos.
    pub(crate) media_dir: PathBuf,
    state: Mutex<State>,
    events: Mutex<Vec<Event>>,
    wake: Box<dyn Fn() + Send + Sync>,
    pub(crate) audit: Audit,
    file: DeviceFile,
    jobs: Sender<Job>,
    pub(crate) stopping: AtomicBool,
    audit_failed: AtomicBool,
    rng: SystemRandom,
}

impl Hub {
    pub(crate) fn new(
        config: Config,
        keys: &dyn MacKeyStore,
        wake: Box<dyn Fn() + Send + Sync>,
    ) -> Result<(Arc<Self>, Receiver<Job>), String> {
        ToPhone::Welcome {
            protocol: oxide_companion_proto::PROTOCOL,
            mac: config.mac_name.clone(),
            scopes: Scopes::default(),
        }
        .validate()
        .map_err(|_| "the Mac's name can't be shown on a phone".to_string())?;
        let pkcs8 = match keys.load()? {
            Some(k) => k,
            None => {
                let k = SoftwareKey::generate();
                keys.save(k.pkcs8())?;
                k.pkcs8().to_vec()
            }
        };
        let key = SoftwareKey::from_pkcs8(&pkcs8)
            .map_err(|_| "the Mac's companion key in the system's store is unreadable")?;
        let mac_fp = tls::fingerprint(&tls::spki(&key.point()));
        std::fs::create_dir_all(&config.data_dir).map_err(|e| e.to_string())?;
        let file = DeviceFile::new(&config.data_dir, &pkcs8);
        let mut events = Vec::new();
        let devices = match file.load() {
            Ok(d) => d,
            Err(e) => {
                file.set_aside();
                events.push(Event::Problem {
                    message: e.to_string(),
                });
                Vec::new()
            }
        };
        let (jobs, rx) = channel();
        let hub = Arc::new(Self {
            limits: config.limits.clone(),
            mac_name: config.mac_name,
            key: Arc::new(key),
            mac_fp,
            media_dir: config.data_dir.join("media"),
            state: Mutex::new(State {
                devices,
                pairing: None,
                next_id: 0,
                conns: HashMap::new(),
                sessions: Vec::new(),
                projects: Vec::new(),
                transcripts: HashMap::new(),
                interest: Vec::new(),
                wanted: HashSet::new(),
                thumbnails: HashMap::new(),
                media: HashMap::new(),
                tickets: HashMap::new(),
                throttle: Throttle::default(),
                acts: HashMap::new(),
                last_device: Instant::now(),
                asks: Vec::new(),
                previews: Vec::new(),
                pictures: HashMap::new(),
                watched: false,
                files: Vec::new(),
                texts: HashMap::new(),
                choices: HashMap::new(),
                queues: HashMap::new(),
            }),
            events: Mutex::new(events),
            wake,
            audit: Audit::new(&config.data_dir),
            file,
            jobs,
            stopping: AtomicBool::new(false),
            audit_failed: AtomicBool::new(false),
            rng: SystemRandom::new(),
        });
        Ok((hub, rx))
    }

    fn emit(&self, e: Event) {
        lock(&self.events).push(e);
        (self.wake)();
    }

    fn job(&self, j: Job) {
        let _ = self.jobs.send(j);
    }

    fn log(&self, r: Record) {
        self.job(Job::Audit(Box::new(r)));
    }

    pub(crate) fn take_events(&self) -> Vec<Event> {
        std::mem::take(&mut *lock(&self.events))
    }

    pub(crate) fn devices(&self) -> Vec<Device> {
        lock(&self.state).devices.clone()
    }

    // --- The background thread ---------------------------------------------

    pub(crate) fn background(self: Arc<Self>, jobs: Receiver<Job>) {
        loop {
            let next = self.tick();
            let wait = next
                .map(|t| t.saturating_duration_since(Instant::now()))
                .unwrap_or(Duration::from_secs(3600));
            match jobs.recv_timeout(wait) {
                Ok(j) => self.run(j),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if self.stopping.load(Ordering::SeqCst) {
                while let Ok(j) = jobs.try_recv() {
                    self.run(j);
                }
                break;
            }
        }
    }

    fn run(&self, job: Job) {
        match job {
            Job::Audit(r) => {
                if let Err(e) = self.audit.write(&r)
                    && !self.audit_failed.swap(true, Ordering::SeqCst)
                {
                    self.emit(Event::Problem {
                        message: format!("the companion's audit log can't be written: {e}"),
                    });
                }
            }
            Job::Save => {
                let devices = lock(&self.state).devices.clone();
                if let Err(e) = self.file.save(&devices) {
                    self.emit(Event::Problem {
                        message: format!(
                            "the paired devices can't be saved to {}: {e}",
                            self.file.path().display()
                        ),
                    });
                }
            }
            Job::Poke => {}
        }
    }

    /// Ends what's due (the pairing window, auto-off) and says when next
    /// to look.
    fn tick(&self) -> Option<Instant> {
        let now = Instant::now();
        let mut st = lock(&self.state);
        let mut next: Option<Instant> = None;
        let mut soonest = |t: Instant| next = Some(next.map_or(t, |n| n.min(t)));
        let mut closed = None;
        if let Some(w) = &st.pairing {
            match &w.proven {
                Some(p) if now >= p.deadline => {
                    if let Some(c) = st.conns.get(&p.conn) {
                        c.push(Input::Bye(ByeReason::PairingRefused));
                    }
                    closed = Some(PairingClosed::Expired);
                }
                Some(p) => soonest(p.deadline),
                None if now >= w.deadline => {
                    st.close_pairing_conns(None);
                    closed = Some(PairingClosed::Expired);
                }
                None => soonest(w.deadline),
            }
        }
        if let Some(why) = closed {
            st.pairing = None;
            self.emit(Event::PairingClosed { why });
        }
        if let Some(after) = self.limits.auto_off {
            let connected = st.conns.values().any(|c| matches!(c.role, Role::Device(_)));
            if !connected {
                let at = st.last_device + after;
                if now >= at {
                    drop(st);
                    self.emit(Event::TurnedOff {
                        why: TurnedOff::AutoOff,
                    });
                    self.halt(ByeReason::TurnedOff);
                    return None;
                }
                soonest(at);
            }
        }
        next
    }

    /// Stops accepting (the accept threads see `stopping` on their next
    /// connection) and closes every connection.
    pub(crate) fn halt(&self, reason: ByeReason) {
        self.stopping.store(true, Ordering::SeqCst);
        self.close_all(reason);
    }

    pub(crate) fn close_all(&self, reason: ByeReason) {
        let st = lock(&self.state);
        for c in st.conns.values() {
            match c.role {
                Role::Handshaking => {
                    let _ = c.socket.shutdown(Shutdown::Both);
                }
                _ => c.push(Input::Bye(reason)),
            }
        }
        drop(st);
        self.job(Job::Poke);
    }

    // --- Connections -------------------------------------------------------

    /// A new connection, unless the address is blocked, there are too
    /// many, or the companion is stopping.
    pub(crate) fn admit(
        &self,
        ip: IpAddr,
        tx: SyncSender<Input>,
        socket: TcpStream,
    ) -> Option<u64> {
        if self.stopping.load(Ordering::SeqCst) {
            return None;
        }
        let now = Instant::now();
        let mut st = lock(&self.state);
        if st.throttle.blocked(ip, now) || st.conns.len() >= self.limits.max_connections {
            return None;
        }
        let id = st.id();
        st.conns.insert(
            id,
            Conn {
                tx,
                socket,
                ip,
                role: Role::Handshaking,
                announced: None,
                subscribed: None,
                projects: Vec::new(),
                asks: Vec::new(),
                previews: Vec::new(),
                watching: false,
                files: Vec::new(),
                open: HashMap::new(),
                nonces: Vec::new(),
                messages: Bucket::new(
                    self.limits.messages_burst,
                    self.limits.messages_per_sec,
                    now,
                ),
            },
        );
        Some(id)
    }

    /// The config for a new handshake: the paired devices' pins (revoked
    /// ones too, to tell them), or any P-256 key while pairing.
    pub(crate) fn server_config(&self) -> Result<ServerConfig, rustls::Error> {
        let st = lock(&self.state);
        let pins = if st.window_open(Instant::now()) {
            None
        } else {
            Some(st.devices.iter().map(|d| d.id.0).collect())
        };
        drop(st);
        tls::server_config(self.key.clone(), pins)
    }

    pub(crate) fn handshake_failed(&self, ip: IpAddr) {
        let mut st = lock(&self.state);
        st.throttle.fail(ip, Instant::now(), &self.limits);
    }

    /// What a finished handshake's key is: a device, a revoked one, a
    /// phone pairing, or nothing we'll talk to (`None`).
    pub(crate) fn classify(&self, conn: u64, peer: &Peer) -> Option<Role> {
        let now = Instant::now();
        let id = DeviceId(peer.fingerprint);
        let mut st = lock(&self.state);
        let ip = st.conns.get(&conn)?.ip;
        let role = match st.device(id) {
            Some(d) if d.is_revoked() => Role::Revoked(id),
            Some(_) => {
                let d = st.device_mut(id).expect("found above");
                d.last_seen = Some(crate::now());
                let new_address = !d.addresses.contains(&ip);
                d.addresses.retain(|a| *a != ip);
                d.addresses.push(ip);
                if d.addresses.len() > MAX_ADDRESSES {
                    d.addresses.remove(0);
                }
                st.last_device = now;
                self.emit(Event::Connected {
                    device: id,
                    address: ip,
                    new_address,
                });
                self.job(Job::Save);
                Role::Device(id)
            }
            None if st.window_open(now) => Role::Pairing,
            None => return None,
        };
        let c = st.conns.get_mut(&conn)?;
        c.role = role;
        if let Role::Device(d) = role {
            c.announced = Some(d);
        }
        Some(role)
    }

    pub(crate) fn unregister(&self, conn: u64) {
        let mut st = lock(&self.state);
        let Some(c) = st.conns.remove(&conn) else {
            return;
        };
        if let Some(d) = c.announced
            && !st.conns.values().any(|o| o.announced == Some(d))
        {
            st.last_device = Instant::now();
            self.emit(Event::Disconnected { device: d });
        }
        if st
            .pairing
            .as_ref()
            .and_then(|w| w.proven.as_ref())
            .is_some_and(|p| p.conn == conn)
        {
            st.pairing = None;
            self.emit(Event::PairingClosed {
                why: PairingClosed::PhoneLeft,
            });
        }
        self.watching_changed(&mut st);
        if !c.open.is_empty() {
            self.interest_changed(&mut st);
        }
        drop(st);
        self.job(Job::Poke);
    }

    pub(crate) fn scopes_of(&self, device: DeviceId) -> Scopes {
        lock(&self.state)
            .device(device)
            .map(|d| d.scopes)
            .unwrap_or_default()
    }

    // --- Pairing -----------------------------------------------------------

    pub(crate) fn start_pairing(&self, addrs: &[SocketAddr]) -> Result<Invite, String> {
        let addrs: Vec<SocketAddr> = addrs
            .iter()
            .filter(|a| !a.ip().is_unspecified())
            .copied()
            .collect();
        let invite = Invite::new(self.mac_fp, addrs, crate::now()).map_err(|e| e.to_string())?;
        let mut st = lock(&self.state);
        st.close_pairing_conns(None);
        let id = st.id();
        st.pairing = Some(Window {
            id,
            secret: invite.secret,
            deadline: Instant::now() + self.limits.pairing_window,
            wrong: 0,
            proven: None,
        });
        drop(st);
        self.job(Job::Poke);
        Ok(invite)
    }

    pub(crate) fn cancel_pairing(&self) {
        let mut st = lock(&self.state);
        st.pairing = None;
        st.close_pairing_conns(None);
    }

    /// A wrong proof, or something other than `Pair` on a pairing
    /// connection: three end the window.
    pub(crate) fn pairing_failed(&self, ip: IpAddr) {
        let mut st = lock(&self.state);
        st.throttle.fail(ip, Instant::now(), &self.limits);
        let Some(w) = st.pairing.as_mut() else {
            return;
        };
        if w.proven.is_some() {
            return;
        }
        w.wrong += 1;
        if w.wrong >= self.limits.pairing_attempts {
            st.pairing = None;
            st.close_pairing_conns(None);
            self.emit(Event::PairingClosed {
                why: PairingClosed::TooManyAttempts,
            });
        }
    }

    /// The phone's `Pair`: its proof checked against the window's secret
    /// over this connection's exporter and both its keys.
    pub(crate) fn pair(
        &self,
        conn: u64,
        peer: &Peer,
        name: String,
        act_key: Vec<u8>,
        proof: [u8; 32],
    ) -> Result<(), ByeReason> {
        let now = Instant::now();
        let mut st = lock(&self.state);
        let ip = st.conns.get(&conn).ok_or(ByeReason::PairingRefused)?.ip;
        let Some(w) = st.pairing.as_mut() else {
            return Err(ByeReason::PairingRefused);
        };
        if w.proven.is_some() || now >= w.deadline {
            return Err(ByeReason::PairingRefused);
        }
        if !verify_proof(&w.secret, &peer.proof_exporter, &peer.key, &act_key, &proof) {
            drop(st);
            self.pairing_failed(ip);
            return Err(ByeReason::PairingRefused);
        }
        // Single use: forgotten once it has served.
        w.secret = [0; 16];
        w.proven = Some(Proven {
            conn,
            name: name.clone(),
            device: DeviceId(peer.fingerprint),
            act_key,
            deadline: now + self.limits.approval_wait,
        });
        let pairing = w.id;
        st.close_pairing_conns(Some(conn));
        drop(st);
        self.emit(Event::PairingRequest {
            pairing,
            name,
            code: peer.code,
        });
        self.job(Job::Poke);
        Ok(())
    }

    pub(crate) fn approve_pairing(
        &self,
        pairing: u64,
        scopes: Scopes,
        projects: ProjectScope,
    ) -> Result<DeviceId, String> {
        let mut st = lock(&self.state);
        let proven = match st.pairing.take() {
            Some(Window {
                id,
                proven: Some(p),
                ..
            }) if id == pairing => p,
            other => {
                st.pairing = other;
                return Err("no phone is waiting to pair".into());
            }
        };
        let Some(ip) = st.conns.get(&proven.conn).map(|c| c.ip) else {
            return Err("the phone disconnected".into());
        };
        let id = proven.device;
        st.devices.retain(|d| d.id != id);
        st.devices.push(Device {
            id,
            name: proven.name.clone(),
            act_key: proven.act_key,
            scopes,
            projects,
            paired: crate::now(),
            last_seen: Some(crate::now()),
            addresses: vec![ip],
            revocation: None,
        });
        st.last_device = Instant::now();
        let c = st.conns.get_mut(&proven.conn).expect("found above");
        c.role = Role::Device(id);
        c.announced = Some(id);
        c.push(Input::Paired(scopes, id));
        drop(st);
        self.job(Job::Save);
        self.log(Record::new("pairing", &id, &proven.name, "paired"));
        self.emit(Event::Paired { device: id });
        self.emit(Event::DevicesChanged);
        self.emit(Event::Connected {
            device: id,
            address: ip,
            new_address: true,
        });
        Ok(id)
    }

    pub(crate) fn refuse_pairing(&self, pairing: u64) {
        let mut st = lock(&self.state);
        if st.pairing.as_ref().is_none_or(|w| w.id != pairing) {
            return;
        }
        let w = st.pairing.take().expect("checked above");
        if let Some(p) = &w.proven {
            if let Some(c) = st.conns.get(&p.conn) {
                c.push(Input::Bye(ByeReason::PairingRefused));
            }
            self.log(Record::new("pairing", &p.device, &p.name, "refused"));
        }
        st.close_pairing_conns(None);
    }

    // --- Devices -----------------------------------------------------------

    pub(crate) fn set_scopes(&self, device: DeviceId, scopes: Scopes, projects: ProjectScope) {
        let mut st = lock(&self.state);
        let Some(d) = st.device_mut(device) else {
            return;
        };
        d.scopes = scopes;
        d.projects = projects;
        let dev = d.clone();
        let mut interest = false;
        let visible = st.visible(&dev);
        let projects_seen = st.visible_projects(&dev);
        let ids: Vec<SessionRef> = visible.iter().map(|s| s.id.clone()).collect();
        for c in st.conns.values_mut() {
            if c.role != Role::Device(device) {
                continue;
            }
            c.watching &= dev.scopes.watch;
            let before = c.open.len();
            c.open.retain(|s, _| ids.contains(s));
            interest |= c.open.len() != before;
            if c.subscribed.is_some() {
                c.subscribed = Some(ids.clone());
                if c.projects != projects_seen {
                    c.projects = projects_seen.clone();
                    c.push(Input::Send(ToPhone::Projects {
                        projects: projects_seen.clone(),
                    }));
                }
                c.push(Input::Send(ToPhone::Sessions {
                    sessions: visible.clone(),
                }));
            }
        }
        st.send_asks();
        st.send_previews();
        st.send_files();
        if interest {
            self.interest_changed(&mut st);
        }
        self.watching_changed(&mut st);
        drop(st);
        self.job(Job::Save);
        self.log(Record::new("scopes", &device, &dev.name, "changed"));
        self.emit(Event::DevicesChanged);
    }

    pub(crate) fn revoke(&self, device: DeviceId) {
        let mut st = lock(&self.state);
        let Some(d) = st.device_mut(device) else {
            return;
        };
        if d.is_revoked() {
            return;
        }
        d.revocation = Some(Revocation {
            revoked: crate::now(),
            state: RevocationState::Pending,
        });
        let name = d.name.clone();
        self.revoke_conns(&mut st, device);
        st.acts.remove(&device);
        drop(st);
        self.job(Job::Save);
        self.log(Record::new("revocation", &device, &name, "revoked"));
        self.emit(Event::DevicesChanged);
    }

    /// The device's live connections turn into revoked ones: the notice,
    /// the acknowledgment, the end.
    fn revoke_conns(&self, st: &mut State, device: DeviceId) {
        let mut interest = false;
        for c in st.conns.values_mut() {
            if c.role == Role::Device(device) {
                c.role = Role::Revoked(device);
                c.subscribed = None;
                interest |= !c.open.is_empty();
                c.open.clear();
                c.watching = false;
                c.nonces.clear();
                c.push(Input::Revoke);
            }
        }
        self.watching_changed(st);
        if interest {
            self.interest_changed(st);
        }
    }

    pub(crate) fn forget(&self, device: DeviceId) {
        let mut st = lock(&self.state);
        let Some(pos) = st.devices.iter().position(|d| d.id == device) else {
            return;
        };
        let d = st.devices.remove(pos);
        // A device still connected gets the notice on its way out.
        self.revoke_conns(&mut st, device);
        st.acts.remove(&device);
        drop(st);
        self.job(Job::Save);
        self.log(Record::new("revocation", &device, &d.name, "forgotten"));
        self.emit(Event::DevicesChanged);
    }

    pub(crate) fn revocation_sent(&self, device: DeviceId) {
        self.revocation_moved(device, |r| match r.state {
            RevocationState::Pending | RevocationState::Sent { .. } => {
                r.state = RevocationState::Sent { at: crate::now() };
                Some("notice sent")
            }
            // Already acknowledged: a later notice changes nothing.
            RevocationState::Received { .. } => None,
        });
    }

    pub(crate) fn revocation_received(&self, device: DeviceId) {
        self.revocation_moved(device, |r| {
            r.state = RevocationState::Received { at: crate::now() };
            Some("notice received")
        });
    }

    fn revocation_moved(
        &self,
        device: DeviceId,
        f: impl FnOnce(&mut Revocation) -> Option<&'static str>,
    ) {
        let mut st = lock(&self.state);
        let Some(d) = st.device_mut(device) else {
            return;
        };
        let Some(r) = d.revocation.as_mut() else {
            return;
        };
        let Some(what) = f(r) else {
            return;
        };
        let name = d.name.clone();
        drop(st);
        self.job(Job::Save);
        self.log(Record::new("revocation", &device, &name, what));
        self.emit(Event::DevicesChanged);
    }

    // --- The projection ----------------------------------------------------

    /// Asks the workbench for a session's whole transcript, once until
    /// it's given, if a phone has it open.
    fn want(&self, st: &mut State, session: SessionRef) {
        if st.interest.contains(&session) && st.wanted.insert(session.clone()) {
            self.emit(Event::TranscriptWanted { session });
        }
    }

    /// Says when the first phone starts showing a preview and the last
    /// stops.
    fn watching_changed(&self, st: &mut State) {
        let on = st.conns.values().any(|c| c.watching);
        if on != st.watched {
            st.watched = on;
            self.emit(Event::WatchingPreviews { on });
        }
    }

    fn interest_changed(&self, st: &mut State) {
        let set: HashSet<&SessionRef> = st.conns.values().flat_map(|c| c.open.keys()).collect();
        let mut list: Vec<SessionRef> = set.into_iter().cloned().collect();
        list.sort_by(|a, b| (&a.project, &a.session).cmp(&(&b.project, &b.session)));
        if list != st.interest {
            st.transcripts.retain(|s, _| list.contains(s));
            st.wanted.retain(|s| list.contains(s));
            st.media.retain(|(s, _), _| list.contains(s));
            st.interest = list.clone();
            self.emit(Event::Interest { sessions: list });
        }
    }

    /// The open projects, and the agents that can start a session in
    /// each: sent whole to each subscribed device whose view of them
    /// changed.
    pub(crate) fn set_projects(&self, mut projects: Vec<ProjectSummary>) {
        projects.retain(|p| p.validate().is_ok());
        let mut st = lock(&self.state);
        if st.projects == projects {
            return;
        }
        st.projects = projects;
        let devices: HashMap<DeviceId, Device> =
            st.devices.iter().map(|d| (d.id, d.clone())).collect();
        let mut sends = Vec::new();
        for (id, c) in &st.conns {
            let (Role::Device(d), Some(_)) = (c.role, &c.subscribed) else {
                continue;
            };
            let Some(dev) = devices.get(&d) else {
                continue;
            };
            let seen = st.visible_projects(dev);
            if seen != c.projects {
                sends.push((*id, seen));
            }
        }
        for (id, seen) in sends {
            if let Some(c) = st.conns.get_mut(&id) {
                c.push(Input::Send(ToPhone::Projects {
                    projects: seen.clone(),
                }));
                c.projects = seen;
            }
        }
    }

    /// What the projects' Preview windows show, and their pictures.
    pub(crate) fn set_previews(
        &self,
        mut previews: Vec<Preview>,
        pictures: HashMap<u64, Arc<[u8]>>,
    ) {
        previews.retain(|p| p.validate().is_ok());
        let mut st = lock(&self.state);
        st.pictures = pictures;
        if st.previews != previews {
            st.previews = previews;
            st.send_previews();
        }
    }

    /// The files agents opened, and their text.
    pub(crate) fn set_files(&self, mut files: Vec<OpenedFile>, texts: HashMap<u64, FileText>) {
        files.retain(|f| f.validate().is_ok());
        let mut st = lock(&self.state);
        st.texts = texts;
        if st.files != files {
            st.files = files;
            st.send_files();
        }
    }

    /// What OxIDE is asking; one that isn't valid (too long) isn't sent.
    pub(crate) fn set_asks(&self, mut asks: Vec<Ask>) {
        asks.retain(|a| a.validate().is_ok());
        let mut st = lock(&self.state);
        if st.asks != asks {
            st.asks = asks;
            st.send_asks();
        }
    }

    pub(crate) fn set_sessions(&self, mut sessions: Vec<SessionSummary>) {
        sessions.retain(|s| s.validate().is_ok());
        let mut st = lock(&self.state);
        let old = std::mem::replace(&mut st.sessions, sessions);
        // Every remembered session is here, not only the open ones.
        let old: HashMap<&SessionRef, &SessionSummary> = old.iter().map(|s| (&s.id, s)).collect();
        let devices: HashMap<DeviceId, Device> =
            st.devices.iter().map(|d| (d.id, d.clone())).collect();
        let mut updates = Vec::new();
        for (id, c) in &st.conns {
            let (Role::Device(d), Some(was)) = (c.role, &c.subscribed) else {
                continue;
            };
            let Some(dev) = devices.get(&d) else {
                continue;
            };
            let visible = st.visible(dev);
            let ids: Vec<SessionRef> = visible.iter().map(|s| s.id.clone()).collect();
            if &ids != was {
                c.push(Input::Send(ToPhone::Sessions { sessions: visible }));
            } else {
                for s in visible {
                    if old.get(&s.id) != Some(&&s) {
                        c.push(Input::Send(ToPhone::SessionChanged { summary: s }));
                    }
                }
            }
            updates.push((*id, ids));
        }
        let live: HashSet<SessionRef> = st.sessions.iter().map(|s| s.id.clone()).collect();
        st.choices.retain(|s, _| live.contains(s));
        st.queues.retain(|s, _| live.contains(s));
        let mut interest = false;
        for (id, ids) in updates {
            if let Some(c) = st.conns.get_mut(&id) {
                c.subscribed = Some(ids);
            }
        }
        for c in st.conns.values_mut() {
            let before = c.open.len();
            c.open.retain(|s, _| live.contains(s));
            interest |= c.open.len() != before;
        }
        if interest {
            self.interest_changed(&mut st);
        }
    }

    pub(crate) fn set_transcript(&self, session: SessionRef, entries: Vec<Entry>) {
        let mut st = lock(&self.state);
        if !st.interest.contains(&session) {
            return;
        }
        let entries = Arc::new(entries);
        st.wanted.remove(&session);
        st.transcripts.insert(session.clone(), entries.clone());
        for c in st.conns.values_mut() {
            if let Some(sent) = c.open.get_mut(&session) {
                *sent = true;
                c.push(Input::Pages(session.clone(), entries.clone()));
            }
        }
    }

    /// A message's picture, to the connections that asked and still have
    /// its session open.
    pub(crate) fn set_thumbnail(&self, session: SessionRef, media: u64, mut data: Vec<u8>) {
        if data.len() > MAX_THUMBNAIL {
            data.clear();
        }
        let mut st = lock(&self.state);
        let waiting = st.thumbnails.remove(&(session.clone(), media));
        for id in waiting.unwrap_or_default() {
            if let Some(c) = st.conns.get(&id)
                && c.open.contains_key(&session)
            {
                c.push(Input::Send(ToPhone::Thumbnail {
                    session: session.clone(),
                    media,
                    data: data.clone(),
                }));
            }
        }
    }

    /// The file of a video in a session's message ([`Event::MediaWanted`]),
    /// or `None`: the waiting ranges are read and sent, and later ones
    /// read from it while the session stays open on a phone.
    pub(crate) fn set_media_file(&self, session: SessionRef, media: u64, file: Option<PathBuf>) {
        let file = file.map(Arc::new);
        let mut st = lock(&self.state);
        if !st.interest.contains(&session) {
            return;
        }
        let key = (session.clone(), media);
        let waiting = match st.media.insert(key, MediaFile::Known(file.clone())) {
            Some(MediaFile::Asked(waiting)) => waiting,
            _ => Vec::new(),
        };
        for (id, offset, len) in waiting {
            let Some(c) = st.conns.get(&id).filter(|c| c.open.contains_key(&session)) else {
                continue;
            };
            c.push(match &file {
                Some(file) => Input::Range(MediaRange {
                    session: session.clone(),
                    media,
                    offset,
                    len,
                    file: file.clone(),
                }),
                None => Input::Send(no_media(session.clone(), media, offset)),
            });
        }
    }

    /// The models and modes a session offers a phone, to those with it
    /// open; one opening it later is told then. Not sent if it isn't valid.
    pub(crate) fn set_choices(
        &self,
        session: SessionRef,
        model: Option<Choices>,
        mode: Option<Choices>,
    ) {
        let m = ToPhone::Choices {
            session: session.clone(),
            model,
            mode,
        };
        let mut st = lock(&self.state);
        if m.validate().is_err()
            || !st.sessions.iter().any(|s| s.id == session)
            || st.choices.get(&session) == Some(&m)
        {
            return;
        }
        for c in st.conns.values() {
            if c.open.contains_key(&session) {
                c.push(Input::Send(m.clone()));
            }
        }
        st.choices.insert(session, m);
    }

    /// The prompts waiting in a session, to the phones with it open; one
    /// opening it later is told then, if there are any. Not sent if it
    /// isn't valid.
    pub(crate) fn set_queue(&self, session: SessionRef, prompts: Vec<QueuedPrompt>, more: u32) {
        let none = prompts.is_empty();
        let m = ToPhone::Queue {
            session: session.clone(),
            prompts,
            more,
        };
        let mut st = lock(&self.state);
        let known = st.queues.get(&session);
        if m.validate().is_err()
            || !st.sessions.iter().any(|s| s.id == session)
            || known == Some(&m)
            || (none && known.is_none())
        {
            return;
        }
        for c in st.conns.values() {
            if c.open.contains_key(&session) {
                c.push(Input::Send(m.clone()));
            }
        }
        if none {
            st.queues.remove(&session);
        } else {
            st.queues.insert(session, m);
        }
    }

    pub(crate) fn put_entry(&self, session: SessionRef, entry: Entry) {
        let mut st = lock(&self.state);
        let Some(t) = st.transcripts.get_mut(&session) else {
            // Let go while the phone closed and opened it again: the
            // workbench gives it whole, else this and every entry after it
            // would be lost.
            self.want(&mut st, session);
            return;
        };
        let list = Arc::make_mut(t);
        match list.iter_mut().find(|e| e.id == entry.id) {
            Some(e) => *e = entry.clone(),
            None => list.push(entry.clone()),
        }
        for c in st.conns.values() {
            if c.open.get(&session) == Some(&true) {
                c.push(Input::Send(ToPhone::Entry {
                    session: session.clone(),
                    entry: entry.clone(),
                }));
            }
        }
    }

    // --- Messages and acts -------------------------------------------------

    /// A paired device's message: the answers to send, or why to close.
    pub(crate) fn on_message(
        &self,
        conn: u64,
        device: DeviceId,
        msg: ToMac,
        uploads: &mut Uploads,
    ) -> Result<Vec<Out>, ByeReason> {
        let now = Instant::now();
        let mut st = lock(&self.state);
        let c = st.conns.get_mut(&conn).ok_or(ByeReason::ProtocolError)?;
        // An open upload's chunks are bounded by its size (and the
        // connection's MAX_HELD), not by the message rate: a video is
        // hundreds of them.
        let expected =
            matches!(&msg, ToMac::Chunk { upload, data } if uploads.expects(*upload, data.len()));
        if !expected && !c.messages.take(now) {
            return Err(ByeReason::ProtocolError);
        }
        if c.role != Role::Device(device) {
            // Revoked meanwhile: the notice is on its way.
            return Ok(Vec::new());
        }
        let Some(dev) = st.device(device).cloned() else {
            return Ok(Vec::new());
        };
        match msg {
            // Written outside the lock. Only a device that may prompt
            // keeps them; its prompt would be refused anyway.
            ToMac::Upload {
                upload,
                name,
                media_type,
                size,
            } => {
                drop(st);
                if dev.scopes.prompt {
                    uploads.start(upload, &name, &media_type, size);
                }
                Ok(Vec::new())
            }
            ToMac::Chunk { upload, data } => {
                drop(st);
                if dev.scopes.prompt {
                    uploads.chunk(upload, &data);
                }
                Ok(Vec::new())
            }
            ToMac::Hello { .. } | ToMac::Pair { .. } | ToMac::RevocationReceived {} => {
                Err(ByeReason::ProtocolError)
            }
            ToMac::ListSessions {} => {
                let sessions = st.visible(&dev);
                let projects = st.visible_projects(&dev);
                let asks = st.visible_asks(&dev);
                let previews = st.visible_previews(&dev);
                let files = st.visible_files(&dev);
                let c = st.conns.get_mut(&conn).expect("found above");
                c.subscribed = Some(sessions.iter().map(|s| s.id.clone()).collect());
                c.projects = projects.clone();
                let mut out = vec![
                    Out::Msg(ToPhone::Projects { projects }),
                    Out::Msg(ToPhone::Sessions { sessions }),
                ];
                if !asks.is_empty() || !c.asks.is_empty() {
                    c.asks = asks.clone();
                    out.push(Out::Msg(ToPhone::Asks { asks }));
                }
                if !previews.is_empty() || !c.previews.is_empty() {
                    c.previews = previews.clone();
                    out.push(Out::Msg(ToPhone::Previews { previews }));
                }
                if !files.is_empty() || !c.files.is_empty() {
                    c.files = files.clone();
                    out.push(Out::Msg(ToPhone::Files { files }));
                }
                Ok(out)
            }
            ToMac::WatchPreviews { on } => {
                let c = st.conns.get_mut(&conn).expect("found above");
                c.watching = on && dev.scopes.watch;
                self.watching_changed(&mut st);
                Ok(Vec::new())
            }
            ToMac::GetFile { file } => {
                let held = st
                    .visible_files(&dev)
                    .iter()
                    .any(|f| f.id == file)
                    .then(|| st.texts.get(&file).cloned())
                    .flatten()
                    .unwrap_or_default();
                Ok(vec![Out::Msg(ToPhone::File {
                    file,
                    first_line: held.first_line.max(1),
                    text: held.text.map(|t| t.to_string()),
                    truncated: held.truncated,
                })])
            }
            ToMac::GetPicture { picture } => {
                let data = st
                    .visible_previews(&dev)
                    .iter()
                    .any(|p| p.picture.is_some_and(|p| p.id == picture))
                    .then(|| st.pictures.get(&picture).cloned())
                    .flatten()
                    .unwrap_or_default();
                // Cut up outside the lock.
                drop(st);
                let chunk = |data: &[u8], last| {
                    Out::Msg(ToPhone::PictureChunk {
                        picture,
                        data: data.to_vec(),
                        last,
                    })
                };
                let mut out: Vec<Out> = data.chunks(MAX_CHUNK).map(|c| chunk(c, false)).collect();
                match out.last_mut() {
                    Some(Out::Msg(ToPhone::PictureChunk { last, .. })) => *last = true,
                    _ => out.push(chunk(&[], true)),
                }
                Ok(out)
            }
            ToMac::GetThumbnail { session, media } => {
                // Only what a transcript it was given lists.
                let c = st.conns.get(&conn).expect("found above");
                let listed = c.open.get(&session) == Some(&true)
                    && st.transcripts.get(&session).is_some_and(|t| {
                        t.iter().any(|e| {
                            matches!(&e.body, EntryBody::User { media: m, .. }
                                | EntryBody::Agent { media: m, .. }
                                if m.iter().any(|m| m.id == media))
                        })
                    });
                if !listed {
                    return Ok(vec![Out::Msg(ToPhone::Thumbnail {
                        session,
                        media,
                        data: Vec::new(),
                    })]);
                }
                let waiting = st.thumbnails.entry((session.clone(), media)).or_default();
                let first = waiting.is_empty();
                if !waiting.contains(&conn) {
                    waiting.push(conn);
                }
                if first {
                    self.emit(Event::ThumbnailWanted { session, media });
                }
                Ok(Vec::new())
            }
            ToMac::GetMedia {
                session,
                media,
                offset,
                len,
            } => {
                // Only a video a transcript it was given lists.
                let c = st.conns.get(&conn).expect("found above");
                let listed = c.open.get(&session) == Some(&true)
                    && st.transcripts.get(&session).is_some_and(|t| {
                        t.iter().any(|e| {
                            matches!(&e.body, EntryBody::User { media: m, .. }
                                | EntryBody::Agent { media: m, .. }
                                if m.iter().any(|m| m.id == media && m.video))
                        })
                    });
                if !listed {
                    return Ok(vec![Out::Msg(no_media(session, media, offset))]);
                }
                let key = (session.clone(), media);
                match st.media.get_mut(&key) {
                    Some(MediaFile::Known(Some(file))) => Ok(vec![Out::Range(MediaRange {
                        session,
                        media,
                        offset,
                        len,
                        file: file.clone(),
                    })]),
                    Some(MediaFile::Known(None)) => {
                        Ok(vec![Out::Msg(no_media(session, media, offset))])
                    }
                    Some(MediaFile::Asked(waiting)) => {
                        waiting.push((conn, offset, len));
                        Ok(Vec::new())
                    }
                    None => {
                        st.media
                            .insert(key, MediaFile::Asked(vec![(conn, offset, len)]));
                        self.emit(Event::MediaWanted { session, media });
                        Ok(Vec::new())
                    }
                }
            }
            ToMac::Open { session } => {
                if !dev.scopes.watch || !st.sees(&dev, &session) {
                    return Ok(vec![Out::Msg(ToPhone::Transcript {
                        session,
                        entries: Vec::new(),
                        last: true,
                    })]);
                }
                let held = st.transcripts.get(&session).cloned();
                let choices = st.choices.get(&session).cloned().map(Out::Msg);
                let queue = st.queues.get(&session).cloned().map(Out::Msg);
                let c = st.conns.get_mut(&conn).expect("found above");
                if !c.open.contains_key(&session) && c.open.len() >= self.limits.max_open {
                    return Err(ByeReason::ProtocolError);
                }
                c.open.insert(session.clone(), held.is_some());
                self.interest_changed(&mut st);
                if held.is_none() {
                    self.want(&mut st, session.clone());
                }
                let pages = held.map(|entries| Out::Pages(session, entries));
                Ok(choices.into_iter().chain(queue).chain(pages).collect())
            }
            ToMac::Close { session } => {
                let c = st.conns.get_mut(&conn).expect("found above");
                if c.open.remove(&session).is_some() {
                    self.interest_changed(&mut st);
                }
                Ok(Vec::new())
            }
            ToMac::NonceRequest {} => {
                let mut nonce = [0u8; 16];
                self.rng
                    .fill(&mut nonce)
                    .map_err(|_| ByeReason::ProtocolError)?;
                let c = st.conns.get_mut(&conn).expect("found above");
                c.nonces.push((nonce, now));
                if c.nonces.len() > self.limits.max_nonces {
                    c.nonces.remove(0);
                }
                Ok(vec![Out::Msg(ToPhone::Nonce {
                    nonce,
                    valid_ms: self.limits.nonce_valid.as_millis().min(u32::MAX as u128) as u32,
                })])
            }
            ToMac::Act { act } => Ok(self.act(&mut st, conn, &dev, act, now, uploads)),
            ToMac::Ping { n } => Ok(vec![Out::Msg(ToPhone::Pong { n })]),
            // A newer app's: it counted against the rate above.
            ToMac::Unknown => Ok(Vec::new()),
        }
    }

    /// Every check the companion can make, in order: rate, nonce,
    /// signature, scope, session and project. What passes goes to the
    /// workbench, which checks the scopes again and the session's mode.
    fn act(
        &self,
        st: &mut State,
        conn: u64,
        dev: &Device,
        signed: SignedAct,
        now: Instant,
        uploads: &mut Uploads,
    ) -> Vec<Out> {
        let id = signed.act.id;
        let ask = match &signed.act.kind {
            act::ActKind::AnswerAsk { project, ask, .. } => st
                .visible_asks(dev)
                .into_iter()
                .find(|a| a.id == *ask && a.project == *project),
            _ => None,
        };
        let refuse = |reason: Refusal| {
            self.log(
                Record::act(&dev.id, &dev.name, &signed.act, "")
                    .about(ask.as_ref())
                    .refused(&reason),
            );
            vec![Out::Msg(ToPhone::ActRefused { id, reason })]
        };
        let bucket = st
            .acts
            .entry(dev.id)
            .or_insert_with(|| Bucket::new(self.limits.acts_burst, self.limits.acts_per_sec, now));
        if !bucket.take(now) {
            return refuse(Refusal::RateLimited {});
        }
        // A newer app's. Its signature covers what isn't known here, so it
        // can't be checked.
        if signed.act.kind == act::ActKind::Unknown {
            return refuse(Refusal::Unsupported {});
        }
        // The nonce is used up whatever follows.
        let c = st.conns.get_mut(&conn).expect("checked by the caller");
        let fresh = match c.nonces.iter().position(|(n, _)| *n == signed.act.nonce) {
            Some(i) => {
                let (_, at) = c.nonces.remove(i);
                now.saturating_duration_since(at) < self.limits.nonce_valid
            }
            None => false,
        };
        if !fresh {
            return refuse(Refusal::StaleNonce {});
        }
        if act::verify(&dev.act_key, &self.mac_fp, &dev.id.0, &signed).is_err() {
            return refuse(Refusal::BadSignature {});
        }
        let needed = signed.act.kind.scope();
        if !has(&dev.scopes, needed) {
            return refuse(Refusal::Scope { needed });
        }
        match (&signed.act.session, &signed.act.kind) {
            (None, act::ActKind::NewSession { project, .. }) => {
                if !dev.projects.allows(project) || !st.projects.iter().any(|p| &p.id == project) {
                    return refuse(Refusal::UnknownSession {});
                }
            }
            (None, act::ActKind::AnswerAsk { allow, .. }) => {
                let Some(a) = &ask else {
                    return refuse(Refusal::UnknownRequest {});
                };
                let button = if *allow { &a.allow } else { &a.refuse };
                if button.is_none() {
                    return refuse(Refusal::NotAllowed {});
                }
            }
            (None, act::ActKind::ChangePreview { project, file, .. }) => {
                if !st
                    .visible_previews(dev)
                    .iter()
                    .any(|p| p.project == *project && p.file == *file)
                {
                    return refuse(Refusal::UnknownRequest {});
                }
            }
            (Some(s), kind) => {
                if !st.sees(dev, s) {
                    return refuse(Refusal::UnknownSession {});
                }
                if let act::ActKind::Answer { request, option } = kind
                    && !dev.scopes.always
                    && always_option(st.transcripts.get(s), request, option)
                {
                    return refuse(Refusal::Scope {
                        needed: Scope::Always,
                    });
                }
            }
            (None, _) => return refuse(Refusal::UnknownSession {}),
        }
        // Last, so nothing is kept for an act refused: the uploads move
        // to where the session keeps them (a rename each).
        let media = match &signed.act.kind {
            act::ActKind::Prompt { media, .. } if !media.is_empty() => match uploads.claim(media) {
                Ok(m) => m,
                Err(message) => return refuse(Refusal::Failed { message }),
            },
            _ => Vec::new(),
        };
        let ticket = st.id();
        st.tickets.insert(
            ticket,
            Ticket {
                conn,
                device: dev.id,
                name: dev.name.clone(),
                act: signed.act.clone(),
                ask: ask.clone(),
            },
        );
        self.log(Record::act(&dev.id, &dev.name, &signed.act, "allowed").about(ask.as_ref()));
        self.emit(Event::Act {
            ticket,
            device: dev.id,
            scopes: dev.scopes,
            act: signed.act,
            media,
        });
        Vec::new()
    }

    /// How an act ended; `Ok(Some(session))` for a new session, with
    /// the session it started.
    pub(crate) fn act_done(&self, ticket: u64, result: Result<Option<SessionRef>, Refusal>) {
        let mut st = lock(&self.state);
        let Some(t) = st.tickets.remove(&ticket) else {
            return;
        };
        let id = t.act.id;
        let (msg, record) = match result {
            Ok(session) => {
                let mut record =
                    Record::act(&t.device, &t.name, &t.act, "done").about(t.ask.as_ref());
                if session.is_some() {
                    record.session = session.clone();
                }
                (ToPhone::ActDone { id, session }, record)
            }
            Err(reason) => (
                ToPhone::ActRefused {
                    id,
                    reason: reason.clone(),
                },
                Record::act(&t.device, &t.name, &t.act, "")
                    .about(t.ask.as_ref())
                    .refused(&reason),
            ),
        };
        if let Some(c) = st.conns.get(&t.conn)
            && c.role == Role::Device(t.device)
        {
            c.push(Input::Send(msg));
        }
        drop(st);
        self.log(record);
    }
}

/// Whether the transcript shows `option` of `request` as an Allow Always.
/// A request the companion hasn't seen is left to the workbench.
/// The answer to a range of a video that can't be had.
pub(crate) fn no_media(session: SessionRef, media: u64, offset: u64) -> ToPhone {
    ToPhone::MediaRange {
        session,
        media,
        offset,
        size: 0,
        data: Vec::new(),
    }
}

fn always_option(transcript: Option<&Arc<Vec<Entry>>>, request: &str, option: &str) -> bool {
    transcript.is_some_and(|t| {
        t.iter().any(|e| match &e.body {
            EntryBody::Permission {
                request: r,
                options,
                ..
            } if r == request => options
                .iter()
                .any(|o| o.id == option && o.kind == ChoiceKind::AllowAlways),
            _ => false,
        })
    })
}
