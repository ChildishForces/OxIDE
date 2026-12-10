//! The IDE's MCP server for clients outside it (S11, D-693): Claude
//! Code, Codex, Gemini or any MCP client reaches the IDE's tools over
//! MCP's Streamable HTTP transport, on this machine only.
//!
//! - **Where:** `http://127.0.0.1:<port>/mcp`, one server for the app
//!   (every project window), started when Settings ▸ Tools ▸ MCP Server
//!   turns it on. The port is the setting's, or the next free one; what
//!   it is and the token are written to `mcp-server.json` in OxIDE's data
//!   folder (owner-only), where `oxide mcp` (the stdio bridge) reads it.
//! - **Security:** it listens on the loopback interface only; every
//!   request needs `Authorization: Bearer <token>`, one of the client
//!   apps' tokens (`mcp_tokens`, D-777): the server knows which app calls,
//!   and a revoked token is refused from its next request on (its open
//!   connections closed); a request whose `Origin` or `Host` isn't this
//!   machine's is refused (MCP's guard against DNS rebinding).
//! - **The transport:** each `POST` carries one JSON-RPC message (or a
//!   batch) and is answered with JSON (`application/json`), which the
//!   spec allows in place of an event stream; `initialize` gives an
//!   `Mcp-Session-Id`; notifications get `202 Accepted`; `GET` (a stream
//!   of the server's own messages) is `405`, as the spec allows, since
//!   the server sends none; `DELETE` ends a session.
//! - **Calls:** `tools/list` is answered here; `tools/call` goes to the
//!   project window whose folder holds the call's `projectPath` (or the
//!   bridge's folder); a folder in no open project is refused, and a
//!   client that says neither gets the only open project (D-706). It
//!   waits for the answer: the workbench runs it on the UI thread, as an
//!   agent's call over ACP.
//! - **Limits** (D-705): at most 32 connections at once, a request's
//!   headers at most 64 KB (100 of them, 8 KB a line), its body 16 MB,
//!   60 s to send it.
//!
//! Nothing here names a client.

use std::collections::{BTreeSet, HashMap};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

pub use crate::mcp_tokens::Client;

/// The port tried first (then the next nineteen).
pub const DEFAULT_PORT: u16 = 64_360;
/// The MCP revisions served, oldest first; the newest unless the client
/// asks for one of these.
const VERSIONS: [&str; 4] = ["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"];
/// The header the stdio bridge names its folder in.
pub const PROJECT_HEADER: &str = "x-oxide-project";
/// How long a call may take (a build, a run) before the client is told.
const CALL_TIMEOUT: Duration = Duration::from_secs(30 * 60);
/// Connections served at once (D-705): more are answered 503 and closed.
pub const MAX_CONNECTIONS: usize = 32;
/// How long a connection may wait for a client's request's bytes.
const READ_TIMEOUT: Duration = Duration::from_secs(60);
/// A request line's or a header's length at most, how many headers, and
/// all of them together (D-705).
const MAX_LINE: usize = 8 * 1024;
const MAX_HEADERS: usize = 100;
const MAX_HEAD: usize = 64 * 1024;

/// A call from outside, for a project window to run.
pub struct RemoteCall {
    pub id: u64,
    /// The client app that called (D-777).
    pub client: Client,
    pub name: String,
    pub arguments: Value,
    pub reply: Sender<Value>,
}

/// A project window that takes calls.
struct Endpoint {
    key: u64,
    root: PathBuf,
    tx: Sender<RemoteCall>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

struct Running {
    port: u16,
    stop: Arc<AtomicBool>,
}

static ENDPOINTS: Mutex<Vec<Endpoint>> = Mutex::new(Vec::new());
static SERVER: Mutex<Option<Running>> = Mutex::new(None);
static NEXT: AtomicU64 = AtomicU64::new(1);
/// The tools clients aren't offered, and router mode (S19), as the
/// settings say.
static EXPOSURE: Mutex<Option<(BTreeSet<String>, bool)>> = Mutex::new(None);

/// The tools listed in router mode, besides the router's own: the ones
/// agents reach for most.
pub const ROUTER_CORE: &[&str] = &[
    "get_file_problems",
    "build_project",
    "search_symbol",
    "get_symbol_info",
    "search_text",
    "read_file",
    "replace_text_in_file",
    "rename_refactoring",
];

/// What the server offers: these tools off, and router mode on or off.
pub fn set_exposure(disabled: BTreeSet<String>, router: bool) {
    if let Ok(mut e) = EXPOSURE.lock() {
        *e = Some((disabled, router));
    }
}

fn exposure() -> (BTreeSet<String>, bool) {
    EXPOSURE
        .lock()
        .ok()
        .and_then(|e| e.clone())
        .unwrap_or_default()
}

/// The router's own tools (S19).
pub(crate) fn router_tools() -> Vec<Value> {
    vec![
        json!({
            "name": "find_tools",
            "description": "Find more of the IDE's tools than are listed: the ones whose name or description has the words given (none: every one). Answers with each one's name, description and input schema; call one with call_tool.",
            "inputSchema": {
                "type": "object",
                "properties": { "query": { "type": "string", "description": "Words to look for." } },
            },
            "annotations": { "readOnlyHint": true },
        }),
        json!({
            "name": "call_tool",
            "description": "Call one of the IDE's tools that find_tools found, by name, with its arguments.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "The tool's name, as find_tools gives it." },
                    "arguments": { "type": "object", "description": "The tool's arguments, as its input schema says." },
                    "projectPath": { "type": "string", "description": "The project's folder, when several are open in OxIDE." },
                },
                "required": ["name"],
            },
        }),
    ]
}

/// The tools on offer (`disabled` off), all of them or (`router`) the
/// core ones and the router's.
pub fn exposed_list(disabled: &BTreeSet<String>, router: bool) -> Value {
    let mut v = crate::agent_tools::remote_list();
    if let Some(t) = v["tools"].as_array_mut() {
        t.retain(|t| {
            let name = t["name"].as_str().unwrap_or("");
            !disabled.contains(name) && (!router || ROUTER_CORE.contains(&name))
        });
        if router {
            t.extend(router_tools());
        }
    }
    v
}

/// The tool a `tools/call` runs and its arguments (`call_tool`'s
/// unwrapped), or the answer itself: find_tools', or a turned-off tool's
/// error.
fn route(
    params: &Value,
    disabled: &BTreeSet<String>,
    router: bool,
) -> Result<(String, Value), Value> {
    let (mut name, mut args) = crate::agent_tools::call_of(params);
    if router && name == "find_tools" {
        return Err(find_tools(disabled, args["query"].as_str().unwrap_or("")));
    }
    if router && name == "call_tool" {
        name = args["name"].as_str().unwrap_or("").to_string();
        let mut inner = args["arguments"].clone();
        if !inner.is_object() {
            inner = json!({});
        }
        if let Some(p) = args.get("projectPath").cloned()
            && let Some(o) = inner.as_object_mut()
        {
            o.entry("projectPath").or_insert(p);
        }
        args = inner;
    }
    if disabled.contains(&name) {
        return Err(crate::agent_tools::text(
            format!("The tool {name} is turned off in OxIDE's MCP Server settings."),
            true,
        ));
    }
    Ok((name, args))
}

/// find_tools' answer: the tools on offer, not listed, whose name or
/// description has every word of `query`.
fn find_tools(disabled: &BTreeSet<String>, query: &str) -> Value {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let found: Vec<Value> = crate::agent_tools::remote_list()["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| {
            let name = t["name"].as_str().unwrap_or("");
            let hay = format!("{name} {}", t["description"].as_str().unwrap_or("")).to_lowercase();
            !disabled.contains(name)
                && !ROUTER_CORE.contains(&name)
                && words.iter().all(|w| hay.contains(w.as_str()))
        })
        .cloned()
        .collect();
    let text = if found.is_empty() {
        "No tool matches.".to_string()
    } else {
        serde_json::to_string_pretty(&found).unwrap_or_default()
    };
    crate::agent_tools::text(text, false)
}

/// A project window's registration: unregistered when dropped.
pub struct Registration {
    pub key: u64,
    pub calls: Receiver<RemoteCall>,
}

impl Drop for Registration {
    fn drop(&mut self) {
        if let Ok(mut e) = ENDPOINTS.lock() {
            e.retain(|x| x.key != self.key);
        }
    }
}

/// Take calls for the project in `root`; `wake` wakes its window.
pub fn register(root: &Path, wake: Arc<dyn Fn() + Send + Sync>) -> Registration {
    let key = NEXT.fetch_add(1, Ordering::Relaxed);
    let (tx, calls) = channel();
    if let Ok(mut e) = ENDPOINTS.lock() {
        e.push(Endpoint {
            key,
            root: canonical(root),
            tx,
            wake,
        });
    }
    Registration { key, calls }
}

fn canonical(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

/// A fresh call number.
pub fn next_id() -> u64 {
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Where the server says where it is: `mcp-server.json` in the data
/// folder.
pub fn info_path() -> Option<PathBuf> {
    crate::state::data_dir().map(|d| d.join("mcp-server.json"))
}

/// Write `text` to `path`, readable and writable by its owner only.
fn write_private(path: &Path, text: &str) -> Result<(), String> {
    crate::mcp_tokens::write_private(path, text)
}

/// What `mcp-server.json` says: the port of a running server (each
/// client's token is its own, in `mcp_tokens`).
#[derive(Clone, Debug, PartialEq)]
pub struct Info {
    pub port: u16,
    pub pid: u32,
}

impl Info {
    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}/mcp", self.port)
    }
}

/// The running server's details, if one wrote them.
pub fn read_info() -> Option<Info> {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(info_path()?).ok()?).ok()?;
    Some(Info {
        port: v["port"].as_u64()? as u16,
        pid: v["pid"].as_u64().unwrap_or(0) as u32,
    })
}

/// The port it listens on, if it's running in this process.
pub fn running_port() -> Option<u16> {
    SERVER.lock().ok()?.as_ref().map(|r| r.port)
}

/// Start the server (on `port`, else the next free one of twenty) or
/// stop it, as the setting says. Does nothing if it's already so. The
/// port it took, if it runs.
pub fn ensure(on: bool, port: u16) -> Result<Option<u16>, String> {
    let mut server = SERVER.lock().map_err(|_| "busy")?;
    if !on {
        if let Some(r) = server.take() {
            r.stop.store(true, Ordering::Relaxed);
            // Wakes the accept loop so it sees the stop.
            let _ = TcpStream::connect(("127.0.0.1", r.port));
            if let Some(p) = info_path()
                && read_info().is_some_and(|i| i.pid == std::process::id())
            {
                let _ = std::fs::remove_file(p);
            }
        }
        return Ok(None);
    }
    if let Some(r) = server.as_ref() {
        return Ok(Some(r.port));
    }
    let dir = crate::state::data_dir().ok_or("there's no data folder")?;
    // OxIDE's own agent sessions' bridge has an internal token, in
    // memory (D-867): one D-777 kept on disk is dropped.
    let _ = crate::mcp_tokens::tidy(&dir);
    let verifier = Arc::new(crate::mcp_tokens::Verifier::new(dir));
    let base = if port == 0 { DEFAULT_PORT } else { port };
    let listener = (0..20u16)
        .filter_map(|i| base.checked_add(i))
        .find_map(|p| TcpListener::bind(("127.0.0.1", p)).ok())
        .ok_or_else(|| format!("ports {base} to {} are all taken", base.saturating_add(19)))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let stop = Arc::new(AtomicBool::new(false));
    let info = json!({ "port": port, "pid": std::process::id() });
    if let Some(p) = info_path() {
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        write_private(&p, &info.to_string())?;
    }
    let s = stop.clone();
    std::thread::Builder::new()
        .name("mcp-server".into())
        .spawn(move || serve(listener, port, verifier, s))
        .map_err(|e| e.to_string())?;
    *server = Some(Running { port, stop });
    Ok(Some(port))
}

fn serve(
    listener: TcpListener,
    port: u16,
    verifier: Arc<crate::mcp_tokens::Verifier>,
    stop: Arc<AtomicBool>,
) {
    let sessions: Arc<Mutex<HashMap<String, String>>> = Arc::default();
    let live = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    for stream in listener.incoming() {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let Ok(mut stream) = stream else { continue };
        // At most so many at once (D-705): a thread each.
        if live.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
            live.fetch_sub(1, Ordering::SeqCst);
            let _ = Response::status(503, "too many connections").write(&mut stream);
            continue;
        }
        let (verifier, sessions, done) = (verifier.clone(), sessions.clone(), live.clone());
        let spawned = std::thread::Builder::new()
            .name("mcp-connection".into())
            .spawn(move || {
                let auth = |t: &str| verifier.check(t);
                let _ = connection(stream, port, &auth, &sessions);
                done.fetch_sub(1, Ordering::SeqCst);
            });
        if spawned.is_err() {
            // The thread never ran: its count goes here.
            live.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

/// A line of at most `max` bytes (its ending included); an error if
/// it's longer. 0 at the stream's end.
fn read_line_max(r: &mut impl BufRead, line: &mut String, max: usize) -> std::io::Result<usize> {
    let n = r.take(max as u64).read_line(line)?;
    if n == max && !line.ends_with('\n') {
        return Err(std::io::Error::other("a line is too long"));
    }
    Ok(n)
}

/// An HTTP request: method, path, headers (lower-case names), body.
#[derive(Debug, Default)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }
}

/// Read one request; `None` at the connection's end.
pub fn read_request(r: &mut impl BufRead) -> std::io::Result<Option<Request>> {
    let mut line = String::new();
    if read_line_max(r, &mut line, MAX_LINE)? == 0 {
        return Ok(None);
    }
    let mut head = line.len();
    let mut parts = line.split_whitespace();
    let mut req = Request {
        method: parts.next().unwrap_or("").to_string(),
        path: parts.next().unwrap_or("").to_string(),
        ..Default::default()
    };
    loop {
        let mut h = String::new();
        let n = read_line_max(r, &mut h, MAX_LINE)?;
        if n == 0 {
            return Ok(None);
        }
        head += n;
        if head > MAX_HEAD || req.headers.len() >= MAX_HEADERS {
            return Err(std::io::Error::other("the request's headers are too big"));
        }
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((n, v)) = h.split_once(':') {
            req.headers
                .push((n.trim().to_ascii_lowercase(), v.trim().to_string()));
        }
    }
    let len: usize = req
        .header("content-length")
        .and_then(|l| l.parse().ok())
        .unwrap_or(0);
    if len > 16 * 1024 * 1024 {
        return Err(std::io::Error::other("too big"));
    }
    req.body = vec![0; len];
    r.read_exact(&mut req.body)?;
    Ok(Some(req))
}

/// A response: status, extra headers, body (JSON when not empty); and
/// the client whose token the request had (not sent).
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
    pub client: Option<Client>,
}

impl Response {
    fn json(v: &Value) -> Self {
        Self {
            status: 200,
            headers: Vec::new(),
            body: v.to_string(),
            client: None,
        }
    }

    fn status(status: u16, why: &str) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: if why.is_empty() {
                String::new()
            } else {
                json!({ "error": why }).to_string()
            },
            client: None,
        }
    }

    fn write(&self, w: &mut impl Write) -> std::io::Result<()> {
        let reason = match self.status {
            200 => "OK",
            202 => "Accepted",
            400 => "Bad Request",
            401 => "Unauthorized",
            403 => "Forbidden",
            404 => "Not Found",
            405 => "Method Not Allowed",
            503 => "Service Unavailable",
            _ => "Error",
        };
        let mut head = format!(
            "HTTP/1.1 {} {reason}\r\nContent-Length: {}\r\n",
            self.status,
            self.body.len()
        );
        if !self.body.is_empty() {
            head.push_str("Content-Type: application/json\r\n");
        }
        for (n, v) in &self.headers {
            head.push_str(&format!("{n}: {v}\r\n"));
        }
        head.push_str("\r\n");
        w.write_all(head.as_bytes())?;
        w.write_all(self.body.as_bytes())?;
        w.flush()
    }
}

/// The connections open now, by the client their last request was
/// from: revoking a client's token closes its own (D-777).
static OPEN: Mutex<Vec<(u64, String, TcpStream)>> = Mutex::new(Vec::new());

/// Close client `id`'s open connections (its token was revoked or
/// regenerated): a call it's waiting on is dropped, and it must connect
/// again, with a token that's valid.
pub fn disconnect(id: &str) {
    if let Ok(mut open) = OPEN.lock() {
        open.retain(|(_, client, s)| {
            if client == id {
                let _ = s.shutdown(std::net::Shutdown::Both);
                false
            } else {
                true
            }
        });
    }
}

/// How many connections client `id` has open.
pub fn open_connections(id: &str) -> usize {
    OPEN.lock()
        .map(|o| o.iter().filter(|(_, c, _)| c == id).count())
        .unwrap_or(0)
}

/// A connection's place in [`OPEN`], given up when it ends.
struct Opened(u64);

impl Drop for Opened {
    fn drop(&mut self) {
        if let Ok(mut open) = OPEN.lock() {
            open.retain(|(k, _, _)| *k != self.0);
        }
    }
}

fn connection(
    stream: TcpStream,
    port: u16,
    auth: &Auth<'_>,
    sessions: &Mutex<HashMap<String, String>>,
) -> std::io::Result<()> {
    stream.set_read_timeout(Some(READ_TIMEOUT))?;
    let key = next_id();
    let _opened = Opened(key);
    let mut out = stream.try_clone()?;
    let mut r = BufReader::new(stream.try_clone()?);
    while let Some(req) = read_request(&mut r)? {
        let close = req
            .header("connection")
            .is_some_and(|c| c.eq_ignore_ascii_case("close"));
        // Before the call runs, the connection is its client's, so
        // revoking the client closes it even while the call waits.
        let client = authorized(&req, auth);
        if let Some(c) = &client
            && let Ok(mut open) = OPEN.lock()
        {
            match open.iter_mut().find(|(k, _, _)| *k == key) {
                Some(e) => e.1 = c.id.clone(),
                None => open.push((key, c.id.clone(), stream.try_clone()?)),
            }
        }
        let resp = handle(&req, port, &|_| client.clone(), sessions, &dispatch);
        resp.write(&mut out)?;
        // A refused token ends the connection.
        if close || resp.status == 401 {
            break;
        }
    }
    Ok(())
}

/// The client a request's token is from: `Authorization: Bearer <token>`,
/// the scheme in any case (RFC 9110).
fn authorized(req: &Request, auth: &Auth<'_>) -> Option<Client> {
    req.header("authorization")
        .and_then(|a| a.trim().split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
        .and_then(|(_, t)| auth(t.trim()))
}

/// Whether `host` (a `Host` or an `Origin`'s host) is this machine.
fn local(host: &str) -> bool {
    let h = host
        .trim_start_matches("http://")
        .trim_start_matches("https://");
    let h = h.split('/').next().unwrap_or(h);
    let name = if h.starts_with('[') {
        h.split(']').next().unwrap_or(h).trim_start_matches('[')
    } else {
        h.rsplit_once(':').map_or(h, |(n, _)| n)
    };
    matches!(name, "127.0.0.1" | "localhost" | "::1")
}

/// Runs a tool call somewhere: the project's window, in the app; a
/// stand-in in tests.
pub type Dispatch = dyn Fn(&Client, Option<&Path>, &str, &Value) -> Result<Value, String>;

/// Which client a token is from, if it's valid now (`mcp_tokens::Verifier`
/// in the app; a stand-in in tests).
pub type Auth<'a> = dyn Fn(&str) -> Option<Client> + 'a;

/// Answer one request (pure but for `dispatch`).
pub fn handle(
    req: &Request,
    port: u16,
    auth: &Auth<'_>,
    sessions: &Mutex<HashMap<String, String>>,
    dispatch: &Dispatch,
) -> Response {
    if req
        .header("origin")
        .is_some_and(|o| !local(o) && o != "null")
        || req.header("host").is_some_and(|h| !local(h))
    {
        return Response::status(403, "requests from other origins aren't served");
    }
    let path = req.path.split('?').next().unwrap_or("");
    if path != "/mcp" && path != "/" {
        return Response::status(404, "the MCP endpoint is /mcp");
    }
    let Some(client) = authorized(req, auth) else {
        let mut r = Response::status(
            401,
            "a valid bearer token is needed: this client's was revoked, or it isn't set up (Settings ▸ Tools ▸ MCP Server)",
        );
        r.headers.push((
            "WWW-Authenticate".into(),
            format!("Bearer realm=\"OxIDE\", port=\"{port}\""),
        ));
        return r;
    };
    let mut r = respond(req, &client, sessions, dispatch);
    r.client = Some(client);
    r
}

/// The answer to an authorized request.
fn respond(
    req: &Request,
    client: &Client,
    sessions: &Mutex<HashMap<String, String>>,
    dispatch: &Dispatch,
) -> Response {
    match req.method.as_str() {
        "POST" => {}
        "DELETE" => {
            if let Some(id) = req.header("mcp-session-id")
                && let Ok(mut s) = sessions.lock()
            {
                s.remove(id);
            }
            return Response::status(200, "");
        }
        _ => {
            let mut r = Response::status(405, "");
            r.headers.push(("Allow".into(), "POST, DELETE".into()));
            return r;
        }
    }
    let Ok(msg) = serde_json::from_slice::<Value>(&req.body) else {
        return Response::json(&json!({
            "jsonrpc": "2.0", "id": null,
            "error": { "code": -32700, "message": "Parse error" },
        }));
    };
    let project = req.header(PROJECT_HEADER).map(PathBuf::from);
    let mut new_session = None;
    let mut one = |m: &Value| -> Option<Value> {
        if m["method"] == "initialize" {
            let id = session_id();
            if let Ok(mut s) = sessions.lock() {
                s.insert(id.clone(), client.id.clone());
            }
            new_session = Some(id);
        }
        answer(m, client, project.as_deref(), dispatch)
    };
    let reply = match &msg {
        Value::Array(batch) => {
            let all: Vec<Value> = batch.iter().filter_map(&mut one).collect();
            (!all.is_empty()).then_some(Value::Array(all))
        }
        m => one(m),
    };
    let mut r = match reply {
        Some(v) => Response::json(&v),
        None => Response::status(202, ""),
    };
    if let Some(id) = new_session {
        r.headers.push(("Mcp-Session-Id".into(), id));
    }
    r
}

fn session_id() -> String {
    let mut b = [0u8; 16];
    let _ = getrandom::fill(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// The answer to one JSON-RPC message (`None` for a notification).
pub fn answer(
    msg: &Value,
    client: &Client,
    project: Option<&Path>,
    dispatch: &Dispatch,
) -> Option<Value> {
    let id = msg.get("id")?.clone();
    let method = msg["method"].as_str().unwrap_or("");
    let ok = |result: Value| Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
    let err = |code: i64, message: String| {
        Some(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }))
    };
    match method {
        "initialize" => {
            let asked = msg["params"]["protocolVersion"].as_str().unwrap_or("");
            let version = if VERSIONS.contains(&asked) {
                asked
            } else {
                VERSIONS[VERSIONS.len() - 1]
            };
            ok(json!({
                "protocolVersion": version,
                "capabilities": { "tools": { "listChanged": false } },
                "serverInfo": { "name": "oxide", "title": "OxIDE", "version": crate::agents::CLIENT.1 },
                "instructions": crate::agent_tools::remote_instructions(),
            }))
        }
        "ping" => ok(json!({})),
        "tools/list" => {
            let (disabled, router) = exposure();
            ok(exposed_list(&disabled, router))
        }
        "tools/call" => {
            let (disabled, router) = exposure();
            let (name, args) = match route(&msg["params"], &disabled, router) {
                Ok(call) => call,
                Err(answer) => return ok(answer),
            };
            let project = args["projectPath"]
                .as_str()
                .filter(|p| !p.is_empty())
                .map(PathBuf::from)
                .or_else(|| project.map(Path::to_path_buf));
            match dispatch(client, project.as_deref(), &name, &args) {
                Ok(r) => ok(r),
                Err(e) => ok(crate::agent_tools::text(e, true)),
            }
        }
        other => err(-32601, format!("Method not found: {other}")),
    }
}

/// The window a call goes to (D-706): the open project holding `wanted`
/// (the call's `projectPath`, or the folder the client runs in); a
/// folder in no open project is refused, so an agent working in one
/// folder never changes another project. A client that says neither (a
/// bare HTTP client) gets the only open project, else is asked to name
/// it.
fn choose<'a, E>(
    endpoints: &'a [E],
    wanted: Option<&Path>,
    of: impl Fn(&E) -> &PathBuf,
) -> Result<&'a E, String> {
    let open = || {
        endpoints
            .iter()
            .map(|e| of(e).display().to_string())
            .collect::<Vec<_>>()
            .join(", ")
    };
    if endpoints.is_empty() {
        return Err("No project is open in OxIDE: open one, then call again.".into());
    }
    match wanted {
        Some(p) => endpoints
            .iter()
            .filter(|e| p.starts_with(of(e)))
            .max_by_key(|e| of(e).as_os_str().len())
            .ok_or_else(|| {
                format!(
                    "{} isn't in a project open in OxIDE, so the call wasn't made. Open: {}. Pass `projectPath` to name one.",
                    p.display(),
                    open()
                )
            }),
        None if endpoints.len() == 1 => Ok(&endpoints[0]),
        None => Err(format!(
            "Several projects are open in OxIDE: pass `projectPath` to say which ({}).",
            open()
        )),
    }
}

/// Send a call to the project window that should run it and wait for
/// its answer.
fn dispatch(
    client: &Client,
    project: Option<&Path>,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    let (tx, rx) = channel();
    {
        let endpoints = ENDPOINTS.lock().map_err(|_| "busy")?;
        let wanted = project.map(canonical);
        let e = choose(&endpoints, wanted.as_deref(), |e| &e.root)?;
        e.tx.send(RemoteCall {
            id: next_id(),
            client: client.clone(),
            name: name.to_string(),
            arguments: args.clone(),
            reply: tx,
        })
        .map_err(|_| "the project window closed")?;
        (e.wake)();
    }
    rx.recv_timeout(CALL_TIMEOUT)
        .map_err(|_| format!("{name} took more than 30 minutes, or its window closed"))
}

/// The client a stdio bridge is for, from its arguments (D-777): `--client
/// <id>` (Auto-Configure and Copy Stdio Config write it), OxIDE's own
/// sessions' for `--session`; `None` for a bridge configured before
/// per-app tokens.
pub fn bridge_client(args: &[String]) -> Option<String> {
    if args.iter().any(|a| a == "--session") {
        return Some(crate::mcp_tokens::SESSION_CLIENT.into());
    }
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--client" {
            return it.next().cloned();
        }
        if let Some(v) = a.strip_prefix("--client=") {
            return Some(v.to_string());
        }
    }
    None
}

/// The stdio bridge (`oxide mcp`): send one JSON-RPC line to the server
/// at `info`, with its client's `token`, and give its answer (`None`: a
/// notification). `project` is the folder the bridge runs in.
pub fn forward(
    info: &Info,
    token: &str,
    project: &Path,
    line: &str,
) -> Result<Option<String>, String> {
    let mut s = TcpStream::connect(("127.0.0.1", info.port)).map_err(|e| e.to_string())?;
    s.set_read_timeout(Some(CALL_TIMEOUT + Duration::from_secs(5)))
        .map_err(|e| e.to_string())?;
    let req = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\n{}: {}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{line}",
        info.port,
        token,
        PROJECT_HEADER,
        project.display(),
        line.len()
    );
    s.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut r = BufReader::new(s);
    let mut status = String::new();
    r.read_line(&mut status).map_err(|e| e.to_string())?;
    let code: u16 = status
        .split_whitespace()
        .nth(1)
        .and_then(|c| c.parse().ok())
        .unwrap_or(0);
    let mut len = 0usize;
    loop {
        let mut h = String::new();
        if r.read_line(&mut h).map_err(|e| e.to_string())? == 0 {
            break;
        }
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((n, v)) = h.split_once(':')
            && n.trim().eq_ignore_ascii_case("content-length")
        {
            len = v.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0; len];
    r.read_exact(&mut body).map_err(|e| e.to_string())?;
    match code {
        200 => Ok(Some(String::from_utf8_lossy(&body).into_owned())),
        202 => Ok(None),
        401 => Err(
            "OxIDE refused this client's token: it was revoked. Configure the client again in OxIDE (Settings ▸ Tools ▸ MCP Server).".into(),
        ),
        c => Err(format!(
            "the IDE answered {c}: {}",
            String::from_utf8_lossy(&body)
        )),
    }
}

/// Whether the process that wrote `info` is still there (a stale file
/// from a crash is ignored).
pub fn reachable(info: &Info) -> bool {
    TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([127, 0, 0, 1], info.port)),
        Duration::from_millis(300),
    )
    .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Turned-off tools and router mode (S19).
    #[test]
    fn tools_turned_off_and_routed() {
        let names = |v: &Value| -> Vec<String> {
            v["tools"]
                .as_array()
                .unwrap()
                .iter()
                .map(|t| t["name"].as_str().unwrap().to_string())
                .collect()
        };
        let all = names(&exposed_list(&BTreeSet::new(), false));
        assert!(all.contains(&"git_status".to_string()));
        let off: BTreeSet<String> = ["git_status".to_string()].into();
        let some = names(&exposed_list(&off, false));
        assert_eq!(some.len(), all.len() - 1);
        assert!(!some.contains(&"git_status".to_string()));
        // Router mode: the core and the router.
        let routed = names(&exposed_list(&off, true));
        assert!(routed.len() < all.len());
        assert!(
            routed.contains(&"find_tools".to_string()) && routed.contains(&"read_file".to_string())
        );
        assert!(!routed.contains(&"search_regex".to_string()));
        // find_tools finds what isn't listed, not what's off.
        let found = route(
            &json!({"name": "find_tools", "arguments": {"query": "regex"}}),
            &off,
            true,
        )
        .unwrap_err();
        let text = found["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("search_regex"), "{text}");
        let found = route(
            &json!({"name": "find_tools", "arguments": {"query": "git"}}),
            &off,
            true,
        )
        .unwrap_err();
        assert!(
            !found["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("\"git_status\"")
        );
        // call_tool unwraps, keeping projectPath.
        let (name, args) = route(
            &json!({"name": "call_tool", "arguments": {"name": "search_regex", "arguments": {"pattern": "x"}, "projectPath": "/p"}}),
            &off,
            true,
        )
        .unwrap();
        assert_eq!(name, "search_regex");
        assert_eq!(args, json!({"pattern": "x", "projectPath": "/p"}));
        // A tool that's off answers so, called directly or routed.
        let e = route(&json!({"name": "git_status"}), &off, false).unwrap_err();
        assert_eq!(e["isError"], true);
        assert!(
            route(
                &json!({"name": "call_tool", "arguments": {"name": "git_status"}}),
                &off,
                true
            )
            .is_err()
        );
        // Without router mode, find_tools is just an unknown tool.
        assert_eq!(
            route(&json!({"name": "find_tools"}), &off, false)
                .unwrap()
                .0,
            "find_tools"
        );
    }

    fn req(method: &str, headers: &[(&str, &str)], body: &str) -> Request {
        Request {
            method: method.into(),
            path: "/mcp".into(),
            headers: headers
                .iter()
                .map(|(n, v)| (n.to_string(), v.to_string()))
                .collect(),
            body: body.as_bytes().to_vec(),
        }
    }

    fn echo(
        client: &Client,
        project: Option<&Path>,
        name: &str,
        args: &Value,
    ) -> Result<Value, String> {
        Ok(crate::agent_tools::text(
            format!(
                "{name} {} in {} from {}",
                args,
                project.map_or("-".into(), |p| p.display().to_string()),
                client.name
            ),
            false,
        ))
    }

    /// Two clients' tokens: `secret` (App A) and `t` (App B).
    fn tok(t: &str) -> Option<Client> {
        let (id, name) = match t {
            "secret" => ("app-a", "App A"),
            "t" => ("app-b", "App B"),
            _ => return None,
        };
        Some(Client {
            id: id.into(),
            name: name.into(),
        })
    }

    #[test]
    fn it_wants_the_token_and_this_machine() {
        let s = Mutex::default();
        let auth = ("authorization", "Bearer secret");
        let host = ("host", "127.0.0.1:64360");
        let ping = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
        assert_eq!(
            handle(&req("POST", &[host], ping), 1, &tok, &s, &echo).status,
            401
        );
        let bad = ("authorization", "Bearer nope");
        assert_eq!(
            handle(&req("POST", &[host, bad], ping), 1, &tok, &s, &echo).status,
            401
        );
        let evil = ("origin", "https://evil.example");
        assert_eq!(
            handle(&req("POST", &[host, auth, evil], ping), 1, &tok, &s, &echo).status,
            403
        );
        let rebound = ("host", "evil.example:64360");
        assert_eq!(
            handle(&req("POST", &[rebound, auth], ping), 1, &tok, &s, &echo).status,
            403
        );
        let ok = handle(&req("POST", &[host, auth], ping), 1, &tok, &s, &echo);
        assert_eq!(ok.status, 200);
        assert!(ok.body.contains("\"result\":{}"), "{}", ok.body);
        assert_eq!(
            handle(&req("GET", &[host, auth], ""), 1, &tok, &s, &echo).status,
            405
        );
        assert!(local("localhost:1") && local("[::1]:4") && local("http://127.0.0.1:9"));
    }

    #[test]
    fn it_speaks_streamable_http() {
        let s = Mutex::default();
        let h = [("authorization", "Bearer t"), ("x-oxide-project", "/p/q")];
        let init = handle(
            &req(
                "POST",
                &h,
                r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
            ),
            1,
            &tok,
            &s,
            &echo,
        );
        let v: Value = serde_json::from_str(&init.body).unwrap();
        assert_eq!(v["result"]["protocolVersion"], "2025-06-18");
        assert!(init.headers.iter().any(|(n, _)| n == "Mcp-Session-Id"));
        let note = handle(
            &req(
                "POST",
                &h,
                r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            ),
            1,
            &tok,
            &s,
            &echo,
        );
        assert_eq!(note.status, 202);
        let list = handle(
            &req(
                "POST",
                &h,
                r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
            ),
            1,
            &tok,
            &s,
            &echo,
        );
        let v: Value = serde_json::from_str(&list.body).unwrap();
        let tools = v["result"]["tools"].as_array().unwrap();
        assert!(tools.iter().any(|t| t["name"] == "get_file_problems"));
        assert!(
            tools
                .iter()
                .all(|t| t["inputSchema"]["properties"]["projectPath"].is_object()),
            "every tool takes projectPath"
        );
        // A call goes to the bridge's folder, unless it names a project.
        let call = handle(
            &req(
                "POST",
                &h,
                r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"git_status","arguments":{}}}"#,
            ),
            1,
            &tok,
            &s,
            &echo,
        );
        assert!(call.body.contains("git_status {} in /p/q"), "{}", call.body);
        let named = handle(
            &req(
                "POST",
                &h,
                r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"git_status","arguments":{"projectPath":"/x"}}}"#,
            ),
            1,
            &tok,
            &s,
            &echo,
        );
        assert!(named.body.contains("in /x"), "{}", named.body);
        // A batch.
        let batch = handle(
            &req(
                "POST",
                &h,
                r#"[{"jsonrpc":"2.0","id":5,"method":"ping"},{"jsonrpc":"2.0","method":"notifications/x"}]"#,
            ),
            1,
            &tok,
            &s,
            &echo,
        );
        let v: Value = serde_json::from_str(&batch.body).unwrap();
        assert_eq!(v.as_array().unwrap().len(), 1);
    }

    #[test]
    fn requests_parse_and_responses_print() {
        let raw = b"POST /mcp HTTP/1.1\r\nHost: localhost\r\nContent-Length: 2\r\n\r\n{}";
        let mut r = BufReader::new(&raw[..]);
        let q = read_request(&mut r).unwrap().unwrap();
        assert_eq!((q.method.as_str(), q.path.as_str()), ("POST", "/mcp"));
        assert_eq!(q.header("host"), Some("localhost"));
        assert_eq!(q.body, b"{}");
        assert!(read_request(&mut r).unwrap().is_none());
        let mut out = Vec::new();
        Response::json(&json!({"a": 1})).write(&mut out).unwrap();
        let s = String::from_utf8(out).unwrap();
        assert!(
            s.starts_with("HTTP/1.1 200 OK\r\nContent-Length: 7\r\n"),
            "{s}"
        );
        assert!(s.ends_with("\r\n\r\n{\"a\":1}"));
    }

    /// The scheme's name in any case (D-705).
    #[test]
    fn bearer_is_case_insensitive() {
        let s = Mutex::default();
        let ping = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
        for a in ["bearer t", "BEARER t", "Bearer  t"] {
            let r = handle(
                &req("POST", &[("authorization", a)], ping),
                1,
                &tok,
                &s,
                &echo,
            );
            assert_eq!(r.status, 200, "{a}");
        }
        let r = handle(
            &req("POST", &[("authorization", "Basic t")], ping),
            1,
            &tok,
            &s,
            &echo,
        );
        assert_eq!(r.status, 401);
    }

    /// Requests' heads are bounded (D-705): a long line, too many headers
    /// or too much in all is an error, not memory spent.
    #[test]
    fn request_heads_are_bounded() {
        let long = format!("POST /mcp HTTP/1.1\r\nX: {}\r\n\r\n", "a".repeat(MAX_LINE));
        assert!(read_request(&mut BufReader::new(long.as_bytes())).is_err());
        let many = format!(
            "POST /mcp HTTP/1.1\r\n{}\r\n",
            (0..MAX_HEADERS + 1)
                .map(|i| format!("X{i}: y\r\n"))
                .collect::<String>()
        );
        assert!(read_request(&mut BufReader::new(many.as_bytes())).is_err());
        let big = format!(
            "POST /mcp HTTP/1.1\r\n{}\r\n",
            (0..20)
                .map(|i| format!("X{i}: {}\r\n", "b".repeat(MAX_LINE - 20)))
                .collect::<String>()
        );
        assert!(read_request(&mut BufReader::new(big.as_bytes())).is_err());
        let line = format!("{} /mcp HTTP/1.1\r\n\r\n", "P".repeat(MAX_LINE));
        assert!(read_request(&mut BufReader::new(line.as_bytes())).is_err());
    }

    /// A call goes to the open project holding the client's folder; a
    /// folder in none is refused rather than sent to another project
    /// (D-706); a client that says nothing gets the only project.
    #[test]
    fn calls_go_only_to_the_clients_project() {
        let one = vec![PathBuf::from("/p/a")];
        let two = vec![PathBuf::from("/p/a"), PathBuf::from("/p/a/inner")];
        let pick = |e: &[PathBuf], w: Option<&str>| {
            choose(e, w.map(Path::new), |x| x).map(|x| x.display().to_string())
        };
        assert_eq!(pick(&one, Some("/p/a/src")).unwrap(), "/p/a");
        assert!(
            pick(&one, Some("/p/other"))
                .unwrap_err()
                .contains("isn't in a project")
        );
        assert_eq!(pick(&two, Some("/p/a/inner/x")).unwrap(), "/p/a/inner");
        assert_eq!(pick(&one, None).unwrap(), "/p/a");
        assert!(pick(&two, None).unwrap_err().contains("projectPath"));
        assert!(pick(&[], Some("/p/a")).is_err());
    }

    /// Each app's token is accepted as that app's, and the call knows
    /// which app made it (D-777).
    #[test]
    fn each_clients_token_is_its_own() {
        let s = Mutex::default();
        let call = r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"git_status","arguments":{"projectPath":"/x"}}}"#;
        for (token, name) in [("secret", "App A"), ("t", "App B")] {
            let a = format!("Bearer {token}");
            let r = handle(
                &req("POST", &[("authorization", &a)], call),
                1,
                &tok,
                &s,
                &echo,
            );
            assert_eq!(r.status, 200);
            assert!(r.body.contains(&format!("from {name}")), "{}", r.body);
            assert_eq!(r.client.unwrap().name, name);
        }
        let r = handle(
            &req("POST", &[("authorization", "Bearer secret2")], call),
            1,
            &tok,
            &s,
            &echo,
        );
        assert_eq!((r.status, r.client), (401, None));
    }

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("oxide-mcp-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// One request on an open connection: its status, `None` if the
    /// connection was closed.
    fn ask(s: &mut TcpStream, port: u16, token: &str) -> Option<u16> {
        let body = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
        let head = format!(
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        s.write_all(head.as_bytes()).ok()?;
        let mut r = BufReader::new(s.try_clone().ok()?);
        let mut status = String::new();
        if r.read_line(&mut status).ok()? == 0 {
            return None;
        }
        let mut len = 0;
        loop {
            let mut h = String::new();
            r.read_line(&mut h).ok()?;
            let h = h.trim_end();
            if h.is_empty() {
                break;
            }
            if let Some(v) = h.strip_prefix("Content-Length: ") {
                len = v.parse().unwrap_or(0);
            }
        }
        let mut b = vec![0; len];
        r.read_exact(&mut b).ok()?;
        status.split_whitespace().nth(1)?.parse().ok()
    }

    /// Over real connections: two apps' tokens work; revoking one closes
    /// its open connection at once and refuses it from then on, the other
    /// untouched; the bridge sends its own client's token (D-777).
    #[test]
    fn a_revoked_token_is_refused_mid_connection() {
        use crate::mcp_tokens::{Kind, Verifier, issue, revoke, token_for};
        let dir = scratch("revoke");
        let a = issue(&dir, "test-mid-a", "App A", Kind::Auto).unwrap();
        let b = issue(&dir, "test-mid-b", "App B", Kind::Http).unwrap();
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let stop = Arc::new(AtomicBool::new(false));
        let (v, st) = (Arc::new(Verifier::new(dir.clone())), stop.clone());
        std::thread::spawn(move || serve(listener, port, v, st));
        let mut ca = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let mut cb = TcpStream::connect(("127.0.0.1", port)).unwrap();
        ca.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        cb.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        assert_eq!(ask(&mut ca, port, &a), Some(200));
        assert_eq!(ask(&mut cb, port, &b), Some(200));
        assert_eq!(ask(&mut ca, port, &a), Some(200), "kept alive");
        // OxIDE's sessions' internal token (D-867) is accepted too.
        let mut cs = TcpStream::connect(("127.0.0.1", port)).unwrap();
        cs.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let session = crate::mcp_tokens::session_token().unwrap();
        assert_eq!(ask(&mut cs, port, session), Some(200));
        assert_eq!(open_connections("test-mid-a"), 1);
        // The bridge picks its own client's token.
        let args = |x: &[&str]| x.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let client = bridge_client(&args(&["mcp", "--client", "test-mid-b"]));
        assert_eq!(client.as_deref(), Some("test-mid-b"));
        let tb = token_for(&dir, client.as_deref()).unwrap();
        assert_eq!(tb, b);
        let info = Info { port, pid: 0 };
        let ping = r#"{"jsonrpc":"2.0","id":7,"method":"ping"}"#;
        let r = forward(&info, &tb, Path::new("/tmp"), ping)
            .unwrap()
            .unwrap();
        assert!(r.contains("\"id\":7"), "{r}");
        assert_eq!(
            bridge_client(&args(&["mcp", "--session"])).as_deref(),
            Some(crate::mcp_tokens::SESSION_CLIENT)
        );
        assert_eq!(bridge_client(&args(&["mcp"])), None);
        // Revoked: its open connection is closed at once.
        revoke(&dir, "test-mid-a").unwrap();
        assert_eq!(open_connections("test-mid-a"), 0);
        assert_eq!(ask(&mut ca, port, &a), None, "closed");
        let mut again = TcpStream::connect(("127.0.0.1", port)).unwrap();
        assert_eq!(ask(&mut again, port, &a), Some(401));
        assert_eq!(ask(&mut again, port, &a), None, "a 401 ends it");
        assert!(
            forward(&info, &a, Path::new("/tmp"), ping)
                .unwrap_err()
                .contains("revoked")
        );
        // The other app still works, on its open connection too.
        assert_eq!(ask(&mut cb, port, &b), Some(200));
        stop.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect(("127.0.0.1", port));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
