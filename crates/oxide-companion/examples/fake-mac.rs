//! A stand-in Mac for developing the phone app (ADR 0026, milestone 5):
//! the real `Companion` on the addresses given, with a few made-up agent
//! sessions in place of the workbench's. For development only; the real
//! Mac side is the workbench's bridge.
//!
//! ```sh
//! cargo run -p oxide-companion --example fake-mac -- [--listen ADDR]... [--auto-approve] [--data DIR]
//!     [--pictures DARK.png,LIGHT.png] [--video CLIP.mov] [--all] [--closed N]
//! ```
//!
//! It prints the pairing invite (text and a QR code) and, when a phone
//! asks to pair, the code to compare, then approves (at once with
//! `--auto-approve`, else when you type `y`). Each act a phone sends is
//! printed and done, and the made-up transcript changes as the chat tab
//! would (a card answered, a prompt answered by a canned reply, a new
//! session started two seconds after it's asked for). Type a
//! command and Return: `p` pairs again, `e` adds an agent message, `b`
//! adds 30 long rows (for the chat's scrolling), `w` toggles the first
//! session between working and waiting (`w 2` the second, and so on),
//! `i N` ends the Nth session's turn, `t` runs another command in it
//! (its steps fold into one line), `d` adds a command that printed a lot to it,
//! and a reply after it (for opening and closing it), `g` adds replies with
//! tables (one that fits, one that wraps, one too wide) to it (`g 2` to the
//! second), `o` opens a file for the user to see in
//! it, `s` streams a
//! reply into it a word at a time (as an agent's text arrives; `s 3` into
//! the third session, `s 3 long` a reply of several paragraphs, taller than
//! the phone's screen), `m` has the agent show the first of `--pictures`
//! and a video in it, then say so (as `show_media` does; `m 2` in the
//! second; the video plays on the phone from `--video`'s file; `m 1 again`
//! shows the last ones again, in another message), `r` revokes
//! every device, `u` queues three prompts in the first session (one with
//! files attached, one long; `u 12` twelve), `n` sends the next of them as
//! a turn's end does, `f` forgets them, `l` lists them, `q` quits.
//!
//! Its first project shows a preview, whose pictures are the two PNGs given
//! (without them it only says it has none); the second's failed to build. A
//! change from the phone "builds" for a second, then shows.
//!
//! `--closed N` lists N sessions more that aren't open, some of a project
//! with no window. `x` closes every window and opens them again.
//!
//! `--all` gives an approved phone every permission, Modes and Allow Always
//! too.
//!
//! The Mac's key is kept in `DIR/fake-mac-key.pk8` (default: a folder in
//! the temporary directory), so a phone stays paired across runs; the
//! devices' file is in the same folder. Neither is the real Mac's.

use std::io::BufRead;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{SystemTime, UNIX_EPOCH};

use oxide_companion::proto::act::{ActKind, PreviewChange};
use oxide_companion::proto::msg::{
    AgentChoice, Ask, AskDetail, Choice, ChoiceKind, ChoiceOption, Choices, Entry, EntryBody,
    EntryMedia, Field, FieldKind, OpenedFile, PermissionChoice, PlanStep, Preview, PreviewDevice,
    PreviewPicture, PreviewState, ProjectSummary, QueuedPrompt, Refusal, Scopes, SessionRef,
    SessionState, SessionSummary, StepStatus, ToolKind, ToolStatus,
};
use oxide_companion::{Companion, Config, Event, FileText, Limits, MacKeyStore, ProjectScope};

/// The Mac's key in a file: for this example only. The real one is in the
/// system's store (`KeychainKey`, D-887).
struct FileKey(PathBuf);

impl MacKeyStore for FileKey {
    fn load(&self) -> Result<Option<Vec<u8>>, String> {
        match std::fs::read(&self.0) {
            Ok(b) => Ok(Some(b)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    fn save(&self, pkcs8: &[u8]) -> Result<(), String> {
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(0o600);
        }
        use std::io::Write;
        o.open(&self.0)
            .and_then(|mut f| f.write_all(pkcs8))
            .map_err(|e| e.to_string())
    }
}

enum Input {
    Wake,
    Line(String),
    /// A streamed reply's next word (`s`), as an agent's text arrives.
    Stream(usize),
    /// The preview has been built again.
    Built,
    /// A new session's agent has opened it.
    Started {
        ticket: u64,
        project: String,
        agent: String,
        worktree: bool,
    },
}

/// Replies with tables (`g`): one as wide as its columns, one whose long
/// column wraps, one that scrolls sideways.
const TABLES: [&str; 3] = [
    "The tests, before and after:\n\n\
     | Test | Before | After |\n|---|---:|---:|\n\
     | `login_works` | 412 ms | **38 ms** |\n| `logout_works` | 40 ms | 39 ms |",
    "What I changed:\n\n\
     | File | What changed | Tests |\n|:--|:--|:-:|\n\
     | `session.rs` | The store tells the handler once a session is kept, so a login never looks for one that isn't there yet | 4 |\n\
     | `login.rs` | Waits for it ([Notify](https://docs.rs/tokio/latest/tokio/sync/struct.Notify.html)) | 2 |\n\nBoth are small.",
    "The choices:\n\n\
     | Store | Survives a restart | Shared by servers | Reads | Writes | Notes |\n|---|:-:|:-:|--:|--:|---|\n\
     | Memory | No | No | 80 ns | 120 ns | What the tests use; nothing to set up, and nothing to clean up after |\n\
     | SQLite | Yes | No | 9 µs | 41 µs | `sessions.db`, one file |\n\
     | Redis | Yes | Yes | 210 µs | 230 µs | `GET a \\| b` needs a server |",
];

/// `n` sessions not open on the Mac, some of a project with no window.
fn closed(n: u64) -> impl Iterator<Item = Session> {
    (0..n).map(|i| {
        let (project, name) = [("p1", "axum-service"), ("p4", "old-project")][(i % 2) as usize];
        Session {
            summary: SessionSummary {
                id: sref(project, &format!("c{i}")),
                project_name: name.into(),
                agent: "Agent".into(),
                title: format!("Closed session {}", i + 1),
                state: SessionState::Idle,
                waiting: 0,
                updated: now() - 86_400 - i * 20_000,
            },
            entries: vec![entry(
                1,
                EntryBody::User {
                    text: format!("What closed session {} was asked.", i + 1),
                    media: Vec::new(),
                },
            )],
        }
    })
}

/// The open projects and their agents; `p3` has no sessions yet, and
/// isn't in a repository (no worktrees).
fn projects() -> Vec<ProjectSummary> {
    let agents = || {
        vec![
            AgentChoice {
                id: "agent".into(),
                name: "Agent".into(),
            },
            AgentChoice {
                id: "other".into(),
                name: "Other Agent".into(),
            },
        ]
    };
    [
        ("p1", "axum-service"),
        ("p2", "oxide-parser"),
        ("p3", "docs-site"),
    ]
    .into_iter()
    .map(|(id, name)| ProjectSummary {
        id: id.into(),
        name: name.into(),
        agents: agents(),
        worktrees: id != "p3",
    })
    .collect()
}

/// The words `s` streams, one every 150 ms.
const STREAM: &[&str] = &[
    "Looking", "at", "the", "login", "test,", "the", "flake", "comes", "from", "a", "shared",
    "session", "store", "that", "another", "test", "clears.", "Giving", "each", "test", "its",
    "own", "store", "fixes", "it.",
];

/// What `s long` streams: several paragraphs, taller than a phone's screen,
/// for watching the chat keep its bottom as a reply grows past it.
const STREAM_LONG: &str = "I split the Pratt parser out of `parse.rs` and checked every caller. \
Here's what changed, and what I'd still look at.\n\n\
**Binding powers.** They now live in one table in `pratt.rs`, keyed by the \
token's kind, instead of three `match` arms spread over `parse_expr`, \
`parse_prefix` and `parse_postfix`. Adding an operator is one row, and the \
table is checked at compile time to cover every operator token.\n\n\
**Prefix and postfix.** Unary minus, `!` and the borrow operators go through \
`parse_prefix`, which asks the table for the right binding power rather than \
hard-coding it. Calls, indexing, field access and `?` share one postfix loop, \
so `a.b()?[0]` parses in a single pass without backtracking.\n\n\
**Errors.** A missing operand now reports the operator it was expected after \
(\"expected an expression after `+`\") and recovers at the next statement \
boundary, so one typo no longer hides every error after it.\n\n\
**Tests.** All 212 existing tests pass. I added 18 for precedence (every pair \
of operators whose order matters), 6 for recovery and 4 for deeply nested \
expressions, which used to overflow the stack at about 4,000 levels and now \
go to 100,000 with the explicit stack.\n\n\
**Still to look at.** Range expressions (`a..b`) are parsed as a special case \
before the table is consulted; they'd fit as a row with no right operand. And \
`grammar.rs:120-164` still duplicates the associativity rules for the \
formatter, which could read them from the same table.";

struct Session {
    summary: SessionSummary,
    entries: Vec<Entry>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn sref(project: &str, session: &str) -> SessionRef {
    SessionRef {
        project: project.into(),
        session: session.into(),
    }
}

fn entry(id: u64, body: EntryBody) -> Entry {
    Entry { id, body }
}

/// A tool call that printed `detail` (nothing when empty).
fn tool(title: &str, tool: ToolKind, status: ToolStatus, detail: &str) -> EntryBody {
    EntryBody::Tool {
        title: title.into(),
        tool,
        status,
        detail: (!detail.is_empty()).then(|| detail.into()),
    }
}

fn sessions() -> Vec<Session> {
    let agent = |markdown: &str| EntryBody::Agent {
        markdown: markdown.into(),
        media: Vec::new(),
    };
    vec![
        Session {
            summary: SessionSummary {
                id: sref("p1", "s1"),
                project_name: "axum-service".into(),
                agent: "Agent".into(),
                title: "Fix the flaky login test".into(),
                state: SessionState::Waiting,
                waiting: 1,
                updated: now() - 60,
            },
            entries: vec![
                entry(
                    1,
                    EntryBody::User {
                        text: "The login test fails about one run in ten. Find out why and fix it."
                            .into(),
                        media: Vec::new(),
                    },
                ),
                entry(
                    2,
                    EntryBody::Thought {
                        text: "Probably a race between the session store and the handler.".into(),
                    },
                ),
                entry(
                    3,
                    EntryBody::Plan {
                        steps: vec![
                            PlanStep {
                                text: "Reproduce the failure".into(),
                                status: StepStatus::Done,
                            },
                            PlanStep {
                                text: "Find the race".into(),
                                status: StepStatus::InProgress,
                            },
                            PlanStep {
                                text: "Fix it and run the tests 100 times".into(),
                                status: StepStatus::Pending,
                            },
                        ],
                    },
                ),
                entry(
                    4,
                    tool("Read tests/login.rs", ToolKind::Read, ToolStatus::Done, ""),
                ),
                entry(
                    20,
                    tool("cargo test --test login", ToolKind::Execute, ToolStatus::Failed, "test login_works ... FAILED"),
                ),
                entry(
                    21,
                    EntryBody::Thought {
                        text: "It fails before the store answers. Who else waits on it?".into(),
                    },
                ),
                entry(
                    22,
                    tool("store.insert", ToolKind::Search, ToolStatus::Done, "src/session.rs:41"),
                ),
                entry(
                    23,
                    tool("git log --oneline -5 -- src/session.rs", ToolKind::Execute, ToolStatus::Done, "a1b2c3d Store sessions in the background"),
                ),
                entry(
                    5,
                    agent(
                        "The test **doesn't wait** for the session to be stored before logging in. \
                         See [the tokio docs](https://docs.rs/tokio/latest/tokio/sync/struct.Notify.html).\n\n\
                         ```rust\nstore.insert(id, session).await;\nnotify.notify_one();\n```\n\n\
                         ![a tracking pixel](https://example.com/pixel.png) <b>HTML is shown as text</b>",
                    ),
                ),
                entry(
                    24,
                    tool("Edit tests/login.rs", ToolKind::Edit, ToolStatus::Done, ""),
                ),
                entry(
                    6,
                    EntryBody::Diff {
                        path: "tests/login.rs".into(),
                        patch: "@@ -12,6 +12,7 @@\n     let app = app().await;\n-    let res = login(&app).await;\n+    store_ready(&app).await;\n+    let res = login(&app).await;\n     assert_eq!(res.status(), 200);\n".into(),
                        truncated: false,
                    },
                ),
                entry(
                    7,
                    EntryBody::Usage {
                        used: 48_200,
                        size: 200_000,
                    },
                ),
                entry(
                    8,
                    EntryBody::Permission {
                        request: "perm-1".into(),
                        title: "Run `cargo test --test login -- --test-threads 1`".into(),
                        options: vec![
                            PermissionChoice {
                                id: "allow".into(),
                                name: "Allow".into(),
                                kind: ChoiceKind::AllowOnce,
                            },
                            PermissionChoice {
                                id: "always".into(),
                                name: "Allow Always".into(),
                                kind: ChoiceKind::AllowAlways,
                            },
                            PermissionChoice {
                                id: "reject".into(),
                                name: "Reject".into(),
                                kind: ChoiceKind::RejectOnce,
                            },
                        ],
                        answered: None,
                    },
                ),
            ],
        },
        Session {
            summary: SessionSummary {
                id: sref("p1", "s2"),
                project_name: "axum-service".into(),
                agent: "Agent".into(),
                title: "Add rate limiting".into(),
                state: SessionState::Waiting,
                waiting: 1,
                updated: now() - 600,
            },
            entries: vec![
                entry(
                    1,
                    EntryBody::User {
                        text: "Add rate limiting to the API.".into(),
                        media: Vec::new(),
                    },
                ),
                entry(
                    2,
                    EntryBody::Question {
                        request: "q-1".into(),
                        title: "How should limits apply?".into(),
                        fields: vec![
                            Field {
                                id: "scope".into(),
                                label: "What should requests be counted by?".into(),
                                header: Some("Limit by".into()),
                                kind: FieldKind::Choice {
                                    options: vec![
                                        choice("IP address", "No sign-in needed; shared networks share a limit.", false),
                                        choice("API key", "Each client has a limit of its own.", true),
                                        choice("Both", "Whichever runs out first.", false),
                                    ],
                                    multiple: false,
                                    other: true,
                                },
                            },
                            Field {
                                id: "routes".into(),
                                label: "Which routes should be limited?".into(),
                                header: Some("Routes".into()),
                                kind: FieldKind::Choice {
                                    options: vec![
                                        choice("/login", "Slows down guessing passwords.", true),
                                        choice("/search", "The costliest query.", false),
                                    ],
                                    multiple: true,
                                    other: false,
                                },
                            },
                            Field {
                                id: "rate".into(),
                                label: "How many requests per minute?".into(),
                                header: Some("Rate".into()),
                                kind: FieldKind::Text {
                                    multiline: false,
                                    number: true,
                                },
                            },
                        ],
                        answered: None,
                    },
                ),
            ],
        },
        Session {
            summary: SessionSummary {
                id: sref("p2", "s3"),
                project_name: "oxide-parser".into(),
                agent: "Other Agent".into(),
                title: "Refactor the expression parser".into(),
                state: SessionState::Idle,
                waiting: 0,
                updated: now() - 7200,
            },
            entries: vec![
                entry(
                    1,
                    EntryBody::User {
                        text: "Split the Pratt parser out of parse.rs.\n\n📎 `parse.rs`, `grammar.rs:120-164`"
                            .into(),
                        media: Vec::new(),
                    },
                ),
                entry(
                    2,
                    agent("Done: `pratt.rs` holds the binding powers and `parse_expr`. All 212 tests pass."),
                ),
                entry(
                    3,
                    EntryBody::Notice {
                        text: "Turn ended.".into(),
                    },
                ),
            ],
        },
    ]
}

/// What OxIDE asks before doing something for an agent: in the first
/// session, from an MCP client of its own, and one Safe Mode holds.
fn asks() -> Vec<Ask> {
    let detail = |label: &str, text: &str| AskDetail {
        label: label.into(),
        text: text.into(),
    };
    vec![
        Ask {
            id: "ask-run".into(),
            project: "p1".into(),
            project_name: "axum-service".into(),
            session: Some(sref("p1", "s1")),
            title: "Run on the Agent\u{2019}s Behalf?".into(),
            text: "An agent wants to run a command in the Terminal:".into(),
            details: vec![
                detail("Command", "cargo test --test login -- --test-threads 1 && \u{23ce}\ncargo clippy --all-targets"),
                detail("In the folder", "~/Development/axum-service"),
            ],
            allow: Some("Run".into()),
            refuse: Some("Cancel".into()),
        },
        Ask {
            id: "ask-push".into(),
            project: "p3".into(),
            project_name: "docs-site".into(),
            session: None,
            title: "Publish on the Agent\u{2019}s Behalf?".into(),
            text: "An MCP client wants to push a branch:".into(),
            details: vec![
                detail("Branch", "fix-links \u{2192} origin/fix-links"),
                detail("Commits", "Fix the broken links in the guide"),
            ],
            allow: Some("Push".into()),
            refuse: Some("Cancel".into()),
        },
        Ask {
            id: "ask-safe".into(),
            project: "p2".into(),
            project_name: "oxide-parser".into(),
            session: Some(sref("p2", "s3")),
            title: "Waiting in Safe Mode".into(),
            text: "An agent wants to use \u{201c}build_project\u{201d}, which runs the project\u{2019}s code. It waits until you trust the project in OxIDE on your Mac.".into(),
            details: Vec::new(),
            allow: None,
            refuse: None,
        },
    ]
}

/// What two projects' Preview windows show.
fn previews() -> Vec<Preview> {
    let device = |id: &str, name: &str| PreviewDevice {
        id: id.into(),
        name: name.into(),
    };
    let preview = Preview {
        project: "p1".into(),
        project_name: "axum-service".into(),
        file: "clients/App/CardView.view".into(),
        previews: vec!["Card".into(), "Card, long title".into(), "Empty".into()],
        selected: 0,
        devices: vec![
            device("mac", "My Mac"),
            device("phone", "Phone"),
            device("tablet", "Tablet 13-inch"),
        ],
        device: Some("phone".into()),
        dark: true,
        state: PreviewState::Ready {},
        picture: None,
    };
    vec![
        preview.clone(),
        Preview {
            project: "p2".into(),
            project_name: "oxide-parser".into(),
            file: "ui/Tree.view".into(),
            previews: vec!["Tree".into()],
            devices: Vec::new(),
            device: None,
            state: PreviewState::Failed {
                message: "Tree.view:12:9: error: cannot find 'TreeRow' in scope\n        TreeRow(node: node)\n        ^~~~~~~".into(),
            },
            ..preview
        },
    ]
}

/// Sends the previews, with a new picture of the first when `shot` is the
/// next one's id.
fn show_previews(c: &Companion, previews: &mut [Preview], files: &[PathBuf], shot: u64) {
    let p = &mut previews[0];
    let mut pictures = std::collections::HashMap::new();
    if p.state == (PreviewState::Ready {})
        && let Some(file) = files.get(usize::from(!p.dark))
        && let Ok(bytes) = std::fs::read(file)
        && bytes.len() > 24
    {
        // A PNG's size is in its header.
        let side = |at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap());
        p.picture = Some(PreviewPicture {
            id: shot,
            width: side(16),
            height: side(20),
            size: bytes.len() as u64,
        });
        pictures.insert(shot, bytes.into());
    }
    c.set_previews(previews.to_vec(), pictures);
}

/// What the first session offers: its models and modes.
fn offered() -> (Choices, Choices) {
    let choices = |list: &[(&str, &str, &str)]| Choices {
        current: list[0].0.into(),
        name: list[0].1.into(),
        options: list
            .iter()
            .map(|(id, name, what)| Choice {
                id: (*id).into(),
                name: (*name).into(),
                description: (!what.is_empty()).then(|| (*what).into()),
            })
            .collect(),
    };
    (
        choices(&[
            ("large", "Large", "The most capable, for hard work"),
            ("medium", "Medium", "Quick, for everyday work"),
            ("small", "Small", ""),
        ]),
        choices(&[
            ("ask", "Always Ask", "Asks before it changes anything"),
            ("plan", "Plan", "Reads and plans, changes nothing"),
            ("edits", "Accept Edits", "Changes files without asking"),
        ]),
    )
}

/// A file an agent opens: one of the MCP client's at first, and with `o`,
/// one of the first session's.
fn opened(id: u64, session: Option<SessionRef>) -> (OpenedFile, FileText) {
    let text: String = (1..=80)
        .map(|n| match n % 8 {
            1 => format!("/// Step {} of signing in.\n", n / 8 + 1),
            2 => format!("async fn step_{}(app: &App) -> Result<(), Error> {{\n", n / 8 + 1),
            3 => "    let store = app.store().await?;\n".into(),
            4 => "    // Each test has a store of its own, so one clearing its sessions doesn't sign the others out.\n".into(),
            5 => "    store.ready().await?;\n".into(),
            6 => "    Ok(())\n".into(),
            7 => "}\n".into(),
            _ => "\n".into(),
        })
        .collect();
    let file = OpenedFile {
        id,
        project: "p1".into(),
        project_name: "axum-service".into(),
        session,
        path: "src/auth/login.rs".into(),
        line: Some(44),
    };
    let text = FileText {
        first_line: 1,
        text: Some(text.into()),
        truncated: false,
    };
    (file, text)
}

fn choose(c: &mut Choices, id: &str) {
    if let Some(o) = c.options.iter().find(|o| o.id == id) {
        (c.current, c.name) = (o.id.clone(), o.name.clone());
    }
}

fn choice(label: &str, description: &str, recommended: bool) -> ChoiceOption {
    ChoiceOption {
        label: label.into(),
        description: Some(description.into()),
        recommended,
    }
}

struct Opts {
    listen: Vec<SocketAddr>,
    auto: bool,
    scopes: Scopes,
    data: PathBuf,
    /// The preview's pictures: dark, light.
    pictures: Vec<PathBuf>,
    /// The video `m` shows, played from this file.
    video: Option<PathBuf>,
    closed: u64,
}

fn opts() -> Result<Opts, String> {
    let mut o = Opts {
        listen: Vec::new(),
        auto: false,
        scopes: Scopes::DEFAULT,
        data: std::env::temp_dir().join("oxide-fake-mac"),
        pictures: Vec::new(),
        video: None,
        closed: 0,
    };
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--listen" => {
                let v = args.next().ok_or("--listen needs an address")?;
                o.listen
                    .push(v.parse().map_err(|_| format!("not an address: {v}"))?);
            }
            "--auto-approve" => o.auto = true,
            "--all" => {
                o.scopes.modes = true;
                o.scopes.always = true;
            }
            "--closed" => {
                let v = args.next().ok_or("--closed needs a number")?;
                o.closed = v.parse().map_err(|_| format!("not a number: {v}"))?;
            }
            "--data" => o.data = args.next().ok_or("--data needs a folder")?.into(),
            "--pictures" => {
                let v = args.next().ok_or("--pictures needs two PNGs")?;
                o.pictures = v.split(',').map(Into::into).collect();
            }
            "--video" => o.video = Some(args.next().ok_or("--video needs a file")?.into()),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    if o.listen.is_empty() {
        o.listen.push("127.0.0.1:47800".parse().unwrap());
    }
    Ok(o)
}

fn show_invite(c: &Companion) {
    match c.start_pairing() {
        Ok(invite) => {
            let text = invite.to_text();
            println!("\nPairing invite (valid two minutes):\n\n{text}\n");
            if let Ok(code) = qrcode::QrCode::new(text.as_bytes()) {
                let qr = code
                    .render::<qrcode::render::unicode::Dense1x2>()
                    .dark_color(qrcode::render::unicode::Dense1x2::Light)
                    .light_color(qrcode::render::unicode::Dense1x2::Dark)
                    .build();
                println!("{qr}\n");
            }
        }
        Err(e) => println!("can't pair: {e}"),
    }
}

fn main() {
    let o = match opts() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("fake-mac: {e}");
            std::process::exit(2);
        }
    };
    std::fs::create_dir_all(&o.data).expect("make the data folder");
    let (tx, rx) = mpsc::channel();
    let wake = tx.clone();
    let c = Companion::start(
        Config {
            mac_name: "Fake Mac".into(),
            listen: o.listen.clone(),
            data_dir: o.data.clone(),
            limits: Limits {
                auto_off: None,
                ..Limits::default()
            },
        },
        &FileKey(o.data.join("fake-mac-key.pk8")),
        move || {
            let _ = wake.send(Input::Wake);
        },
    )
    .unwrap_or_else(|e| {
        eprintln!("fake-mac: {e}");
        std::process::exit(1);
    });
    println!(
        "Fake Mac listening on {:?}, data in {}",
        c.local_addrs(),
        o.data.display()
    );
    println!(
        "Commands: p pair, o open a file, e add a message, s [N] [long] stream a reply, b add 30 long rows, d add a long command, g [N] add tables, m [N] show a picture, w [N] toggle working, i [N] end a turn, u [N] queue prompts, n send the next, x close or open the windows, r revoke all, f forget all, l list, q quit"
    );
    let stdin_tx = tx.clone();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { return };
            if stdin_tx.send(Input::Line(line)).is_err() {
                return;
            }
        }
    });

    let mut sessions = sessions();
    sessions.extend(closed(o.closed));
    let projects = projects();
    let mut asks = asks();
    c.set_projects(projects.clone());
    c.set_asks(asks.clone());
    let mut previews = previews();
    let mut shot = 1;
    show_previews(&c, &mut previews, &o.pictures, shot);
    c.set_sessions(sessions.iter().map(|s| s.summary.clone()).collect());
    let (mut model, mut mode) = offered();
    let first = sessions[0].summary.id.clone();
    c.set_choices(first.clone(), Some(model.clone()), Some(mode.clone()));
    let mut files = vec![opened(1, None)];
    let show_files = |c: &Companion, files: &[(OpenedFile, FileText)]| {
        c.set_files(
            files.iter().map(|(f, _)| f.clone()).collect(),
            files.iter().map(|(f, t)| (f.id, t.clone())).collect(),
        );
    };
    show_files(&c, &files);
    let mut queue: Vec<QueuedPrompt> = Vec::new();
    let mut next_queued = 1;
    if c.devices().is_empty() {
        show_invite(&c);
    }
    let mut pending: Option<u64> = None;
    let mut away = false;
    // The files phones sent, by the id (from 1) messages list them with.
    let mut sent: Vec<PathBuf> = Vec::new();
    let mut next_id = 100;
    let mut stream_id = 0;
    let mut stream_session = 0usize;
    let mut stream_words: Vec<&str> = STREAM.to_vec();
    for input in rx {
        match input {
            Input::Line(line) => match line.trim() {
                "x" => {
                    away = !away;
                    if away {
                        c.set_projects(Vec::new());
                        c.set_sessions(Vec::new());
                    } else {
                        c.set_projects(projects.clone());
                        c.set_sessions(sessions.iter().map(|s| s.summary.clone()).collect());
                    }
                    println!("windows {}", if away { "closed" } else { "open" });
                }
                "y" | "Y" if pending.is_some() => {
                    let p = pending.take().unwrap();
                    match c.approve_pairing(p, o.scopes, ProjectScope::All) {
                        Ok(_) => println!("approved"),
                        Err(e) => println!("couldn't approve: {e}"),
                    }
                }
                "n" | "N" if pending.is_some() => {
                    c.refuse_pairing(pending.take().unwrap());
                    println!("refused");
                }
                "p" => show_invite(&c),
                "o" => {
                    files.push(opened(files.len() as u64 + 1, Some(first.clone())));
                    show_files(&c, &files);
                }
                "e" => {
                    next_id += 1;
                    let s = &mut sessions[0];
                    let e = entry(
                        next_id,
                        EntryBody::Agent {
                            markdown: format!("A new message, number {next_id}."),
                            media: Vec::new(),
                        },
                    );
                    s.entries.push(e.clone());
                    c.put_entry(s.summary.id.clone(), e);
                    println!("added entry {next_id}");
                }
                // A long transcript of tall rows (for the chat's scrolling).
                "b" => {
                    let s = &mut sessions[0];
                    for k in 0..30 {
                        next_id += 1;
                        let body = if k % 2 == 0 {
                            EntryBody::Agent {
                                markdown: format!(
                                    "Row {next_id}: a longer reply, with **bold** text and a block of code.\n\n```rust\nfn main() {{\n    let n = {k};\n    println!(\"{{n}}\");\n}}\n```\n\nAnd a paragraph after it that wraps over a few lines on a phone's screen."
                                ),
                                media: Vec::new(),
                            }
                        } else {
                            EntryBody::User {
                                text: format!("Message {next_id}: carry on with the next step."),
                                media: Vec::new(),
                            }
                        };
                        let e = entry(next_id, body);
                        s.entries.push(e.clone());
                        c.put_entry(s.summary.id.clone(), e);
                    }
                    println!("added 30 rows, to {next_id}");
                }
                // A line that opens to more than a screen, with a reply after.
                "d" => {
                    let s = &mut sessions[0];
                    let printed: Vec<String> = (1..=60)
                        .map(|k| format!("crates/example/src/file_{k}.rs"))
                        .collect();
                    for body in [
                        tool(
                            "git ls-files crates/example",
                            ToolKind::Execute,
                            ToolStatus::Done,
                            &printed.join("\n"),
                        ),
                        EntryBody::Agent {
                            markdown: "That's every file in the example.".into(),
                            media: Vec::new(),
                        },
                    ] {
                        next_id += 1;
                        let e = entry(next_id, body);
                        s.entries.push(e.clone());
                        c.put_entry(s.summary.id.clone(), e);
                    }
                    println!("added a long command, to {next_id}");
                }
                cmd if cmd.split(' ').next() == Some("g") => {
                    let n = cmd.split(' ').nth(1).and_then(|n| n.parse().ok());
                    let n: usize = n.unwrap_or(1);
                    let Some(s) = n.checked_sub(1).and_then(|i| sessions.get_mut(i)) else {
                        println!("no session {n}");
                        continue;
                    };
                    for markdown in TABLES {
                        next_id += 1;
                        let e = entry(
                            next_id,
                            EntryBody::Agent {
                                markdown: markdown.into(),
                                media: Vec::new(),
                            },
                        );
                        s.entries.push(e.clone());
                        c.put_entry(s.summary.id.clone(), e);
                    }
                    println!("added tables, to {next_id}");
                }
                // The agent shows a picture and a video (a frame of it: the
                // picture again), then says so.
                cmd if cmd.split(' ').next() == Some("m") => {
                    let n = cmd.split(' ').nth(1).and_then(|n| n.parse().ok());
                    let n: usize = n.unwrap_or(1);
                    let Some(s) = n.checked_sub(1).and_then(|i| sessions.get_mut(i)) else {
                        println!("no session {n}");
                        continue;
                    };
                    let Some(picture) = o.pictures.first() else {
                        println!("no picture: start with --pictures");
                        continue;
                    };
                    if cmd.split(' ').nth(2) != Some("again") || sent.len() < 2 {
                        sent.push(picture.clone());
                        sent.push(
                            o.video
                                .clone()
                                .unwrap_or_else(|| picture.with_extension("mov")),
                        );
                    }
                    let clip = sent.len() as u64;
                    let shot = clip - 1;
                    for body in [
                        EntryBody::Agent {
                            markdown: String::new(),
                            media: vec![
                                EntryMedia {
                                    id: shot,
                                    name: "after.png".into(),
                                    video: false,
                                },
                                EntryMedia {
                                    id: clip,
                                    name: "streaming.mov".into(),
                                    video: true,
                                },
                            ],
                        },
                        EntryBody::Agent {
                            markdown: "Here's the screen after the change, and a recording of a reply streaming in.".into(),
                            media: Vec::new(),
                        },
                    ] {
                        next_id += 1;
                        let e = entry(next_id, body);
                        s.entries.push(e.clone());
                        c.put_entry(s.summary.id.clone(), e);
                    }
                    println!("showed a picture, to {next_id}");
                }
                cmd if cmd.split(' ').next() == Some("s") => {
                    let mut args = cmd.split(' ').skip(1);
                    let n: usize = args.next().and_then(|n| n.parse().ok()).unwrap_or(1);
                    let Some(i) = n.checked_sub(1).filter(|&i| i < sessions.len()) else {
                        println!("no session {n}");
                        continue;
                    };
                    stream_words = if args.next() == Some("long") {
                        STREAM_LONG.split(' ').collect()
                    } else {
                        STREAM.to_vec()
                    };
                    let words = stream_words.len();
                    next_id += 1;
                    stream_id = next_id;
                    stream_session = i;
                    let s = &mut sessions[i];
                    s.summary.state = SessionState::Working;
                    c.set_sessions(sessions.iter().map(|s| s.summary.clone()).collect());
                    let tx = tx.clone();
                    std::thread::spawn(move || {
                        for k in 0..words {
                            std::thread::sleep(std::time::Duration::from_millis(150));
                            if tx.send(Input::Stream(k)).is_err() {
                                return;
                            }
                        }
                    });
                    println!("streaming entry {stream_id}");
                }
                // A step at a time: each starts, and ends when the next does.
                "t" => {
                    let s = &mut sessions[0];
                    s.summary.state = SessionState::Working;
                    if let Some(last) = s.entries.last_mut()
                        && let EntryBody::Tool { status, .. } = &mut last.body
                    {
                        *status = ToolStatus::Done;
                        c.put_entry(s.summary.id.clone(), last.clone());
                    }
                    next_id += 1;
                    let e = entry(
                        next_id,
                        tool(
                            &format!("cargo test --test login -- --seed {next_id}"),
                            ToolKind::Execute,
                            ToolStatus::Running,
                            "running 3 tests",
                        ),
                    );
                    s.entries.push(e.clone());
                    c.put_entry(s.summary.id.clone(), e);
                    c.set_sessions(sessions.iter().map(|s| s.summary.clone()).collect());
                    println!("running step {next_id}");
                }
                cmd if cmd.split(' ').next() == Some("u") => {
                    let n = cmd.split(' ').nth(1).and_then(|n| n.parse().ok());
                    let texts = [
                        ("Then run the whole test suite again.", 0),
                        ("Compare it with these two screenshots.", 2),
                        (
                            "Once that passes, update the documentation: the page on signing in, and the one on sessions.\n\nKeep both short, and say what changed at the top.",
                            0,
                        ),
                    ];
                    for (text, attached) in texts.iter().cycle().take(n.unwrap_or(3)) {
                        queue.push(QueuedPrompt {
                            id: next_queued,
                            text: text.to_string(),
                            truncated: false,
                            attached: *attached,
                        });
                        next_queued += 1;
                    }
                    c.set_queue(first.clone(), queue.clone(), 0);
                    println!("{} queued", queue.len());
                }
                "n" => {
                    if queue.is_empty() {
                        println!("nothing queued");
                        continue;
                    }
                    let send = ActKind::Prompt {
                        text: queue.remove(0).text,
                        media: Vec::new(),
                    };
                    c.set_queue(first.clone(), queue.clone(), 0);
                    let s = &mut sessions[0];
                    apply(&c, s, &send, &[], &mut sent, &mut next_id);
                    s.summary.state = SessionState::Working;
                    c.set_sessions(sessions.iter().map(|s| s.summary.clone()).collect());
                }
                cmd if matches!(cmd.split(' ').next(), Some("w" | "i")) => {
                    let mut words = cmd.split_whitespace();
                    let ends = words.next() == Some("i");
                    let n = words.next().and_then(|n| n.parse().ok()).unwrap_or(1usize);
                    let Some(s) = n.checked_sub(1).and_then(|i| sessions.get_mut(i)) else {
                        println!("no session {n}");
                        continue;
                    };
                    let s = &mut s.summary;
                    s.state = match s.state {
                        _ if ends => SessionState::Idle,
                        SessionState::Working => SessionState::Waiting,
                        _ => SessionState::Working,
                    };
                    s.waiting = u32::from(s.state == SessionState::Waiting);
                    s.updated = now();
                    println!("session {n} is {:?}", s.state);
                    c.set_sessions(sessions.iter().map(|s| s.summary.clone()).collect());
                }
                "r" => {
                    for d in c.devices() {
                        c.revoke(d.id);
                        println!("revoked {}", d.name);
                    }
                }
                "f" => {
                    for d in c.devices() {
                        c.forget(d.id);
                        println!("forgot {}", d.name);
                    }
                }
                "l" => {
                    for d in c.devices() {
                        println!("{}: {:?} {:?}", d.name, d.scopes, d.revocation);
                    }
                }
                "q" => break,
                "" => {}
                other => println!("unknown command {other:?}"),
            },
            Input::Stream(k) => {
                let s = &mut sessions[stream_session];
                let e = entry(
                    stream_id,
                    EntryBody::Agent {
                        markdown: stream_words[..=k].join(" "),
                        media: Vec::new(),
                    },
                );
                match s.entries.iter_mut().find(|x| x.id == stream_id) {
                    Some(x) => *x = e.clone(),
                    None => s.entries.push(e.clone()),
                }
                c.put_entry(s.summary.id.clone(), e);
                if k + 1 == stream_words.len() {
                    s.summary.state = SessionState::Idle;
                    c.set_sessions(sessions.iter().map(|s| s.summary.clone()).collect());
                }
            }
            Input::Wake => {
                for e in c.take_events() {
                    match e {
                        Event::PairingRequest {
                            pairing,
                            name,
                            code,
                        } => {
                            let code = oxide_companion::proto::pairing::format_code(code);
                            println!("\n{name} asks to pair. Code: {code}");
                            if o.auto {
                                match c.approve_pairing(pairing, o.scopes, ProjectScope::All) {
                                    Ok(_) => println!("approved (auto)"),
                                    Err(e) => println!("couldn't approve: {e}"),
                                }
                            } else {
                                println!("Approve? Type y or n and Return.");
                                pending = Some(pairing);
                            }
                        }
                        Event::Interest { sessions: open } => {
                            for s in &sessions {
                                if open.contains(&s.summary.id) {
                                    c.set_transcript(s.summary.id.clone(), s.entries.clone());
                                }
                            }
                        }
                        // The file as it is, if it's small enough to send; for
                        // a video, the first picture sent stands in for a frame.
                        Event::ThumbnailWanted { session, media } => {
                            let video = |f: &PathBuf| {
                                f.extension().is_some_and(|e| {
                                    ["mov", "mp4"].iter().any(|v| e.eq_ignore_ascii_case(v))
                                })
                            };
                            let data = sent
                                .get(media as usize - 1)
                                .and_then(|f| {
                                    if video(f) {
                                        sent.iter().find(|f| !video(f))
                                    } else {
                                        Some(f)
                                    }
                                })
                                .and_then(|f| std::fs::read(f).ok());
                            c.set_thumbnail(session, media, data.unwrap_or_default());
                        }
                        // A video's file, which the phone plays.
                        Event::MediaWanted { session, media } => {
                            let file = sent.get(media as usize - 1).filter(|f| {
                                f.extension().is_some_and(|e| {
                                    ["mov", "mp4"].iter().any(|v| e.eq_ignore_ascii_case(v))
                                })
                            });
                            c.set_media_file(session, media, file.cloned());
                        }
                        Event::TranscriptWanted { session } => {
                            if let Some(s) = sessions.iter().find(|s| s.summary.id == session) {
                                c.set_transcript(session, s.entries.clone());
                            }
                        }
                        Event::Act {
                            ticket,
                            act:
                                oxide_companion::proto::act::Act {
                                    kind:
                                        ActKind::NewSession {
                                            project,
                                            agent,
                                            worktree,
                                        },
                                    ..
                                },
                            ..
                        } => {
                            println!("new session in {project} with {agent}");
                            let tx = tx.clone();
                            std::thread::spawn(move || {
                                std::thread::sleep(std::time::Duration::from_secs(2));
                                let _ = tx.send(Input::Started {
                                    ticket,
                                    project,
                                    agent,
                                    worktree,
                                });
                            });
                        }
                        Event::Act {
                            ticket, act, media, ..
                        } => {
                            println!("act {}: {:?} on {:?}", act.id, act.kind, act.session);
                            for m in &media {
                                println!("  {} ({}) at {}", m.name, m.media_type, m.path.display());
                            }
                            if let ActKind::AnswerAsk { ask, .. } = &act.kind {
                                asks.retain(|a| a.id != *ask);
                                c.set_asks(asks.clone());
                            }
                            if act.session.as_ref() == Some(&first) {
                                let working = sessions[0].summary.state != SessionState::Idle;
                                let done = act_on_queue(
                                    &mut queue,
                                    &mut next_queued,
                                    &act.kind,
                                    working,
                                    media.len() as u32,
                                );
                                if let Some(result) = done {
                                    c.set_queue(first.clone(), queue.clone(), 0);
                                    if let Ok(Some(text)) = &result {
                                        let send = ActKind::Prompt {
                                            text: text.clone(),
                                            media: Vec::new(),
                                        };
                                        let s = &mut sessions[0];
                                        apply(&c, s, &send, &[], &mut sent, &mut next_id);
                                        s.summary.state = SessionState::Working;
                                    }
                                    c.act_done(ticket, result.map(|_| ()));
                                    continue;
                                }
                                match &act.kind {
                                    ActKind::SetModel { value } => choose(&mut model, value),
                                    ActKind::SetMode { mode: to } => choose(&mut mode, to),
                                    _ => {}
                                }
                                c.set_choices(
                                    first.clone(),
                                    Some(model.clone()),
                                    Some(mode.clone()),
                                );
                            }
                            if let ActKind::ChangePreview {
                                project, change, ..
                            } = &act.kind
                                && *project == previews[0].project
                            {
                                let p = &mut previews[0];
                                match change {
                                    PreviewChange::Select { preview } => p.selected = *preview,
                                    PreviewChange::Device { device } => {
                                        p.device = Some(device.clone());
                                    }
                                    PreviewChange::Appearance { dark } => p.dark = *dark,
                                    PreviewChange::Refresh {} => {}
                                }
                                p.state = PreviewState::Working {
                                    step: "Building\u{2026}".into(),
                                };
                                show_previews(&c, &mut previews, &o.pictures, shot);
                                let tx = tx.clone();
                                std::thread::spawn(move || {
                                    std::thread::sleep(std::time::Duration::from_secs(1));
                                    let _ = tx.send(Input::Built);
                                });
                            }
                            if let Some(sid) = &act.session
                                && let Some(s) = sessions.iter_mut().find(|s| &s.summary.id == sid)
                            {
                                apply(&c, s, &act.kind, &media, &mut sent, &mut next_id);
                            }
                            c.act_done(ticket, Ok(()));
                            c.set_sessions(sessions.iter().map(|s| s.summary.clone()).collect());
                        }
                        other => println!("{other:?}"),
                    }
                }
            }
            Input::Built => {
                previews[0].state = PreviewState::Ready {};
                shot += 1;
                show_previews(&c, &mut previews, &o.pictures, shot);
            }
            Input::Started {
                ticket,
                project,
                agent,
                worktree,
            } => {
                let found = projects.iter().find(|p| p.id == project).and_then(|p| {
                    p.agents
                        .iter()
                        .find(|a| a.id == agent)
                        .map(|a| (p.name.clone(), a.name.clone()))
                });
                let Some((project_name, agent)) = found else {
                    c.session_started(
                        ticket,
                        Err(Refusal::Failed {
                            message: "OxIDE doesn't have that agent.".into(),
                        }),
                    );
                    continue;
                };
                next_id += 1;
                let id = sref(&project, &format!("n{next_id}"));
                sessions.push(Session {
                    summary: SessionSummary {
                        id: id.clone(),
                        project_name,
                        agent,
                        title: "New Session".into(),
                        state: SessionState::Idle,
                        waiting: 0,
                        updated: now(),
                    },
                    entries: worktree
                        .then(|| {
                            entry(
                                1,
                                EntryBody::Notice {
                                    text: format!("Working in a worktree on oxide/agent-{}", now()),
                                },
                            )
                        })
                        .into_iter()
                        .collect(),
                });
                c.set_sessions(sessions.iter().map(|s| s.summary.clone()).collect());
                c.session_started(ticket, Ok(id.clone()));
                println!("started {}", id.session);
            }
        }
    }
    c.stop();
}

/// What the act does to the first session's queue, if anything: refused
/// when the prompt it names is gone, else the text to send now, if any.
fn act_on_queue(
    queue: &mut Vec<QueuedPrompt>,
    next: &mut u64,
    kind: &ActKind,
    working: bool,
    attached: u32,
) -> Option<Result<Option<String>, Refusal>> {
    if let ActKind::Prompt { text, .. } = kind {
        if !working {
            return None;
        }
        queue.push(QueuedPrompt {
            id: *next,
            text: text.clone(),
            truncated: false,
            attached,
        });
        *next += 1;
        return Some(Ok(None));
    }
    let (ActKind::EditQueued { prompt, .. }
    | ActKind::SendQueued { prompt }
    | ActKind::RemoveQueued { prompt }) = kind
    else {
        return None;
    };
    let Some(k) = queue.iter().position(|q| q.id == *prompt) else {
        return Some(Err(Refusal::UnknownRequest {}));
    };
    Some(Ok(match kind {
        ActKind::EditQueued { text, .. } => {
            queue[k].text = text.clone();
            queue[k].id = *next;
            *next += 1;
            None
        }
        ActKind::SendQueued { .. } => Some(queue.remove(k).text),
        _ => {
            queue.remove(k);
            None
        }
    }))
}

/// What the chat tab would do with the act, roughly.
fn apply(
    c: &Companion,
    s: &mut Session,
    kind: &ActKind,
    media: &[oxide_companion::Media],
    sent: &mut Vec<PathBuf>,
    next_id: &mut u64,
) {
    let id = s.summary.id.clone();
    let put = |s: &mut Session, e: Entry| {
        match s.entries.iter_mut().find(|x| x.id == e.id) {
            Some(x) => *x = e.clone(),
            None => s.entries.push(e.clone()),
        }
        c.put_entry(id.clone(), e);
    };
    *next_id += 1;
    let notice = entry(
        *next_id,
        EntryBody::Notice {
            text: "Answered from the phone".into(),
        },
    );
    match kind {
        ActKind::Answer { request, option } => {
            if let Some(mut e) = s
                .entries
                .iter()
                .find(
                    |e| matches!(&e.body, EntryBody::Permission { request: r, .. } if r == request),
                )
                .cloned()
            {
                if let EntryBody::Permission { answered, .. } = &mut e.body {
                    *answered = Some(option.clone());
                }
                put(s, e);
                put(s, notice);
                s.summary.waiting = s.summary.waiting.saturating_sub(1);
                s.summary.state = SessionState::Working;
            }
        }
        ActKind::AnswerQuestion { request, .. } | ActKind::Decline { request } => {
            if let Some(mut e) = s
                .entries
                .iter()
                .find(|e| matches!(&e.body, EntryBody::Question { request: r, .. } if r == request))
                .cloned()
            {
                if let EntryBody::Question { answered, .. } = &mut e.body {
                    *answered = Some(match kind {
                        ActKind::AnswerQuestion { answers, .. } => answers
                            .iter()
                            .map(|a| a.values.join(", "))
                            .collect::<Vec<_>>()
                            .join("; "),
                        _ => "Skipped".into(),
                    });
                }
                put(s, e);
                put(s, notice);
                s.summary.waiting = s.summary.waiting.saturating_sub(1);
                s.summary.state = SessionState::Working;
            }
        }
        ActKind::Prompt { text, .. } => {
            let listed = media.iter().map(|m| {
                sent.push(m.path.clone());
                EntryMedia {
                    id: sent.len() as u64,
                    name: m.name.clone(),
                    video: m.media_type.starts_with("video/"),
                }
            });
            let body = EntryBody::User {
                text: text.clone(),
                media: listed.collect(),
            };
            put(s, entry(*next_id, body));
            *next_id += 1;
            put(
                s,
                entry(
                    *next_id,
                    EntryBody::Agent {
                        markdown: format!(
                            "(A canned reply to a prompt of {} characters.)",
                            text.chars().count()
                        ),
                        media: Vec::new(),
                    },
                ),
            );
            s.summary.state = SessionState::Idle;
        }
        ActKind::Stop {} => {
            put(
                s,
                entry(
                    *next_id,
                    EntryBody::Notice {
                        text: "Stopped from the phone".into(),
                    },
                ),
            );
            s.summary.state = SessionState::Idle;
        }
        _ => put(s, notice),
    }
    s.summary.updated = now();
}
