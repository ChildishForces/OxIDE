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
}

impl Prepared {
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
    _file: &HttpFile,
    resolver: &Resolver,
    base_dir: &Path,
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
                let bytes = std::fs::read(&full)
                    .map_err(|e| format!("Can't read {}: {e}", full.display()))?;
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
    if !missing.is_empty() {
        return Err(unresolved(missing));
    }
    let url = full_url(&raw_url, &headers, !block.directives.no_auto_encoding);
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
    })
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

/// Send it (blocking: a worker thread's call).
pub fn send(p: &Prepared) -> Result<Exchange, String> {
    let mut r = oxide_net::Request::new(&p.method, p.url.clone())
        .follow_redirects(p.follow_redirects)
        .connect_timeout(p.connection_timeout)
        .timeout(None)
        .stall_timeout(Some(p.timeout))
        .max_bytes(256 << 20);
    for (k, v) in &p.headers {
        r = r.header(k.clone(), v.clone());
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
            format!("{:?}", std::thread::current().id()).replace(|c: char| !c.is_ascii_digit(), "")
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
