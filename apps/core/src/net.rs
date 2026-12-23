//! A connection to the Mac: TCP to each of its addresses in turn, then
//! TLS 1.3 with its key pinned (`tls::client_config`: raw public keys, no
//! resumption), and framed messages read with the protocol's limits.

use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use oxide_companion_proto::frame::{FrameReader, decode, encode};
use oxide_companion_proto::msg::{ToMac, ToPhone};
use oxide_companion_proto::tls::{self, P256Key, Peer};
use rustls::ClientConnection;

use crate::CompanionError;

/// How long a TCP connection to one address may take.
pub(crate) const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// How long the TLS handshake, and each wait for the Mac's answer while
/// setting up, may take.
pub(crate) const SETUP_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a write may block.
pub(crate) const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

/// Lets another thread end an attempt to connect (or a connection) by
/// shutting its socket down.
#[derive(Default)]
pub(crate) struct Cancel {
    sock: Mutex<Option<TcpStream>>,
    canceled: AtomicBool,
}

impl Cancel {
    fn watch(&self, sock: &TcpStream) {
        *self.sock.lock().unwrap() = sock.try_clone().ok();
        // Canceled just before: end this one too.
        if self.is_canceled() {
            let _ = sock.shutdown(Shutdown::Both);
        }
    }

    pub(crate) fn cancel(&self) {
        self.canceled.store(true, Ordering::SeqCst);
        if let Some(s) = self.sock.lock().unwrap().as_ref() {
            let _ = s.shutdown(Shutdown::Both);
        }
    }

    pub(crate) fn is_canceled(&self) -> bool {
        self.canceled.load(Ordering::SeqCst)
    }
}

/// An open, authenticated connection: the Mac's key matched the pin.
pub(crate) struct Link {
    pub conn: ClientConnection,
    pub sock: TcpStream,
    pub frames: FrameReader,
    pub peer: Peer,
    pub addr: SocketAddr,
}

fn is_pin_failure(e: &std::io::Error) -> bool {
    e.get_ref()
        .and_then(|inner| inner.downcast_ref::<rustls::Error>())
        .is_some_and(|r| matches!(r, rustls::Error::InvalidCertificate(_)))
}

/// Connects to the first of `addrs` that answers as the Mac pinned by
/// `mac`, in order. `cancel` gets each socket, so another thread can end
/// the attempt.
pub(crate) fn connect(
    addrs: &[SocketAddr],
    mac: [u8; 32],
    key: Arc<dyn P256Key>,
    cancel: &Cancel,
) -> Result<Link, CompanionError> {
    if addrs.is_empty() {
        return Err(CompanionError::Unreachable {
            message: "no address".into(),
        });
    }
    let config = Arc::new(
        tls::client_config(key, mac).map_err(|e| CompanionError::Key {
            message: e.to_string(),
        })?,
    );
    let mut wrong_mac = false;
    let mut last = String::new();
    for &addr in addrs {
        if cancel.is_canceled() {
            return Err(CompanionError::Canceled);
        }
        let sock = match TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) {
            Ok(s) => s,
            Err(e) => {
                last = format!("{addr}: {e}");
                continue;
            }
        };
        cancel.watch(&sock);
        match handshake(sock, config.clone(), addr) {
            Ok(link) => return Ok(link),
            Err(_) if cancel.is_canceled() => return Err(CompanionError::Canceled),
            Err(e) if is_pin_failure(&e) => {
                wrong_mac = true;
                last = format!("{addr}: {e}");
            }
            Err(e) => last = format!("{addr}: {e}"),
        }
    }
    if wrong_mac {
        Err(CompanionError::WrongMac)
    } else {
        Err(CompanionError::Unreachable { message: last })
    }
}

fn handshake(
    mut sock: TcpStream,
    config: Arc<rustls::ClientConfig>,
    addr: SocketAddr,
) -> std::io::Result<Link> {
    sock.set_nodelay(true)?;
    sock.set_read_timeout(Some(SETUP_TIMEOUT))?;
    sock.set_write_timeout(Some(WRITE_TIMEOUT))?;
    let mut conn = ClientConnection::new(config, tls::server_name())
        .map_err(|e| std::io::Error::new(ErrorKind::InvalidData, e))?;
    // Each frame (an upload's chunk is most of 1 MiB) is written whole
    // and then flushed, so rustls's default 64 KiB limit would only cut it
    // (as on the Mac's side).
    conn.set_buffer_limit(None);
    let end = Instant::now() + SETUP_TIMEOUT;
    while conn.is_handshaking() {
        if Instant::now() >= end {
            return Err(ErrorKind::TimedOut.into());
        }
        conn.complete_io(&mut sock)?;
    }
    let peer = tls::peer(&conn).map_err(|e| std::io::Error::new(ErrorKind::InvalidData, e))?;
    Ok(Link {
        conn,
        sock,
        frames: FrameReader::new(),
        peer,
        addr,
    })
}

impl Link {
    /// Encodes `m` (checking it) and writes it out.
    pub(crate) fn send(&mut self, m: &ToMac) -> Result<(), CompanionError> {
        let bytes = encode(m)?;
        self.conn.writer().write_all(&bytes).map_err(lost)?;
        self.flush()
    }

    pub(crate) fn flush(&mut self) -> Result<(), CompanionError> {
        while self.conn.wants_write() {
            self.conn.write_tls(&mut self.sock).map_err(lost)?;
        }
        Ok(())
    }

    /// Takes what the TLS layer has decrypted into the frame reader, and
    /// returns the next whole message, if there's one. Those of a newer
    /// OxIDE that this app doesn't know are skipped.
    pub(crate) fn next_message(&mut self) -> Result<Option<ToPhone>, CompanionError> {
        loop {
            if let Some(f) = self.frames.next_frame()? {
                match decode(&f)? {
                    ToPhone::Unknown => continue,
                    m => return Ok(Some(m)),
                }
            }
            let mut buf = [0u8; 16 * 1024];
            match self.conn.reader().read(&mut buf) {
                Ok(0) => {
                    return Err(CompanionError::Unreachable {
                        message: "the Mac closed the connection".into(),
                    });
                }
                Ok(n) => self.frames.push(&buf[..n])?,
                Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(None),
                Err(e) => return Err(lost(e)),
            }
        }
    }

    /// Feeds bytes read from the socket to the TLS layer.
    pub(crate) fn feed(&mut self, mut bytes: &[u8]) -> Result<(), CompanionError> {
        while !bytes.is_empty() {
            self.conn.read_tls(&mut bytes).map_err(lost)?;
            self.conn
                .process_new_packets()
                .map_err(|e| CompanionError::Protocol {
                    message: e.to_string(),
                })?;
            self.take_plaintext()?;
        }
        // Alerts or key updates the TLS layer wants to answer.
        self.flush()
    }

    /// What's been decrypted into the frame reader. Between two reads of
    /// the TLS layer: it holds one record's worth, and refuses more until
    /// it's taken. (The end of the stream is `next_message`'s to report.)
    fn take_plaintext(&mut self) -> Result<(), CompanionError> {
        let mut buf = [0u8; 16 * 1024];
        while let Ok(n) = self.conn.reader().read(&mut buf) {
            if n == 0 {
                break;
            }
            self.frames.push(&buf[..n])?;
        }
        Ok(())
    }

    /// Waits up to `timeout` for the next message, reading the socket on
    /// this thread (while setting up, before the connection's threads).
    pub(crate) fn recv(&mut self, timeout: Duration) -> Result<ToPhone, CompanionError> {
        let end = Instant::now() + timeout;
        loop {
            if let Some(m) = self.next_message()? {
                return Ok(m);
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(CompanionError::TimedOut);
            }
            self.sock.set_read_timeout(Some(left)).map_err(lost)?;
            let mut buf = [0u8; 16 * 1024];
            let n = match self.sock.read(&mut buf) {
                Ok(0) => {
                    return Err(CompanionError::Unreachable {
                        message: "the Mac closed the connection".into(),
                    });
                }
                Ok(n) => n,
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    return Err(CompanionError::TimedOut);
                }
                Err(e) => return Err(lost(e)),
            };
            self.feed(&buf[..n])?;
        }
    }

    /// Ends the connection politely, then for good.
    pub(crate) fn close(&mut self) {
        self.conn.send_close_notify();
        let _ = self.flush();
        let _ = self.sock.shutdown(Shutdown::Both);
    }
}

pub(crate) fn lost(e: std::io::Error) -> CompanionError {
    CompanionError::Unreachable {
        message: e.to_string(),
    }
}

/// The invite's or the paired Mac's addresses, as socket addresses: each
/// exactly as Rust writes it (as the invite has them), at most eight.
pub(crate) fn addresses(texts: &[String]) -> Vec<SocketAddr> {
    texts
        .iter()
        .filter_map(|t| t.parse::<SocketAddr>().ok())
        .take(oxide_companion_proto::pairing::MAX_ADDRS)
        .collect()
}
