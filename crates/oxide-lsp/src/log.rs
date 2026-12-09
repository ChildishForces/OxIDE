//! A language server's log (D-1120): what it wrote to its standard error,
//! what it said through `window/logMessage` and `window/showMessage`, how
//! its process ended, OxIDE's own lines about it (started, stopped, why
//! it couldn't start) and, while tracing is on, every JSON-RPC message
//! both ways. IntelliJ's Language Services keep the same, so a server that
//! stops leaves the reason behind.
//!
//! The log outlives a client: the workbench makes one per server and
//! hands it to each process it starts there ([`crate::LspClient::spawn_logged`]),
//! so a restart keeps what the last one said. It holds at most
//! [`MAX_LINES`] lines, dropping the oldest. Readers follow it by sequence
//! number ([`ServerLog::since`]), which costs an atomic load while
//! nothing's new.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

/// Lines kept, the oldest dropped first.
pub const MAX_LINES: usize = 20_000;

/// A traced message longer than this is cut (a whole file's text).
const MAX_TRACED: usize = 64 * 1024;

/// What a line of the log is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogKind {
    /// The server's standard error.
    Stderr,
    /// `window/logMessage` or `window/showMessage`, by LSP's
    /// `MessageType` (1 error, 2 warning, 3 info, 4 log, 5 debug).
    Message(u8),
    /// OxIDE's own line: started, stopped, exited with a code.
    Ide,
    /// A message OxIDE sent (while tracing).
    Sent,
    /// A message the server sent (while tracing).
    Received,
}

impl LogKind {
    /// A traced JSON-RPC message.
    pub fn is_trace(self) -> bool {
        matches!(self, Self::Sent | Self::Received)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogLine {
    pub at: SystemTime,
    pub kind: LogKind,
    /// One line, or a traced message's JSON whole.
    pub text: String,
    /// OxIDE's own line about a failure (it couldn't start, it stopped).
    pub error: bool,
}

#[derive(Default)]
struct Inner {
    lines: Mutex<VecDeque<LogLine>>,
    /// Lines ever pushed: the sequence number of the next one.
    pushed: AtomicU64,
    trace: AtomicBool,
    /// Someone shows it: the client wakes the UI as lines arrive.
    watched: AtomicBool,
}

/// A server's log, shared by the client's threads and whoever shows it.
#[derive(Clone, Default)]
pub struct ServerLog(Arc<Inner>);

impl std::fmt::Debug for ServerLog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServerLog")
            .field("lines", &self.0.pushed.load(Ordering::Relaxed))
            .finish()
    }
}

impl PartialEq for ServerLog {
    /// The same log, not equal text.
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl ServerLog {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&self, kind: LogKind, text: &str) {
        self.push_line(kind, text, false);
    }

    /// OxIDE's own line about something that went wrong.
    pub fn error(&self, text: &str) {
        self.push_line(LogKind::Ide, text, true);
    }

    fn push_line(&self, kind: LogKind, text: &str, error: bool) {
        let text = if kind.is_trace() && text.len() > MAX_TRACED {
            let mut end = MAX_TRACED;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            format!("{}… ({} bytes)", &text[..end], text.len())
        } else {
            text.trim_end_matches(['\r', '\n']).to_string()
        };
        let mut lines = self.0.lines.lock().unwrap_or_else(|e| e.into_inner());
        if lines.len() == MAX_LINES {
            lines.pop_front();
        }
        lines.push_back(LogLine {
            at: SystemTime::now(),
            kind,
            text,
            error,
        });
        self.0.pushed.fetch_add(1, Ordering::Release);
    }

    /// The sequence number of the next line: what [`since`](Self::since)
    /// takes to read only what's new.
    pub fn seq(&self) -> u64 {
        self.0.pushed.load(Ordering::Acquire)
    }

    /// Lines pushed at or after `seq` (those still kept), and the
    /// sequence number to ask from next.
    pub fn since(&self, seq: u64) -> (Vec<LogLine>, u64) {
        if self.seq() == seq {
            return (Vec::new(), seq);
        }
        let lines = self.0.lines.lock().unwrap_or_else(|e| e.into_inner());
        let next = self.0.pushed.load(Ordering::Acquire);
        let first = next - lines.len() as u64;
        let skip = seq.saturating_sub(first) as usize;
        (lines.iter().skip(skip).cloned().collect(), next)
    }

    /// Every line kept.
    pub fn lines(&self) -> Vec<LogLine> {
        self.since(0).0
    }

    /// Forget every line (Clear Log): readers start again from the next.
    pub fn clear(&self) {
        self.0
            .lines
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }

    /// Whether JSON-RPC messages are logged.
    pub fn tracing(&self) -> bool {
        self.0.trace.load(Ordering::Relaxed)
    }

    pub fn set_tracing(&self, on: bool) {
        self.0.trace.store(on, Ordering::Relaxed);
    }

    /// Whether the UI shows it, and wants a wake as lines arrive.
    pub fn watched(&self) -> bool {
        self.0.watched.load(Ordering::Relaxed)
    }

    pub fn set_watched(&self, on: bool) {
        self.0.watched.store(on, Ordering::Relaxed);
    }

    /// The last of its own failure lines and standard error lines before
    /// it, for a notice: why it stopped, in its words.
    pub fn last_error(&self) -> Option<String> {
        let lines = self.0.lines.lock().unwrap_or_else(|e| e.into_inner());
        lines
            .iter()
            .rev()
            .filter(|l| !l.kind.is_trace())
            .find(|l| {
                l.kind == LogKind::Stderr && !l.text.trim().is_empty()
                    || l.kind == LogKind::Message(1)
            })
            .map(|l| l.text.clone())
    }
}

/// How a process ended, in words: `exit code 1`, `killed by signal 9
/// (SIGKILL)`.
pub fn describe_exit(status: std::process::ExitStatus) -> String {
    if let Some(code) = status.code() {
        return format!("exit code {code}");
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(sig) = status.signal() {
            let name = match sig {
                1 => " (SIGHUP)",
                2 => " (SIGINT)",
                6 => " (SIGABRT)",
                9 => " (SIGKILL)",
                10 => " (SIGBUS)",
                11 => " (SIGSEGV)",
                15 => " (SIGTERM)",
                _ => "",
            };
            return format!("killed by signal {sig}{name}");
        }
    }
    status.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readers_follow_by_sequence_and_old_lines_drop() {
        let log = ServerLog::new();
        log.push(LogKind::Stderr, "one\n");
        let (lines, next) = log.since(0);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].text, "one");
        assert_eq!(log.since(next).0, Vec::new());
        log.push(LogKind::Message(1), "two");
        let (lines, next2) = log.since(next);
        assert_eq!(lines.len(), 1);
        assert_eq!(next2, 2);
        for i in 0..MAX_LINES {
            log.push(LogKind::Stderr, &i.to_string());
        }
        let all = log.lines();
        assert_eq!(all.len(), MAX_LINES);
        assert_eq!(all[0].text, "0");
        // A reader far behind gets what's kept.
        assert_eq!(log.since(1).0.len(), MAX_LINES);
        log.clear();
        assert!(log.lines().is_empty());
        let s = log.seq();
        log.push(LogKind::Ide, "after");
        assert_eq!(log.since(s).0.len(), 1);
    }

    #[test]
    fn the_last_error_is_the_servers_own_words() {
        let log = ServerLog::new();
        log.push(LogKind::Ide, "Started");
        assert_eq!(log.last_error(), None);
        log.push(LogKind::Stderr, "thread 'main' panicked at src/main.rs:3");
        log.push(LogKind::Stderr, "");
        log.push(LogKind::Sent, "{}");
        assert_eq!(
            log.last_error().as_deref(),
            Some("thread 'main' panicked at src/main.rs:3")
        );
    }

    #[test]
    fn traced_messages_are_cut() {
        let log = ServerLog::new();
        log.push(LogKind::Sent, &"é".repeat(MAX_TRACED));
        let l = &log.lines()[0];
        assert!(l.text.len() < MAX_TRACED + 40);
        assert!(l.text.ends_with("bytes)"));
    }
}
