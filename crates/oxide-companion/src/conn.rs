//! A connection: TLS over the socket, frames, and the three kinds of
//! connection the Mac accepts (ADR 0026):
//!
//! - a **device's**: `Hello`, `Welcome` with its scopes, then its
//!   messages, each answered through the hub;
//! - a **pairing connection** (an unpinned key while the window is open):
//!   `Hello`, `Welcome` with no scopes, `Pair`, then nothing until Approve
//!   (`Paired`, and it carries on as the device's) or the end;
//! - a **revoked connection**: `Hello`, `Bye { revoked }`, the phone's
//!   `RevocationReceived` (or a few seconds), and the end. Nothing else is
//!   read or sent.
//!
//! Each has two threads: one reads the socket into a channel, the other
//! owns the TLS state and waits on that channel for the socket's bytes
//! and the hub's messages alike, so nothing polls.

use std::collections::VecDeque;
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
use std::net::{IpAddr, Shutdown, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError, sync_channel};
use std::time::{Duration, Instant};

use oxide_companion_proto::frame::{FrameReader, MAX_FRAME, decode, encode};
use oxide_companion_proto::msg::{
    ByeReason, Entry, EntryBody, MAX_CHUNK, MAX_ITEMS, Scopes, SessionRef, ToMac, ToPhone, Validate,
};
use oxide_companion_proto::tls::{self, Peer};
use rustls::ServerConnection;

use crate::hub::{Hub, MediaRange, Out, Role, no_media};
use crate::media::Uploads;
use crate::store::DeviceId;

/// What a connection's thread waits for.
pub(crate) enum Input {
    /// Bytes from the socket.
    Bytes(Vec<u8>),
    /// The socket closed.
    Eof,
    Send(ToPhone),
    Pages(SessionRef, Arc<Vec<Entry>>),
    /// A video's bytes to read and send.
    Range(MediaRange),
    Bye(ByeReason),
    /// Pairing approved: carry on as this device.
    Paired(Scopes, DeviceId),
    /// The device was revoked: send the notice and close.
    Revoke,
}

/// Inputs queued per connection; a connection further behind is closed.
const QUEUE: usize = 256;
const READ_CHUNK: usize = 16 * 1024;
/// What an entry too large for a frame (or not valid) is shown as.
pub(crate) const TOO_LARGE: &str = "This entry is too large to show on a phone.";

pub(crate) fn accept(hub: Arc<Hub>, listener: TcpListener) {
    for stream in listener.incoming() {
        if hub.stopping.load(Ordering::SeqCst) {
            break;
        }
        let tcp = match stream {
            Ok(t) => t,
            Err(_) => {
                // Out of descriptors, say: don't spin on it.
                std::thread::sleep(Duration::from_millis(50));
                continue;
            }
        };
        let Ok(addr) = tcp.peer_addr() else {
            continue;
        };
        let _ = tcp.set_nodelay(true);
        let (Ok(socket), Ok(reader)) = (tcp.try_clone(), tcp.try_clone()) else {
            continue;
        };
        let (tx, rx) = sync_channel(QUEUE);
        let Some(id) = hub.admit(addr.ip(), tx.clone(), socket) else {
            continue;
        };
        let read = std::thread::Builder::new()
            .name("companion-read".into())
            .spawn(move || read_socket(reader, tx));
        let h = hub.clone();
        let ip = addr.ip();
        let run = std::thread::Builder::new()
            .name("companion-conn".into())
            .spawn(move || {
                serve(&h, id, tcp, ip, rx);
                h.unregister(id);
            });
        if read.is_err() || run.is_err() {
            hub.unregister(id);
        }
    }
}

fn read_socket(mut tcp: TcpStream, tx: std::sync::mpsc::SyncSender<Input>) {
    let mut buf = vec![0u8; READ_CHUNK];
    loop {
        match tcp.read(&mut buf) {
            Ok(0) | Err(_) => {
                let _ = tx.send(Input::Eof);
                return;
            }
            Ok(n) => {
                if tx.send(Input::Bytes(buf[..n].to_vec())).is_err() {
                    return;
                }
            }
        }
    }
}

fn serve(hub: &Hub, id: u64, tcp: TcpStream, ip: IpAddr, rx: Receiver<Input>) {
    let Ok(config) = hub.server_config() else {
        return;
    };
    let Ok(mut tls) = ServerConnection::new(Arc::new(config)) else {
        return;
    };
    // Each frame (at most 1 MiB) is written whole and then flushed to the
    // socket, so rustls's default 64 KiB limit would only cut frames.
    tls.set_buffer_limit(None);
    let mut link = Link {
        tls,
        tcp,
        rx,
        frames: FrameReader::new(),
        queue: VecDeque::new(),
        peer_closed: false,
    };
    let deadline = Instant::now() + hub.limits.handshake_timeout;
    if link.handshake(deadline).is_err() {
        hub.handshake_failed(ip);
        link.shutdown();
        return;
    }
    let Ok(peer) = tls::peer(&link.tls) else {
        link.shutdown();
        return;
    };
    let Some(role) = hub.classify(id, &peer) else {
        // An unknown key once the pairing window has closed.
        hub.handshake_failed(ip);
        link.close(None);
        return;
    };
    let (min, max) = match link.next(Instant::now() + hub.limits.handshake_timeout) {
        Next::Frame(ToMac::Hello { min, max }) => (min, max),
        Next::Frame(_) | Next::Broken => {
            if role == Role::Pairing {
                hub.pairing_failed(ip);
            }
            link.close(Some(ByeReason::ProtocolError));
            return;
        }
        Next::Input(Input::Bye(r)) => {
            link.close(Some(r));
            return;
        }
        _ => {
            link.close(None);
            return;
        }
    };
    let speaks = (min..=max).contains(&oxide_companion_proto::PROTOCOL);
    match role {
        // Told whatever it speaks: the notice is what matters.
        Role::Revoked(d) => revoked(hub, &mut link, d),
        // Which version this Mac speaks, for the phone to say which side to
        // update.
        _ if !speaks => {
            link.send(&welcome(hub, Scopes::default()));
            link.close(None);
        }
        Role::Pairing => pairing(hub, &mut link, id, ip, &peer),
        Role::Device(d) => {
            if link.send(&welcome(hub, hub.scopes_of(d))) {
                device(hub, &mut link, id, d);
            } else {
                link.close(None);
            }
        }
        Role::Handshaking => link.close(None),
    }
}

fn welcome(hub: &Hub, scopes: Scopes) -> ToPhone {
    ToPhone::Welcome {
        protocol: oxide_companion_proto::PROTOCOL,
        mac: hub.mac_name.clone(),
        scopes,
    }
}

/// A paired device's connection, until it ends.
fn device(hub: &Hub, link: &mut Link, id: u64, d: DeviceId) {
    let mut idle = Instant::now() + hub.limits.idle;
    // Deleted, with whatever no prompt claimed, when this returns.
    let mut uploads = Uploads::new(hub.media_dir.clone(), id);
    loop {
        match link.next(idle) {
            Next::Frame(msg) => {
                idle = Instant::now() + hub.limits.idle;
                match hub.on_message(id, d, msg, &mut uploads) {
                    Ok(outs) => {
                        for o in outs {
                            let sent = match o {
                                Out::Msg(m) => link.send(&m),
                                Out::Pages(s, e) => link.send_pages(&s, &e),
                                Out::Range(r) => link.send(&read_range(&r)),
                            };
                            if !sent {
                                return link.close(None);
                            }
                        }
                    }
                    Err(r) => return link.close(Some(r)),
                }
            }
            Next::Input(input) => {
                let sent = match input {
                    Input::Send(m) => link.send(&m),
                    Input::Pages(s, e) => link.send_pages(&s, &e),
                    Input::Range(r) => link.send(&read_range(&r)),
                    Input::Bye(r) => return link.close(Some(r)),
                    Input::Revoke => return revoked(hub, link, d),
                    Input::Paired(..) | Input::Bytes(_) | Input::Eof => true,
                };
                if !sent {
                    return link.close(None);
                }
            }
            Next::Timeout => return link.close(Some(ByeReason::Idle)),
            Next::Broken => return link.close(Some(ByeReason::ProtocolError)),
            Next::Closed => return link.close(None),
        }
    }
}

/// A pairing connection: `Pair`, then waiting for the Mac's answer.
fn pairing(hub: &Hub, link: &mut Link, id: u64, ip: IpAddr, peer: &Peer) {
    if !link.send(&welcome(hub, Scopes::default())) {
        return link.close(None);
    }
    match link.next(Instant::now() + hub.limits.handshake_timeout) {
        Next::Frame(ToMac::Pair {
            name,
            act_key,
            proof,
        }) => {
            if let Err(r) = hub.pair(id, peer, name, act_key, proof) {
                return link.close(Some(r));
            }
        }
        Next::Frame(_) | Next::Broken => {
            hub.pairing_failed(ip);
            return link.close(Some(ByeReason::ProtocolError));
        }
        Next::Input(Input::Bye(r)) => return link.close(Some(r)),
        _ => return link.close(None),
    }
    // The hub ends the wait (refused, canceled, expired); this is only a
    // backstop.
    let deadline = Instant::now() + hub.limits.approval_wait + Duration::from_secs(5);
    loop {
        match link.next(deadline) {
            Next::Input(Input::Paired(scopes, d)) => {
                if !link.send(&ToPhone::Paired { scopes }) {
                    return link.close(None);
                }
                return device(hub, link, id, d);
            }
            Next::Input(Input::Bye(r)) => return link.close(Some(r)),
            Next::Input(_) => {}
            Next::Frame(ToMac::Ping { n }) => {
                if !link.send(&ToPhone::Pong { n }) {
                    return link.close(None);
                }
            }
            Next::Frame(_) | Next::Broken => return link.close(Some(ByeReason::ProtocolError)),
            Next::Timeout => return link.close(Some(ByeReason::PairingRefused)),
            Next::Closed => return link.close(None),
        }
    }
}

/// A revoked device: the notice, its acknowledgment, the end.
fn revoked(hub: &Hub, link: &mut Link, d: DeviceId) {
    if !link.send(&ToPhone::Bye {
        reason: ByeReason::Revoked,
    }) {
        return link.close(None);
    }
    hub.revocation_sent(d);
    let deadline = Instant::now() + hub.limits.revoked_ack_wait;
    loop {
        match link.next(deadline) {
            Next::Frame(ToMac::RevocationReceived {}) => {
                hub.revocation_received(d);
                break;
            }
            // Nothing else is acted on: messages sent before the phone
            // saw the notice, the hub's updates.
            Next::Frame(_) | Next::Input(Input::Send(_) | Input::Pages(..) | Input::Range(_)) => {}
            Next::Input(_) | Next::Broken | Next::Timeout | Next::Closed => break,
        }
    }
    link.close(None);
}

enum Next {
    Frame(ToMac),
    Input(Input),
    Timeout,
    /// The phone broke the protocol (a bad frame or message).
    Broken,
    /// The connection is gone (closed, or a TLS error).
    Closed,
}

enum PumpError {
    Tls,
    Frame,
}

struct Link {
    tls: ServerConnection,
    tcp: TcpStream,
    rx: Receiver<Input>,
    frames: FrameReader,
    /// Whole frames read and not yet handled.
    queue: VecDeque<Vec<u8>>,
    peer_closed: bool,
}

impl Link {
    fn flush(&mut self) -> std::io::Result<()> {
        while self.tls.wants_write() {
            self.tls.write_tls(&mut self.tcp)?;
        }
        Ok(())
    }

    /// Feeds the socket's bytes to TLS and its plaintext to the frames.
    fn pump(&mut self, bytes: &[u8]) -> Result<(), PumpError> {
        let mut rest = bytes;
        while !rest.is_empty() {
            if self.tls.read_tls(&mut rest).is_err() {
                return Err(PumpError::Tls);
            }
            if self.tls.process_new_packets().is_err() {
                // Send the alert.
                let _ = self.flush();
                return Err(PumpError::Tls);
            }
            self.drain()?;
        }
        // Handshake messages, alerts, key updates.
        self.flush().map_err(|_| PumpError::Tls)
    }

    fn drain(&mut self) -> Result<(), PumpError> {
        let mut buf = vec![0u8; READ_CHUNK];
        loop {
            match self.tls.reader().read(&mut buf) {
                Ok(0) => {
                    self.peer_closed = true;
                    return Ok(());
                }
                Ok(n) => {
                    self.frames.push(&buf[..n]).map_err(|_| PumpError::Frame)?;
                    while let Some(f) = self.frames.next_frame().map_err(|_| PumpError::Frame)? {
                        self.queue.push_back(f);
                    }
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(()),
                Err(_) => return Err(PumpError::Tls),
            }
        }
    }

    fn handshake(&mut self, deadline: Instant) -> Result<(), ()> {
        while self.tls.is_handshaking() {
            let wait = deadline.saturating_duration_since(Instant::now());
            if wait.is_zero() {
                return Err(());
            }
            match self.rx.recv_timeout(wait) {
                Ok(Input::Bytes(b)) => self.pump(&b).map_err(|_| ())?,
                _ => return Err(()),
            }
        }
        Ok(())
    }

    fn next(&mut self, deadline: Instant) -> Next {
        loop {
            if let Some(f) = self.queue.pop_front() {
                return match decode::<ToMac>(&f) {
                    Ok(m) => Next::Frame(m),
                    Err(_) => Next::Broken,
                };
            }
            if self.peer_closed {
                return Next::Closed;
            }
            let wait = deadline.saturating_duration_since(Instant::now());
            if wait.is_zero() {
                return Next::Timeout;
            }
            match self.rx.recv_timeout(wait) {
                Ok(Input::Bytes(b)) => match self.pump(&b) {
                    Ok(()) => {}
                    Err(PumpError::Frame) => return Next::Broken,
                    Err(PumpError::Tls) => return Next::Closed,
                },
                Ok(Input::Eof) => self.peer_closed = true,
                Ok(other) => return Next::Input(other),
                Err(RecvTimeoutError::Timeout) => return Next::Timeout,
                Err(RecvTimeoutError::Disconnected) => return Next::Closed,
            }
        }
    }

    /// Sends a message; `false` if the connection is gone. A message that
    /// can't be sent as it is (an entry too large, too many sessions for a
    /// frame) is sent cut down.
    fn send(&mut self, msg: &ToPhone) -> bool {
        let Some(bytes) = fitting(msg) else {
            return true;
        };
        self.tls.writer().write_all(&bytes).is_ok() && self.flush().is_ok()
    }

    fn send_pages(&mut self, session: &SessionRef, entries: &[Entry]) -> bool {
        pages(session, entries).iter().all(|p| self.send(p))
    }

    fn close(&mut self, reason: Option<ByeReason>) {
        if let Some(reason) = reason {
            self.send(&ToPhone::Bye { reason });
        }
        self.tls.send_close_notify();
        let _ = self.flush();
        self.shutdown();
    }

    fn shutdown(&mut self) {
        let _ = self.tcp.shutdown(Shutdown::Both);
    }
}

/// A video's range, read from its file: as much of it as there is, with
/// the file's size; none (size 0) if it can't be read.
fn read_range(r: &MediaRange) -> ToPhone {
    let read = || -> std::io::Result<(u64, Vec<u8>)> {
        let mut file = std::fs::File::open(&*r.file)?;
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Err(ErrorKind::InvalidInput.into());
        }
        let size = meta.len();
        let start = r.offset.min(size);
        let n = (size - start).min(u64::from(r.len)).min(MAX_CHUNK as u64) as usize;
        file.seek(SeekFrom::Start(start))?;
        let mut data = vec![0; n];
        file.read_exact(&mut data)?;
        Ok((size, data))
    };
    match read() {
        Ok((size, data)) => ToPhone::MediaRange {
            session: r.session.clone(),
            media: r.media,
            offset: r.offset,
            size,
            data,
        },
        Err(_) => no_media(r.session.clone(), r.media, r.offset),
    }
}

fn too_large(id: u64) -> Entry {
    Entry {
        id,
        body: EntryBody::Notice {
            text: TOO_LARGE.into(),
        },
    }
}

/// The message's frame, or, if it can't be one, the nearest that can.
fn fitting(msg: &ToPhone) -> Option<Vec<u8>> {
    if let Ok(b) = encode(msg) {
        return Some(b);
    }
    match msg {
        ToPhone::Entry { session, entry } => encode(&ToPhone::Entry {
            session: session.clone(),
            entry: too_large(entry.id),
        })
        .ok(),
        ToPhone::Sessions { sessions } if sessions.len() > 1 => {
            let mut keep = sessions.clone();
            while keep.len() > 1 {
                keep.truncate(keep.len() / 2);
                if let Ok(b) = encode(&ToPhone::Sessions {
                    sessions: keep.clone(),
                }) {
                    return Some(b);
                }
            }
            None
        }
        _ => None,
    }
}

/// A transcript as frames: oldest first, each page within a frame and
/// [`MAX_ITEMS`] entries, `last` on the final one (an empty transcript is
/// one empty page). An entry that can't be sent alone is replaced by a
/// notice that says so.
pub(crate) fn pages(session: &SessionRef, entries: &[Entry]) -> Vec<ToPhone> {
    let page = |entries: Vec<Entry>, last: bool| ToPhone::Transcript {
        session: session.clone(),
        entries,
        last,
    };
    let overhead = serde_json::to_vec(&page(Vec::new(), false))
        .map(|b| b.len())
        .unwrap_or(MAX_FRAME);
    let budget = MAX_FRAME.saturating_sub(overhead + 16);
    let mut out = Vec::new();
    let mut current = Vec::new();
    let mut size = 0;
    for e in entries {
        let n = serde_json::to_vec(e).map(|b| b.len()).unwrap_or(usize::MAX);
        let (e, n) = if e.validate().is_err() || n > budget {
            let small = too_large(e.id);
            let n = serde_json::to_vec(&small).map(|b| b.len()).unwrap_or(0);
            (small, n)
        } else {
            (e.clone(), n)
        };
        if !current.is_empty() && (size + n + 1 > budget || current.len() >= MAX_ITEMS) {
            out.push(page(std::mem::take(&mut current), false));
            size = 0;
        }
        size += n + 1;
        current.push(e);
    }
    out.push(page(current, true));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> SessionRef {
        SessionRef {
            project: "p".into(),
            session: "s".into(),
        }
    }

    fn text(id: u64, n: usize) -> Entry {
        Entry {
            id,
            body: EntryBody::Agent {
                markdown: "x".repeat(n),
                media: Vec::new(),
            },
        }
    }

    #[test]
    fn an_empty_transcript_is_one_last_page() {
        let p = pages(&session(), &[]);
        assert_eq!(p.len(), 1);
        assert!(
            matches!(&p[0], ToPhone::Transcript { entries, last: true, .. } if entries.is_empty())
        );
    }

    #[test]
    fn a_long_transcript_is_paged_within_frames_in_order() {
        let entries: Vec<Entry> = (0..12).map(|i| text(i, 200 * 1024)).collect();
        let p = pages(&session(), &entries);
        assert!(p.len() > 1);
        let mut ids = Vec::new();
        for (i, page) in p.iter().enumerate() {
            encode(page).expect("each page fits a frame");
            let ToPhone::Transcript { entries, last, .. } = page else {
                panic!()
            };
            assert_eq!(*last, i == p.len() - 1);
            ids.extend(entries.iter().map(|e| e.id));
        }
        assert_eq!(ids, (0..12).collect::<Vec<_>>());
    }

    #[test]
    fn an_entry_too_large_for_a_frame_is_shown_as_a_notice() {
        // Valid (within the text limit) but, escaped, over a frame.
        let big = Entry {
            id: 7,
            body: EntryBody::Agent {
                markdown: "\u{1}".repeat(200 * 1024),
                media: Vec::new(),
            },
        };
        let p = pages(&session(), &[text(1, 10), big]);
        let ToPhone::Transcript { entries, .. } = &p[p.len() - 1] else {
            panic!()
        };
        let last = entries.last().unwrap();
        assert_eq!(last.id, 7);
        assert!(matches!(&last.body, EntryBody::Notice { text } if text == TOO_LARGE));
    }
}
