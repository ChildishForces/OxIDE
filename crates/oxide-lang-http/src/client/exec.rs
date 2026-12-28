//! Sending a request: its variables resolved, its body put together
//! (files read beside the request file), then through `oxide_net` (the
//! IDE's one HTTP client, D-767): redirects followed unless
//! `@no-redirect`, IntelliJ's timeouts (60 s to connect, 60 s between
//! packets, unless the directives say otherwise).

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::parse::{BodyPart, HttpFile, RequestBlock};
use super::vars::Resolver;

/// Where a request's body came from, for Copy as cURL and the history.
#[derive(Clone, Debug, PartialEq)]
pub enum BodySource {
    /// Written in the file (or several pieces).
    Inline,
    /// One file, all of it (`< ./body.json`).
    File(PathBuf),
}

/// A request ready to send.
#[derive(Clone, Debug, PartialEq)]
pub struct Prepared {
    pub index: usize,
    /// Its name or `#N`.
    pub title: String,
    pub method: String,
    pub url: String,
    pub http_version: Option<String>,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
    pub body_source: BodySource,
    /// The body as the history writes it: text, with files as `< path`.
    pub body_text: Option<String>,
    pub follow_redirects: bool,
    pub no_log: bool,
    pub timeout: Duration,
    pub connection_timeout: Duration,
    /// `>> file` (resolved): where to write the response, and whether to
    /// overwrite it.
    pub redirect: Option<(PathBuf, bool)>,
    /// A multipart body's parts (Copy as cURL's `-F`), when it is one.
    pub form: Option<Vec<FormPart>>,
    /// `Authorization: Digest user password`: the user and password to
    /// answer a server's Digest challenge with (the header itself is
    /// never sent).
    pub digest: Option<(String, String)>,
    /// The environment's client certificate and key (PEM), and whether
    /// the server's certificate goes unchecked (`SSLConfiguration`).
    pub client_cert: Option<(Vec<u8>, Vec<u8>)>,
    pub insecure: bool,
}

impl Prepared {
    /// The request line's HTTP version, for the client.
    pub fn version(&self) -> oxide_net::HttpVersion {
        match self.http_version.as_deref() {
            Some(v) if v.contains("Prior Knowledge") => oxide_net::HttpVersion::Http2PriorKnowledge,
            Some(v) if v.starts_with("HTTP/2") => oxide_net::HttpVersion::Http2,
            _ => oxide_net::HttpVersion::Http1,
        }
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// A request and its answer.
#[derive(Clone, Debug, PartialEq)]
pub struct Exchange {
    pub request: Prepared,
    pub status: u16,
    pub reason: String,
    pub version: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub content_type: Option<String>,
    pub elapsed: Duration,
    /// Where the answer came from (after redirects).
    pub url: String,
}

/// IntelliJ's defaults.
pub const TIMEOUT: Duration = Duration::from_secs(60);
pub const CONNECTION_TIMEOUT: Duration = Duration::from_secs(60);
/// The most a request may take altogether, however its packets trickle
/// in (`@timeout` is the gap allowed between them).
pub const TOTAL_TIMEOUT: Duration = Duration::from_secs(10 * 60);

fn unresolved(names: Vec<String>) -> String {
    if names.len() == 1 {
        format!("Unresolved variable: {}", names[0])
    } else {
        format!("Unresolved variables: {}", names.join(", "))
    }
}

/// Put request `block` of `file` together; files are read relative to
/// `base_dir` (the request file's folder).
pub fn prepare(
    block: &RequestBlock,
    file: &HttpFile,
    resolver: &Resolver,
    base_dir: &Path,
) -> Result<Prepared, String> {
    prepare_with(block, file, resolver, base_dir, true)
}

/// [`prepare`] without reading `< file` bodies (Copy as cURL, on the UI
/// thread, D-837): a body from one file is named (`BodySource::File`),
/// a multipart body's parts are kept apart (`Prepared::form`); only
/// `<@` files, whose variables must be filled in, are read.
pub fn prepare_unread(
    block: &RequestBlock,
    file: &HttpFile,
    resolver: &Resolver,
    base_dir: &Path,
) -> Result<Prepared, String> {
    prepare_with(block, file, resolver, base_dir, false)
}

fn prepare_with(
    block: &RequestBlock,
    _file: &HttpFile,
    resolver: &Resolver,
    base_dir: &Path,
    read: bool,
) -> Result<Prepared, String> {
    let mut missing: Vec<String> = Vec::new();
    let mut res = |s: &str| -> String {
        match resolver.resolve(s) {
            Ok(v) => v,
            Err(m) => {
                for n in m {
                    if !missing.contains(&n) {
                        missing.push(n);
                    }
                }
                s.to_string()
            }
        }
    };
    let raw_url = res(block.url.trim());
    let headers: Vec<(String, String)> = block
        .headers
        .iter()
        .map(|(k, v)| (res(k), res(v)))
        .collect();
    let multipart = headers.iter().any(|(k, v)| {
        k.eq_ignore_ascii_case("content-type") && v.to_ascii_lowercase().starts_with("multipart/")
    });
    let sep: &[u8] = if multipart { b"\r\n" } else { b"\n" };
    let mut body: Vec<u8> = Vec::new();
    let mut body_text = String::new();
    let mut source = BodySource::Inline;
    for (i, part) in block.body.iter().enumerate() {
        if i > 0 {
            body.extend_from_slice(sep);
            body_text.push('\n');
        }
        match part {
            BodyPart::Text(t) => {
                let t = res(t);
                let t = if multipart {
                    t.replace('\n', "\r\n")
                } else {
                    t
                };
                body.extend_from_slice(t.as_bytes());
                body_text.push_str(&t);
            }
            BodyPart::File { path, substitute } => {
                let p = res(path);
                let full = base_dir.join(&p);
                let bytes = if read || *substitute {
                    std::fs::read(&full)
                        .map_err(|e| format!("Can't read {}: {e}", full.display()))?
                } else {
                    Vec::new()
                };
                if *substitute {
                    let t = res(&String::from_utf8_lossy(&bytes));
                    body.extend_from_slice(t.as_bytes());
                } else {
                    body.extend_from_slice(&bytes);
                }
                body_text.push_str(&format!("< {}", full.display()));
                if block.body.len() == 1 {
                    source = BodySource::File(full);
                }
            }
        }
    }
    let redirect = block
        .redirect
        .as_ref()
        .map(|(p, force)| (base_dir.join(res(p)), *force));
    let form = multipart.then(|| form_parts(block, &mut res, base_dir));
    if !missing.is_empty() {
        return Err(unresolved(missing));
    }
    let url = full_url(&raw_url, &headers, !block.directives.no_auto_encoding);
    let (headers, digest) = credentials(headers);
    let has_body = !block.body.is_empty();
    Ok(Prepared {
        index: block.index,
        title: block.title(),
        method: block.method.clone(),
        url,
        http_version: block.http_version.clone(),
        headers,
        body: has_body.then_some(body),
        body_source: source,
        body_text: has_body.then_some(body_text),
        follow_redirects: !block.directives.no_redirect,
        no_log: block.directives.no_log,
        timeout: block.directives.timeout.unwrap_or(TIMEOUT),
        connection_timeout: block
            .directives
            .connection_timeout
            .unwrap_or(CONNECTION_TIMEOUT),
        redirect,
        digest,
        form,
        client_cert: None,
        insecure: false,
    })
}

/// A multipart body's part (D-837).
#[derive(Clone, Debug, PartialEq)]
pub struct FormPart {
    pub name: String,
    pub value: FormValue,
}

#[derive(Clone, Debug, PartialEq)]
pub enum FormValue {
    Text(String),
    /// From a file: its path, the file name sent and its content type.
    File {
        path: PathBuf,
        filename: Option<String>,
        content_type: Option<String>,
    },
}

/// A multipart body's parts, from the request as written (its boundary
/// lines, each part's headers, its text or `< file`).
fn form_parts(
    block: &RequestBlock,
    res: &mut dyn FnMut(&str) -> String,
    base_dir: &Path,
) -> Vec<FormPart> {
    enum Line {
        Text(String),
        File(String),
    }
    let mut lines = Vec::new();
    for part in &block.body {
        match part {
            BodyPart::Text(t) => lines.extend(t.split('\n').map(|l| Line::Text(res(l)))),
            BodyPart::File { path, .. } => lines.push(Line::File(res(path))),
        }
    }
    let quoted = |h: &str, key: &str| -> Option<String> {
        let i = h.find(&format!("{key}=\""))? + key.len() + 2;
        Some(h[i..].split('"').next()?.to_string())
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        // A boundary line starts a part.
        if !matches!(&lines[i], Line::Text(t) if t.trim_start().starts_with("--")) {
            i += 1;
            continue;
        }
        i += 1;
        let (mut name, mut filename, mut ct) = (None, None, None);
        while let Some(Line::Text(h)) = lines.get(i) {
            i += 1;
            if h.trim().is_empty() {
                break;
            }
            let lower = h.to_ascii_lowercase();
            if lower.starts_with("content-disposition:") {
                name = quoted(h, "name");
                filename = quoted(h, "filename");
            } else if let Some(v) = lower.strip_prefix("content-type:") {
                ct = Some(h[h.len() - v.len()..].trim().to_string());
            }
        }
        let mut text: Vec<String> = Vec::new();
        let mut file = None;
        while let Some(l) = lines.get(i) {
            match l {
                Line::Text(t) if t.trim_start().starts_with("--") => break,
                Line::Text(t) => text.push(t.clone()),
                Line::File(p) => file = Some(base_dir.join(p)),
            }
            i += 1;
        }
        let Some(name) = name else { continue };
        let value = match file {
            Some(path) => FormValue::File {
                path,
                filename,
                content_type: ct,
            },
            None => {
                while text.last().is_some_and(|l| l.is_empty()) {
                    text.pop();
                }
                FormValue::Text(text.join("\n"))
            }
        };
        out.push(FormPart { name, value });
    }
    out
}

/// A user and password.
pub type UserPass = (String, String);

/// IntelliJ's `Authorization` shorthands: `Basic user password` is sent
/// as `Basic base64(user:password)` (one word after `Basic` is taken as
/// already encoded); `Digest user password` isn't sent at all, but kept
/// to answer the server's challenge with.
pub fn credentials(headers: Vec<(String, String)>) -> (Vec<(String, String)>, Option<UserPass>) {
    let mut digest = None;
    let mut out = Vec::with_capacity(headers.len());
    for (k, v) in headers {
        if !k.eq_ignore_ascii_case("authorization") {
            out.push((k, v));
            continue;
        }
        let t = v.trim();
        let (scheme, rest) = t.split_once(char::is_whitespace).unwrap_or((t, ""));
        let rest = rest.trim();
        let pair = rest
            .split_once(char::is_whitespace)
            .map(|(u, p)| (u.to_string(), p.trim().to_string()));
        if scheme.eq_ignore_ascii_case("basic")
            && let Some((user, pass)) = &pair
        {
            let encoded = super::curl::base64(format!("{user}:{pass}").as_bytes());
            out.push((k, format!("Basic {encoded}")));
        } else if scheme.eq_ignore_ascii_case("digest")
            && let Some(pair) = pair
            && !rest.contains('=')
        {
            digest = Some(pair);
        } else {
            out.push((k, v));
        }
    }
    (out, digest)
}

/// The URL to ask: a path alone goes to its `Host` header's host; no
/// scheme means `http://`; characters a URL can't hold are encoded
/// (unless `@no-auto-encoding`).
pub fn full_url(url: &str, headers: &[(String, String)], encode: bool) -> String {
    let mut u = url.trim().to_string();
    if u.starts_with('/')
        && let Some((_, host)) = headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("host"))
    {
        u = format!("{}{u}", host.trim());
    }
    if !u.contains("://") {
        u = format!("http://{u}");
    }
    if encode { encode_url(&u) } else { u }
}

/// Percent-encode what a URL can't hold as it is (spaces, non-ASCII,
/// `"<>\^`{|}`); `%` escapes already there stay.
pub fn encode_url(u: &str) -> String {
    let mut out = String::with_capacity(u.len());
    for c in u.chars() {
        if c.is_ascii() && !c.is_ascii_control() && !" \"<>\\^`{|}".contains(c) {
            out.push(c);
        } else {
            let mut b = [0u8; 4];
            for byte in c.encode_utf8(&mut b).bytes() {
                out.push_str(&format!("%{byte:02X}"));
            }
        }
    }
    out
}

/// Send it (blocking: a worker thread's call). With Digest credentials,
/// the request goes once without them and, if the server asks
/// (`401` with `WWW-Authenticate: Digest …`), again with its answer
/// (RFC 7616: MD5 or SHA-256, `qop=auth`).
pub fn send(p: &Prepared) -> Result<Exchange, String> {
    let first = send_with(p, None)?;
    let Some((user, pass)) = &p.digest else {
        return Ok(first);
    };
    if first.status != 401 {
        return Ok(first);
    }
    let Some(challenge) = first
        .headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("www-authenticate"))
        .find_map(|(_, v)| super::digest::Challenge::parse(v))
    else {
        return Ok(first);
    };
    let uri = super::digest::request_uri(&p.url);
    let cnonce = super::digest::cnonce();
    match challenge.answer(user, pass, &p.method, &uri, &cnonce, p.body.as_deref()) {
        Some(auth) => send_with(p, Some(auth)),
        None => Ok(first),
    }
}

/// [`send`] on a thread of its own, returning as soon as `cancel` turns
/// on (`None`: stopped; the connection is left to end on its own, within
/// its timeouts, and its answer dropped).
pub fn send_cancellable(
    p: &Prepared,
    cancel: &std::sync::atomic::AtomicBool,
) -> Option<Result<Exchange, String>> {
    let (tx, rx) = std::sync::mpsc::channel();
    let p2 = p.clone();
    let spawned = std::thread::Builder::new()
        .name("http request".into())
        .spawn(move || {
            let _ = tx.send(send(&p2));
        });
    if let Err(e) = spawned {
        return Some(Err(e.to_string()));
    }
    loop {
        if cancel.load(std::sync::atomic::Ordering::Acquire) {
            return None;
        }
        match rx.recv_timeout(Duration::from_millis(25)) {
            Ok(r) => return Some(r),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                return Some(Err("the request's thread ended".into()));
            }
        }
    }
}

fn send_with(p: &Prepared, authorization: Option<String>) -> Result<Exchange, String> {
    let mut r = oxide_net::Request::new(&p.method, p.url.clone())
        .follow_redirects(p.follow_redirects)
        .connect_timeout(p.connection_timeout)
        .timeout(Some(TOTAL_TIMEOUT))
        .stall_timeout(Some(p.timeout))
        .max_bytes(256 << 20)
        .http_version(p.version())
        .insecure(p.insecure);
    if let Some((c, k)) = &p.client_cert {
        r = r.client_cert(c.clone(), k.clone());
    }
    for (k, v) in &p.headers {
        r = r.header(k.clone(), v.clone());
    }
    if let Some(a) = authorization {
        r = r.header("Authorization", a);
    }
    if let Some(b) = &p.body {
        r = r.body(b.clone());
    }
    let res = r.send().map_err(|e| e.to_string())?;
    Ok(Exchange {
        request: p.clone(),
        status: res.status,
        reason: res.reason,
        version: res.version,
        headers: res.headers,
        content_type: res.content_type,
        body: res.body,
        elapsed: res.elapsed,
        url: res.url,
    })
}

/// Write a response's body where `>> file` says: a new file (`-1`,
/// `-2`… before its extension when it's there), or over it with `>>!`.
/// Gives the file written.
pub fn write_redirect(target: &(PathBuf, bool), body: &[u8]) -> std::io::Result<PathBuf> {
    let (path, force) = target;
    let mut p = path.clone();
    if !force {
        let stem = path
            .file_stem()
            .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
        let ext = path.extension().map(|e| e.to_string_lossy().into_owned());
        let mut n = 1;
        while p.exists() {
            let name = match &ext {
                Some(e) => format!("{stem}-{n}.{e}"),
                None => format!("{stem}-{n}"),
            };
            p = path.with_file_name(name);
            n += 1;
        }
    }
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(&p, body)?;
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::parse::parse;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "oxide-http-exec-{name}-{}",
            format!("{}-{:?}", std::process::id(), std::thread::current().id())
                .replace(|c: char| !c.is_ascii_digit(), "")
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A server echoing each request as JSON-ish text.
    fn serve() -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        std::thread::spawn(move || {
            for c in l.incoming() {
                let Ok(mut c) = c else { continue };
                std::thread::spawn(move || {
                    let mut r = BufReader::new(c.try_clone().unwrap());
                    loop {
                        let mut head = String::new();
                        loop {
                            let mut line = String::new();
                            if r.read_line(&mut line).unwrap_or(0) == 0 {
                                return;
                            }
                            if line == "\r\n" {
                                break;
                            }
                            head.push_str(&line);
                        }
                        let len: usize = head
                            .lines()
                            .find_map(|l| {
                                let (k, v) = l.split_once(':')?;
                                k.eq_ignore_ascii_case("content-length")
                                    .then(|| v.trim().parse().ok())?
                            })
                            .unwrap_or(0);
                        let mut body = vec![0u8; len];
                        if r.read_exact(&mut body).is_err() {
                            return;
                        }
                        let first = head.lines().next().unwrap_or("").to_string();
                        let (status, extra) = if first.contains("/moved") {
                            ("302 Found", "Location: /x\r\n")
                        } else {
                            ("200 OK", "")
                        };
                        let token = head
                            .lines()
                            .find(|l| l.to_ascii_lowercase().starts_with("authorization:"))
                            .unwrap_or("")
                            .to_string();
                        let out = format!(
                            "{{\"line\":\"{first}\",\"auth\":\"{token}\",\"body\":\"{}\"}}",
                            String::from_utf8_lossy(&body)
                                .replace('\n', "\\n")
                                .replace('"', "'")
                        );
                        let resp = format!(
                            "HTTP/1.1 {status}\r\n{extra}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{out}",
                            out.len()
                        );
                        if c.write_all(resp.as_bytes()).is_err() {
                            return;
                        }
                    }
                });
            }
        });
        base
    }

    #[test]
    fn parse_prepare_send() {
        let base = serve();
        let dir = temp("e2e");
        std::fs::write(dir.join("body.json"), "{\"from\": \"{{who}}\"}").unwrap();
        let text = format!(
            "@base = {base}\n@who = file\n\n### get\nGET {{{{base}}}}/users?q=a b\nAuthorization: Bearer {{{{token}}}}\n\n###\nPOST {{{{base}}}}/make\nContent-Type: application/json\n\n{{\"id\": {{{{$randomInt}}}}}}\n\n###\nPUT {{{{base}}}}/raw\n\n< ./body.json\n\n###\nPUT {{{{base}}}}/subst\n\n<@ ./body.json\n\n###\n# @no-redirect\nGET {{{{base}}}}/moved\n\n###\nGET {{{{base}}}}/{{{{missing}}}}\n"
        );
        let f = parse(&text);
        let r = Resolver::new(&f, vec![("token".into(), "T".into())], Box::new(|_| None));
        let go = |i: usize| {
            let p = prepare(&f.requests[i], &f, &r, &dir)?;
            send(&p)
        };
        let e = go(0).unwrap();
        assert_eq!(e.status, 200);
        let t = String::from_utf8_lossy(&e.body).into_owned();
        assert!(t.contains("GET /users?q=a%20b HTTP/1.1"), "{t}");
        assert!(t.contains("Bearer T"), "{t}");
        assert_eq!(e.content_type.as_deref(), Some("application/json"));
        let e = go(1).unwrap();
        let t = String::from_utf8_lossy(&e.body).into_owned();
        assert!(t.contains("POST /make") && t.contains("{'id': "), "{t}");
        let e = go(2).unwrap();
        assert!(String::from_utf8_lossy(&e.body).contains("{'from': '{{who}}'}"));
        assert_eq!(
            e.request.body_source,
            BodySource::File(dir.join("./body.json"))
        );
        let e = go(3).unwrap();
        assert!(String::from_utf8_lossy(&e.body).contains("{'from': 'file'}"));
        let e = go(4).unwrap();
        assert_eq!(e.status, 302);
        assert_eq!(go(5).unwrap_err(), "Unresolved variable: missing");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// IntelliJ's `Basic user password` is sent encoded; `Digest user
    /// password` is never sent as written: the request goes without it,
    /// and the server's challenge is answered (checked by the server
    /// with the RFC's computation).
    #[test]
    fn basic_and_digest_authorization() {
        use std::io::{BufRead, BufReader, Write};
        let seen: std::sync::Arc<std::sync::Mutex<Vec<String>>> = Default::default();
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let s = seen.clone();
        std::thread::spawn(move || {
            for c in l.incoming() {
                let Ok(mut c) = c else { continue };
                let mut r = BufReader::new(c.try_clone().unwrap());
                let mut head = String::new();
                loop {
                    let mut line = String::new();
                    if r.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    head.push_str(&line);
                }
                let auth = head
                    .lines()
                    .find_map(|l| {
                        l.strip_prefix("authorization: ")
                            .or(l.strip_prefix("Authorization: "))
                    })
                    .unwrap_or("")
                    .to_string();
                s.lock().unwrap().push(auth.clone());
                let ok = if head.contains("/basic") {
                    auth == "Basic dXNlcjpwYXNz"
                } else {
                    let c = crate::client::digest::Challenge {
                        realm: "r".into(),
                        nonce: "n0nce".into(),
                        qop: vec!["auth".into()],
                        algorithm: "SHA-256".into(),
                        ..Default::default()
                    };
                    let cnonce = auth
                        .split("cnonce=\"")
                        .nth(1)
                        .and_then(|x| x.split('"').next())
                        .unwrap_or("");
                    !cnonce.is_empty()
                        && Some(auth.clone())
                            == c.answer("user", "pass", "GET", "/digest?x=1", cnonce, None)
                };
                let resp = if ok {
                    "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok"
                        .to_string()
                } else {
                    "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Digest realm=\"r\", nonce=\"n0nce\", qop=\"auth\", algorithm=SHA-256\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
                };
                let _ = c.write_all(resp.as_bytes());
            }
        });
        let dir = temp("auth");
        let text = format!(
            "GET {base}/basic\nAuthorization: Basic user pass\n\n###\nGET {base}/digest?x=1\nAuthorization: Digest user pass\n"
        );
        let f = parse(&text);
        let res = Resolver::new(&f, Vec::new(), Box::new(|_| None));
        let basic = send(&prepare(&f.requests[0], &f, &res, &dir).unwrap()).unwrap();
        assert_eq!(basic.status, 200);
        let p = prepare(&f.requests[1], &f, &res, &dir).unwrap();
        assert!(p.header("authorization").is_none());
        assert_eq!(p.digest, Some(("user".into(), "pass".into())));
        let digest = send(&p).unwrap();
        assert_eq!(digest.status, 200);
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 3, "{seen:?}");
        assert_eq!(seen[1], "", "the first try goes without credentials");
        assert!(seen.iter().all(|a| !a.contains("pass")), "{seen:?}");
        assert!(seen[2].starts_with("Digest username=\"user\""), "{seen:?}");
        // One word after Basic is already encoded; Copy as cURL hands
        // Digest to curl.
        let (h, d) = credentials(vec![("Authorization".into(), "Basic dXNlcjpwYXNz".into())]);
        assert_eq!(h[0].1, "Basic dXNlcjpwYXNz");
        assert!(d.is_none());
        assert!(crate::client::curl::to_curl(&p).contains("--digest --user \"user:pass\""));
    }

    #[test]
    fn urls() {
        let h = vec![("Host".to_string(), "example.org:8080".to_string())];
        assert_eq!(full_url("/a b", &h, true), "http://example.org:8080/a%20b");
        assert_eq!(
            full_url("example.org/é", &[], true),
            "http://example.org/%C3%A9"
        );
        assert_eq!(full_url("https://x/a b", &[], false), "https://x/a b");
    }

    #[test]
    fn multipart_uses_crlf_and_files() {
        let dir = temp("multi");
        std::fs::write(dir.join("a.txt"), "A").unwrap();
        let f = parse(
            "POST http://x/up\nContent-Type: multipart/form-data; boundary=b\n\n--b\nContent-Disposition: form-data; name=\"f\"; filename=\"a.txt\"\n\n< ./a.txt\n--b--\n",
        );
        let r = Resolver::new(&f, vec![], Box::new(|_| None));
        let p = prepare(&f.requests[0], &f, &r, &dir).unwrap();
        assert_eq!(
            String::from_utf8(p.body.unwrap()).unwrap(),
            "--b\r\nContent-Disposition: form-data; name=\"f\"; filename=\"a.txt\"\r\n\r\nA\r\n--b--"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn redirected_output() {
        let dir = temp("redir");
        let t = (dir.join("out.json"), false);
        assert_eq!(write_redirect(&t, b"1").unwrap(), dir.join("out.json"));
        assert_eq!(write_redirect(&t, b"2").unwrap(), dir.join("out-1.json"));
        assert_eq!(
            write_redirect(&(dir.join("out.json"), true), b"3").unwrap(),
            dir.join("out.json")
        );
        assert_eq!(std::fs::read(dir.join("out.json")).unwrap(), b"3");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
