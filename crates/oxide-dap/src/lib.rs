//! A Debug Adapter Protocol client (ADR 0009, D-166). The adapter (e.g.
//! `lldb-dap`) runs as a child process; messages are `Content-Length`
//! framed JSON, as LSP's. Like `oxide-lsp`, nothing here blocks the
//! caller: requests are queued to a writer thread, and responses, events
//! and the adapter's own requests arrive on a channel (`DapClient::poll`),
//! with `wake` called when they do.
//!
//! [`protocol`] has the requests and replies the IDE uses.

pub mod protocol;

use std::io::{BufReader, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};

use serde_json::{Value, json};

/// Something from the adapter.
#[derive(Clone, Debug, PartialEq)]
pub enum DapEvent {
    /// The reply to request `seq` (`command`).
    Response {
        seq: u64,
        command: String,
        success: bool,
        /// Why it failed, if it did.
        message: Option<String>,
        body: Value,
    },
    /// An event (`stopped`, `output`, `terminated`…).
    Event { event: String, body: Value },
    /// A request from the adapter (`runInTerminal`, `startDebugging`):
    /// answer with [`DapClient::respond`].
    Request {
        seq: u64,
        command: String,
        arguments: Value,
    },
    /// The adapter exited or its output ended.
    Closed,
}

pub struct DapClient {
    child: Child,
    out: Sender<Value>,
    events: Receiver<DapEvent>,
    seq: u64,
}

/// Where `name` is: as given if it's a path; else, on macOS, Xcode's
/// (`xcrun -f`: its debug server is signed to debug other processes,
/// which other LLDB builds on the `PATH` may not be, D-166); else on the
/// `PATH`. `None` if nowhere.
pub fn find_adapter(name: &str) -> Option<std::path::PathBuf> {
    let p = Path::new(name);
    if p.components().count() > 1 {
        return p.is_file().then(|| p.to_path_buf());
    }
    #[cfg(target_os = "macos")]
    if let Ok(out) = Command::new("xcrun").args(["-f", name]).output()
        && out.status.success()
    {
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !s.is_empty() {
            return Some(s.into());
        }
    }
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths)
        .map(|dir| dir.join(name))
        .find(|c| c.is_file())
}

impl DapClient {
    /// Start `program args…` as the adapter. `wake` is called (on a reader
    /// thread) whenever something arrives.
    pub fn spawn(
        program: &Path,
        args: &[String],
        wake: impl Fn() + Send + 'static,
    ) -> std::io::Result<Self> {
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let stdin = child.stdin.take().expect("piped");
        let stdout = child.stdout.take().expect("piped");
        let (out, out_rx) = channel::<Value>();
        std::thread::Builder::new()
            .name("dap-writer".into())
            .spawn(move || {
                let mut w = std::io::BufWriter::new(stdin);
                while let Ok(msg) = out_rx.recv() {
                    if oxide_lsp::write_message(&mut w, &msg).is_err() || w.flush().is_err() {
                        return;
                    }
                }
            })?;
        let (tx, events) = channel();
        std::thread::Builder::new()
            .name("dap-reader".into())
            .spawn(move || {
                let mut r = BufReader::new(stdout);
                loop {
                    let ev = match oxide_lsp::read_message(&mut r) {
                        Ok(Some(msg)) => parse(msg),
                        _ => Some(DapEvent::Closed),
                    };
                    let closed = ev == Some(DapEvent::Closed);
                    if let Some(ev) = ev
                        && tx.send(ev).is_err()
                    {
                        return;
                    }
                    wake();
                    if closed {
                        return;
                    }
                }
            })?;
        Ok(Self {
            child,
            out,
            events,
            seq: 0,
        })
    }

    /// Send request `command`; returns its `seq` (its response carries it).
    pub fn request(&mut self, command: &str, arguments: Value) -> u64 {
        self.seq += 1;
        let _ = self.out.send(json!({
            "seq": self.seq,
            "type": "request",
            "command": command,
            "arguments": arguments,
        }));
        self.seq
    }

    /// Answer the adapter's request `seq`.
    pub fn respond(&mut self, seq: u64, command: &str, success: bool, body: Value) {
        self.seq += 1;
        let _ = self.out.send(json!({
            "seq": self.seq,
            "type": "response",
            "request_seq": seq,
            "command": command,
            "success": success,
            "body": body,
        }));
    }

    /// What has arrived since the last call.
    pub fn poll(&self) -> Vec<DapEvent> {
        self.events.try_iter().collect()
    }

    /// Wait up to `timeout` for the next message (tests and tools only; the
    /// IDE polls).
    pub fn wait(&self, timeout: std::time::Duration) -> Option<DapEvent> {
        self.events.recv_timeout(timeout).ok()
    }
}

impl Drop for DapClient {
    fn drop(&mut self) {
        // The adapter usually exits after `disconnect`; make sure.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn parse(msg: Value) -> Option<DapEvent> {
    let str_of = |k: &str| msg[k].as_str().unwrap_or("").to_string();
    match msg["type"].as_str()? {
        "response" => Some(DapEvent::Response {
            seq: msg["request_seq"].as_u64()?,
            command: str_of("command"),
            success: msg["success"].as_bool().unwrap_or(false),
            message: msg["message"].as_str().map(str::to_string),
            body: msg["body"].clone(),
        }),
        "event" => Some(DapEvent::Event {
            event: str_of("event"),
            body: msg["body"].clone(),
        }),
        "request" => Some(DapEvent::Request {
            seq: msg["seq"].as_u64()?,
            command: str_of("command"),
            arguments: msg["arguments"].clone(),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
