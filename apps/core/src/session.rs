//! A paired device's connection: `Hello`, then the Mac's `Welcome` (or a
//! revocation's notice), then the session list, transcripts and acts.
//!
//! Two threads, as on the Mac's side (D-1797215601): one reads the socket
//! into a channel, the other owns the TLS state and waits on that channel
//! for the socket's bytes and the app's requests alike, so nothing polls.
//! It pings when the connection has been quiet for a while (the Mac closes
//! one idle five minutes) and gives up when no answer comes. An act is
//! signed on a thread of its own, since the act key waits for the user's
//! biometrics, so the transcript keeps arriving meanwhile.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Read;
use std::net::{Shutdown, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use oxide_companion_proto::PROTOCOL;
use oxide_companion_proto::act::{self as pa, Act, SignedAct};
use oxide_companion_proto::msg::{
    ByeReason as PByeReason, MAX_CHUNK, MAX_PICTURE, SessionRef as PSessionRef, ToMac, ToPhone,
};
use oxide_companion_proto::tls::P256Key;

use crate::net::{self, Cancel, Link, SETUP_TIMEOUT};
use crate::types::*;
use crate::{CompanionError, EnclaveKey, Key, KeyError, hello_refused, other_version};

/// Hears what the Mac sends, on the connection's thread. Implementations
/// hand it to the UI's thread; only [`revoked`](Self::revoked) must do its
/// work before returning.
#[uniffi::export(callback_interface)]
pub trait ConnectionListener: Send + Sync {
    /// The open projects this device may see, then the recent ones the Mac
    /// opens when a session starts there, each with the agents a new
    /// session there may use (after `list_sessions`, before `sessions`;
    /// again whole whenever they change).
    fn projects(&self, projects: Vec<ProjectSummary>);
    /// What OxIDE is asking before it does something for an agent, oldest
    /// first: the whole list whenever it changes (none until then).
    fn asks(&self, asks: Vec<Ask>);
    /// What the projects' Preview windows show: the whole list whenever it
    /// changes (none until then).
    fn previews(&self, previews: Vec<Preview>);
    /// A picture asked for with `get_picture`, whole (PNG or JPEG).
    fn picture(&self, id: u64, data: Vec<u8>);
    /// The files agents opened on the Mac for the user to see, oldest
    /// first: the whole list whenever it changes (none until then).
    fn files(&self, files: Vec<OpenedFile>);
    /// A file asked for with `get_file`.
    fn file(&self, id: u64, text: FileText);
    /// A message's picture asked for with `get_thumbnail` (PNG or JPEG);
    /// empty when the Mac has none to show.
    fn thumbnail(&self, session: SessionRef, media: u64, data: Vec<u8>);
    /// Bytes of a video asked for with `get_media`, from `offset`, and the
    /// whole file's `size`; fewer than asked at its end. `size` 0: the Mac
    /// has none to give.
    fn media_range(&self, session: SessionRef, media: u64, offset: u64, size: u64, data: Vec<u8>);
    /// The models and modes an open session may be switched to, both
    /// whenever either changes; `None`: nothing to choose.
    fn choices(&self, session: SessionRef, model: Option<Choices>, mode: Option<Choices>);
    /// The prompts waiting in an open session for its agent to be done, the
    /// next first, and how many more there are than those: the whole list
    /// whenever it changes (none until then).
    fn queue(&self, session: SessionRef, prompts: Vec<QueuedPrompt>, more: u32);
    /// The sessions this device may see (after `list_sessions`).
    fn sessions(&self, sessions: Vec<SessionSummary>);
    /// A session added or changed.
    fn session_changed(&self, summary: SessionSummary);
    /// A page of an opened session's transcript, oldest first; `last` on
    /// the final page. The first page replaces what the app had.
    fn transcript(&self, session: SessionRef, entries: Vec<Entry>, first: bool, last: bool);
    /// An entry added to an open session, or one that changed (same id).
    fn entry(&self, session: SessionRef, entry: Entry);
    /// How act `id` ended.
    fn act_result(&self, id: u64, outcome: ActOutcome);
    /// The Mac revoked this device. Before returning, the app stores its
    /// revocation marker for this Mac and erases its cache for it
    /// (D-1797200935); returning `true` sends the Mac its
    /// acknowledgment. The keys and the pin are erased after, when the
    /// connection reports `Revoked` (`closed`, or `connect`'s error).
    fn revoked(&self) -> bool;
    /// The connection ended; nothing more comes.
    fn closed(&self, reason: CloseReason);
}

/// When to ping, and how long to wait for its answer.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Timing {
    /// Quiet this long, ping (well under the Mac's 5-minute idle limit).
    pub ping_after: Duration,
    /// No answer to a ping this long, the connection is lost.
    pub pong_wait: Duration,
    /// As `pong_wait`, for a ping the app asked for (`Connection::check`).
    pub check_wait: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            ping_after: Duration::from_secs(60),
            pong_wait: Duration::from_secs(20),
            check_wait: Duration::from_secs(5),
        }
    }
}

enum Input {
    Bytes(Vec<u8>),
    Eof(String),
    Send(ToMac),
    Check,
    Act {
        id: u64,
        session: Option<PSessionRef>,
        kind: pa::ActKind,
        media: Vec<MediaFile>,
    },
    Signed(SignedAct),
    NotSigned {
        id: u64,
        message: String,
    },
    Disconnect,
}

/// A paired device's live connection to its Mac.
#[derive(uniffi::Object)]
pub struct Connection {
    tx: Sender<Input>,
    mac_name: String,
    scopes: Scopes,
    address: String,
    next_act: AtomicU64,
    sock: Mutex<Option<TcpStream>>,
}

#[uniffi::export]
impl Connection {
    /// Connects to the paired Mac (its addresses in order, its key
    /// pinned), says hello and waits for its welcome. Blocks: call it off
    /// the main thread. A revoked device hears the Mac's notice here:
    /// `listener.revoked` runs (on this thread), and this returns
    /// `Revoked`.
    #[uniffi::constructor]
    pub fn connect(
        mac: PairedMac,
        channel: Box<dyn EnclaveKey>,
        act: Box<dyn EnclaveKey>,
        listener: Box<dyn ConnectionListener>,
    ) -> Result<Arc<Self>, CompanionError> {
        Self::connect_with(mac, channel, act, listener, Timing::default())
    }

    /// The Mac's name, from its welcome.
    pub fn mac_name(&self) -> String {
        self.mac_name.clone()
    }

    /// What the Mac lets this device do now.
    pub fn scopes(&self) -> Scopes {
        self.scopes
    }

    /// The address that answered.
    pub fn address(&self) -> String {
        self.address.clone()
    }

    /// Asks for the projects and the session list
    /// (`ConnectionListener::projects`, then `sessions`), kept current
    /// from then on.
    pub fn list_sessions(&self) {
        let _ = self.tx.send(Input::Send(ToMac::ListSessions {}));
    }

    /// Follows a session: its transcript in pages, then each change.
    pub fn open(&self, session: SessionRef) {
        let _ = self.tx.send(Input::Send(ToMac::Open {
            session: session.into(),
        }));
    }

    /// Stops following it.
    pub fn close(&self, session: SessionRef) {
        let _ = self.tx.send(Input::Send(ToMac::Close {
            session: session.into(),
        }));
    }

    /// Whether the app is showing a preview: the Mac makes their pictures
    /// only meanwhile.
    pub fn watch_previews(&self, on: bool) {
        let _ = self.tx.send(Input::Send(ToMac::WatchPreviews { on }));
    }

    /// Asks for a preview's picture (`ConnectionListener::picture`; nothing
    /// comes if a newer one has taken its place).
    pub fn get_picture(&self, id: u64) {
        let _ = self.tx.send(Input::Send(ToMac::GetPicture { picture: id }));
    }

    /// Asks for an opened file's text (`ConnectionListener::file`).
    pub fn get_file(&self, id: u64) {
        let _ = self.tx.send(Input::Send(ToMac::GetFile { file: id }));
    }

    /// Asks for the picture of a message's media, in a session whose
    /// transcript has come (`ConnectionListener::thumbnail`).
    pub fn get_thumbnail(&self, session: SessionRef, media: u64) {
        let _ = self.tx.send(Input::Send(ToMac::GetThumbnail {
            session: session.into(),
            media,
        }));
    }

    /// Asks for bytes `offset..offset + len` of a video in a message, in a
    /// session whose transcript has come, to play it
    /// (`ConnectionListener::media_range`); `len` is cut to a chunk (512
    /// KiB).
    pub fn get_media(&self, session: SessionRef, media: u64, offset: u64, len: u32) {
        let len = len.clamp(1, MAX_CHUNK as u32);
        let _ = self.tx.send(Input::Send(ToMac::GetMedia {
            session: session.into(),
            media,
            offset,
            len,
        }));
    }

    /// The most `get_media` gives at a time, in bytes.
    pub fn media_chunk(&self) -> u32 {
        MAX_CHUNK as u32
    }

    /// Asks the Mac to do something: requests a nonce, has the act key
    /// sign (the owner's biometrics), sends it. Returns the act's id; how
    /// it ended comes to `ConnectionListener::act_result`. `session` is
    /// none only for a new session.
    pub fn act(&self, session: Option<SessionRef>, kind: ActKind) -> u64 {
        let id = self.next_act.fetch_add(1, Ordering::SeqCst);
        let media = match &kind {
            ActKind::Prompt { media, .. } => media.clone(),
            _ => Vec::new(),
        };
        let _ = self.tx.send(Input::Act {
            id,
            session: session.map(Into::into),
            kind: kind.into(),
            media,
        });
        id
    }

    /// Asks the Mac for a sign of life now, for an app back from the
    /// background: the network may have changed under a connection kept
    /// open. With no answer soon, `ConnectionListener::closed` hears
    /// `Lost`.
    pub fn check(&self) {
        let _ = self.tx.send(Input::Check);
    }

    /// Closes the connection; `ConnectionListener::closed` hears
    /// `Disconnected`.
    pub fn disconnect(&self) {
        let _ = self.tx.send(Input::Disconnect);
        // If the connection's thread is stuck writing, end it.
        if let Some(s) = self.sock.lock().unwrap().take() {
            let _ = s.shutdown(Shutdown::Read);
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        let _ = self.tx.send(Input::Disconnect);
    }
}

impl Connection {
    pub(crate) fn connect_with(
        mac: PairedMac,
        channel: Box<dyn EnclaveKey>,
        act: Box<dyn EnclaveKey>,
        listener: Box<dyn ConnectionListener>,
        timing: Timing,
    ) -> Result<Arc<Self>, CompanionError> {
        let pin: [u8; 32] =
            mac.fingerprint
                .as_slice()
                .try_into()
                .map_err(|_| CompanionError::Key {
                    message: "not a Mac's fingerprint".into(),
                })?;
        let channel = Key::new(channel)?;
        let act = Key::new(act)?;
        let addrs = net::addresses(&mac.addresses);
        let mut link = net::connect(
            &addrs,
            pin,
            channel.clone() as Arc<dyn P256Key>,
            &Cancel::default(),
        )?;
        link.send(&ToMac::Hello {
            min: PROTOCOL,
            max: PROTOCOL,
        })?;
        let (mac_name, scopes) = match link.recv(SETUP_TIMEOUT) {
            Ok(ToPhone::Welcome {
                protocol,
                mac,
                scopes,
            }) if protocol == PROTOCOL => (mac, scopes),
            Ok(ToPhone::Bye {
                reason: PByeReason::Revoked,
            }) => {
                let acknowledged = acknowledge(&mut link, &*listener);
                link.close();
                return Err(CompanionError::Revoked { acknowledged });
            }
            Ok(ToPhone::Bye { reason }) => {
                link.close();
                return Err(hello_refused(reason));
            }
            Ok(ToPhone::Welcome { protocol, .. }) => {
                link.close();
                return Err(other_version(protocol));
            }
            Ok(_) => {
                link.close();
                return Err(CompanionError::Protocol {
                    message: "an unexpected message".into(),
                });
            }
            Err(e) => {
                link.close();
                return Err(e);
            }
        };
        // From here, the reader thread waits on the socket for as long as
        // it takes; writes still time out.
        link.sock.set_read_timeout(None).map_err(net::lost)?;
        let reader = link.sock.try_clone().map_err(net::lost)?;
        let canceler = link.sock.try_clone().map_err(net::lost)?;
        let (tx, rx) = mpsc::channel();
        let read_tx = tx.clone();
        std::thread::Builder::new()
            .name("companion-read".into())
            .spawn(move || read_socket(reader, read_tx))
            .map_err(net::lost)?;
        let address = link.addr.to_string();
        let owner = Owner {
            link,
            rx,
            tx: tx.clone(),
            listener,
            act,
            mac: pin,
            device: channel.fingerprint(),
            timing,
            waiting_nonce: VecDeque::new(),
            signing: HashSet::new(),
            sent: HashSet::new(),
            paging: HashSet::new(),
            pictures: HashMap::new(),
            ping: 0,
            pong_due: None,
            quiet_since: Instant::now(),
            uploads: 0,
        };
        std::thread::Builder::new()
            .name("companion-connection".into())
            .spawn(move || owner.run())
            .map_err(net::lost)?;
        let start = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(1);
        Ok(Arc::new(Self {
            tx,
            mac_name,
            scopes: scopes.into(),
            address,
            next_act: AtomicU64::new(start),
            sock: Mutex::new(Some(canceler)),
        }))
    }
}

/// The revocation's acknowledgment, once the app has stored its marker and
/// erased its cache (`ConnectionListener::revoked`).
fn acknowledge(link: &mut Link, listener: &dyn ConnectionListener) -> bool {
    listener.revoked() && link.send(&ToMac::RevocationReceived {}).is_ok()
}

fn read_socket(mut sock: TcpStream, tx: Sender<Input>) {
    let mut buf = vec![0u8; 32 * 1024];
    loop {
        match sock.read(&mut buf) {
            Ok(0) => {
                let _ = tx.send(Input::Eof("the Mac closed the connection".into()));
                return;
            }
            Ok(n) => {
                if tx.send(Input::Bytes(buf[..n].to_vec())).is_err() {
                    return;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => {
                let _ = tx.send(Input::Eof(e.to_string()));
                return;
            }
        }
    }
}

struct Owner {
    link: Link,
    rx: Receiver<Input>,
    tx: Sender<Input>,
    listener: Box<dyn ConnectionListener>,
    act: Arc<Key>,
    mac: [u8; 32],
    device: [u8; 32],
    timing: Timing,
    /// Acts waiting for their nonce, in the order the nonces were asked.
    waiting_nonce: VecDeque<(u64, Option<PSessionRef>, pa::ActKind)>,
    /// Acts being signed.
    signing: HashSet<u64>,
    /// Acts sent, waiting for the Mac's answer.
    sent: HashSet<u64>,
    /// Sessions whose transcript pages are arriving.
    paging: HashSet<PSessionRef>,
    /// Pictures arriving, by id.
    pictures: HashMap<u64, Vec<u8>>,
    ping: u64,
    pong_due: Option<Instant>,
    quiet_since: Instant,
    /// Uploads sent so far (their ids).
    uploads: u64,
}

/// What ends the connection.
enum End {
    Closed(CloseReason),
}

impl Owner {
    fn run(mut self) {
        let reason = match self.serve() {
            Err(End::Closed(r)) => r,
            Ok(()) => CloseReason::Disconnected,
        };
        self.link.close();
        // Acts that never got an answer.
        let unsent: Vec<u64> = self
            .waiting_nonce
            .drain(..)
            .map(|(id, ..)| id)
            .chain(self.signing.drain())
            .collect();
        for id in unsent {
            self.listener.act_result(
                id,
                ActOutcome::NotSent {
                    message: "The connection closed before it was sent.".into(),
                },
            );
        }
        for id in std::mem::take(&mut self.sent) {
            self.listener.act_result(id, ActOutcome::Unanswered);
        }
        self.listener.closed(reason);
    }

    fn deadline(&self) -> Instant {
        match self.pong_due {
            Some(due) => due,
            None => self.quiet_since + self.timing.ping_after,
        }
    }

    fn serve(&mut self) -> Result<(), End> {
        // Anything already decrypted while setting up.
        self.drain()?;
        loop {
            let wait = self.deadline().saturating_duration_since(Instant::now());
            let input = match self.rx.recv_timeout(wait) {
                Ok(i) => i,
                Err(RecvTimeoutError::Timeout) => {
                    if self.pong_due.is_some() {
                        return Err(lost("The Mac stopped answering."));
                    }
                    self.ping(self.timing.pong_wait)?;
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            };
            match input {
                Input::Bytes(b) => {
                    self.link.feed(&b).map_err(end)?;
                    self.quiet_since = Instant::now();
                    self.drain()?;
                }
                Input::Eof(why) => {
                    // Whatever arrived before the end still counts (a Bye).
                    self.drain()?;
                    return Err(lost(&why));
                }
                Input::Send(m) => self.send(&m)?,
                Input::Check => match self.pong_due {
                    // One is on its way: only wait less for it.
                    Some(due) => {
                        self.pong_due = Some(due.min(Instant::now() + self.timing.check_wait));
                    }
                    None => self.ping(self.timing.check_wait)?,
                },
                Input::Act {
                    id,
                    session,
                    mut kind,
                    media,
                } => {
                    if !media.is_empty() {
                        match self.upload(&media)? {
                            Ok(refs) => {
                                if let pa::ActKind::Prompt { media, .. } = &mut kind {
                                    *media = refs;
                                }
                            }
                            Err(message) => {
                                self.listener
                                    .act_result(id, ActOutcome::NotSent { message });
                                continue;
                            }
                        }
                    }
                    self.waiting_nonce.push_back((id, session, kind));
                    self.send(&ToMac::NonceRequest {})?;
                }
                Input::Signed(signed) => {
                    let id = signed.act.id;
                    if self.signing.remove(&id) {
                        self.sent.insert(id);
                        self.send(&ToMac::Act { act: signed })?;
                    }
                }
                Input::NotSigned { id, message } => {
                    if self.signing.remove(&id) {
                        self.listener
                            .act_result(id, ActOutcome::NotSent { message });
                    }
                }
                Input::Disconnect => return Ok(()),
            }
        }
    }

    /// Sends each file as an upload, in chunks, hashing it as it goes:
    /// the hashes the prompt's act names (and its signature covers). The
    /// Mac reads them in order, so they're whole before the act arrives.
    /// `Ok(Err(why))` for a file that can't be sent.
    fn upload(&mut self, files: &[MediaFile]) -> Result<Result<Vec<pa::MediaRef>, String>, End> {
        use oxide_companion_proto::msg::{MAX_CHUNK, MAX_MEDIA, MAX_PROMPT_MEDIA, Validate};
        use std::io::Read as _;
        if files.len() > MAX_PROMPT_MEDIA {
            return Ok(Err(format!(
                "A message can carry at most {MAX_PROMPT_MEDIA} pictures and videos."
            )));
        }
        let mut refs = Vec::new();
        for f in files {
            let opened = std::fs::File::open(&f.path).and_then(|file| {
                let size = file.metadata()?.len();
                Ok((file, size))
            });
            let Ok((mut file, size)) = opened else {
                return Ok(Err(format!("Couldn't read “{}”.", f.name)));
            };
            if size > MAX_MEDIA {
                return Ok(Err(format!(
                    "“{}” is too large to send (at most {} MB).",
                    f.name,
                    MAX_MEDIA >> 20
                )));
            }
            self.uploads += 1;
            let upload = self.uploads;
            let start = ToMac::Upload {
                upload,
                name: f.name.clone(),
                media_type: f.media_type.clone(),
                size,
            };
            if start.validate().is_err() {
                return Ok(Err(format!("“{}” can't be sent.", f.name)));
            }
            self.send(&start)?;
            let mut hash = ring::digest::Context::new(&ring::digest::SHA256);
            let mut buf = vec![0u8; MAX_CHUNK];
            let mut left = size;
            while left > 0 {
                let want = (left as usize).min(MAX_CHUNK);
                if file.read_exact(&mut buf[..want]).is_err() {
                    return Ok(Err(format!("Couldn't read “{}”.", f.name)));
                }
                hash.update(&buf[..want]);
                self.send(&ToMac::Chunk {
                    upload,
                    data: buf[..want].to_vec(),
                })?;
                left -= want as u64;
            }
            let sha256 = hash
                .finish()
                .as_ref()
                .try_into()
                .expect("SHA-256 is 32 bytes");
            refs.push(pa::MediaRef { sha256 });
        }
        Ok(Ok(refs))
    }

    fn ping(&mut self, wait: Duration) -> Result<(), End> {
        self.ping += 1;
        self.send(&ToMac::Ping { n: self.ping })?;
        self.pong_due = Some(Instant::now() + wait);
        Ok(())
    }

    fn send(&mut self, m: &ToMac) -> Result<(), End> {
        self.link.send(m).map_err(end)
    }

    /// Handles every whole message decrypted so far.
    fn drain(&mut self) -> Result<(), End> {
        while let Some(m) = self.link.next_message().map_err(end)? {
            self.handle(m)?;
        }
        Ok(())
    }

    fn handle(&mut self, m: ToPhone) -> Result<(), End> {
        match m {
            ToPhone::Projects { projects } => self
                .listener
                .projects(projects.into_iter().map(Into::into).collect()),
            ToPhone::Asks { asks } => self
                .listener
                .asks(asks.into_iter().map(Into::into).collect()),
            ToPhone::Previews { previews } => self
                .listener
                .previews(previews.into_iter().map(Into::into).collect()),
            ToPhone::PictureChunk {
                picture,
                data,
                last,
            } => {
                let held: usize = self.pictures.values().map(Vec::len).sum();
                if (held + data.len()) as u64 > 2 * MAX_PICTURE {
                    return Err(protocol("more of a picture than it may send"));
                }
                self.pictures.entry(picture).or_default().extend(data);
                if last
                    && let Some(whole) = self.pictures.remove(&picture)
                    && !whole.is_empty()
                {
                    self.listener.picture(picture, whole);
                }
            }
            ToPhone::Sessions { sessions } => self
                .listener
                .sessions(sessions.into_iter().map(Into::into).collect()),
            ToPhone::SessionChanged { summary } => self.listener.session_changed(summary.into()),
            ToPhone::Transcript {
                session,
                entries,
                last,
            } => {
                // Pages come in order after an Open; the app knows a first
                // page by having asked. The protocol has no page number, so
                // the core tracks it.
                let first = self.paging.insert(session.clone());
                if last {
                    self.paging.remove(&session);
                }
                self.listener.transcript(
                    session.into(),
                    entries.into_iter().map(Into::into).collect(),
                    first,
                    last,
                );
            }
            ToPhone::Files { files } => self
                .listener
                .files(files.into_iter().map(Into::into).collect()),
            ToPhone::File {
                file,
                first_line,
                text,
                truncated,
            } => self.listener.file(
                file,
                FileText {
                    first_line,
                    text,
                    truncated,
                },
            ),
            ToPhone::Thumbnail {
                session,
                media,
                data,
            } => self.listener.thumbnail(session.into(), media, data),
            ToPhone::MediaRange {
                session,
                media,
                offset,
                size,
                data,
            } => self
                .listener
                .media_range(session.into(), media, offset, size, data),
            ToPhone::Choices {
                session,
                model,
                mode,
            } => self
                .listener
                .choices(session.into(), model.map(Into::into), mode.map(Into::into)),
            ToPhone::Queue {
                session,
                prompts,
                more,
            } => self.listener.queue(
                session.into(),
                prompts.into_iter().map(Into::into).collect(),
                more,
            ),
            ToPhone::Entry { session, entry } => self.listener.entry(session.into(), entry.into()),
            ToPhone::Nonce { nonce, .. } => {
                let Some((id, session, kind)) = self.waiting_nonce.pop_front() else {
                    return Err(protocol("a nonce nobody asked for"));
                };
                self.signing.insert(id);
                self.sign(Act {
                    id,
                    nonce,
                    session,
                    kind,
                });
            }
            ToPhone::ActDone { id, session } => {
                if self.sent.remove(&id) {
                    self.listener.act_result(
                        id,
                        ActOutcome::Done {
                            session: session.map(Into::into),
                        },
                    );
                }
            }
            ToPhone::ActRefused { id, reason } => {
                if self.sent.remove(&id) {
                    self.listener.act_result(
                        id,
                        ActOutcome::Refused {
                            reason: reason.into(),
                        },
                    );
                }
            }
            ToPhone::Bye {
                reason: PByeReason::Revoked,
            } => {
                let acknowledged = acknowledge(&mut self.link, &*self.listener);
                return Err(End::Closed(CloseReason::Revoked { acknowledged }));
            }
            ToPhone::Bye { reason } => {
                return Err(End::Closed(CloseReason::Bye {
                    reason: reason.into(),
                }));
            }
            ToPhone::Pong { n } => {
                if n == self.ping {
                    self.pong_due = None;
                }
            }
            ToPhone::Welcome { .. } | ToPhone::Paired { .. } => {
                return Err(protocol("an unexpected message"));
            }
            // `next_message` skips them.
            ToPhone::Unknown => {}
        }
        Ok(())
    }

    /// Signs on a thread of its own: the act key may wait for Face ID.
    fn sign(&self, act: Act) {
        let key = self.act.clone();
        let tx = self.tx.clone();
        let (mac, device) = (self.mac, self.device);
        let fallback = self.tx.clone();
        let id = act.id;
        let spawned = std::thread::Builder::new()
            .name("companion-sign".into())
            .spawn(move || {
                let id = act.id;
                let _ = tx.send(match sign(&key, act, &mac, &device) {
                    Ok(signed) => Input::Signed(signed),
                    Err(message) => Input::NotSigned { id, message },
                });
            });
        if spawned.is_err() {
            let _ = fallback.send(Input::NotSigned {
                id,
                message: "Couldn't start signing it.".into(),
            });
        }
    }
}

/// An act signed by the act key, checked before it's sent: a key that
/// gave a signature its own public key doesn't verify would only get the
/// act refused.
fn sign(key: &Key, act: Act, mac: &[u8; 32], device: &[u8; 32]) -> Result<SignedAct, String> {
    use oxide_companion_proto::msg::Validate;
    act.validate().map_err(|e| e.to_string())?;
    let bytes = pa::signed_bytes(&act, mac, device);
    let signature = key.sign_raw(&bytes).map_err(|e| match e {
        KeyError::Canceled => "Canceled.".to_string(),
        KeyError::Failed { message } => format!("Couldn't sign it ({message})."),
    })?;
    let signed = SignedAct { act, signature };
    pa::verify(&key.spki(), mac, device, &signed)
        .map_err(|_| "The key's signature didn't verify.".to_string())?;
    Ok(signed)
}

fn end(e: CompanionError) -> End {
    match e {
        CompanionError::Protocol { message } => protocol(&message),
        other => lost(&other.to_string()),
    }
}

fn lost(message: &str) -> End {
    End::Closed(CloseReason::Lost {
        message: message.to_string(),
    })
}

fn protocol(message: &str) -> End {
    End::Closed(CloseReason::Lost {
        message: format!("The Mac broke the protocol ({message})."),
    })
}
