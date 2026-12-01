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
    /// The adapter's process; `None` for one that was already running
    /// (`connect`).
    child: Option<Child>,
    /// A connection to close when the client goes (TCP).
    conn: Option<std::net::TcpStream>,
    out: Sender<Value>,
    /// Told when the writer has written everything queued and stopped.
    written: Option<Receiver<()>>,
    events: Receiver<DapEvent>,
    seq: u64,
    /// Where it listens, for an adapter reached over TCP: another session
    /// connects there (DAP's `startDebugging`, D-526).
    address: Option<String>,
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

/// How OxIDE talks to an adapter (D-416).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Transport {
    /// Over its standard input and output (most adapters).
    #[default]
    Stdio,
    /// Over TCP: the adapter listens and prints where (`127.0.0.1:52312`
    /// somewhere on a line of its standard output), and OxIDE connects
    /// (Delve's `dlv dap --listen=127.0.0.1:0`).
    Listens,
}

/// The first `host:port` in a line (`… listening at: 127.0.0.1:52312`).
pub fn listen_address(line: &str) -> Option<String> {
    line.split(|c: char| c.is_whitespace() || c == ',' || c == '"')
        .filter_map(|w| {
            let w = w.trim_end_matches(['.', ')']);
            let (host, port) = w.rsplit_once(':')?;
            let host = host.trim_start_matches('[').trim_end_matches(']');
            let ok_host = host == "localhost"
                || host == "::1"
                || host.split('.').count() == 4 && host.split('.').all(|p| p.parse::<u8>().is_ok());
            (ok_host && port.parse::<u16>().is_ok_and(|p| p > 0)).then(|| {
                if host.contains(':') {
                    format!("[{host}]:{port}")
                } else {
                    format!("{host}:{port}")
                }
            })
        })
        .next()
}

impl DapClient {
    /// Start `program args…` as the adapter, in `cwd` if given (an adapter
    /// that builds what it debugs builds there: Delve, D-416), talking
    /// `transport`. `wake` is called (on a reader thread) whenever
    /// something arrives.
    pub fn start(
        program: &Path,
        args: &[String],
        cwd: Option<&Path>,
        transport: Transport,
        wake: impl Fn() + Send + 'static,
    ) -> std::io::Result<Self> {
        let mut command = Command::new(program);
        command.args(args);
        if let Some(d) = cwd.filter(|d| d.is_dir()) {
            command.current_dir(d);
        }
        match transport {
            Transport::Stdio => Self::spawn_command(command, wake),
            Transport::Listens => Self::spawn_listening(command, wake),
        }
    }

    /// An adapter that listens on TCP: started, its standard output read
    /// until it says where (10 s at most), then connected to; the rest of
    /// its output is drained so it never blocks writing.
    fn spawn_listening(
        mut command: Command,
        wake: impl Fn() + Send + 'static,
    ) -> std::io::Result<Self> {
        use std::io::BufRead;
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let stdout = child.stdout.take().expect("piped");
        let (addr_tx, addr_rx) = channel::<String>();
        std::thread::Builder::new()
            .name("dap-adapter-out".into())
            .spawn(move || {
                let mut sent = false;
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    if !sent && let Some(a) = listen_address(&line) {
                        let _ = addr_tx.send(a);
                        sent = true;
                    }
                }
            })?;
        let addr = match addr_rx.recv_timeout(std::time::Duration::from_secs(10)) {
            Ok(a) => a,
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(std::io::Error::other(
                    "the debugger didn't say where it listens",
                ));
            }
        };
        let stream = std::net::TcpStream::connect(&addr)?;
        let reader = stream.try_clone()?;
        let mut c = Self::over(Some(child), Box::new(stream), Box::new(reader), wake)?;
        c.address = Some(addr);
        Ok(c)
    }

    /// Where it listens, if it's reached over TCP.
    pub fn address(&self) -> Option<&str> {
        self.address.as_deref()
    }

    /// An adapter that's already running and listens at `addr`
    /// (`host:port`): connected to, nothing started (DAP's `debugServer`,
    /// D-466). Closing the client closes the connection, which ends the
    /// adapter's session.
    pub fn connect(addr: &str, wake: impl Fn() + Send + 'static) -> std::io::Result<Self> {
        let stream = std::net::TcpStream::connect(addr)?;
        let reader = stream.try_clone()?;
        let keep = stream.try_clone()?;
        let mut c = Self::over(None, Box::new(stream), Box::new(reader), wake)?;
        c.conn = Some(keep);
        c.address = Some(addr.to_string());
        Ok(c)
    }

    /// Start `program args…` as the adapter, over its standard input and
    /// output. `wake` is called (on a reader thread) whenever something
    /// arrives.
    pub fn spawn(
        program: &Path,
        args: &[String],
        wake: impl Fn() + Send + 'static,
    ) -> std::io::Result<Self> {
        let mut command = Command::new(program);
        command.args(args);
        Self::spawn_command(command, wake)
    }

    fn spawn_command(
        mut command: Command,
        wake: impl Fn() + Send + 'static,
    ) -> std::io::Result<Self> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let stdin = child.stdin.take().expect("piped");
        let stdout = child.stdout.take().expect("piped");
        Self::over(Some(child), Box::new(stdin), Box::new(stdout), wake)
    }

    /// The client over a connection to `child`: a writer and a reader
    /// thread.
    fn over(
        child: Option<Child>,
        writer: Box<dyn std::io::Write + Send>,
        reader: Box<dyn std::io::Read + Send>,
        wake: impl Fn() + Send + 'static,
    ) -> std::io::Result<Self> {
        let (out, out_rx) = channel::<Value>();
        let (written_tx, written) = channel::<()>();
        std::thread::Builder::new()
            .name("dap-writer".into())
            .spawn(move || {
                let mut w = std::io::BufWriter::new(writer);
                while let Ok(msg) = out_rx.recv() {
                    if oxide_lsp::write_message(&mut w, &msg).is_err() || w.flush().is_err() {
                        break;
                    }
                }
                let _ = written_tx.send(());
            })?;
        let (tx, events) = channel();
        std::thread::Builder::new()
            .name("dap-reader".into())
            .spawn(move || {
                let mut r = BufReader::new(reader);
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
            conn: None,
            out,
            written: Some(written),
            events,
            seq: 0,
            address: None,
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

impl DapClient {
    /// End the client once what's queued (a `disconnect`) has been sent
    /// (S14): on a thread of its own, so nothing waits, the writer is given
    /// two seconds to write it, the adapter two more to exit by itself (an
    /// attached program is then detached from, not killed with it), and
    /// only then is the adapter killed and the connection closed.
    pub fn close(mut self) {
        let child = self.child.take();
        let conn = self.conn.take();
        let written = self.written.take();
        // The writer ends once every message queued is written.
        drop(self);
        let _ = std::thread::Builder::new()
            .name("dap-close".into())
            .spawn(move || {
                let grace = std::time::Duration::from_secs(2);
                if let Some(w) = written {
                    let _ = w.recv_timeout(grace);
                }
                if let Some(mut c) = child {
                    let end = std::time::Instant::now() + grace;
                    while std::time::Instant::now() < end {
                        if c.try_wait().ok().flatten().is_some() {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    }
                    let _ = c.kill();
                    let _ = c.wait();
                }
                if let Some(c) = conn {
                    let _ = c.shutdown(std::net::Shutdown::Both);
                }
            });
    }
}

impl Drop for DapClient {
    fn drop(&mut self) {
        // The adapter usually exits after `disconnect`; make sure.
        if let Some(c) = &mut self.child {
            let _ = c.kill();
            let _ = c.wait();
        }
        if let Some(c) = &self.conn {
            let _ = c.shutdown(std::net::Shutdown::Both);
        }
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
