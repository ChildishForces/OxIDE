//! OxIDE's HTTP client (D-766, D-767): requests made in the process,
//! where `curl` processes made them before: GETs for downloads and any
//! method with a body for the HTTP Client's request files. HTTP/1.1 from `ureq`, TLS from
//! `rustls` with the `ring` crypto provider, and certificates checked
//! against the operating system's trust store (`rustls-platform-verifier`:
//! the Keychain on macOS, the certificate store on Windows, the system's
//! bundle on Linux), so a company's own root, installed there, is trusted
//! as the browser trusts it.
//!
//! Calls block: make them on a worker thread, never the UI thread.
//!
//! - **What's sent:** the URL, a generic `User-Agent` (`OxIDE/<version>`,
//!   or the caller's, which must name no one) and the caller's headers.
//!   Nothing about the user; no cookies; no compression asked for (a
//!   download's bytes are the file's, for its checksum).
//! - **Schemes:** `https` and `http`; [`Request::https_only`] refuses
//!   `http`, also when a redirect leads there. `file://` only when the
//!   caller allows it ([`Request::allow_file`]: local mirrors, tests),
//!   and never as a redirect's target.
//! - **Redirects** are followed up to a limit (10 by default), each
//!   checked as the first request is.
//! - **Timeouts:** to connect, for the whole request, and for a stall (no
//!   byte read for that long: what a long download needs instead of an
//!   overall limit).
//! - **Size:** answers larger than [`Request::max_bytes`] are refused,
//!   from their `Content-Length` before reading or once they pass it.
//! - **Proxies,** as curl takes them from the environment: `https_proxy`
//!   (or `HTTPS_PROXY`) for `https`, `http_proxy` for `http` (curl doesn't
//!   read `HTTP_PROXY`, which a CGI script's request can set), else
//!   `all_proxy`/`ALL_PROXY`; `no_proxy`/`NO_PROXY` lists hosts (and their
//!   subdomains) reached directly, `*` all of them.
//! - **Downloads** stream to a file ([`Request::download`]), reporting
//!   progress; a failed one leaves no file behind.
//!
//! - **HTTP/2** ([`Request::http_version`], S26: the HTTP Client's
//!   request lines) through `h2` on a small tokio runtime of the call's
//!   own (`h2.rs`); **WebSocket** connections (`ws.rs`, `tungstenite`);
//!   a **client certificate** and, for a request file that says so, no
//!   check of the server's ([`Request::client_cert`],
//!   [`Request::insecure`]). The app's own requests use none of these.
//!
//! Errors say what was asked and what went wrong
//! (`https://x/y answered 404 Not Found`).

use std::io::{Read, Write};
use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

/// What reads an answer's body: its reader, its size when known, and the
/// URL it came from.
type BodyReader<'a> = dyn FnMut(&mut dyn Read, Option<u64>, &str) -> Result<(), Error> + 'a;

/// The User-Agent sent unless the caller gives one: the app and its
/// version, nothing about the user.
static USER_AGENT: OnceLock<String> = OnceLock::new();

/// Name the app's version in the User-Agent (`OxIDE/<version>`), once, at
/// start; until then it's `OxIDE`.
pub fn set_version(version: &str) {
    let _ = USER_AGENT.set(format!("OxIDE/{version}"));
}

/// The User-Agent sent unless the caller gives one.
pub fn user_agent() -> &'static str {
    USER_AGENT.get().map_or("OxIDE", String::as_str)
}

/// The app's proxy (S21: Settings ▸ HTTP Proxy), used by every request
/// that doesn't choose its own.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum AppProxy {
    /// The environment's, as curl reads it (the default).
    #[default]
    Env,
    /// None: always direct.
    Direct,
    /// This one (`http://user:pass@host:port`, `socks5://…`), except for
    /// the hosts in `no_proxy` (as the variable lists them).
    Manual { url: String, no_proxy: String },
}

static APP_PROXY: std::sync::RwLock<AppProxy> = std::sync::RwLock::new(AppProxy::Env);

/// Set the app's proxy.
pub fn set_app_proxy(p: AppProxy) {
    if let Ok(mut a) = APP_PROXY.write() {
        *a = p;
    }
}

/// The proxy `app` gives `url`, `env` read for the environment's.
pub fn app_proxy_for(
    app: &AppProxy,
    url: &str,
    env: &dyn Fn(&str) -> Option<String>,
) -> Option<String> {
    match app {
        AppProxy::Env => proxy_for(url, env),
        AppProxy::Direct => None,
        AppProxy::Manual { url: p, no_proxy } => {
            let host = host_of(url)?;
            (!bypass(&host, no_proxy)).then(|| p.clone())
        }
    }
}

/// Where a request's proxy comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Proxy {
    /// The app's (its settings; the environment's unless they say
    /// otherwise), the default.
    Env,
    /// None: always direct.
    Direct,
    /// This one (`http://host:port`, `socks5://…`), for every host.
    Url(String),
}

mod h2;
pub mod ws;

/// Which HTTP a request speaks (S26, the HTTP Client's request lines).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HttpVersion {
    /// HTTP/1.1.
    #[default]
    Http1,
    /// HTTP/2 when an `https` server agrees (ALPN), else HTTP/1.1.
    Http2,
    /// HTTP/2 at once (`h2c` for `http`, no HTTP/1.1 fallback).
    Http2PriorKnowledge,
}

/// A request's TLS options beyond the defaults.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tls {
    /// A client certificate (its chain) and its key, as PEM.
    pub client_cert: Option<(Vec<u8>, Vec<u8>)>,
    /// The server's certificate isn't checked.
    pub insecure: bool,
}

/// A request: GET unless made with [`Request::new`].
#[derive(Clone, Debug)]
pub struct Request {
    method: String,
    url: String,
    body: Option<Vec<u8>>,
    follow_redirects: bool,
    headers: Vec<(String, String)>,
    https_only: bool,
    allow_file: bool,
    max_redirects: u32,
    connect_timeout: Duration,
    timeout: Option<Duration>,
    stall_timeout: Option<Duration>,
    max_bytes: u64,
    proxy: Proxy,
    version: HttpVersion,
    tls: Tls,
}

/// An answer: its status, the URL it finally came from (after
/// redirects), its content type and its body; its reason phrase, HTTP
/// version and headers (in the order received), and how long it took
/// from the first byte sent to the last read.
#[derive(Clone, Debug, PartialEq)]
pub struct Response {
    pub status: u16,
    pub url: String,
    pub content_type: Option<String>,
    pub body: Vec<u8>,
    /// The status's usual words (`OK`, `Not Found`); empty if it has none.
    pub reason: String,
    /// `HTTP/1.1`, `HTTP/2.0`…
    pub version: String,
    pub headers: Vec<(String, String)>,
    pub elapsed: Duration,
}

impl Response {
    /// A success (2xx).
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// The body as text (invalid UTF-8 replaced).
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    /// A header's value (the first of its name, any case).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// What the answer to a request was, besides its body (see `run_with`).
struct Head {
    status: u16,
    url: String,
    content_type: Option<String>,
    version: String,
    headers: Vec<(String, String)>,
}

/// How far a download has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub got: u64,
    /// Its whole size, when the server says.
    pub total: Option<u64>,
}

impl Progress {
    /// From 0 to 1, when the size is known.
    pub fn fraction(&self) -> Option<f32> {
        self.total
            .filter(|t| *t > 0)
            .map(|t| (self.got as f32 / t as f32).min(1.0))
    }
}

/// Why a request failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The URL isn't one this client can ask.
    BadUrl {
        url: String,
        why: String,
    },
    /// A scheme the request doesn't allow (`http` when only HTTPS is,
    /// `file` unless allowed, a redirect to either).
    Refused {
        url: String,
        why: String,
    },
    /// The server answered with an error status ([`Request::bytes`],
    /// [`Request::download`]).
    Status {
        url: String,
        status: u16,
        reason: String,
    },
    /// Larger than the request's limit.
    TooLarge {
        url: String,
        limit: u64,
    },
    TooManyRedirects {
        url: String,
        limit: u32,
    },
    TimedOut {
        url: String,
    },
    /// Couldn't connect, resolve, or finish TLS; the connection broke.
    Network {
        url: String,
        message: String,
    },
    /// Writing the download (or reading a `file://`).
    Io {
        path: String,
        message: String,
    },
}

impl Error {
    /// The HTTP status, for [`Error::Status`].
    pub fn status(&self) -> Option<u16> {
        match self {
            Error::Status { status, .. } => Some(*status),
            _ => None,
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::BadUrl { url, why } => write!(f, "can't ask {url}: {why}"),
            Error::Refused { url, why } => write!(f, "refused {url}: {why}"),
            Error::Status {
                url,
                status,
                reason,
            } => {
                if reason.is_empty() {
                    write!(f, "{url} answered {status}")
                } else {
                    write!(f, "{url} answered {status} {reason}")
                }
            }
            Error::TooLarge { url, limit } => {
                write!(f, "{url} is larger than the {} allowed", size(*limit))
            }
            Error::TooManyRedirects { url, limit } => {
                write!(f, "{url} redirected more than {limit} times")
            }
            Error::TimedOut { url } => write!(f, "{url} took too long to answer"),
            Error::Network { url, message } => write!(f, "couldn't reach {url}: {message}"),
            Error::Io { path, message } => write!(f, "{path}: {message}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<Error> for String {
    fn from(e: Error) -> String {
        e.to_string()
    }
}

/// A byte count as people read it.
fn size(b: u64) -> String {
    const MB: u64 = 1 << 20;
    if b >= MB {
        format!("{} MB", b / MB)
    } else if b >= 1024 {
        format!("{} KB", b / 1024)
    } else {
        format!("{b} bytes")
    }
}

impl Request {
    /// A GET of `url`, with the defaults: 10 redirects, 30 s to connect,
    /// 60 s for the whole request, 64 MB at most, the environment's proxy.
    pub fn get(url: impl Into<String>) -> Self {
        Self::new("GET", url)
    }

    /// A request with any method (`POST`, `PROPFIND`…), upper-cased.
    pub fn new(method: &str, url: impl Into<String>) -> Self {
        Self {
            method: method.trim().to_ascii_uppercase(),
            url: url.into(),
            body: None,
            follow_redirects: true,
            headers: Vec::new(),
            https_only: false,
            allow_file: false,
            max_redirects: 10,
            connect_timeout: Duration::from_secs(30),
            timeout: Some(Duration::from_secs(60)),
            stall_timeout: None,
            max_bytes: 64 << 20,
            proxy: Proxy::Env,
            version: HttpVersion::Http1,
            tls: Tls::default(),
        }
    }

    /// Speak HTTP/2 (S26). Through a proxy, HTTP/1.1 is spoken.
    pub fn http_version(mut self, v: HttpVersion) -> Self {
        self.version = v;
        self
    }

    /// Offer this client certificate (PEM: its chain, then its private
    /// key) when the server asks for one.
    pub fn client_cert(mut self, cert_pem: Vec<u8>, key_pem: Vec<u8>) -> Self {
        self.tls.client_cert = Some((cert_pem, key_pem));
        self
    }

    /// Don't check the server's certificate (a request file's
    /// `verifyHostCertificate: false`; never the app's own requests).
    pub fn insecure(mut self, on: bool) -> Self {
        self.tls.insecure = on;
        self
    }

    /// The URL asked for.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// The method asked with.
    pub fn method(&self) -> &str {
        &self.method
    }

    /// Send this body (with its `Content-Length`).
    pub fn body(mut self, body: Vec<u8>) -> Self {
        self.body = Some(body);
        self
    }

    /// Follow redirects (the default), or answer with the 3xx itself.
    pub fn follow_redirects(mut self, on: bool) -> Self {
        self.follow_redirects = on;
        self
    }

    /// Send this header too (`User-Agent` replaces the default one).
    pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    /// Over HTTPS only: `http` refused, and so is a redirect to it.
    pub fn https_only(mut self, on: bool) -> Self {
        self.https_only = on;
        self
    }

    /// Allow a `file://` URL as the request's own (never a redirect's).
    pub fn allow_file(mut self, on: bool) -> Self {
        self.allow_file = on;
        self
    }

    pub fn max_redirects(mut self, n: u32) -> Self {
        self.max_redirects = n;
        self
    }

    pub fn connect_timeout(mut self, d: Duration) -> Self {
        self.connect_timeout = d;
        self
    }

    /// The whole request's limit, redirects and body included (`None`:
    /// none; give a [`stall_timeout`](Self::stall_timeout) then).
    pub fn timeout(mut self, d: Option<Duration>) -> Self {
        self.timeout = d;
        self
    }

    /// Give up when nothing has been read for this long.
    pub fn stall_timeout(mut self, d: Option<Duration>) -> Self {
        self.stall_timeout = d;
        self
    }

    /// The largest answer taken.
    pub fn max_bytes(mut self, n: u64) -> Self {
        self.max_bytes = n;
        self
    }

    pub fn proxy(mut self, p: Proxy) -> Self {
        self.proxy = p;
        self
    }

    /// Ask, and read the answer whatever its status.
    pub fn send(&self) -> Result<Response, Error> {
        let mut body = Vec::new();
        let mut read = |r: &mut dyn Read, _total: Option<u64>, url: &str| {
            read_limited(r, &mut body, self.max_bytes, url)
        };
        let start = Instant::now();
        let head = self.run_with(&mut read, None)?;
        Ok(Response {
            reason: reason(head.status).to_string(),
            status: head.status,
            url: head.url,
            content_type: head.content_type,
            body,
            version: head.version,
            headers: head.headers,
            elapsed: start.elapsed(),
        })
    }

    /// Ask, and take the body of a success; another status is an error.
    pub fn bytes(&self) -> Result<Vec<u8>, Error> {
        let r = self.send()?;
        if !r.ok() {
            return Err(status_error(&r.url, r.status));
        }
        Ok(r.body)
    }

    /// [`bytes`](Self::bytes) as text.
    pub fn text(&self) -> Result<String, Error> {
        self.bytes()
            .map(|b| String::from_utf8_lossy(&b).into_owned())
    }

    /// Stream a success's body to `to` (created or replaced), calling
    /// `progress` as it comes (at most every 100 ms, and once at the end).
    /// On any failure the file is removed. Gives the bytes written.
    pub fn download(&self, to: &Path, progress: &mut dyn FnMut(Progress)) -> Result<u64, Error> {
        let io = |e: std::io::Error| Error::Io {
            path: to.display().to_string(),
            message: e.to_string(),
        };
        let result = (|| {
            let mut file = std::fs::File::create(to).map_err(io)?;
            let mut written = 0u64;
            let mut failed_status = None;
            // Only a success is written: an error's page isn't the file.
            let mut read = |r: &mut dyn Read, total: Option<u64>, url: &str| {
                if let Some(t) = total
                    && t > self.max_bytes
                {
                    return Err(Error::TooLarge {
                        url: url.to_string(),
                        limit: self.max_bytes,
                    });
                }
                let mut buf = vec![0u8; 64 << 10];
                let mut shown = Instant::now();
                progress(Progress { got: 0, total });
                loop {
                    let n = match r.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => n,
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(e) => return Err(read_error(url, e)),
                    };
                    written += n as u64;
                    if written > self.max_bytes {
                        return Err(Error::TooLarge {
                            url: url.to_string(),
                            limit: self.max_bytes,
                        });
                    }
                    file.write_all(&buf[..n]).map_err(io)?;
                    if shown.elapsed() >= Duration::from_millis(100) {
                        shown = Instant::now();
                        progress(Progress {
                            got: written,
                            total,
                        });
                    }
                }
                progress(Progress {
                    got: written,
                    total,
                });
                Ok(())
            };
            let head = self.run_with(&mut read, Some(&mut failed_status))?;
            if !(200..300).contains(&head.status) {
                return Err(status_error(&head.url, head.status));
            }
            file.flush().map_err(io)?;
            Ok(written)
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(to);
        }
        result
    }

    /// Follow the request to its answer, handing the body to `read` (with
    /// its size if known, and the URL it came from). With `failed`, an
    /// error status is put there and its body isn't read (a download
    /// doesn't write an error's page).
    fn run_with(
        &self,
        read: &mut BodyReader<'_>,
        mut failed: Option<&mut Option<u16>>,
    ) -> Result<Head, Error> {
        let deadline = self.timeout.map(|t| Instant::now() + t);
        let mut url = self.url.trim().to_string();
        let mut method = self.method.clone();
        let mut body = self.body.clone();
        let mut headers = self.headers.clone();
        let mut hops = 0u32;
        loop {
            let scheme = scheme_of(&url).ok_or_else(|| Error::BadUrl {
                url: url.clone(),
                why: "it has no scheme (https://…)".into(),
            })?;
            match scheme.as_str() {
                "https" => {}
                "http" if !self.https_only => {}
                "http" => {
                    return Err(Error::Refused {
                        url,
                        why: if hops > 0 {
                            "redirected to plain HTTP; only HTTPS is allowed".into()
                        } else {
                            "only HTTPS is allowed".into()
                        },
                    });
                }
                "file" if self.allow_file && hops == 0 => {
                    return self.read_file(&url, read);
                }
                other => {
                    return Err(Error::Refused {
                        url: url.clone(),
                        why: format!("{other}:// isn't allowed here"),
                    });
                }
            }
            let remaining = match deadline {
                Some(d) => {
                    let left = d.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        return Err(Error::TimedOut { url });
                    }
                    Some(left)
                }
                None => None,
            };
            let mut req = ureq::http::Request::builder()
                .method(method.as_str())
                .uri(url.as_str());
            let mut agent_header = None;
            for (k, v) in &headers {
                if k.eq_ignore_ascii_case("user-agent") {
                    agent_header = Some(v.clone());
                } else {
                    req = req.header(k.as_str(), v.as_str());
                }
            }
            let proxy = match &self.proxy {
                Proxy::Direct => None,
                Proxy::Url(p) => Some(p.clone()),
                Proxy::Env => {
                    let app = APP_PROXY.read().map(|a| a.clone()).unwrap_or_default();
                    app_proxy_for(&app, &url, &|k| std::env::var(k).ok())
                }
            };
            let proxy = match proxy {
                Some(p) => Some(ureq::Proxy::new(&p).map_err(|e| Error::BadUrl {
                    url: p.clone(),
                    why: format!("the proxy's address isn't one ({e})"),
                })?),
                None => None,
            };
            let ua = agent_header.as_deref().unwrap_or(user_agent()).to_string();
            if self.version != HttpVersion::Http1 && proxy.is_none() {
                let call = h2::Call {
                    method: &method,
                    url: &url,
                    headers: &headers,
                    body: body.as_deref(),
                    user_agent: &ua,
                    prior_knowledge: self.version == HttpVersion::Http2PriorKnowledge,
                    tls: &self.tls,
                    connect_timeout: self.connect_timeout,
                    deadline,
                    stall: self.stall_timeout,
                    max_bytes: self.max_bytes,
                };
                if let h2::Outcome::Done(a) = h2::send(&call)? {
                    let loc = a
                        .headers
                        .iter()
                        .find(|(k, _)| k.eq_ignore_ascii_case("location"))
                        .map(|(_, v)| v.clone());
                    if self.follow_redirects
                        && matches!(a.status, 301 | 302 | 303 | 307 | 308)
                        && let Some(loc) = loc
                    {
                        self.redirect(
                            a.status,
                            &loc,
                            &mut url,
                            &mut method,
                            &mut body,
                            &mut headers,
                            &mut hops,
                        )?;
                        continue;
                    }
                    let ok = (200..300).contains(&a.status);
                    if !ok && let Some(f) = failed.as_deref_mut() {
                        *f = Some(a.status);
                    }
                    let content_type = a
                        .headers
                        .iter()
                        .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
                        .map(|(_, v)| v.clone());
                    if ok || failed.is_none() {
                        read(&mut a.body.as_slice(), Some(a.body.len() as u64), &url)?;
                    }
                    return Ok(Head {
                        status: a.status,
                        url,
                        content_type,
                        version: "HTTP/2.0".into(),
                        headers: a.headers,
                    });
                }
            }
            let bad = |e: ureq::http::Error| Error::BadUrl {
                url: url.clone(),
                why: e.to_string(),
            };
            let res = match &body {
                Some(b) => {
                    let r = req.body(b.as_slice()).map_err(bad)?;
                    self.call(r, &ua, proxy, remaining)
                }
                None => {
                    let r = req.body(()).map_err(bad)?;
                    self.call(r, &ua, proxy, remaining)
                }
            }
            .map_err(|e| call_error(&url, e))?;
            let status = res.status().as_u16();
            if self.follow_redirects
                && matches!(status, 301 | 302 | 303 | 307 | 308)
                && let Some(loc) = res.headers().get("location").and_then(|v| v.to_str().ok())
            {
                let loc = loc.to_string();
                self.redirect(
                    status,
                    &loc,
                    &mut url,
                    &mut method,
                    &mut body,
                    &mut headers,
                    &mut hops,
                )?;
                continue;
            }
            let version = format!("{:?}", res.version());
            let headers: Vec<(String, String)> = res
                .headers()
                .iter()
                .map(|(k, v)| {
                    (
                        header_case(k.as_str()),
                        String::from_utf8_lossy(v.as_bytes()).into_owned(),
                    )
                })
                .collect();
            let content_type = res
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            let ok = (200..300).contains(&status);
            if !ok && let Some(f) = failed.as_deref_mut() {
                *f = Some(status);
            }
            let mut body = res.into_body();
            let total = body.content_length();
            if ok || failed.is_none() {
                if let Some(t) = total
                    && t > self.max_bytes
                {
                    return Err(Error::TooLarge {
                        url,
                        limit: self.max_bytes,
                    });
                }
                let mut reader = body.with_config().limit(u64::MAX).reader();
                read(&mut reader, total, &url)?;
            }
            return Ok(Head {
                status,
                url,
                content_type,
                version,
                headers,
            });
        }
    }

    /// Follow a redirect: the next URL, method, body and headers.
    #[allow(clippy::too_many_arguments)]
    fn redirect(
        &self,
        status: u16,
        loc: &str,
        url: &mut String,
        method: &mut String,
        body: &mut Option<Vec<u8>>,
        headers: &mut Vec<(String, String)>,
        hops: &mut u32,
    ) -> Result<(), Error> {
        *hops += 1;
        if *hops > self.max_redirects {
            return Err(Error::TooManyRedirects {
                url: self.url.clone(),
                limit: self.max_redirects,
            });
        }
        let next = join(url, loc.trim());
        // As curl (7.58 on): credentials go only to the origin they were
        // given for, never to another scheme, host or port a redirect
        // names.
        if origin(&next) != origin(url) {
            headers.retain(|(k, _)| !is_credential(k));
        }
        *url = next;
        // As curl -L and browsers: a 303 becomes a GET (a HEAD stays one),
        // and so does a POST's 301 or 302; a 307 or 308 repeats the
        // request as it was.
        let to_get = match status {
            303 => method != "HEAD",
            301 | 302 => method == "POST",
            _ => false,
        };
        if to_get {
            *method = "GET".into();
            *body = None;
            // The body's headers go with it.
            headers.retain(|(k, _)| {
                !k.eq_ignore_ascii_case("content-type") && !k.eq_ignore_ascii_case("content-length")
            });
        }
        Ok(())
    }

    /// Send one request (no redirects followed) with this request's
    /// settings.
    fn call<S: ureq::AsSendBody>(
        &self,
        req: ureq::http::Request<S>,
        ua: &str,
        proxy: Option<ureq::Proxy>,
        remaining: Option<Duration>,
    ) -> Result<ureq::http::Response<ureq::Body>, ureq::Error> {
        let a = agent();
        let req = a
            .configure_request(req)
            // Any method a request file names (`PROPFIND`, `MKCOL`).
            .allow_non_standard_methods(true)
            .user_agent(ua)
            .proxy(proxy)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_connect(Some(self.connect_timeout))
            .timeout_global(remaining)
            .timeout_per_read(self.stall_timeout);
        let req = if self.tls == Tls::default() {
            req.build()
        } else {
            req.tls_config(self.tls_config()?).build()
        };
        a.run(req)
    }

    /// The TLS settings with this request's client certificate and
    /// checking.
    fn tls_config(&self) -> Result<ureq::tls::TlsConfig, ureq::Error> {
        let mut b = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::Rustls)
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .disable_verification(self.tls.insecure);
        if let Some((c, k)) = &self.tls.client_cert {
            let chain: Vec<ureq::tls::Certificate<'static>> = ureq::tls::parse_pem(c)
                .filter_map(|i| match i {
                    Ok(ureq::tls::PemItem::Certificate(c)) => Some(c),
                    _ => None,
                })
                .collect();
            let key = ureq::tls::PrivateKey::from_pem(k)?;
            b = b.client_cert(Some(ureq::tls::ClientCert::new_with_certs(&chain, key)));
        }
        Ok(b.build())
    }

    fn read_file(&self, url: &str, read: &mut BodyReader<'_>) -> Result<Head, Error> {
        let path = file_path(url);
        let io = |e: std::io::Error| Error::Io {
            path: path.clone(),
            message: e.to_string(),
        };
        let mut f = std::fs::File::open(&path).map_err(io)?;
        if f.metadata().is_ok_and(|m| m.is_dir()) {
            return Err(io(std::io::Error::other("it's a folder")));
        }
        let total = f.metadata().ok().map(|m| m.len());
        read(&mut f, total, url)?;
        Ok(Head {
            status: 200,
            url: url.to_string(),
            content_type: None,
            version: String::new(),
            headers: Vec::new(),
        })
    }
}

fn status_error(url: &str, status: u16) -> Error {
    Error::Status {
        url: url.to_string(),
        status,
        reason: reason(status).to_string(),
    }
}

/// A header's name as servers usually write it (`content-type` →
/// `Content-Type`); the HTTP library gives them lower case.
fn header_case(name: &str) -> String {
    name.split('-')
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_ascii_uppercase().to_string() + c.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join("-")
}

/// The usual words for a status.
pub fn reason(status: u16) -> &'static str {
    match status {
        100 => "Continue",
        101 => "Switching Protocols",
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        203 => "Non-Authoritative Information",
        204 => "No Content",
        205 => "Reset Content",
        206 => "Partial Content",
        300 => "Multiple Choices",
        301 => "Moved Permanently",
        302 => "Found",
        303 => "See Other",
        304 => "Not Modified",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        407 => "Proxy Authentication Required",
        408 => "Request Timeout",
        409 => "Conflict",
        410 => "Gone",
        411 => "Length Required",
        412 => "Precondition Failed",
        413 => "Content Too Large",
        415 => "Unsupported Media Type",
        418 => "I'm a teapot",
        422 => "Unprocessable Content",
        429 => "Too Many Requests",
        451 => "Unavailable For Legal Reasons",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "",
    }
}

/// Read all of `r` into `out`, refusing more than `limit` bytes.
fn read_limited(r: &mut dyn Read, out: &mut Vec<u8>, limit: u64, url: &str) -> Result<(), Error> {
    let mut buf = [0u8; 16 << 10];
    loop {
        let n = match r.read(&mut buf) {
            Ok(0) => return Ok(()),
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(read_error(url, e)),
        };
        if out.len() as u64 + n as u64 > limit {
            return Err(Error::TooLarge {
                url: url.to_string(),
                limit,
            });
        }
        out.extend_from_slice(&buf[..n]);
    }
}

fn read_error(url: &str, e: std::io::Error) -> Error {
    if e.kind() == std::io::ErrorKind::TimedOut || e.to_string().contains("timeout") {
        return Error::TimedOut {
            url: url.to_string(),
        };
    }
    Error::Network {
        url: url.to_string(),
        message: e.to_string(),
    }
}

fn call_error(url: &str, e: ureq::Error) -> Error {
    let url = url.to_string();
    match e {
        ureq::Error::Timeout(_) => Error::TimedOut { url },
        ureq::Error::HostNotFound => Error::Network {
            url,
            message: "its host wasn't found".into(),
        },
        ureq::Error::ConnectionFailed => Error::Network {
            url,
            message: "the connection failed".into(),
        },
        ureq::Error::Io(e) if e.kind() == std::io::ErrorKind::TimedOut => Error::TimedOut { url },
        ureq::Error::Io(e) => Error::Network {
            url,
            message: e.to_string(),
        },
        ureq::Error::BadUri(why) => Error::BadUrl { url, why },
        e => Error::Network {
            url,
            message: e.to_string(),
        },
    }
}

/// The client every request shares (its connections are kept a while):
/// rustls with ring, the system's verifier, no proxy of its own (each
/// request chooses), no redirects or status errors (handled here).
fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::Rustls)
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .build();
        ureq::Agent::config_builder()
            .tls_config(tls)
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            .user_agent(user_agent())
            .build()
            .new_agent()
    })
}

/// Headers that carry credentials: never sent to another origin.
fn is_credential(name: &str) -> bool {
    ["authorization", "cookie", "proxy-authorization"]
        .iter()
        .any(|h| name.eq_ignore_ascii_case(h))
}

/// A URL's origin: its scheme, host and port (the scheme's default when
/// none is written), lower case.
fn origin(url: &str) -> (String, String, u16) {
    let scheme = scheme_of(url).unwrap_or_default();
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    // `host:port`, `[v6]:port`; a v6 address alone has colons too.
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p))
            if p.chars().all(|c| c.is_ascii_digit()) && (!h.contains(':') || h.ends_with(']')) =>
        {
            (h.to_string(), p.parse().ok())
        }
        _ => (authority.to_string(), None),
    };
    let port = port.unwrap_or(match scheme.as_str() {
        "https" => 443,
        _ => 80,
    });
    (scheme, host.to_ascii_lowercase(), port)
}

/// `url`'s scheme, lower case.
fn scheme_of(url: &str) -> Option<String> {
    let (s, _) = url.split_once("://")?;
    (!s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)))
    .then(|| s.to_ascii_lowercase())
}

/// `url`'s host, lower case, without its port or user.
fn host_of(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let auth = rest.split(['/', '?', '#']).next()?;
    let auth = auth.rsplit_once('@').map_or(auth, |(_, h)| h);
    let host = if let Some(v6) = auth.strip_prefix('[') {
        v6.split(']').next()?
    } else {
        auth.split(':').next()?
    };
    Some(host.to_ascii_lowercase())
}

/// A `file://` URL's path, percent-decoded.
fn file_path(url: &str) -> String {
    let rest = &url["file://".len().min(url.len())..];
    // `file://localhost/x` and `file:///x`.
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    let b = rest.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Some(v) = std::str::from_utf8(&b[i + 1..i + 3])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    let s = String::from_utf8(out).unwrap_or_else(|_| rest.to_string());
    // `file:///C:/x` on Windows.
    if cfg!(windows) && s.len() > 2 && s.as_bytes()[0] == b'/' && s.as_bytes()[2] == b':' {
        return s[1..].to_string();
    }
    s
}

/// A redirect's `Location` against the URL it came from.
pub fn join(base: &str, loc: &str) -> String {
    if scheme_of(loc).is_some() {
        return loc.to_string();
    }
    let scheme = scheme_of(base).unwrap_or_else(|| "https".into());
    if let Some(rest) = loc.strip_prefix("//") {
        return format!("{scheme}://{rest}");
    }
    let after = base.split_once("://").map_or(base, |(_, r)| r);
    let (auth, path) = match after.find(['/', '?', '#']) {
        Some(i) => (&after[..i], &after[i..]),
        None => (after, "/"),
    };
    let origin = format!("{scheme}://{auth}");
    if loc.starts_with('/') {
        return format!("{origin}{loc}");
    }
    let path = path.split(['?', '#']).next().unwrap_or("/");
    if loc.starts_with('?') {
        return format!("{origin}{path}{loc}");
    }
    let dir = &path[..path.rfind('/').map_or(0, |i| i + 1)];
    let whole = format!("{dir}{loc}");
    let mut parts: Vec<&str> = Vec::new();
    for seg in whole.split('/').skip(1) {
        match seg {
            "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    format!("{origin}/{}", parts.join("/"))
}

/// The proxy for `url` from the environment `env` reads, as curl chooses
/// it (see the crate's notes): `None` to go direct.
pub fn proxy_for(url: &str, env: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let get = |k: &str| env(k).filter(|v| !v.trim().is_empty());
    let scheme = scheme_of(url)?;
    let host = host_of(url)?;
    if let Some(list) = get("no_proxy").or_else(|| get("NO_PROXY"))
        && bypass(&host, &list)
    {
        return None;
    }
    let own = match scheme.as_str() {
        "https" => get("https_proxy").or_else(|| get("HTTPS_PROXY")),
        "http" => get("http_proxy"),
        _ => None,
    };
    let p = own.or_else(|| get("all_proxy").or_else(|| get("ALL_PROXY")))?;
    let p = p.trim();
    // curl takes `host:port` as an HTTP proxy.
    Some(if p.contains("://") {
        p.to_string()
    } else {
        format!("http://{p}")
    })
}

/// Whether `no_proxy`'s list names `host`: `*`, the host itself, or a
/// domain it's in (`example.com` and `.example.com` both cover
/// `api.example.com`); a port on an entry is ignored.
fn bypass(host: &str, list: &str) -> bool {
    list.split([',', ' '])
        .map(str::trim)
        .filter(|e| !e.is_empty())
        .any(|e| {
            if e == "*" {
                return true;
            }
            let e = e.to_ascii_lowercase();
            let e = if e.starts_with('[') {
                e.trim_start_matches('[')
                    .split(']')
                    .next()
                    .unwrap_or("")
                    .to_string()
            } else if e.matches(':').count() == 1 {
                e.split(':').next().unwrap_or("").to_string()
            } else {
                e
            };
            let e = e.trim_start_matches("*.").trim_start_matches('.');
            !e.is_empty() && (host == e || host.ends_with(&format!(".{e}")))
        })
}

#[cfg(test)]
mod tests;
