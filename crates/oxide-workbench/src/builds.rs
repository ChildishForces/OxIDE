//! Builds (D-614): Build ▸ Build Project (⌘F9) and Build Selected
//! Configuration, as IntelliJ's. A profile says how its project builds
//! (`Contributions::build`), a configuration type how one of its
//! configurations builds without running (`ConfigType::build`); both give
//! a [`BuildCommand`]: a command and, optionally, a reader that turns its
//! standard output into the compiler's messages.
//!
//! A build runs as a program on pipes (`console::Program`). Its output goes
//! to the Build tool window's **Build Output** tab, its messages to the
//! tree there (by file), as build events; when it fails, the workbench
//! shows the window and, unless the setting says not to, the first error
//! in the editor. A message may carry fixes (the compiler's suggestions),
//! which the Build window applies. Nothing here names a tool.

use std::ops::Range;
use std::path::PathBuf;

use oxide_ui::kit::Action;

use crate::console::{Chunk, Program};
use crate::profile::{BuildEvent, OutputKind, RunConfig};

/// Build ▸ Build Project (⌘F9).
pub const BUILD_PROJECT: Action = Action::new("build.buildProject");
/// Build ▸ Build Selected Configuration: the title bar's configuration,
/// built without running.
pub const BUILD_CONFIGURATION: Action = Action::new("build.buildConfiguration");
/// The Build Output tab's Rerun and Stop.
pub const BUILD_AGAIN: Action = Action::new("build.buildAgain");
pub const STOP_BUILD: Action = Action::new("build.stop");

/// The Build window's tab for builds.
pub const VIEW: &str = "Build Output";

/// What builds something: a command, and how to read its standard output
/// (none: every line is shown as it is).
#[derive(Clone)]
pub struct BuildCommand {
    /// The Build window's headline, e.g. "Build app".
    pub title: String,
    pub config: RunConfig,
    pub reader: Option<MakeReader>,
}

impl std::fmt::Debug for BuildCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BuildCommand")
            .field("title", &self.title)
            .field("config", &self.config)
            .field("reader", &self.reader.is_some())
            .finish()
    }
}

impl PartialEq for BuildCommand {
    fn eq(&self, other: &Self) -> bool {
        self.title == other.title && self.config == other.config
    }
}

/// Makes a build's reader (one per build: it may keep state).
pub type MakeReader = std::rc::Rc<dyn Fn() -> Box<dyn BuildOutput>>;

/// Reads a build tool's standard output, a line at a time.
pub trait BuildOutput {
    fn line(&mut self, line: &str) -> Vec<BuildLine>;
}

/// What a line of a build's output is.
#[derive(Clone, Debug, PartialEq)]
pub enum BuildLine {
    /// Text for the console (with its line break).
    Text(String),
    /// A compiler message: for the tree, its text for the console.
    Message(BuildMessage),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
    Info,
}

/// A compiler's message (an error, a warning) where it points.
#[derive(Clone, Debug, PartialEq)]
pub struct BuildMessage {
    pub severity: Severity,
    /// Its first line: "error[E0425]: cannot find value `x` in this scope".
    pub title: String,
    /// The file (absolute), and the 0-based line and column (chars).
    pub file: Option<PathBuf>,
    pub line: usize,
    pub col: usize,
    /// How the compiler shows it (the console's text; may hold ANSI).
    pub rendered: String,
    /// What would fix it (the compiler's suggestions).
    pub fixes: Vec<BuildFix>,
}

/// A fix: edits to files.
#[derive(Clone, Debug, PartialEq)]
pub struct BuildFix {
    pub title: String,
    pub edits: Vec<FixEdit>,
}

/// Replace `bytes` of `file` (as it was built) with `text`.
#[derive(Clone, Debug, PartialEq)]
pub struct FixEdit {
    pub file: PathBuf,
    pub bytes: Range<usize>,
    pub text: String,
}

/// A build that ended: how, and its messages.
#[derive(Clone, Debug, PartialEq)]
pub struct Finished {
    pub ok: bool,
    pub messages: Vec<BuildMessage>,
    /// Why it was run (a step before launching a configuration).
    pub purpose: Purpose,
}

impl Finished {
    /// The first error that points at a file.
    pub fn first_error(&self) -> Option<&BuildMessage> {
        self.messages
            .iter()
            .find(|m| m.severity == Severity::Error && m.file.is_some())
    }
}

/// Why a build runs.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Purpose {
    /// Asked for (Build Project, Build Configuration…).
    #[default]
    Asked,
    /// A step before launching a configuration (D-615): what waits for it.
    BeforeLaunch(u64),
    /// An agent's `build_project` (D-692): the call waiting for it.
    Tool(u64),
}

struct Running {
    program: Program,
    reader: Option<Box<dyn BuildOutput>>,
    /// Standard output not yet a whole line.
    partial: String,
    messages: Vec<BuildMessage>,
    purpose: Purpose,
}

/// Runs builds, one at a time: a new one stops the one under way, but
/// builds before launches wait for each other (D-617: a compound's).
#[derive(Default)]
pub struct Builder {
    running: Option<Running>,
    /// The last build asked for (Rerun).
    pub last: Option<BuildCommand>,
    events: Vec<BuildEvent>,
    /// Builds that ended without running out (they couldn't start, or a
    /// new build stopped them).
    ended: Vec<Finished>,
    /// Builds before launches waiting for the one under way.
    queue: std::collections::VecDeque<(BuildCommand, Purpose, crate::console::Wake)>,
}

impl Builder {
    /// Start `command`, stopping a build under way (a build before a
    /// launch waits for another such instead). Its events and its end come
    /// from `poll`.
    pub fn start(&mut self, command: BuildCommand, purpose: Purpose, wake: crate::console::Wake) {
        let before = |p: &Purpose| matches!(p, Purpose::BeforeLaunch(_));
        if let Some(r) = &self.running
            && before(&purpose)
            && before(&r.purpose)
        {
            self.queue.push_back((command, purpose, wake));
            return;
        }
        if let Some(r) = self.running.take() {
            r.program.terminate();
            self.events.push(BuildEvent::Finished {
                ok: false,
                message: Some("stopped".into()),
            });
            self.ended.push(Finished {
                ok: false,
                messages: r.messages,
                purpose: r.purpose,
            });
        }
        self.events.push(BuildEvent::Started {
            view: VIEW.into(),
            title: command.title.clone(),
            rerun: Some(BUILD_AGAIN),
            stop: Some(STOP_BUILD),
        });
        let c = &command.config;
        let mut line = vec![c.program.clone()];
        line.extend(c.args.iter().cloned());
        self.events.push(BuildEvent::Output {
            text: format!("{}\n", crate::run_configs::join_args(&line)),
            kind: OutputKind::Command,
        });
        match Program::spawn(c, wake) {
            Ok(program) => {
                self.last = Some(command.clone());
                self.running = Some(Running {
                    reader: command.reader.as_ref().map(|r| r()),
                    program,
                    partial: String::new(),
                    messages: Vec::new(),
                    purpose,
                });
            }
            Err(e) => {
                self.events.push(BuildEvent::Output {
                    text: format!("Can't run {}: {e}\n", c.program),
                    kind: OutputKind::Err,
                });
                self.events.push(BuildEvent::Finished {
                    ok: false,
                    message: Some(format!("can't run {}", c.program)),
                });
                // Nothing to wait for: it ended now.
                self.ended.push(Finished {
                    ok: false,
                    messages: Vec::new(),
                    purpose,
                });
            }
        }
    }

    /// Stop the build under way (the Build window's Stop).
    pub fn stop(&mut self) -> bool {
        match &self.running {
            Some(r) => {
                r.program.interrupt();
                true
            }
            None => false,
        }
    }

    pub fn running(&self) -> bool {
        self.running.is_some()
    }

    /// What happened since the last call: the Build window's events, and
    /// the builds that ended (the next waiting one started).
    pub fn poll(&mut self) -> (Vec<BuildEvent>, Vec<Finished>) {
        let mut ended = std::mem::take(&mut self.ended);
        let mut done = None;
        if let Some(r) = &mut self.running {
            for chunk in r.program.poll() {
                match chunk {
                    Chunk::Out(b) => {
                        r.partial.push_str(&String::from_utf8_lossy(&b));
                        while let Some(nl) = r.partial.find('\n') {
                            let line: String = r.partial.drain(..=nl).collect();
                            read_line(r, &line, &mut self.events);
                        }
                    }
                    Chunk::Err(b) => self.events.push(BuildEvent::Output {
                        text: String::from_utf8_lossy(&b).into_owned(),
                        kind: OutputKind::Err,
                    }),
                    // A task's (D-801): builds run programs.
                    Chunk::System(_) | Chunk::Styled(..) | Chunk::Link(..) | Chunk::Edit(..) => {}
                    Chunk::Exit(code) => {
                        let rest = std::mem::take(&mut r.partial);
                        if !rest.is_empty() {
                            read_line(r, &rest, &mut self.events);
                        }
                        let ok = code == Some(0);
                        let errors = r
                            .messages
                            .iter()
                            .filter(|m| m.severity == Severity::Error)
                            .count();
                        let warnings = r
                            .messages
                            .iter()
                            .filter(|m| m.severity == Severity::Warning)
                            .count();
                        let message = (!ok).then(|| match (errors, code) {
                            (0, None) => "stopped".to_string(),
                            (0, Some(c)) => format!("exit code {c}"),
                            (1, _) => "1 error".to_string(),
                            (n, _) => format!("{n} errors"),
                        });
                        let summary = match (errors, warnings) {
                            (0, 0) => String::new(),
                            (e, w) => format!(
                                "{}{}{}\n",
                                count(e, "error"),
                                if e > 0 && w > 0 { ", " } else { "" },
                                count(w, "warning")
                            ),
                        };
                        if !summary.is_empty() {
                            self.events.push(BuildEvent::Output {
                                text: summary,
                                kind: OutputKind::Out,
                            });
                        }
                        self.events.push(BuildEvent::Finished { ok, message });
                        done = Some(Finished {
                            ok,
                            messages: std::mem::take(&mut r.messages),
                            purpose: r.purpose.clone(),
                        });
                    }
                }
            }
            if done.is_some() {
                self.running = None;
            }
        }
        ended.extend(done);
        if self.running.is_none()
            && let Some((c, p, w)) = self.queue.pop_front()
        {
            self.start(c, p, w);
        }
        ended.append(&mut self.ended);
        (std::mem::take(&mut self.events), ended)
    }
}

/// "2 errors", "1 warning", "" for none.
fn count(n: usize, what: &str) -> String {
    match n {
        0 => String::new(),
        1 => format!("1 {what}"),
        n => format!("{n} {what}s"),
    }
}

/// A line of standard output through the build's reader, as events.
fn read_line(r: &mut Running, line: &str, events: &mut Vec<BuildEvent>) {
    let lines = match &mut r.reader {
        Some(reader) => reader.line(line),
        None => vec![BuildLine::Text(line.to_string())],
    };
    for l in lines {
        match l {
            BuildLine::Text(text) => events.push(BuildEvent::Output {
                text,
                kind: OutputKind::Out,
            }),
            BuildLine::Message(m) => {
                // The same message again (a crate built twice, as a
                // program and as its tests): once is enough.
                if r.messages.iter().any(|o| {
                    (&o.title, &o.file, o.line, o.col) == (&m.title, &m.file, m.line, m.col)
                }) {
                    continue;
                }
                let mut text = m.rendered.clone();
                if !text.ends_with('\n') {
                    text.push('\n');
                }
                events.push(BuildEvent::Output {
                    text,
                    kind: if m.severity == Severity::Error {
                        OutputKind::Err
                    } else {
                        OutputKind::Out
                    },
                });
                r.messages.push(m.clone());
                events.push(BuildEvent::Message(m));
            }
        }
    }
}

/// A fix's edits to one file's text (`text` as it is now) as LSP edits
/// (UTF-16 positions), latest first not needed: they don't overlap. An
/// edit past the end of the text (the file changed since) is `None`.
pub fn lsp_edits(text: &str, edits: &[&FixEdit]) -> Option<Vec<(oxide_lsp::Range, String)>> {
    let position = |byte: usize| -> Option<oxide_lsp::Position> {
        if byte > text.len() || !text.is_char_boundary(byte) {
            return None;
        }
        let before = &text[..byte];
        let line = before.matches('\n').count();
        let start = before.rfind('\n').map_or(0, |i| i + 1);
        let character = before[start..].encode_utf16().count();
        Some(oxide_lsp::Position {
            line: line as u32,
            character: character as u32,
        })
    };
    edits
        .iter()
        .map(|e| {
            Some((
                oxide_lsp::Range {
                    start: position(e.bytes.start)?,
                    end: position(e.bytes.end)?,
                },
                e.text.clone(),
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// Reads `M:<file>:<line>:<title>` lines as errors, others as text.
    struct Reader;
    impl BuildOutput for Reader {
        fn line(&mut self, line: &str) -> Vec<BuildLine> {
            match line.trim_end().strip_prefix("M:") {
                Some(rest) => {
                    let mut p = rest.splitn(3, ':');
                    let (file, line, title) =
                        (p.next().unwrap(), p.next().unwrap(), p.next().unwrap());
                    vec![BuildLine::Message(BuildMessage {
                        severity: Severity::Error,
                        title: title.into(),
                        file: Some(file.into()),
                        line: line.parse().unwrap(),
                        col: 0,
                        rendered: format!("error: {title}"),
                        fixes: Vec::new(),
                    })]
                }
                None => vec![BuildLine::Text(line.to_string())],
            }
        }
    }

    fn reader() -> Box<dyn BuildOutput> {
        Box::new(Reader)
    }

    /// A build's output becomes events: its command, its messages (with
    /// their text in the console), its end; it reports how it ended and
    /// the first error.
    #[cfg(unix)]
    #[test]
    fn a_build_reports_its_messages_and_its_end() {
        let mut b = Builder::default();
        b.start(
            BuildCommand {
                title: "Build app".into(),
                config: RunConfig {
                    name: String::new(),
                    program: "sh".into(),
                    args: vec![
                        "-c".into(),
                        "echo hello; echo M:/p/a.rs:3:bad; echo oops >&2; exit 1".into(),
                    ],
                    cwd: std::env::temp_dir(),
                    env: Vec::new(),
                    ..Default::default()
                },
                reader: Some(std::rc::Rc::new(reader)),
            },
            Purpose::BeforeLaunch(7),
            Arc::new(|| {}),
        );
        let mut events = Vec::new();
        let finished = loop {
            let (e, done) = b.poll();
            events.extend(e);
            if let Some(d) = done.into_iter().next() {
                break d;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        assert!(!finished.ok);
        assert_eq!(finished.purpose, Purpose::BeforeLaunch(7));
        let first = finished.first_error().unwrap();
        assert_eq!((first.title.as_str(), first.line), ("bad", 3));
        assert!(matches!(&events[0], BuildEvent::Started { view, .. } if view == VIEW));
        assert!(
            matches!(&events[1], BuildEvent::Output { text, kind: OutputKind::Command } if text.starts_with("sh -c"))
        );
        assert!(
            events
                .iter()
                .any(|e| matches!(e, BuildEvent::Message(m) if m.title == "bad"))
        );
        assert!(events.iter().any(
            |e| matches!(e, BuildEvent::Output { text, kind: OutputKind::Out } if text == "hello\n")
        ));
        assert!(events.iter().any(
            |e| matches!(e, BuildEvent::Output { text, kind: OutputKind::Err } if text.contains("oops"))
        ));
        assert_eq!(
            events.last(),
            Some(&BuildEvent::Finished {
                ok: false,
                message: Some("1 error".into())
            })
        );
        assert!(!b.running());
    }

    #[test]
    fn fixes_become_lsp_edits_in_utf16() {
        let text = "fn é() {\n    let x = 1;\n}\n";
        let at = text.find("x").unwrap();
        let e = FixEdit {
            file: "/p/a.rs".into(),
            bytes: at..at + 1,
            text: "_x".into(),
        };
        let edits = lsp_edits(text, &[&e]).unwrap();
        assert_eq!(edits[0].0.start.line, 1);
        assert_eq!(edits[0].0.start.character, 8);
        let tail = "fn é".len();
        let e2 = FixEdit {
            bytes: tail..tail,
            ..e.clone()
        };
        assert_eq!(lsp_edits(text, &[&e2]).unwrap()[0].0.start.character, 4);
        let past = FixEdit {
            bytes: 999..1000,
            ..e
        };
        assert!(lsp_edits(text, &[&past]).is_none());
    }
}
