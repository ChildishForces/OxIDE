//! The core against a real Mac side (`oxide_companion::Companion`) over
//! loopback, with real TLS and software keys in place of the enclave's.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use oxide_companion::proto::msg as pm;
use oxide_companion::proto::tls::{P256Key, SoftwareKey};
use oxide_companion::{Companion, Config, Event, Limits, MemoryKey, ProjectScope, RevocationState};

use crate::session::Timing;
use crate::*;

const WAIT: Duration = Duration::from_secs(5);

// --- The Mac ---------------------------------------------------------------

struct Mac {
    c: Companion,
    backlog: Mutex<Vec<Event>>,
}

fn temp_dir() -> std::path::PathBuf {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static N: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "oxide-companion-client-test-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

impl Mac {
    fn start(limits: Limits) -> Self {
        let keys = MemoryKey::new();
        let c = Companion::start(
            Config {
                mac_name: "Test Mac".into(),
                listen: vec!["127.0.0.1:0".parse().unwrap()],
                data_dir: temp_dir(),
                limits,
            },
            &keys,
            || {},
        )
        .expect("start");
        Self {
            c,
            backlog: Mutex::new(Vec::new()),
        }
    }

    fn expect<T>(&self, what: &str, f: impl Fn(&Event) -> Option<T>) -> T {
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
}

fn quick() -> Limits {
    Limits {
        auto_off: None,
        ..Limits::default()
    }
}

// --- The phone's keys and listeners ----------------------------------------

/// A software key standing in for the enclave's; `refuse` makes it act
/// as if the user canceled Face ID.
#[derive(Clone)]
struct TestKey {
    key: Arc<SoftwareKey>,
    refuse: Arc<Mutex<bool>>,
}

impl TestKey {
    fn new() -> Self {
        Self {
            key: Arc::new(SoftwareKey::generate()),
            refuse: Arc::new(Mutex::new(false)),
        }
    }
}

impl EnclaveKey for TestKey {
    fn point(&self) -> Vec<u8> {
        self.key.point().to_vec()
    }

    fn sign(&self, message: Vec<u8>) -> Result<Vec<u8>, KeyError> {
        if *self.refuse.lock().unwrap() {
            return Err(KeyError::Canceled);
        }
        P256Key::sign(&*self.key, &message).map_err(|message| KeyError::Failed { message })
    }
}

struct Codes(Mutex<Sender<String>>);

impl PairingListener for Codes {
    fn code(&self, code: String, mac_name: String) {
        assert_eq!(mac_name, "Test Mac");
        let _ = self.0.lock().unwrap().send(code);
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Heard {
    Projects(Vec<ProjectSummary>),
    Asks(Vec<Ask>),
    Previews(Vec<Preview>),
    Picture(u64, Vec<u8>),
    Files(Vec<OpenedFile>),
    File(u64, FileText),
    Thumbnail(SessionRef, u64, Vec<u8>),
    MediaRange(SessionRef, u64, u64, u64, Vec<u8>),
    Choices(SessionRef, Option<Choices>, Option<Choices>),
    Queue(SessionRef, Vec<QueuedPrompt>, u32),
    Sessions(Vec<SessionSummary>),
    Changed(SessionSummary),
    Transcript(SessionRef, Vec<Entry>, bool, bool),
    Entry(SessionRef, Entry),
    Act(u64, ActOutcome),
    Revoked,
    Closed(CloseReason),
}

struct Ears {
    tx: Mutex<Sender<Heard>>,
    /// What `revoked` answers: whether the cache was erased.
    erased: bool,
}

impl ConnectionListener for Ears {
    fn projects(&self, projects: Vec<ProjectSummary>) {
        self.hear(Heard::Projects(projects));
    }
    fn asks(&self, asks: Vec<Ask>) {
        self.hear(Heard::Asks(asks));
    }
    fn previews(&self, previews: Vec<Preview>) {
        self.hear(Heard::Previews(previews));
    }
    fn picture(&self, id: u64, data: Vec<u8>) {
        self.hear(Heard::Picture(id, data));
    }
    fn files(&self, files: Vec<OpenedFile>) {
        self.hear(Heard::Files(files));
    }
    fn file(&self, id: u64, text: FileText) {
        self.hear(Heard::File(id, text));
    }
    fn thumbnail(&self, session: SessionRef, media: u64, data: Vec<u8>) {
        self.hear(Heard::Thumbnail(session, media, data));
    }
    fn media_range(&self, session: SessionRef, media: u64, offset: u64, size: u64, data: Vec<u8>) {
        self.hear(Heard::MediaRange(session, media, offset, size, data));
    }
    fn choices(&self, session: SessionRef, model: Option<Choices>, mode: Option<Choices>) {
        self.hear(Heard::Choices(session, model, mode));
    }
    fn queue(&self, session: SessionRef, prompts: Vec<QueuedPrompt>, more: u32) {
        self.hear(Heard::Queue(session, prompts, more));
    }
    fn sessions(&self, sessions: Vec<SessionSummary>) {
        self.hear(Heard::Sessions(sessions));
    }
    fn session_changed(&self, summary: SessionSummary) {
        self.hear(Heard::Changed(summary));
    }
    fn transcript(&self, session: SessionRef, entries: Vec<Entry>, first: bool, last: bool) {
        self.hear(Heard::Transcript(session, entries, first, last));
    }
    fn entry(&self, session: SessionRef, entry: Entry) {
        self.hear(Heard::Entry(session, entry));
    }
    fn act_result(&self, id: u64, outcome: ActOutcome) {
        self.hear(Heard::Act(id, outcome));
    }
    fn revoked(&self) -> bool {
        self.hear(Heard::Revoked);
        self.erased
    }
    fn closed(&self, reason: CloseReason) {
        self.hear(Heard::Closed(reason));
    }
}

impl Ears {
    fn hear(&self, h: Heard) {
        let _ = self.tx.lock().unwrap().send(h);
    }
}

fn ears() -> (Box<Ears>, Receiver<Heard>) {
    let (tx, rx) = mpsc::channel();
    (
        Box::new(Ears {
            tx: Mutex::new(tx),
            erased: true,
        }),
        rx,
    )
}

/// The next thing heard that `f` picks, skipping others.
fn hear<T>(rx: &Receiver<Heard>, f: impl Fn(&Heard) -> Option<T>) -> T {
    let end = Instant::now() + WAIT;
    loop {
        let left = end.saturating_duration_since(Instant::now());
        let h = rx.recv_timeout(left).expect("heard nothing in time");
        if let Some(t) = f(&h) {
            return t;
        }
    }
}

// --- Pairing ---------------------------------------------------------------

struct Paired {
    mac: PairedMac,
    channel: TestKey,
    act: TestKey,
}

/// Pairs through the core, approving on the Mac with `scopes` once the
/// codes match.
fn pair(mac: &Mac, scopes: pm::Scopes) -> Paired {
    let invite = mac.c.start_pairing().unwrap().to_text();
    let (channel, act) = (TestKey::new(), TestKey::new());
    let (tx, rx) = mpsc::channel();
    let pairing = Pairing::new(invite).unwrap();
    let (c, a) = (channel.clone(), act.clone());
    let p = pairing.clone();
    let run = std::thread::spawn(move || {
        p.run(
            "Test Phone".into(),
            Box::new(c),
            Box::new(a),
            Box::new(Codes(Mutex::new(tx))),
        )
    });
    let (ticket, code) = mac.expect("pairing request", |e| match e {
        Event::PairingRequest { pairing, code, .. } => Some((*pairing, *code)),
        _ => None,
    });
    let shown = rx.recv_timeout(WAIT).unwrap();
    assert_eq!(
        shown,
        oxide_companion::proto::pairing::format_code(code),
        "both screens show the same code"
    );
    mac.c
        .approve_pairing(ticket, scopes, ProjectScope::All)
        .unwrap();
    let paired = run.join().unwrap().expect("paired");
    assert_eq!(paired.fingerprint, mac.c.fingerprint().to_vec());
    assert_eq!(paired.name, "Test Mac");
    assert_eq!(paired.scopes, scopes.into());
    Paired {
        mac: paired,
        channel,
        act,
    }
}

fn connect(p: &Paired) -> (Arc<Connection>, Receiver<Heard>) {
    let (ears, rx) = ears();
    let c = Connection::connect(
        p.mac.clone(),
        Box::new(p.channel.clone()),
        Box::new(p.act.clone()),
        ears,
    )
    .expect("connected");
    (c, rx)
}

#[test]
fn pairing_shows_the_macs_code_and_ends_paired() {
    let mac = Mac::start(quick());
    let p = pair(&mac, pm::Scopes::DEFAULT);
    assert_eq!(p.mac.addresses, vec![mac.c.local_addrs()[0].to_string()]);
    // The device the Mac now knows has this phone's channel key.
    let fp = key_fingerprint(p.channel.point()).unwrap();
    assert!(mac.c.devices().iter().any(|d| d.id.0.to_vec() == fp));
}

#[test]
fn a_refused_pairing_says_so() {
    let mac = Mac::start(quick());
    let invite = mac.c.start_pairing().unwrap().to_text();
    let (tx, _rx) = mpsc::channel();
    let pairing = Pairing::new(invite).unwrap();
    let p = pairing.clone();
    let run = std::thread::spawn(move || {
        p.run(
            "Test Phone".into(),
            Box::new(TestKey::new()),
            Box::new(TestKey::new()),
            Box::new(Codes(Mutex::new(tx))),
        )
    });
    let ticket = mac.expect("pairing request", |e| match e {
        Event::PairingRequest { pairing, .. } => Some(*pairing),
        _ => None,
    });
    mac.c.refuse_pairing(ticket);
    let r = run.join().unwrap();
    assert_eq!(r, Err(CompanionError::Refused));
}

#[test]
fn canceling_pairing_ends_it() {
    let mac = Mac::start(quick());
    let invite = mac.c.start_pairing().unwrap().to_text();
    let (tx, rx) = mpsc::channel();
    let pairing = Pairing::new(invite).unwrap();
    let p = pairing.clone();
    let run = std::thread::spawn(move || {
        p.run(
            "Test Phone".into(),
            Box::new(TestKey::new()),
            Box::new(TestKey::new()),
            Box::new(Codes(Mutex::new(tx))),
        )
    });
    // Waiting for Approve: cancel.
    rx.recv_timeout(WAIT).unwrap();
    pairing.cancel();
    assert_eq!(run.join().unwrap(), Err(CompanionError::Canceled));
}

#[test]
fn invites_are_read_strictly() {
    assert!(matches!(
        parse_invite("https://example.com".into()),
        Err(CompanionError::BadInvite { .. })
    ));
    let mac = Mac::start(quick());
    let invite = mac.c.start_pairing().unwrap();
    // Pasted with a line break around it: fine.
    let info = parse_invite(format!("  {}\n", invite.to_text())).unwrap();
    assert_eq!(info.mac_fingerprint, invite.mac.to_vec());
    assert_eq!(info.addresses, vec![invite.addrs[0].to_string()]);
    // Expired long ago.
    let mut old = invite.clone();
    old.expires = 1000;
    assert_eq!(parse_invite(old.to_text()), Err(CompanionError::Expired));
    assert!(matches!(
        Pairing::new(old.to_text()),
        Err(CompanionError::Expired)
    ));
}

#[test]
fn a_bad_key_from_the_app_is_refused() {
    struct Short;
    impl EnclaveKey for Short {
        fn point(&self) -> Vec<u8> {
            vec![4; 33]
        }
        fn sign(&self, _: Vec<u8>) -> Result<Vec<u8>, KeyError> {
            Err(KeyError::Canceled)
        }
    }
    let mac = Mac::start(quick());
    let pairing = Pairing::new(mac.c.start_pairing().unwrap().to_text()).unwrap();
    let (tx, _rx) = mpsc::channel();
    let r = pairing.run(
        "Phone".into(),
        Box::new(Short),
        Box::new(TestKey::new()),
        Box::new(Codes(Mutex::new(tx))),
    );
    assert!(matches!(r, Err(CompanionError::Key { .. })), "{r:?}");
}

// --- Connections -------------------------------------------------------------

/// A Mac that answers one `Hello` with `answer`, as one of another version
/// does: its address and its key's fingerprint.
fn answering(answer: pm::ToPhone) -> (std::net::SocketAddr, [u8; 32]) {
    use oxide_companion::proto::{frame, tls};
    use std::io::{Read, Write};
    let key = Arc::new(SoftwareKey::generate());
    let fingerprint = tls::fingerprint(&tls::spki(&key.point()));
    let config = tls::server_config(key, None).unwrap();
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    std::thread::spawn(move || {
        let (tcp, _) = l.accept().unwrap();
        let tls = rustls::ServerConnection::new(Arc::new(config)).unwrap();
        let mut s = rustls::StreamOwned::new(tls, tcp);
        let mut len = [0; 4];
        s.read_exact(&mut len).unwrap();
        let mut body = vec![0; u32::from_be_bytes(len) as usize];
        s.read_exact(&mut body).unwrap();
        assert!(matches!(
            frame::decode::<pm::ToMac>(&body),
            Ok(pm::ToMac::Hello { .. })
        ));
        s.write_all(&frame::encode(&answer).unwrap()).unwrap();
        s.flush().unwrap();
        // Until the phone closes.
        let _ = s.read(&mut len);
    });
    (addr, fingerprint)
}

#[test]
fn a_mac_of_another_version_is_said_to_be_one() {
    let refused = pm::ToPhone::Bye {
        reason: pm::ByeReason::ProtocolError,
    };
    let other = |protocol| pm::ToPhone::Welcome {
        protocol,
        mac: "Test Mac".into(),
        scopes: pm::Scopes::default(),
    };
    let ours = oxide_companion::proto::PROTOCOL;
    for (answer, said) in [
        // Before protocol 14, a Mac only refused.
        (refused, CompanionError::MacTooOld),
        (other(ours - 1), CompanionError::MacTooOld),
        (other(ours + 1), CompanionError::MacTooNew),
    ] {
        let (addr, fingerprint) = answering(answer.clone());
        let (ears, _rx) = ears();
        let r = Connection::connect(
            PairedMac {
                fingerprint: fingerprint.to_vec(),
                name: "Test Mac".into(),
                addresses: vec![addr.to_string()],
                scopes: pm::Scopes::DEFAULT.into(),
            },
            Box::new(TestKey::new()),
            Box::new(TestKey::new()),
            ears,
        );
        assert_eq!(r.err().as_ref(), Some(&said), "{answer:?}");

        let (addr, fingerprint) = answering(answer.clone());
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let invite = oxide_companion::proto::Invite::new(fingerprint, vec![addr], now).unwrap();
        let (tx, _codes) = mpsc::channel();
        let r = Pairing::new(invite.to_text()).unwrap().run(
            "Test Phone".into(),
            Box::new(TestKey::new()),
            Box::new(TestKey::new()),
            Box::new(Codes(Mutex::new(tx))),
        );
        assert_eq!(r, Err(said), "{answer:?}");
    }
}

/// A newer Mac's entry of a kind this app doesn't know keeps its place,
/// saying what to do.
#[test]
fn an_entry_of_a_kind_unknown_here_says_to_update() {
    let e = Entry::from(pm::Entry {
        id: 3,
        body: pm::EntryBody::Unknown,
    });
    assert_eq!(e.id, 3);
    assert!(matches!(e.body, EntryBody::Notice { text } if text.contains("Update this app")));
}

#[test]
fn another_key_at_the_address_is_not_the_mac() {
    let mac = Mac::start(quick());
    let mut p = pair(&mac, pm::Scopes::DEFAULT);
    p.mac.fingerprint = vec![7; 32];
    let (ears, _rx) = ears();
    let r = Connection::connect(
        p.mac.clone(),
        Box::new(p.channel.clone()),
        Box::new(p.act.clone()),
        ears,
    );
    assert!(matches!(r, Err(CompanionError::WrongMac)), "{:?}", r.err());
}

#[test]
fn the_addresses_are_tried_in_order() {
    let mac = Mac::start(quick());
    let mut p = pair(&mac, pm::Scopes::DEFAULT);
    // A port nobody listens on first.
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let dead = closed.local_addr().unwrap().to_string();
    drop(closed);
    p.mac.addresses.insert(0, dead);
    let (c, _rx) = connect(&p);
    assert_eq!(c.address(), mac.c.local_addrs()[0].to_string());
    assert_eq!(c.mac_name(), "Test Mac");
    assert_eq!(c.scopes(), pm::Scopes::DEFAULT.into());
}

fn summary(project: &str, id: &str) -> pm::SessionSummary {
    pm::SessionSummary {
        id: pm::SessionRef {
            project: project.into(),
            session: id.into(),
        },
        project_name: "Project".into(),
        agent: "Agent".into(),
        title: "Fix the tests".into(),
        state: pm::SessionState::Waiting,
        waiting: 1,
        updated: 1,
    }
}

fn permission(id: u64, request: &str) -> pm::Entry {
    pm::Entry {
        id,
        body: pm::EntryBody::Permission {
            request: request.into(),
            title: "Run tests".into(),
            options: vec![
                pm::PermissionChoice {
                    id: "once".into(),
                    name: "Allow".into(),
                    kind: pm::ChoiceKind::AllowOnce,
                },
                pm::PermissionChoice {
                    id: "always".into(),
                    name: "Allow Always".into(),
                    kind: pm::ChoiceKind::AllowAlways,
                },
            ],
            answered: None,
        },
    }
}

/// Connected and following session p/s, whose transcript has a card.
fn watching(mac: &Mac, scopes: pm::Scopes) -> (Arc<Connection>, Receiver<Heard>, SessionRef) {
    mac.c.set_sessions(vec![summary("p", "s")]);
    let p = pair(mac, scopes);
    let (c, rx) = connect(&p);
    c.list_sessions();
    let list = hear(&rx, |h| match h {
        Heard::Sessions(s) => Some(s.clone()),
        _ => None,
    });
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].title, "Fix the tests");
    assert_eq!(list[0].state, SessionState::Waiting);
    let s = list[0].id.clone();
    c.open(s.clone());
    mac.expect("interest", |e| match e {
        Event::Interest { sessions } if !sessions.is_empty() => Some(()),
        _ => None,
    });
    mac.c
        .set_transcript(s.clone().into(), vec![permission(1, "r1")]);
    let (entries, first, last) = hear(&rx, |h| match h {
        Heard::Transcript(_, e, f, l) => Some((e.clone(), *f, *l)),
        _ => None,
    });
    assert!(first && last);
    assert!(matches!(&entries[0].body, EntryBody::Permission { request, .. } if request == "r1"));
    (c, rx, s)
}

#[test]
fn sessions_transcripts_and_their_changes_arrive() {
    let mac = Mac::start(quick());
    let (_c, rx, s) = watching(&mac, pm::Scopes::DEFAULT);
    mac.c.put_entry(
        s.clone().into(),
        pm::Entry {
            id: 2,
            body: pm::EntryBody::Agent {
                markdown: "**Done.** See [the docs](https://example.com).".into(),
                media: Vec::new(),
            },
        },
    );
    let e = hear(&rx, |h| match h {
        Heard::Entry(_, e) => Some(e.clone()),
        _ => None,
    });
    assert_eq!(e.id, 2);
    let mut changed = summary("p", "s");
    changed.state = pm::SessionState::Working;
    changed.waiting = 0;
    mac.c.set_sessions(vec![changed]);
    let c = hear(&rx, |h| match h {
        Heard::Changed(s) => Some(s.clone()),
        Heard::Sessions(s) => s.first().cloned(),
        _ => None,
    });
    assert_eq!(c.state, SessionState::Working);
}

/// The files agents opened are listed, and one's text comes when asked.
#[test]
fn an_opened_files_text_arrives() {
    let mac = Mac::start(quick());
    let file = |id| pm::OpenedFile {
        id,
        project: "p".into(),
        project_name: "Project p".into(),
        session: None,
        path: "src/a".into(),
        line: Some(7),
    };
    let text = oxide_companion::FileText {
        first_line: 5,
        text: Some("a\nb\n".into()),
        truncated: true,
    };
    mac.c.set_files(vec![file(3)], [(3, text)].into());
    let p = pair(&mac, pm::Scopes::DEFAULT);
    let (c, rx) = connect(&p);
    c.list_sessions();
    let listed = hear(&rx, |h| match h {
        Heard::Files(f) => Some(f.clone()),
        _ => None,
    });
    assert_eq!(listed, vec![file(3).into()]);
    let ask = |id| {
        c.get_file(id);
        hear(&rx, |h| match h {
            Heard::File(i, t) if *i == id => Some(t.clone()),
            _ => None,
        })
    };
    let got = ask(3);
    assert_eq!((got.first_line, got.truncated), (5, true));
    assert_eq!(got.text.as_deref(), Some("a\nb\n"));
    assert_eq!(ask(4).text, None, "not one that's listed");
}

/// What an open session offers is heard as it changes.
#[test]
fn a_sessions_models_and_modes_arrive() {
    let mac = Mac::start(quick());
    let (_c, rx, s) = watching(&mac, pm::Scopes::DEFAULT);
    let model = pm::Choices {
        current: "big".into(),
        name: "Big".into(),
        options: vec![pm::Choice {
            id: "small".into(),
            name: "Small".into(),
            description: Some("Quick".into()),
        }],
    };
    mac.c
        .set_choices(s.clone().into(), Some(model.clone()), None);
    let (of, got, mode) = hear(&rx, |h| match h {
        Heard::Choices(s, model, mode) => Some((s.clone(), model.clone(), mode.clone())),
        _ => None,
    });
    assert_eq!((of, got, mode), (s, Some(model.into()), None));
}

/// An open session's queue is heard, and an act on a prompt in it reaches
/// the Mac naming that prompt.
#[test]
fn a_sessions_queue_arrives_and_is_acted_on() {
    let mac = Mac::start(quick());
    let (c, rx, s) = watching(&mac, pm::Scopes::DEFAULT);
    let prompt = pm::QueuedPrompt {
        id: 1 << 41,
        text: "Then the docs".into(),
        truncated: false,
        attached: 2,
    };
    mac.c.set_queue(s.clone().into(), vec![prompt.clone()], 3);
    let got = hear(&rx, |h| match h {
        Heard::Queue(s, q, more) => Some((s.clone(), q.clone(), *more)),
        _ => None,
    });
    assert_eq!(got, (s.clone(), vec![prompt.into()], 3));
    let id = c.act(
        Some(s),
        ActKind::EditQueued {
            prompt: 1 << 41,
            text: "Then the tests".into(),
        },
    );
    let ticket = mac.expect("the act", |e| match e {
        Event::Act { ticket, act, .. } => {
            assert_eq!(
                act.kind,
                oxide_companion::proto::ActKind::EditQueued {
                    prompt: 1 << 41,
                    text: "Then the tests".into()
                }
            );
            Some(*ticket)
        }
        _ => None,
    });
    mac.c.act_done(ticket, Ok(()));
    let outcome = hear(&rx, |h| match h {
        Heard::Act(i, o) if *i == id => Some(o.clone()),
        _ => None,
    });
    assert_eq!(outcome, ActOutcome::Done { session: None });
}

/// Messages many times a TLS record's size, arriving several records to a
/// read: the connection takes them all and stays open.
#[test]
fn large_messages_arrive_and_the_connection_stays() {
    let mac = Mac::start(quick());
    let (_c, rx, s) = watching(&mac, pm::Scopes::DEFAULT);
    let text = "word ".repeat(50_000);
    for id in 10..30 {
        mac.c.put_entry(
            s.clone().into(),
            pm::Entry {
                id,
                body: pm::EntryBody::Agent {
                    markdown: text.clone(),
                    media: Vec::new(),
                },
            },
        );
    }
    for id in 10..30 {
        let e = hear(&rx, |h| match h {
            Heard::Entry(_, e) => Some(e.clone()),
            Heard::Closed(r) => panic!("closed: {r:?}"),
            _ => None,
        });
        assert_eq!(e.id, id);
        assert!(matches!(e.body, EntryBody::Agent { markdown, .. } if markdown == text));
    }
}

/// The app hears the projects first, then the sessions; a new session's
/// act comes back done with the session, whose summary came before it.
#[test]
fn a_new_session_starts_in_a_project_and_comes_back_with_its_ref() {
    let mac = Mac::start(quick());
    mac.c.set_projects(vec![pm::ProjectSummary {
        id: "p".into(),
        name: "app".into(),
        agents: vec![pm::AgentChoice {
            id: "agent".into(),
            name: "Agent".into(),
        }],
        worktrees: true,
    }]);
    let p = pair(&mac, pm::Scopes::DEFAULT);
    let (c, rx) = connect(&p);
    c.list_sessions();
    let projects = hear(&rx, |h| match h {
        Heard::Projects(p) => Some(p.clone()),
        Heard::Sessions(_) => panic!("the projects come first"),
        _ => None,
    });
    assert_eq!(
        projects,
        vec![ProjectSummary {
            id: "p".into(),
            name: "app".into(),
            agents: vec![AgentChoice {
                id: "agent".into(),
                name: "Agent".into(),
            }],
            worktrees: true,
        }]
    );
    hear(&rx, |h| {
        matches!(h, Heard::Sessions(s) if s.is_empty()).then_some(())
    });

    let id = c.act(
        None,
        ActKind::NewSession {
            project: "p".into(),
            agent: "agent".into(),
            worktree: true,
        },
    );
    let (ticket, kind) = mac.expect("act", |e| match e {
        Event::Act { ticket, act, .. } => Some((*ticket, act.kind.clone())),
        _ => None,
    });
    assert!(
        matches!(
            kind,
            oxide_companion::proto::ActKind::NewSession { worktree: true, .. }
        ),
        "{kind:?}"
    );
    mac.c.set_sessions(vec![summary("p", "new")]);
    mac.c.session_started(
        ticket,
        Ok(pm::SessionRef {
            project: "p".into(),
            session: "new".into(),
        }),
    );
    let listed = hear(&rx, |h| match h {
        Heard::Sessions(s) => Some(s.clone()),
        Heard::Act(..) => panic!("the session's summary comes first"),
        _ => None,
    });
    assert_eq!(listed[0].id.session, "new");
    let outcome = hear(&rx, |h| match h {
        Heard::Act(i, o) if *i == id => Some(o.clone()),
        _ => None,
    });
    assert_eq!(
        outcome,
        ActOutcome::Done {
            session: Some(SessionRef {
                project: "p".into(),
                session: "new".into(),
            })
        }
    );
}

#[test]
fn a_signed_act_reaches_the_mac_and_its_outcome_the_app() {
    let mac = Mac::start(quick());
    let (c, rx, s) = watching(&mac, pm::Scopes::DEFAULT);
    let id = c.act(
        Some(s.clone()),
        ActKind::Answer {
            request: "r1".into(),
            option: "once".into(),
        },
    );
    let (ticket, act) = mac.expect("act", |e| match e {
        Event::Act { ticket, act, .. } => Some((*ticket, act.clone())),
        _ => None,
    });
    assert_eq!(act.id, id);
    mac.c.act_done(ticket, Ok(()));
    let outcome = hear(&rx, |h| match h {
        Heard::Act(i, o) if *i == id => Some(o.clone()),
        _ => None,
    });
    assert_eq!(outcome, ActOutcome::Done { session: None });

    // Allow Always without the scope: refused by the Mac, said why.
    let id = c.act(
        Some(s),
        ActKind::Answer {
            request: "r1".into(),
            option: "always".into(),
        },
    );
    let outcome = hear(&rx, |h| match h {
        Heard::Act(i, o) if *i == id => Some(o.clone()),
        _ => None,
    });
    assert_eq!(
        outcome,
        ActOutcome::Refused {
            reason: Refusal::Scope {
                needed: Scope::Always
            }
        }
    );
}

#[test]
fn a_canceled_signature_sends_nothing() {
    let mac = Mac::start(quick());
    mac.c.set_sessions(vec![summary("p", "s")]);
    let p = pair(&mac, pm::Scopes::DEFAULT);
    *p.act.refuse.lock().unwrap() = true;
    let (c, rx) = connect(&p);
    let id = c.act(
        Some(SessionRef {
            project: "p".into(),
            session: "s".into(),
        }),
        ActKind::Prompt {
            text: "Carry on".into(),
            media: Vec::new(),
        },
    );
    let outcome = hear(&rx, |h| match h {
        Heard::Act(i, o) if *i == id => Some(o.clone()),
        _ => None,
    });
    assert!(matches!(outcome, ActOutcome::NotSent { .. }), "{outcome:?}");
    assert!(
        !mac.c
            .take_events()
            .iter()
            .any(|e| matches!(e, Event::Act { .. }))
    );
}

#[test]
fn a_prompts_pictures_are_uploaded_and_reach_the_mac_whole() {
    let mac = Mac::start(quick());
    let (c, rx, s) = watching(&mac, pm::Scopes::DEFAULT);
    let dir = std::env::temp_dir().join(format!("oxide-core-media-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // Over two chunks, and a small one.
    let big: Vec<u8> = (0..(pm::MAX_CHUNK * 2 + 17))
        .map(|i| (i % 253) as u8)
        .collect();
    std::fs::write(dir.join("clip.mov"), &big).unwrap();
    std::fs::write(dir.join("shot.png"), b"png bytes").unwrap();
    let file = |name: &str, media_type: &str| MediaFile {
        path: dir.join(name).to_string_lossy().into_owned(),
        name: name.into(),
        media_type: media_type.into(),
    };
    let id = c.act(
        Some(s.clone()),
        ActKind::Prompt {
            text: "Look".into(),
            media: vec![
                file("clip.mov", "video/quicktime"),
                file("shot.png", "image/png"),
            ],
        },
    );
    let (ticket, media) = mac.expect("act", |e| match e {
        Event::Act { ticket, media, .. } => Some((*ticket, media.clone())),
        _ => None,
    });
    assert_eq!(media.len(), 2);
    assert_eq!(std::fs::read(&media[0].path).unwrap(), big);
    assert_eq!(media[1].name, "shot.png");
    assert_eq!(std::fs::read(&media[1].path).unwrap(), b"png bytes");
    mac.c.act_done(ticket, Ok(()));
    let outcome = hear(&rx, |h| match h {
        Heard::Act(i, o) if *i == id => Some(o.clone()),
        _ => None,
    });
    assert_eq!(outcome, ActOutcome::Done { session: None });

    // A file that isn't there, or isn't a picture or video, isn't sent.
    for f in [
        file("gone.png", "image/png"),
        file("shot.png", "text/plain"),
    ] {
        let id = c.act(
            Some(s.clone()),
            ActKind::Prompt {
                text: String::new(),
                media: vec![f],
            },
        );
        let outcome = hear(&rx, |h| match h {
            Heard::Act(i, o) if *i == id => Some(o.clone()),
            _ => None,
        });
        assert!(matches!(outcome, ActOutcome::NotSent { .. }), "{outcome:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_invalid_act_is_not_sent() {
    let mac = Mac::start(quick());
    let (c, rx, s) = watching(&mac, pm::Scopes::DEFAULT);
    let id = c.act(
        Some(s),
        ActKind::Prompt {
            text: "   ".into(),
            media: Vec::new(),
        },
    );
    let outcome = hear(&rx, |h| match h {
        Heard::Act(i, o) if *i == id => Some(o.clone()),
        _ => None,
    });
    assert!(matches!(outcome, ActOutcome::NotSent { .. }), "{outcome:?}");
}

#[test]
fn pings_keep_a_quiet_connection_open() {
    let mac = Mac::start(Limits {
        idle: Duration::from_millis(600),
        ..quick()
    });
    let p = pair(&mac, pm::Scopes::DEFAULT);
    let (ears, rx) = ears();
    let c = Connection::connect_with(
        p.mac.clone(),
        Box::new(p.channel.clone()),
        Box::new(p.act.clone()),
        ears,
        Timing {
            ping_after: Duration::from_millis(150),
            pong_wait: Duration::from_secs(2),
            ..Timing::default()
        },
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    assert!(rx.try_recv().is_err(), "still open, nothing heard");
    c.disconnect();
    assert_eq!(
        hear(&rx, |h| match h {
            Heard::Closed(r) => Some(r.clone()),
            _ => None,
        }),
        CloseReason::Disconnected
    );
}

/// Forwards to the Mac until frozen: then, like a network the phone has
/// left, it carries nothing and closes nothing.
fn freezable(mac: String) -> (String, Arc<AtomicBool>) {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = l.local_addr().unwrap().to_string();
    let frozen = Arc::new(AtomicBool::new(false));
    let f = frozen.clone();
    std::thread::spawn(move || {
        let phone = l.accept().unwrap().0;
        let mac = TcpStream::connect(mac).unwrap();
        let ways = [
            (phone.try_clone().unwrap(), mac.try_clone().unwrap()),
            (mac, phone),
        ];
        for (mut from, mut to) in ways {
            let f = f.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                while let Ok(n @ 1..) = from.read(&mut buf) {
                    if !f.load(Ordering::SeqCst) && to.write_all(&buf[..n]).is_err() {
                        return;
                    }
                }
            });
        }
    });
    (at, frozen)
}

#[test]
fn a_check_keeps_a_live_connection_and_ends_a_dead_one() {
    let mac = Mac::start(quick());
    let p = pair(&mac, pm::Scopes::DEFAULT);
    let (at, frozen) = freezable(p.mac.addresses[0].clone());
    let (ears, rx) = ears();
    let c = Connection::connect_with(
        PairedMac {
            addresses: vec![at],
            ..p.mac.clone()
        },
        Box::new(p.channel.clone()),
        Box::new(p.act.clone()),
        ears,
        // Only a check would notice in time.
        Timing {
            check_wait: Duration::from_millis(400),
            ..Timing::default()
        },
    )
    .unwrap();
    c.check();
    std::thread::sleep(Duration::from_millis(800));
    assert!(rx.try_recv().is_err(), "answered, so still open");

    frozen.store(true, Ordering::SeqCst);
    c.check();
    let reason = hear(&rx, |h| match h {
        Heard::Closed(r) => Some(r.clone()),
        _ => None,
    });
    assert!(matches!(reason, CloseReason::Lost { .. }), "{reason:?}");
}

// --- Revocation (D-1797200935) ----------------------------------------------

fn device_id(p: &Paired) -> oxide_companion::DeviceId {
    let fp: [u8; 32] = key_fingerprint(p.channel.point())
        .unwrap()
        .try_into()
        .unwrap();
    oxide_companion::DeviceId(fp)
}

fn wait_received(mac: &Mac, id: oxide_companion::DeviceId) {
    let end = Instant::now() + WAIT;
    loop {
        let d = mac.c.devices().into_iter().find(|d| d.id == id).unwrap();
        if matches!(
            d.revocation.map(|r| r.state),
            Some(RevocationState::Received { .. })
        ) {
            return;
        }
        assert!(Instant::now() < end, "never acknowledged");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_revocation_while_connected_erases_then_acknowledges() {
    let mac = Mac::start(quick());
    let p = pair(&mac, pm::Scopes::DEFAULT);
    let (_c, rx) = connect(&p);
    mac.c.revoke(device_id(&p));
    hear(&rx, |h| (*h == Heard::Revoked).then_some(()));
    assert_eq!(
        hear(&rx, |h| match h {
            Heard::Closed(r) => Some(r.clone()),
            _ => None,
        }),
        CloseReason::Revoked { acknowledged: true }
    );
    wait_received(&mac, device_id(&p));
}

#[test]
fn a_device_revoked_while_away_hears_it_on_connecting() {
    let mac = Mac::start(quick());
    let p = pair(&mac, pm::Scopes::DEFAULT);
    let id = device_id(&p);
    mac.c.revoke(id);
    let (ears, rx) = ears();
    let r = Connection::connect(
        p.mac.clone(),
        Box::new(p.channel.clone()),
        Box::new(p.act.clone()),
        ears,
    );
    assert_eq!(
        r.err(),
        Some(CompanionError::Revoked { acknowledged: true })
    );
    hear(&rx, |h| (*h == Heard::Revoked).then_some(()));
    wait_received(&mac, id);
}

#[test]
fn no_acknowledgment_until_the_cache_is_erased() {
    let mac = Mac::start(Limits {
        revoked_ack_wait: Duration::from_millis(300),
        ..quick()
    });
    let p = pair(&mac, pm::Scopes::DEFAULT);
    let id = device_id(&p);
    mac.c.revoke(id);
    let (tx, _rx) = mpsc::channel();
    let r = Connection::connect(
        p.mac.clone(),
        Box::new(p.channel.clone()),
        Box::new(p.act.clone()),
        Box::new(Ears {
            tx: Mutex::new(tx),
            erased: false,
        }),
    );
    assert_eq!(
        r.err(),
        Some(CompanionError::Revoked {
            acknowledged: false
        })
    );
    std::thread::sleep(Duration::from_millis(400));
    let d = mac.c.devices().into_iter().find(|d| d.id == id).unwrap();
    assert!(matches!(
        d.revocation.map(|r| r.state),
        Some(RevocationState::Sent { .. })
    ));
}

// --- The cache -----------------------------------------------------------------

#[test]
fn the_cache_reads_back_what_it_wrote_and_nothing_else() {
    let entries: Vec<Entry> = vec![
        permission(1, "r1").into(),
        Entry {
            id: 2,
            body: EntryBody::Diff {
                path: "src/main.rs".into(),
                patch: "-a\n+b\n".into(),
                truncated: false,
            },
        },
        Entry {
            id: 3,
            body: EntryBody::User {
                text: "Look".into(),
                media: vec![EntryMedia {
                    id: u64::MAX,
                    name: "shot.png".into(),
                    video: false,
                }],
                files: vec!["main.rs".into(), "lib.rs:3-9".into()],
            },
        },
        // What an agent showed (D-1797660549) is kept too.
        Entry {
            id: 4,
            body: EntryBody::Agent {
                markdown: String::new(),
                media: vec![EntryMedia {
                    id: 9,
                    name: "run.mov".into(),
                    video: true,
                }],
            },
        },
    ];
    let bytes = encode_transcript(entries.clone()).unwrap();
    assert_eq!(decode_transcript(bytes.clone()).unwrap(), entries);
    // Another version, an unknown field, a bad entry: refused.
    let s = String::from_utf8(bytes).unwrap();
    assert!(decode_transcript(s.replace("\"v\":1", "\"v\":2").into_bytes()).is_err());
    assert!(decode_transcript(s.replace("\"v\":1", "\"v\":1,\"x\":0").into_bytes()).is_err());
    assert!(decode_transcript(s.replace("\"r1\"", "\"\"").into_bytes()).is_err());
    assert!(
        encode_transcript(vec![Entry {
            id: 3,
            body: EntryBody::User {
                text: "nul\0".into(),
                media: Vec::new(),
                files: Vec::new(),
            }
        }])
        .is_err()
    );
}

#[test]
fn fingerprints_read_in_groups() {
    assert_eq!(
        format_fingerprint(vec![0xAB, 0xCD, 0x01, 0x02, 0x03]),
        "ABCD 0102 03"
    );
}

#[test]
fn an_ask_arrives_whole_and_its_answer_reaches_the_mac() {
    let mac = Mac::start(quick());
    mac.c.set_asks(vec![pm::Ask {
        id: "a1".into(),
        project: "p".into(),
        project_name: "Project p".into(),
        session: None,
        title: "Run?".into(),
        text: "An MCP client wants to run:".into(),
        details: vec![pm::AskDetail {
            label: "Command".into(),
            text: "make test".into(),
        }],
        allow: Some("Run".into()),
        refuse: Some("Cancel".into()),
    }]);
    let p = pair(&mac, pm::Scopes::DEFAULT);
    let (c, rx) = connect(&p);
    c.list_sessions();
    let asks = hear(&rx, |h| match h {
        Heard::Asks(a) => Some(a.clone()),
        _ => None,
    });
    assert_eq!(asks.len(), 1);
    assert_eq!(asks[0].details[0].text, "make test");
    assert_eq!(asks[0].allow.as_deref(), Some("Run"));
    let id = c.act(
        None,
        ActKind::AnswerAsk {
            project: asks[0].project.clone(),
            ask: asks[0].id.clone(),
            allow: true,
        },
    );
    let ticket = mac.expect("act", |e| match e {
        Event::Act { ticket, act, .. } => {
            assert!(matches!(
                &act.kind,
                oxide_companion::proto::act::ActKind::AnswerAsk { ask, allow: true, .. } if ask == "a1"
            ));
            Some(*ticket)
        }
        _ => None,
    });
    mac.c.act_done(ticket, Ok(()));
    let outcome = hear(&rx, |h| match h {
        Heard::Act(i, o) if *i == id => Some(o.clone()),
        _ => None,
    });
    assert!(matches!(outcome, ActOutcome::Done { .. }));
}

/// A message's picture comes when asked for, and says when there's none.
#[test]
fn a_messages_picture_arrives() {
    let mac = Mac::start(quick());
    let (c, rx, s) = watching(&mac, pm::Scopes::DEFAULT);
    mac.c.put_entry(
        s.clone().into(),
        pm::Entry {
            id: 2,
            body: pm::EntryBody::User {
                text: "Look\n\n📎 `main.rs`".into(),
                media: vec![pm::EntryMedia {
                    id: 7,
                    name: "shot.png".into(),
                    video: false,
                }],
            },
        },
    );
    let media = hear(&rx, |h| match h {
        Heard::Entry(
            _,
            Entry {
                body: EntryBody::User { text, media, files },
                ..
            },
        ) => {
            // What's attached comes apart from the text.
            assert_eq!((text.as_str(), files.join("|")), ("Look", "main.rs".into()));
            media.first().cloned()
        }
        _ => None,
    });
    assert_eq!(media.name, "shot.png");
    let got = || {
        hear(&rx, |h| match h {
            Heard::Thumbnail(of, id, data) if *of == s => Some((*id, data.clone())),
            _ => None,
        })
    };
    c.get_thumbnail(s.clone(), media.id);
    mac.expect("thumbnail", |e| match e {
        Event::ThumbnailWanted { media: 7, .. } => Some(()),
        _ => None,
    });
    mac.c.set_thumbnail(s.clone().into(), 7, vec![1, 2, 3]);
    assert_eq!(got(), (7, vec![1, 2, 3]));
    c.get_thumbnail(s.clone(), 8);
    assert_eq!(got(), (8, Vec::new()));
}

/// A message's video comes in the ranges asked for, with its size, and
/// says when there's none.
#[test]
fn a_messages_video_arrives_in_ranges() {
    let mac = Mac::start(quick());
    let (c, rx, s) = watching(&mac, pm::Scopes::DEFAULT);
    let dir = std::env::temp_dir().join(format!("oxide-core-video-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let clip = dir.join("clip.mov");
    let bytes: Vec<u8> = (0..700_000u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(&clip, &bytes).unwrap();
    mac.c.put_entry(
        s.clone().into(),
        pm::Entry {
            id: 2,
            body: pm::EntryBody::Agent {
                markdown: String::new(),
                media: vec![pm::EntryMedia {
                    id: 7,
                    name: "clip.mov".into(),
                    video: true,
                }],
            },
        },
    );
    hear(&rx, |h| matches!(h, Heard::Entry(..)).then_some(()));
    let got = || {
        hear(&rx, |h| match h {
            Heard::MediaRange(of, id, offset, size, data) if *of == s => {
                Some((*id, *offset, *size, data.clone()))
            }
            _ => None,
        })
    };
    let chunk = c.media_chunk();
    c.get_media(s.clone(), 7, 0, u32::MAX);
    mac.expect("media", |e| match e {
        Event::MediaWanted { media: 7, .. } => Some(()),
        _ => None,
    });
    mac.c
        .set_media_file(s.clone().into(), 7, Some(clip.clone()));
    // Asked for more than a chunk: a chunk.
    assert_eq!(got(), (7, 0, 700_000, bytes[..chunk as usize].to_vec()));
    c.get_media(s.clone(), 7, u64::from(chunk), chunk);
    assert_eq!(
        got(),
        (
            7,
            u64::from(chunk),
            700_000,
            bytes[chunk as usize..].to_vec()
        )
    );
    c.get_media(s.clone(), 8, 0, 10);
    assert_eq!(got(), (8, 0, 0, Vec::new()));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_previews_picture_arrives_whole() {
    let mac = Mac::start(quick());
    let bytes: Vec<u8> = (0..1_300_000u32).map(|i| (i % 251) as u8).collect();
    mac.c.set_previews(
        vec![pm::Preview {
            project: "p".into(),
            project_name: "Project p".into(),
            file: "Card.view".into(),
            previews: vec!["Card".into()],
            selected: 0,
            devices: Vec::new(),
            device: None,
            dark: true,
            state: pm::PreviewState::Working {
                step: "Building".into(),
            },
            picture: Some(pm::PreviewPicture {
                id: 5,
                width: 10,
                height: 20,
                size: bytes.len() as u64,
            }),
        }],
        [(5, bytes.clone().into())].into(),
    );
    let p = pair(&mac, pm::Scopes::DEFAULT);
    let (c, rx) = connect(&p);
    c.list_sessions();
    let shown = hear(&rx, |h| match h {
        Heard::Previews(p) => p.first().cloned(),
        _ => None,
    });
    assert_eq!(
        shown.state,
        PreviewState::Working {
            step: "Building".into()
        }
    );
    c.watch_previews(true);
    // One that's gone says nothing; the one there comes whole.
    c.get_picture(4);
    c.get_picture(shown.picture.unwrap().id);
    let (id, got) = hear(&rx, |h| match h {
        Heard::Picture(id, data) => Some((*id, data.clone())),
        _ => None,
    });
    assert_eq!(id, 5);
    assert!(got == bytes);
    let act = c.act(
        None,
        ActKind::ChangePreview {
            project: shown.project,
            file: shown.file,
            change: PreviewChange::Refresh,
        },
    );
    let ticket = mac.expect("act", |e| match e {
        Event::Act { ticket, .. } => Some(*ticket),
        _ => None,
    });
    mac.c.act_done(ticket, Ok(()));
    let outcome = hear(&rx, |h| match h {
        Heard::Act(i, o) if *i == act => Some(o.clone()),
        _ => None,
    });
    assert!(matches!(outcome, ActOutcome::Done { .. }));
}
