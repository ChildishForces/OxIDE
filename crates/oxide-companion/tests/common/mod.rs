//! A Mac and a phone over loopback: the companion as the workbench would
//! run it, and a test phone speaking the protocol with software keys.

#![allow(dead_code)]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use oxide_companion::proto::act::{self, Act, ActKind};
use oxide_companion::proto::frame::{FrameReader, decode, encode};
use oxide_companion::proto::msg::{
    ChoiceKind, Entry, EntryBody, PermissionChoice, Scopes, SessionRef, SessionState,
    SessionSummary, ToMac, ToPhone,
};
use oxide_companion::proto::pairing::{self, Invite};
use oxide_companion::proto::tls::{self, P256Key, Peer, SoftwareKey};
use oxide_companion::{Companion, Config, DeviceId, Event, Limits, MemoryKey, ProjectScope};
use rustls::{ClientConnection, StreamOwned};

pub const WAIT: Duration = Duration::from_secs(5);

pub fn temp_dir() -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "oxide-companion-test-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub struct Mac {
    pub c: Companion,
    pub dir: PathBuf,
    pub keys: Arc<MemoryKey>,
    backlog: Mutex<Vec<Event>>,
}

impl Mac {
    pub fn start(limits: Limits) -> Self {
        Self::start_in(temp_dir(), Arc::new(MemoryKey::new()), limits)
    }

    pub fn start_in(dir: PathBuf, keys: Arc<MemoryKey>, limits: Limits) -> Self {
        let c = Companion::start(
            Config {
                mac_name: "Test Mac".into(),
                listen: vec!["127.0.0.1:0".parse().unwrap()],
                data_dir: dir.clone(),
                limits,
            },
            &*keys,
            || {},
        )
        .expect("start");
        Self {
            c,
            dir,
            keys,
            backlog: Mutex::new(Vec::new()),
        }
    }

    pub fn addr(&self) -> SocketAddr {
        self.c.local_addrs()[0]
    }

    /// The first event (seen or still to come) that `f` picks, removed.
    pub fn expect<T>(&self, what: &str, f: impl Fn(&Event) -> Option<T>) -> T {
        let end = Instant::now() + WAIT;
        loop {
            {
                let mut b = self.backlog.lock().unwrap();
                b.extend(self.c.take_events());
                if let Some(i) = b.iter().position(|e| f(e).is_some()) {
                    return f(&b.remove(i)).unwrap();
                }
            }
            assert!(Instant::now() < end, "no event: {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Whether `f` picks any event within `within`.
    pub fn sees(&self, within: Duration, f: impl Fn(&Event) -> bool) -> bool {
        let end = Instant::now() + within;
        loop {
            {
                let mut b = self.backlog.lock().unwrap();
                b.extend(self.c.take_events());
                if b.iter().any(&f) {
                    return true;
                }
            }
            if Instant::now() >= end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    pub fn device(&self, id: DeviceId) -> oxide_companion::Device {
        self.c.devices().into_iter().find(|d| d.id == id).unwrap()
    }

    /// Waits until the device's state satisfies `f`.
    pub fn wait_device(&self, id: DeviceId, f: impl Fn(&oxide_companion::Device) -> bool) {
        let end = Instant::now() + WAIT;
        while !f(&self.device(id)) {
            assert!(Instant::now() < end, "the device never got there");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

pub struct Phone {
    pub stream: StreamOwned<ClientConnection, TcpStream>,
    frames: FrameReader,
    pub channel: Arc<SoftwareKey>,
    pub act: Arc<SoftwareKey>,
    pub peer: Peer,
    pub mac: [u8; 32],
}

pub fn new_keys() -> (Arc<SoftwareKey>, Arc<SoftwareKey>) {
    (
        Arc::new(SoftwareKey::generate()),
        Arc::new(SoftwareKey::generate()),
    )
}

impl Phone {
    /// Connects and finishes the handshake as the phone sees it (TLS 1.3:
    /// the Mac may still refuse its key after).
    pub fn connect(
        addr: SocketAddr,
        mac: [u8; 32],
        channel: Arc<SoftwareKey>,
        act: Arc<SoftwareKey>,
    ) -> Result<Self, String> {
        let config = tls::client_config(channel.clone() as Arc<dyn P256Key>, mac)
            .map_err(|e| e.to_string())?;
        let mut conn = ClientConnection::new(Arc::new(config), tls::server_name())
            .map_err(|e| e.to_string())?;
        let mut tcp = TcpStream::connect(addr).map_err(|e| e.to_string())?;
        tcp.set_read_timeout(Some(WAIT)).unwrap();
        while conn.is_handshaking() {
            conn.complete_io(&mut tcp).map_err(|e| e.to_string())?;
        }
        let peer = tls::peer(&conn).map_err(|e| e.to_string())?;
        Ok(Self {
            stream: StreamOwned::new(conn, tcp),
            frames: FrameReader::new(),
            channel,
            act,
            peer,
            mac,
        })
    }

    pub fn device_id(&self) -> DeviceId {
        DeviceId(tls::fingerprint(&tls::spki(&self.channel.point())))
    }

    pub fn send(&mut self, m: &ToMac) -> Result<(), String> {
        self.stream
            .write_all(&encode(m).unwrap())
            .and_then(|_| self.stream.flush())
            .map_err(|e| e.to_string())
    }

    pub fn raw(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.stream
            .write_all(bytes)
            .and_then(|_| self.stream.flush())
            .map_err(|e| e.to_string())
    }

    pub fn recv(&mut self) -> Result<ToPhone, String> {
        let mut buf = [0u8; 16384];
        loop {
            if let Some(f) = self.frames.next_frame().map_err(|e| e.to_string())? {
                return decode(&f).map_err(|e| e.to_string());
            }
            let n = self.stream.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                return Err("closed".into());
            }
            self.frames.push(&buf[..n]).map_err(|e| e.to_string())?;
        }
    }

    /// The next message `f` picks, skipping others (session updates).
    pub fn recv_until<T>(&mut self, f: impl Fn(&ToPhone) -> Option<T>) -> T {
        loop {
            let m = self.recv().expect("a message");
            if let Some(t) = f(&m) {
                return t;
            }
        }
    }

    pub fn hello(&mut self) -> Result<ToPhone, String> {
        self.send(&ToMac::Hello {
            min: oxide_companion::proto::PROTOCOL,
            max: oxide_companion::proto::PROTOCOL,
        })?;
        self.recv()
    }

    /// The pairing message for `invite`'s secret, over this connection.
    pub fn pair_msg(&self, secret: &[u8; 16], name: &str) -> ToMac {
        let channel = tls::spki(&self.channel.point());
        let act_key = tls::spki(&self.act.point());
        ToMac::Pair {
            name: name.into(),
            proof: pairing::proof(secret, &self.peer.proof_exporter, &channel, &act_key),
            act_key,
        }
    }

    pub fn nonce(&mut self) -> [u8; 16] {
        self.send(&ToMac::NonceRequest {}).unwrap();
        self.recv_until(|m| match m {
            ToPhone::Nonce { nonce, .. } => Some(*nonce),
            _ => None,
        })
    }

    /// Signs and sends an act with a fresh nonce.
    pub fn act(&mut self, id: u64, session: Option<SessionRef>, kind: ActKind) -> Act {
        let nonce = self.nonce();
        let a = Act {
            id,
            nonce,
            session,
            kind,
        };
        let signed = act::sign(&*self.act, a.clone(), &self.mac, &self.device_id().0).unwrap();
        self.send(&ToMac::Act { act: signed }).unwrap();
        a
    }

    /// The answer to act `id`: `Ok` if done, the refusal if not.
    pub fn act_result(&mut self, id: u64) -> Result<(), oxide_companion::proto::msg::Refusal> {
        self.recv_until(|m| match m {
            ToPhone::ActDone { id: i, .. } if *i == id => Some(Ok(())),
            ToPhone::ActRefused { id: i, reason } if *i == id => Some(Err(reason.clone())),
            _ => None,
        })
    }
}

/// Pairs a phone with the scopes given; the phone stays connected.
pub fn pair(mac: &Mac, scopes: Scopes, projects: ProjectScope) -> Phone {
    let invite = mac.c.start_pairing().unwrap();
    let (channel, act) = new_keys();
    pair_with(mac, &invite, channel, act, scopes, projects)
}

pub fn pair_with(
    mac: &Mac,
    invite: &Invite,
    channel: Arc<SoftwareKey>,
    act: Arc<SoftwareKey>,
    scopes: Scopes,
    projects: ProjectScope,
) -> Phone {
    let mut p = Phone::connect(invite.addrs[0], invite.mac, channel, act).unwrap();
    assert!(matches!(
        p.hello().unwrap(),
        ToPhone::Welcome { scopes, .. } if scopes == Scopes::default()
    ));
    let m = p.pair_msg(&invite.secret, "Test Phone");
    p.send(&m).unwrap();
    let (pairing, code) = mac.expect("pairing request", |e| match e {
        Event::PairingRequest { pairing, code, .. } => Some((*pairing, *code)),
        _ => None,
    });
    assert_eq!(code, p.peer.code, "both screens show the same code");
    mac.c.approve_pairing(pairing, scopes, projects).unwrap();
    assert_eq!(p.recv().unwrap(), ToPhone::Paired { scopes });
    p
}

/// Connects a paired phone again and says hello.
pub fn reconnect(mac: &Mac, p: &Phone) -> Phone {
    let mut q = Phone::connect(mac.addr(), p.mac, p.channel.clone(), p.act.clone()).unwrap();
    assert!(matches!(q.hello().unwrap(), ToPhone::Welcome { .. }));
    q
}

pub fn all_scopes() -> Scopes {
    Scopes {
        watch: true,
        answer: true,
        prompt: true,
        modes: true,
        always: true,
    }
}

pub fn session(project: &str, id: &str) -> SessionRef {
    SessionRef {
        project: project.into(),
        session: id.into(),
    }
}

pub fn summary(project: &str, id: &str, title: &str) -> SessionSummary {
    SessionSummary {
        id: session(project, id),
        project_name: format!("Project {project}"),
        agent: "Agent".into(),
        title: title.into(),
        state: SessionState::Waiting,
        waiting: 1,
        updated: 1,
    }
}

pub fn permission(id: u64, request: &str) -> Entry {
    Entry {
        id,
        body: EntryBody::Permission {
            request: request.into(),
            title: "Run tests".into(),
            options: vec![
                PermissionChoice {
                    id: "once".into(),
                    name: "Allow".into(),
                    kind: ChoiceKind::AllowOnce,
                },
                PermissionChoice {
                    id: "always".into(),
                    name: "Allow Always".into(),
                    kind: ChoiceKind::AllowAlways,
                },
            ],
            answered: None,
        },
    }
}

pub fn quick() -> Limits {
    Limits {
        auto_off: None,
        ..Limits::default()
    }
}
