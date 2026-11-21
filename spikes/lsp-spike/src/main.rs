//! Stock rust-analyzer over LSP (D-065): the `ra-spike` scenario through a
//! separate process, to measure what the process boundary costs.
//!
//! ```text
//! lsp-spike [WORKSPACE_DIR] [FILE_IN_IT] [COMPLETE_AFTER]
//! ```
//! Defaults to `fixtures/axum-service`, `src/routes/todos.rs`, `state.`.
//! Runs the `rust-analyzer` on PATH (rustup's), with cache priming on,
//! `checkOnSave` off (no `cargo check`) and experimental diagnostics off,
//! like `ra-spike`. Measures: time until the server is quiescent (loaded
//! and primed), diagnostics for the open file, completion (cold, warm),
//! five edits (didChange → diagnostics published, completion), message
//! sizes, and the server's resident memory.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

struct Server {
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<(Value, usize)>,
    next_id: i64,
    /// Settings returned for `workspace/configuration`.
    settings: Value,
    /// Notifications that arrived while waiting for something else.
    backlog: Vec<Value>,
}

impl Server {
    fn spawn(settings: Value) -> Self {
        let mut child = Command::new("rust-analyzer")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("rust-analyzer on PATH");
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let mut r = BufReader::new(stdout);
            loop {
                let mut len = 0usize;
                loop {
                    let mut line = String::new();
                    if r.read_line(&mut line).unwrap_or(0) == 0 {
                        return;
                    }
                    let line = line.trim_end();
                    if line.is_empty() {
                        break;
                    }
                    if let Some(v) = line.strip_prefix("Content-Length: ") {
                        len = v.parse().unwrap();
                    }
                }
                let mut buf = vec![0; len];
                if r.read_exact(&mut buf).is_err() {
                    return;
                }
                let v: Value = serde_json::from_slice(&buf).expect("json");
                if tx.send((v, len)).is_err() {
                    return;
                }
            }
        });
        Self {
            child,
            stdin,
            rx,
            next_id: 1,
            settings,
            backlog: Vec::new(),
        }
    }

    fn send(&mut self, msg: &Value) -> usize {
        let body = serde_json::to_vec(msg).unwrap();
        write!(self.stdin, "Content-Length: {}\r\n\r\n", body.len()).unwrap();
        self.stdin.write_all(&body).unwrap();
        self.stdin.flush().unwrap();
        body.len()
    }

    fn notify(&mut self, method: &str, params: Value) -> usize {
        self.send(&json!({ "jsonrpc": "2.0", "method": method, "params": params }))
    }

    /// Answer requests the server makes of the client.
    fn answer(&mut self, msg: &Value) {
        let (Some(id), Some(method)) = (msg.get("id"), msg.get("method").and_then(Value::as_str))
        else {
            return;
        };
        let result = match method {
            "workspace/configuration" => {
                let n = msg["params"]["items"].as_array().map_or(1, Vec::len);
                Value::Array(vec![self.settings.clone(); n])
            }
            _ => Value::Null, // workDoneProgress/create, registerCapability, …
        };
        let reply = json!({ "jsonrpc": "2.0", "id": id.clone(), "result": result });
        self.send(&reply);
    }

    /// Next message, answering server requests along the way.
    fn next(&mut self, timeout: Duration) -> Option<(Value, usize)> {
        match self.rx.recv_timeout(timeout) {
            Ok((msg, len)) => {
                if msg.get("id").is_some() && msg.get("method").is_some() {
                    self.answer(&msg);
                }
                Some((msg, len))
            }
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => panic!("rust-analyzer exited"),
        }
    }

    /// Send a request and wait for its response: (result, response bytes).
    fn request(&mut self, method: &str, params: Value) -> (Value, usize) {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        loop {
            let (msg, len) = self
                .next(Duration::from_secs(120))
                .expect("response in time");
            if msg.get("id") == Some(&json!(id)) && msg.get("method").is_none() {
                if let Some(e) = msg.get("error") {
                    panic!("{method} failed: {e}");
                }
                return (msg["result"].clone(), len);
            }
            if msg.get("id").is_none() {
                self.backlog.push(msg);
            }
        }
    }

    /// Wait for a notification matching `pred` (checking the backlog first).
    fn wait_for(&mut self, timeout: Duration, pred: impl Fn(&Value) -> bool) -> Option<Value> {
        if let Some(i) = self.backlog.iter().position(&pred) {
            return Some(self.backlog.remove(i));
        }
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.checked_duration_since(Instant::now())?;
            let (msg, _) = self.next(left)?;
            if pred(&msg) {
                return Some(msg);
            }
        }
    }

    fn rss_mb(&self) -> f64 {
        let out = Command::new("ps")
            .args(["-o", "rss=", "-p", &self.child.id().to_string()])
            .output();
        out.ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .and_then(|s| s.trim().parse::<f64>().ok())
            .map_or(0.0, |kb| kb / 1024.0)
    }
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn uri(p: &Path) -> String {
    format!("file://{}", p.display())
}

/// Zero-based (line, UTF-16 column) of byte offset `at`.
fn position(text: &str, at: usize) -> Value {
    let before = &text[..at];
    let line = before.matches('\n').count();
    let col = before
        .rsplit('\n')
        .next()
        .unwrap_or("")
        .encode_utf16()
        .count();
    json!({ "line": line, "character": col })
}

fn main() {
    let mut args = std::env::args().skip(1);
    let root = std::fs::canonicalize(PathBuf::from(
        args.next()
            .unwrap_or_else(|| "fixtures/axum-service".into()),
    ))
    .expect("workspace dir");
    let file = root.join(args.next().unwrap_or_else(|| "src/routes/todos.rs".into()));
    let anchor = args.next().unwrap_or_else(|| "state.".into());
    let text = std::fs::read_to_string(&file).expect("file");
    let at = text
        .find(&anchor)
        .expect("COMPLETE_AFTER occurs in the file")
        + anchor.len();

    let version = Command::new("rust-analyzer").arg("--version").output().ok();
    let version = version.map_or_else(String::new, |o| {
        String::from_utf8_lossy(&o.stdout).trim().to_string()
    });
    println!("== lsp-spike: {version} over LSP ==");

    let settings = json!({
        "cachePriming": { "enable": true },
        "checkOnSave": false,
        "diagnostics": { "experimental": { "enable": false } },
    });
    let t0 = Instant::now();
    let mut s = Server::spawn(settings.clone());
    let (init, _) = s.request(
        "initialize",
        json!({
            "processId": std::process::id(),
            "rootUri": uri(&root),
            "workspaceFolders": [{ "uri": uri(&root), "name": "fixture" }],
            "initializationOptions": settings,
            "capabilities": {
                "window": { "workDoneProgress": true },
                "workspace": { "configuration": true },
                "textDocument": {
                    "completion": { "completionItem": { "snippetSupport": true } },
                    "publishDiagnostics": { "versionSupport": true },
                    "diagnostic": {},
                },
                "experimental": { "serverStatusNotification": true },
            },
        }),
    );
    let pull = init["capabilities"].get("diagnosticProvider").is_some();
    s.notify("initialized", json!({}));
    let doc = uri(&file);
    s.notify(
        "textDocument/didOpen",
        json!({ "textDocument": { "uri": doc, "languageId": "rust", "version": 0, "text": text } }),
    );
    let initialized_ms = ms(t0);

    // Loaded and primed: rust-analyzer reports `quiescent` when done.
    let quiet = s.wait_for(Duration::from_secs(300), |m| {
        m["method"] == "experimental/serverStatus" && m["params"]["quiescent"] == true
    });
    println!(
        "spawn + initialize: {initialized_ms:.0} ms · quiescent (loaded + primed): {:.0} ms{} · server rss {:.0} MB",
        ms(t0),
        if quiet.is_some() { "" } else { " (timed out)" },
        s.rss_mb()
    );

    // Diagnostics for the open file: pull if supported, else the push.
    let diagnostics = |s: &mut Server, version: i64| -> (f64, usize, usize) {
        let t = Instant::now();
        if pull {
            let (r, bytes) = s.request(
                "textDocument/diagnostic",
                json!({ "textDocument": { "uri": doc } }),
            );
            let n = r["items"].as_array().map_or(0, Vec::len);
            (ms(t), n, bytes)
        } else {
            let m = s
                .wait_for(Duration::from_secs(60), |m| {
                    m["method"] == "textDocument/publishDiagnostics"
                        && m["params"]["uri"] == doc
                        && m["params"]["version"].as_i64().unwrap_or(version) >= version
                })
                .expect("diagnostics published");
            let n = m["params"]["diagnostics"].as_array().map_or(0, Vec::len);
            (ms(t), n, 0)
        }
    };
    let (cold, n, _) = diagnostics(&mut s, 0);
    let (warm, _, bytes) = diagnostics(&mut s, 0);
    println!(
        "diagnostics ({}): first {cold:.1} ms, again {warm:.2} ms ({n} found, {bytes} B)",
        if pull { "pull" } else { "push" }
    );

    let pos = position(&text, at);
    let completion = |s: &mut Server| {
        let t = Instant::now();
        let (r, bytes) = s.request(
            "textDocument/completion",
            json!({
                "textDocument": { "uri": doc },
                "position": pos,
                "context": { "triggerKind": 2, "triggerCharacter": "." },
            }),
        );
        let items = r.get("items").cloned().unwrap_or(r);
        let labels: Vec<String> = items
            .as_array()
            .map(|a| {
                let mut a: Vec<&Value> = a.iter().collect();
                a.sort_by_key(|i| i["sortText"].as_str().unwrap_or("").to_string());
                a.iter()
                    .take(6)
                    .map(|i| i["label"].as_str().unwrap_or("").to_string())
                    .collect()
            })
            .unwrap_or_default();
        let n = items.as_array().map_or(0, Vec::len);
        (ms(t), n, bytes, labels)
    };
    let (cold, n, _, labels) = completion(&mut s);
    let (warm, _, bytes, _) = completion(&mut s);
    println!(
        "completion after `{anchor}`: cold {cold:.1} ms, warm {warm:.2} ms ({n} items, {bytes} B: {}…)",
        labels.join(", ")
    );

    // Typing: the same edits as ra-spike, sent as full-text didChange.
    let mut edited = text.clone();
    edited.push_str("\nfn __ra_spike() -> u32 { let s: &str = 1; 0 }\n");
    for i in 0..5 {
        edited.push_str(&format!("// keystroke {i}\n"));
        let v = i + 1;
        let t = Instant::now();
        let sent = s.notify(
            "textDocument/didChange",
            json!({
                "textDocument": { "uri": doc, "version": v },
                "contentChanges": [{ "text": edited }],
            }),
        );
        let send_ms = ms(t);
        let (c_ms, _, _, _) = completion(&mut s);
        let (d_ms, n, _) = diagnostics(&mut s, v);
        println!(
            "edit {i}: didChange {send_ms:.2} ms ({sent} B) · completion {c_ms:.1} ms · diagnostics {d_ms:.1} ms ({n} found)"
        );
    }
    println!("server rss at end: {:.0} MB", s.rss_mb());

    let _ = s.request("shutdown", Value::Null);
    s.notify("exit", Value::Null);
    let _ = s.child.wait();
}
