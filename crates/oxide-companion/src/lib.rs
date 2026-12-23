//! The mobile companion's Mac side (ADR 0026): the listener and its
//! connections, TLS 1.3 with pinned P-256 keys, pairing with a compared
//! code, the paired devices, limits, revocation and the audit log.
//!
//! It knows sessions only as the projection the workbench gives it
//! ([`Companion::set_sessions`], [`Companion::set_transcript`],
//! [`Companion::put_entry`]) and hands the phone's acts back as
//! [`Event::Act`]s, verified (signature, nonce, scopes, projects, rate)
//! but not applied: the workbench applies them through the chat tab's own
//! paths and answers with [`Companion::act_done`]. It never touches the
//! agents, and names none (D-070).
//!
//! Threads: an accept thread per address, two per connection (one reads
//! the socket, one runs the connection), and one background thread for
//! timers, the devices' file and the audit log. The UI thread never waits
//! on any of them: [`Companion::start`] does I/O (the Keychain, the
//! devices' file, binding), so call it on a worker; everything else only
//! takes a lock briefly and queues.

#![forbid(unsafe_code)]

mod audit;
mod conn;
mod hub;
mod limits;
mod media;
pub mod store;

use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

pub use oxide_companion_proto as proto;
use oxide_companion_proto::act::Act;
use oxide_companion_proto::msg::{
    Entry, ProjectSummary, Refusal, Scopes, SessionRef, SessionSummary,
};

pub use audit::{AUDIT_FILE, AUDIT_ROTATED, MAX_LOG};
pub use hub::FileText;
pub use limits::Limits;
pub use media::{MAX_HELD, Media};
pub use store::{
    DEVICES_FILE, Device, DeviceId, KeychainKey, LoadError, MacKeyStore, MemoryKey, ProjectScope,
    Revocation, RevocationState,
};

/// Seconds since the Unix epoch.
pub(crate) fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[derive(Clone, Debug)]
pub struct Config {
    /// The name phones show for this Mac.
    pub mac_name: String,
    /// Where to listen: the interfaces chosen in Settings, each a concrete
    /// address (an invite can't name `0.0.0.0`). Port 0 picks one.
    pub listen: Vec<SocketAddr>,
    /// OxIDE's data folder: the devices' file and the audit log.
    pub data_dir: PathBuf,
    pub limits: Limits,
}

/// What the workbench hears, through [`Companion::take_events`] after a
/// wake.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A phone proved it scanned the QR code: show "Pair *name*?" with the
    /// code (`format_code`) and Approve.
    PairingRequest {
        pairing: u64,
        name: String,
        code: u32,
    },
    /// The pairing window closed without a device paired.
    PairingClosed {
        why: PairingClosed,
    },
    Paired {
        device: DeviceId,
    },
    /// A device was added, changed, revoked or forgotten, or its notice's
    /// state moved.
    DevicesChanged,
    /// A paired device connected; `new_address` if from an address it
    /// hasn't used before (the Mac notifies).
    Connected {
        device: DeviceId,
        address: std::net::IpAddr,
        new_address: bool,
    },
    Disconnected {
        device: DeviceId,
    },
    /// The sessions some phone has open: give their transcripts
    /// ([`Companion::set_transcript`]) and keep them current.
    Interest {
        sessions: Vec<SessionRef>,
    },
    /// A session some phone has open whose whole transcript the companion
    /// doesn't hold (a phone closed and opened it again, so it was let
    /// go): give it again with [`Companion::set_transcript`], since
    /// entries given meanwhile ([`Companion::put_entry`]) were dropped.
    /// Sent once until it's given; keep each, as more than one may come
    /// between two looks.
    TranscriptWanted {
        session: SessionRef,
    },
    /// Some phone started showing a preview, or the last one stopped: make
    /// their pictures ([`Companion::set_previews`]) only meanwhile.
    WatchingPreviews {
        on: bool,
    },
    /// A phone asked for a picture or video of a message in a transcript it
    /// has open: answer with [`Companion::set_thumbnail`], always (each is
    /// asked for once until then).
    ThumbnailWanted {
        session: SessionRef,
        media: u64,
    },
    /// A phone asked to play a video of a message in a transcript it has
    /// open: name its file with [`Companion::set_media_file`], always (it's
    /// asked for once while the session stays open on a phone). The
    /// companion reads what the phone asks of it, off the caller's thread.
    MediaWanted {
        session: SessionRef,
        media: u64,
    },
    /// An act that passed the companion's checks. Apply it (checking the
    /// scopes again, and refusing a session in a mode that skips
    /// permissions) and answer with [`Companion::act_done`] (or, for a
    /// new session, [`Companion::session_started`]).
    Act {
        ticket: u64,
        device: DeviceId,
        scopes: Scopes,
        act: Act,
        /// A prompt's pictures and videos, kept in the data folder's
        /// `media/` (in the order the act names them).
        media: Vec<Media>,
    },
    /// Listening stopped by itself.
    TurnedOff {
        why: TurnedOff,
    },
    /// Something the user should know (the devices' file was refused, the
    /// audit log couldn't be written).
    Problem {
        message: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PairingClosed {
    Expired,
    TooManyAttempts,
    /// The proven phone disconnected before Approve.
    PhoneLeft,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnedOff {
    /// No device connected for [`Limits::auto_off`].
    AutoOff,
}

/// The companion while it's on. Dropping it stops listening and closes
/// every connection (`Bye { turned_off }`).
pub struct Companion {
    hub: Arc<hub::Hub>,
    addrs: Vec<SocketAddr>,
    threads: Vec<JoinHandle<()>>,
}

impl Companion {
    /// Loads (or makes, the first time) the Mac's channel key, reads the
    /// devices, and listens. `wake` is called whenever there are events.
    pub fn start(
        config: Config,
        keys: &dyn MacKeyStore,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, String> {
        if config.listen.is_empty() {
            return Err("no address to listen on".into());
        }
        let listeners = config
            .listen
            .iter()
            .map(|a| TcpListener::bind(a).map_err(|e| format!("can't listen on {a}: {e}")))
            .collect::<Result<Vec<_>, _>>()?;
        let addrs = listeners
            .iter()
            .map(|l| l.local_addr().map_err(|e| e.to_string()))
            .collect::<Result<Vec<_>, _>>()?;
        let (hub, jobs) = hub::Hub::new(config, keys, Box::new(wake))?;
        let mut threads = Vec::new();
        for l in listeners {
            let hub = hub.clone();
            threads.push(
                std::thread::Builder::new()
                    .name("companion-accept".into())
                    .spawn(move || conn::accept(hub, l))
                    .map_err(|e| e.to_string())?,
            );
        }
        let bg = hub.clone();
        threads.push(
            std::thread::Builder::new()
                .name("companion-background".into())
                .spawn(move || bg.background(jobs))
                .map_err(|e| e.to_string())?,
        );
        Ok(Self {
            hub,
            addrs,
            threads,
        })
    }

    /// Where it listens, with the ports chosen.
    pub fn local_addrs(&self) -> &[SocketAddr] {
        &self.addrs
    }

    /// The Mac's channel key's fingerprint, which invites carry.
    pub fn fingerprint(&self) -> [u8; 32] {
        self.hub.mac_fp
    }

    pub fn audit_path(&self) -> PathBuf {
        self.hub.audit.path().to_path_buf()
    }

    pub fn take_events(&self) -> Vec<Event> {
        self.hub.take_events()
    }

    pub fn devices(&self) -> Vec<Device> {
        self.hub.devices()
    }

    /// Opens the pairing window: the invite (the QR code's text,
    /// `Invite::to_text`) for every address listened on. A window already
    /// open is replaced, its secret forgotten.
    pub fn start_pairing(&self) -> Result<proto::Invite, String> {
        self.hub.start_pairing(&self.addrs)
    }

    /// The dialog closed: the window and any pairing connection end.
    pub fn cancel_pairing(&self) {
        self.hub.cancel_pairing();
    }

    /// Approve on the Mac, with the scopes chosen there.
    pub fn approve_pairing(
        &self,
        pairing: u64,
        scopes: Scopes,
        projects: ProjectScope,
    ) -> Result<DeviceId, String> {
        self.hub.approve_pairing(pairing, scopes, projects)
    }

    pub fn refuse_pairing(&self, pairing: u64) {
        self.hub.refuse_pairing(pairing);
    }

    /// Changes what a device may do, from its next message on.
    pub fn set_scopes(&self, device: DeviceId, scopes: Scopes, projects: ProjectScope) {
        self.hub.set_scopes(device, scopes, projects);
    }

    /// Revokes a device: its connections get the notice and close at once,
    /// and its key is kept so a phone that connects later is told too.
    pub fn revoke(&self, device: DeviceId) {
        self.hub.revoke(device);
    }

    /// Forgets a device, revoked or not. A phone that hasn't had the
    /// notice can then only be cleared by the app's 30-day expiry (the
    /// workbench warns).
    pub fn forget(&self, device: DeviceId) {
        self.hub.forget(device);
    }

    /// The sessions, all of them: each device sees those of its projects.
    pub fn set_sessions(&self, sessions: Vec<SessionSummary>) {
        self.hub.set_sessions(sessions);
    }

    /// A session's whole transcript (after [`Event::Interest`] names it, or
    /// to start over).
    pub fn set_transcript(&self, session: SessionRef, entries: Vec<Entry>) {
        self.hub.set_transcript(session, entries);
    }

    /// An entry added to a session's transcript, or changed (same id).
    pub fn put_entry(&self, session: SessionRef, entry: Entry) {
        self.hub.put_entry(session, entry);
    }

    /// The picture of a message's media ([`Event::ThumbnailWanted`]): a PNG
    /// or JPEG of at most [`MAX_THUMBNAIL`](proto::msg::MAX_THUMBNAIL)
    /// bytes, or empty when there's none.
    pub fn set_thumbnail(&self, session: SessionRef, media: u64, data: Vec<u8>) {
        self.hub.set_thumbnail(session, media, data);
    }

    /// The file of a video a phone wants to play ([`Event::MediaWanted`]),
    /// or `None` when there's none: a file of that session's messages,
    /// never another (the phone gets its bytes).
    pub fn set_media_file(
        &self,
        session: SessionRef,
        media: u64,
        file: Option<std::path::PathBuf>,
    ) {
        self.hub.set_media_file(session, media, file);
    }

    /// The models and the modes a phone may switch a session to; each
    /// `None` if none. Phones with it open are told when they change.
    pub fn set_choices(
        &self,
        session: SessionRef,
        model: Option<proto::msg::Choices>,
        mode: Option<proto::msg::Choices>,
    ) {
        self.hub.set_choices(session, model, mode);
    }

    /// The prompts waiting in a session for its agent to be done, the next
    /// first, and how many more there are than those listed. Phones with it
    /// open are told when they change.
    pub fn set_queue(
        &self,
        session: SessionRef,
        prompts: Vec<proto::msg::QueuedPrompt>,
        more: u32,
    ) {
        self.hub.set_queue(session, prompts, more);
    }

    /// The open projects (the workbench's windows), each with the agents
    /// that can start a session there: each device sees those of its
    /// projects, for a new session ([`ActKind::NewSession`]).
    ///
    /// [`ActKind::NewSession`]: proto::act::ActKind::NewSession
    pub fn set_projects(&self, projects: Vec<ProjectSummary>) {
        self.hub.set_projects(projects);
    }

    /// What OxIDE is asking before it does something for an agent or an
    /// MCP client, oldest first: each device sees those of its projects,
    /// and answers with [`ActKind::AnswerAsk`].
    ///
    /// [`ActKind::AnswerAsk`]: proto::act::ActKind::AnswerAsk
    pub fn set_asks(&self, asks: Vec<proto::msg::Ask>) {
        self.hub.set_asks(asks);
    }

    /// What the projects' Preview windows show, and the pictures they name,
    /// by id (PNG or JPEG).
    pub fn set_previews(
        &self,
        previews: Vec<proto::msg::Preview>,
        pictures: std::collections::HashMap<u64, Arc<[u8]>>,
    ) {
        self.hub.set_previews(previews, pictures);
    }

    /// The files agents opened for the user to see, oldest first, and
    /// their text, by id.
    pub fn set_files(
        &self,
        files: Vec<proto::msg::OpenedFile>,
        texts: std::collections::HashMap<u64, FileText>,
    ) {
        self.hub.set_files(files, texts);
    }

    /// The outcome of an [`Event::Act`].
    pub fn act_done(&self, ticket: u64, result: Result<(), Refusal>) {
        self.hub.act_done(ticket, result.map(|()| None));
    }

    /// The outcome of an [`Event::Act`] that started a session: the
    /// session, once its agent has opened it (and its summary has been
    /// given to [`Companion::set_sessions`], so the phone has it first).
    pub fn session_started(&self, ticket: u64, result: Result<SessionRef, Refusal>) {
        self.hub.act_done(ticket, result.map(Some));
    }

    /// Stops listening and closes every connection.
    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        if self.threads.is_empty() {
            return;
        }
        // Auto-off may have halted it already; halting again is harmless.
        self.hub.halt(proto::msg::ByeReason::TurnedOff);
        // Wake each accept thread with a connection of our own.
        for a in &self.addrs {
            let mut to = *a;
            if to.ip().is_unspecified() {
                to.set_ip(match to {
                    SocketAddr::V4(_) => std::net::Ipv4Addr::LOCALHOST.into(),
                    SocketAddr::V6(_) => std::net::Ipv6Addr::LOCALHOST.into(),
                });
            }
            let _ = TcpStream::connect_timeout(&to, Duration::from_secs(1));
        }
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

impl Drop for Companion {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Owner-only files (the devices' file, the audit log).
mod platform {
    use std::fs::{File, OpenOptions};
    use std::io;
    use std::path::Path;

    pub(crate) fn private_file(path: &Path, append: bool) -> io::Result<File> {
        let mut o = OpenOptions::new();
        o.create(true);
        if append {
            o.append(true);
        } else {
            o.write(true).truncate(true);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(0o600);
        }
        let f = o.open(path)?;
        // A file made before with wider permissions is narrowed too.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        }
        Ok(f)
    }
}
