//! The IDE's MCP server for clients outside it (S11, D-693): Claude
//! Code, Codex, Gemini or any MCP client reaches the IDE's tools over
//! MCP's Streamable HTTP transport, on this machine only.
//!
//! - **Where:** `http://127.0.0.1:<port>/mcp`, one server for the app
//!   (every project window), started when Settings ▸ Tools ▸ MCP Server
//!   turns it on. The port is the setting's, or the next free one; what
//!   it is and the token are written to `mcp-server.json` in OxIDE's data
//!   folder (owner-only), where `oxide mcp` (the stdio bridge) reads them.
//! - **Security:** it listens on the loopback interface only; every
//!   request needs `Authorization: Bearer <token>` (a random token kept
//!   in the data folder); a request whose `Origin` or `Host` isn't this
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

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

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

/// The token clients must send: made once (random), kept in the data
/// folder, readable by its owner only.
pub fn token() -> Result<String, String> {
    let dir = crate::state::data_dir().ok_or("there's no data folder")?;
    let path = dir.join("mcp-token");
    if let Ok(t) = std::fs::read_to_string(&path)
        && t.trim().len() >= 32
    {
        return Ok(t.trim().to_string());
    }
    let mut bytes = [0u8; 24];
    getrandom::fill(&mut bytes).map_err(|e| format!("no randomness: {e}"))?;
    let t: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    write_private(&path, &t)?;
    Ok(t)
}

/// Write `text` to `path`, readable and writable by its owner only.
fn write_private(path: &Path, text: &str) -> Result<(), String> {
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let mut f = o.open(path).map_err(|e| e.to_string())?;
    f.write_all(text.as_bytes()).map_err(|e| e.to_string())
}

/// What `mcp-server.json` says: the port and token of a running server.
#[derive(Clone, Debug, PartialEq)]
pub struct Info {
    pub port: u16,
    pub token: String,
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
        token: v["token"].as_str()?.to_string(),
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
    let token = token()?;
    let base = if port == 0 { DEFAULT_PORT } else { port };
    let listener = (0..20u16)
        .filter_map(|i| base.checked_add(i))
        .find_map(|p| TcpListener::bind(("127.0.0.1", p)).ok())
        .ok_or_else(|| format!("ports {base} to {} are all taken", base.saturating_add(19)))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let stop = Arc::new(AtomicBool::new(false));
    let info = json!({ "port": port, "token": token, "pid": std::process::id() });
    if let Some(p) = info_path() {
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        write_private(&p, &info.to_string())?;
    }
    let (s, t) = (stop.clone(), token.clone());
    std::thread::Builder::new()
        .name("mcp-server".into())
        .spawn(move || serve(listener, port, t, s))
        .map_err(|e| e.to_string())?;
    *server = Some(Running { port, stop });
    Ok(Some(port))
}

fn serve(listener: TcpListener, port: u16, token: String, stop: Arc<AtomicBool>) {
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
        let (token, sessions, done) = (token.clone(), sessions.clone(), live.clone());
        let spawned = std::thread::Builder::new()
            .name("mcp-connection".into())
            .spawn(move || {
                let _ = connection(stream, port, &token, &sessions);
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

/// A response: status, extra headers, body (JSON when not empty).
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Response {
    fn json(v: &Value) -> Self {
        Self {
            status: 200,
            headers: Vec::new(),
            body: v.to_string(),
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

fn connection(
    stream: TcpStream,
    port: u16,
    token: &str,
    sessions: &Mutex<HashMap<String, String>>,
) -> std::io::Result<()> {
    stream.set_read_timeout(Some(READ_TIMEOUT))?;
    let mut out = stream.try_clone()?;
    let mut r = BufReader::new(stream);
    while let Some(req) = read_request(&mut r)? {
        let close = req
            .header("connection")
            .is_some_and(|c| c.eq_ignore_ascii_case("close"));
        let resp = handle(&req, port, token, sessions, &dispatch);
        resp.write(&mut out)?;
        if close {
            break;
        }
    }
    Ok(())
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
pub type Dispatch = dyn Fn(Option<&Path>, &str, &Value) -> Result<Value, String>;

/// Answer one request (pure but for `dispatch`).
pub fn handle(
    req: &Request,
    port: u16,
    token: &str,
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
    // The scheme's name is case-insensitive (RFC 9110).
    let authorized = req
        .header("authorization")
        .and_then(|a| a.trim().split_once(' '))
        .is_some_and(|(scheme, t)| scheme.eq_ignore_ascii_case("bearer") && t.trim() == token);
    if !authorized {
        let mut r = Response::status(
            401,
            "a bearer token is needed (Settings ▸ Tools ▸ MCP Server)",
        );
        r.headers.push((
            "WWW-Authenticate".into(),
            format!("Bearer realm=\"OxIDE\", port=\"{port}\""),
        ));
        return r;
    }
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
                s.insert(id.clone(), String::new());
            }
            new_session = Some(id);
        }
        answer(m, project.as_deref(), dispatch)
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
pub fn answer(msg: &Value, project: Option<&Path>, dispatch: &Dispatch) -> Option<Value> {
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
        "tools/list" => ok(crate::agent_tools::remote_list()),
        "tools/call" => {
            let (name, args) = crate::agent_tools::call_of(&msg["params"]);
            let project = args["projectPath"]
                .as_str()
                .filter(|p| !p.is_empty())
                .map(PathBuf::from)
                .or_else(|| project.map(Path::to_path_buf));
            match dispatch(project.as_deref(), &name, &args) {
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
fn dispatch(project: Option<&Path>, name: &str, args: &Value) -> Result<Value, String> {
    let (tx, rx) = channel();
    {
        let endpoints = ENDPOINTS.lock().map_err(|_| "busy")?;
        let wanted = project.map(canonical);
        let e = choose(&endpoints, wanted.as_deref(), |e| &e.root)?;
        e.tx.send(RemoteCall {
            id: next_id(),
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

/// The stdio bridge (`oxide mcp`): send one JSON-RPC line to the server
/// at `info` and give its answer (`None`: a notification). `project` is
/// the folder the bridge runs in.
pub fn forward(info: &Info, project: &Path, line: &str) -> Result<Option<String>, String> {
    let mut s = TcpStream::connect(("127.0.0.1", info.port)).map_err(|e| e.to_string())?;
    s.set_read_timeout(Some(CALL_TIMEOUT + Duration::from_secs(5)))
        .map_err(|e| e.to_string())?;
    let req = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\n{}: {}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{line}",
        info.port,
        info.token,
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

    fn echo(project: Option<&Path>, name: &str, args: &Value) -> Result<Value, String> {
        Ok(crate::agent_tools::text(
            format!(
                "{name} {} in {}",
                args,
                project.map_or("-".into(), |p| p.display().to_string())
            ),
            false,
        ))
    }

    #[test]
    fn it_wants_the_token_and_this_machine() {
        let s = Mutex::default();
        let auth = ("authorization", "Bearer secret");
        let host = ("host", "127.0.0.1:64360");
        let ping = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
        assert_eq!(
            handle(&req("POST", &[host], ping), 1, "secret", &s, &echo).status,
            401
        );
        let bad = ("authorization", "Bearer nope");
        assert_eq!(
            handle(&req("POST", &[host, bad], ping), 1, "secret", &s, &echo).status,
            401
        );
        let evil = ("origin", "https://evil.example");
        assert_eq!(
            handle(
                &req("POST", &[host, auth, evil], ping),
                1,
                "secret",
                &s,
                &echo
            )
            .status,
            403
        );
        let rebound = ("host", "evil.example:64360");
        assert_eq!(
            handle(&req("POST", &[rebound, auth], ping), 1, "secret", &s, &echo).status,
            403
        );
        let ok = handle(&req("POST", &[host, auth], ping), 1, "secret", &s, &echo);
        assert_eq!(ok.status, 200);
        assert!(ok.body.contains("\"result\":{}"), "{}", ok.body);
        assert_eq!(
            handle(&req("GET", &[host, auth], ""), 1, "secret", &s, &echo).status,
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
            "t",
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
            "t",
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
            "t",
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
            "t",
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
            "t",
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
            "t",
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
                "t",
                &s,
                &echo,
            );
            assert_eq!(r.status, 200, "{a}");
        }
        let r = handle(
            &req("POST", &[("authorization", "Basic t")], ping),
            1,
            "t",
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
}
