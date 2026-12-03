//! Against a server on 127.0.0.1 (never the network).

use super::*;

/// The app's proxy (S21): the environment's, none, or its own with
/// exceptions.
#[test]
fn the_apps_proxy() {
    let env = |k: &str| (k == "https_proxy").then(|| "http://env:1".to_string());
    let u = "https://api.example.com/x";
    assert_eq!(
        app_proxy_for(&AppProxy::Env, u, &env).as_deref(),
        Some("http://env:1")
    );
    assert_eq!(app_proxy_for(&AppProxy::Direct, u, &env), None);
    let manual = AppProxy::Manual {
        url: "socks5://p:1080".into(),
        no_proxy: "localhost, .internal".into(),
    };
    assert_eq!(
        app_proxy_for(&manual, u, &env).as_deref(),
        Some("socks5://p:1080")
    );
    assert_eq!(app_proxy_for(&manual, "http://localhost:8080/", &env), None);
    assert_eq!(app_proxy_for(&manual, "https://git.internal/", &env), None);
    assert!(ureq::Proxy::new("socks5://user:pw@p:1080").is_ok());
}
use std::io::{BufRead, BufReader};
use std::net::TcpListener;
use std::sync::Mutex;

/// What the test server answers a path with: the whole response, and a
/// pause before it (or `None`: hold the connection, answer nothing).
type Route = Arc<dyn Fn(&str) -> Option<(Vec<u8>, Duration)> + Send + Sync>;

/// A server on a free port answering through `route`; the request lines
/// and headers it got.
fn serve(route: Route) -> (String, Arc<Mutex<Vec<String>>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let s = seen.clone();
    std::thread::spawn(move || {
        for c in l.incoming() {
            let Ok(mut c) = c else { continue };
            let (route, s) = (route.clone(), s.clone());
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
                    let target = head.split(' ').nth(1).unwrap_or("").to_string();
                    s.lock().unwrap().push(head);
                    match route(&target) {
                        Some((bytes, pause)) => {
                            std::thread::sleep(pause);
                            if c.write_all(&bytes).is_err() {
                                return;
                            }
                        }
                        None => {
                            std::thread::sleep(Duration::from_secs(5));
                            return;
                        }
                    }
                }
            });
        }
    });
    (base, seen)
}

fn answer(status: &str, headers: &[(&str, &str)], body: &[u8]) -> Vec<u8> {
    let mut out = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\n", body.len());
    for (k, v) in headers {
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    out.push_str("\r\n");
    let mut out = out.into_bytes();
    out.extend_from_slice(body);
    out
}

fn ok(body: &[u8]) -> Option<(Vec<u8>, Duration)> {
    Some((answer("200 OK", &[], body), Duration::ZERO))
}

fn temp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!(
        "oxide-net-{name}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A GET answers its body; the User-Agent is OxIDE's (or the caller's)
/// and nothing else about the client is sent; statuses are kept.
#[test]
fn gets_and_sends_only_whats_asked() {
    let (base, seen) = serve(Arc::new(|p: &str| match p {
        "/a" => ok(b"hello"),
        _ => Some((answer("404 Not Found", &[], b"no"), Duration::ZERO)),
    }));
    let r = Request::get(format!("{base}/a"))
        .proxy(Proxy::Direct)
        .send()
        .unwrap();
    assert_eq!((r.status, r.text().as_str()), (200, "hello"));
    let head = seen.lock().unwrap()[0].to_lowercase();
    assert!(head.starts_with("get /a http/1.1"), "{head}");
    assert!(head.contains(&format!("user-agent: {}", user_agent().to_lowercase())));
    assert!(!head.contains("cookie"), "{head}");
    assert!(!head.contains("accept-encoding"), "{head}");
    let r = Request::get(format!("{base}/b"))
        .proxy(Proxy::Direct)
        .header("User-Agent", "OxIDE/1 (test)")
        .send()
        .unwrap();
    assert_eq!(r.status, 404);
    assert!(
        seen.lock().unwrap()[1]
            .to_lowercase()
            .contains("user-agent: oxide/1 (test)")
    );
    let e = Request::get(format!("{base}/b"))
        .proxy(Proxy::Direct)
        .bytes()
        .unwrap_err();
    assert_eq!(e.status(), Some(404));
    assert_eq!(e.to_string(), format!("{base}/b answered 404 Not Found"));
}

/// Redirects are followed (relative ones too) up to the limit; with
/// HTTPS only, plain HTTP is refused, first or after a redirect.
#[test]
fn redirects_and_https_only() {
    let (base, _) = serve(Arc::new(|p: &str| {
        let to = |loc: &str| {
            Some((
                answer("302 Found", &[("Location", loc)], b""),
                Duration::ZERO,
            ))
        };
        match p {
            "/one" => to("/dir/two"),
            "/dir/two" => to("three?x=1"),
            "/dir/three?x=1" => ok(b"there"),
            "/loop" => to("/loop"),
            "/to-file" => to("file:///etc/hosts"),
            _ => None,
        }
    }));
    let r = Request::get(format!("{base}/one"))
        .proxy(Proxy::Direct)
        .send()
        .unwrap();
    assert_eq!(r.text(), "there");
    assert_eq!(r.url, format!("{base}/dir/three?x=1"));
    let e = Request::get(format!("{base}/loop"))
        .proxy(Proxy::Direct)
        .max_redirects(3)
        .send()
        .unwrap_err();
    assert!(matches!(e, Error::TooManyRedirects { limit: 3, .. }), "{e}");
    let e = Request::get(format!("{base}/one"))
        .https_only(true)
        .send()
        .unwrap_err();
    assert!(matches!(e, Error::Refused { .. }), "{e}");
    assert!(e.to_string().contains("only HTTPS"), "{e}");
    // A redirect never reaches a file, even when the request may.
    let e = Request::get(format!("{base}/to-file"))
        .proxy(Proxy::Direct)
        .allow_file(true)
        .send()
        .unwrap_err();
    assert!(matches!(e, Error::Refused { .. }), "{e}");
}

#[test]
fn joins_redirects() {
    assert_eq!(join("https://a/b/c", "d"), "https://a/b/d");
    assert_eq!(join("https://a/b/c", "../d"), "https://a/d");
    assert_eq!(join("https://a/b/c?q", "/x"), "https://a/x");
    assert_eq!(join("https://a:8/b", "//c/d"), "https://c/d");
    assert_eq!(join("https://a", "x"), "https://a/x");
    assert_eq!(join("https://a/b", "http://c/"), "http://c/");
}

/// Answers over the limit are refused, by their length or as they come;
/// a stalled server or a slow one times out.
#[test]
fn limits_and_timeouts() {
    let (base, _) = serve(Arc::new(|p: &str| match p {
        "/big" => ok(&[b'x'; 5000]),
        "/chunked" => {
            let mut out = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
            for _ in 0..10 {
                out.extend_from_slice(b"3e8\r\n");
                out.extend_from_slice(&[b'y'; 1000]);
                out.extend_from_slice(b"\r\n");
            }
            out.extend_from_slice(b"0\r\n\r\n");
            Some((out, Duration::ZERO))
        }
        "/slow" => Some((answer("200 OK", &[], b"late"), Duration::from_secs(3))),
        _ => None,
    }));
    let get = |p: &str| Request::get(format!("{base}{p}")).proxy(Proxy::Direct);
    assert_eq!(get("/big").max_bytes(5000).bytes().unwrap().len(), 5000);
    let e = get("/big").max_bytes(4999).bytes().unwrap_err();
    assert!(matches!(e, Error::TooLarge { limit: 4999, .. }), "{e}");
    assert!(
        e.to_string().contains("larger than the 4 KB allowed"),
        "{e}"
    );
    let e = get("/chunked").max_bytes(4000).bytes().unwrap_err();
    assert!(matches!(e, Error::TooLarge { .. }), "{e}");
    assert_eq!(get("/chunked").bytes().unwrap().len(), 10_000);
    let t = Instant::now();
    let e = get("/slow")
        .timeout(Some(Duration::from_millis(500)))
        .bytes()
        .unwrap_err();
    assert!(matches!(e, Error::TimedOut { .. }), "{e}");
    assert!(t.elapsed() < Duration::from_secs(2));
    let e = get("/hold")
        .timeout(None)
        .stall_timeout(Some(Duration::from_millis(300)))
        .bytes()
        .unwrap_err();
    assert!(matches!(e, Error::TimedOut { .. }), "{e}");
}

/// A download streams to its file with progress; an error status or a
/// limit passed leaves no file.
#[test]
fn downloads_with_progress() {
    let (base, _) = serve(Arc::new(|p: &str| match p {
        "/file" => ok(&vec![7u8; 300_000]),
        _ => Some((answer("404 Not Found", &[], b"page"), Duration::ZERO)),
    }));
    let dir = temp("download");
    let to = dir.join("f");
    let mut seen = Vec::new();
    let n = Request::get(format!("{base}/file"))
        .proxy(Proxy::Direct)
        .download(&to, &mut |p| seen.push(p))
        .unwrap();
    assert_eq!(n, 300_000);
    assert_eq!(std::fs::read(&to).unwrap(), vec![7u8; 300_000]);
    let last = *seen.last().unwrap();
    assert_eq!(last.got, 300_000);
    assert_eq!(last.fraction(), Some(1.0));
    let e = Request::get(format!("{base}/missing"))
        .proxy(Proxy::Direct)
        .download(&dir.join("g"), &mut |_| {})
        .unwrap_err();
    assert_eq!(e.status(), Some(404));
    assert!(!dir.join("g").exists());
    let e = Request::get(format!("{base}/file"))
        .proxy(Proxy::Direct)
        .max_bytes(1000)
        .download(&dir.join("h"), &mut |_| {})
        .unwrap_err();
    assert!(matches!(e, Error::TooLarge { .. }), "{e}");
    assert!(!dir.join("h").exists());
    let _ = std::fs::remove_dir_all(dir);
}

/// `file://` only when allowed.
#[test]
fn files_only_when_allowed() {
    let dir = temp("file");
    let f = dir.join("a b.txt");
    std::fs::write(&f, "local").unwrap();
    let url = format!("file://{}", f.display()).replace(' ', "%20");
    let e = Request::get(&url).send().unwrap_err();
    assert!(matches!(e, Error::Refused { .. }), "{e}");
    assert_eq!(Request::get(&url).allow_file(true).text().unwrap(), "local");
    let to = dir.join("copy");
    Request::get(&url)
        .allow_file(true)
        .download(&to, &mut |_| {})
        .unwrap();
    assert_eq!(std::fs::read_to_string(&to).unwrap(), "local");
    let e = Request::get(format!("file://{}/nothing", dir.display()))
        .allow_file(true)
        .send()
        .unwrap_err();
    assert!(matches!(e, Error::Io { .. }), "{e}");
    let _ = std::fs::remove_dir_all(dir);
}

/// A proxy is asked in the request's place (a tunnel through an HTTP
/// proxy: `CONNECT`, then the request), and the environment's is chosen
/// as curl chooses it.
#[test]
fn proxies() {
    let (proxy, seen) = serve(Arc::new(|t: &str| {
        if t.starts_with('/') {
            ok(b"via proxy")
        } else {
            Some((
                b"HTTP/1.1 200 Connection established\r\n\r\n".to_vec(),
                Duration::ZERO,
            ))
        }
    }));
    let r = Request::get("http://example.invalid/x")
        .proxy(Proxy::Url(proxy))
        .text()
        .unwrap();
    assert_eq!(r, "via proxy");
    {
        let seen = seen.lock().unwrap();
        assert!(
            seen[0].starts_with("CONNECT example.invalid:80 "),
            "{seen:?}"
        );
        assert!(seen[1].starts_with("GET /x HTTP/1.1"), "{seen:?}");
    }

    let env = |vars: &'static [(&'static str, &'static str)]| {
        move |k: &str| {
            vars.iter()
                .find(|(n, _)| *n == k)
                .map(|(_, v)| v.to_string())
        }
    };
    let e = env(&[
        ("HTTPS_PROXY", "proxy:3128"),
        ("HTTP_PROXY", "http://ignored:1"),
        ("no_proxy", "localhost, .internal.example,10.0.0.1:80"),
    ]);
    assert_eq!(
        proxy_for("https://crates.io/x", &e),
        Some("http://proxy:3128".into())
    );
    // curl doesn't read HTTP_PROXY (httpoxy).
    assert_eq!(proxy_for("http://crates.io/x", &e), None);
    assert_eq!(proxy_for("https://localhost:8080/", &e), None);
    assert_eq!(proxy_for("https://a.internal.example/", &e), None);
    assert_eq!(proxy_for("https://internal.example/", &e), None);
    assert_eq!(proxy_for("https://10.0.0.1/", &e), None);
    assert_eq!(
        proxy_for("https://notinternal.example/", &e),
        Some("http://proxy:3128".into())
    );
    let e = env(&[
        ("http_proxy", "http://h:1"),
        ("ALL_PROXY", "socks5://s:2"),
        ("NO_PROXY", "example.com"),
    ]);
    assert_eq!(proxy_for("http://x.org/", &e), Some("http://h:1".into()));
    assert_eq!(proxy_for("https://x.org/", &e), Some("socks5://s:2".into()));
    assert_eq!(proxy_for("https://api.example.com/", &e), None);
    let e = env(&[("https_proxy", "http://p:1"), ("NO_PROXY", "*")]);
    assert_eq!(proxy_for("https://x.org/", &e), None);
    assert_eq!(proxy_for("https://x.org/", &env(&[])), None);
}

/// A bad URL and a host that isn't there fail with what was asked.
#[test]
fn says_what_failed() {
    let e = Request::get("not a url").send().unwrap_err();
    assert!(matches!(e, Error::BadUrl { .. }), "{e}");
    let e = Request::get("ftp://x/y").send().unwrap_err();
    assert!(e.to_string().contains("ftp:// isn't allowed"), "{e}");
    // A port nothing listens on.
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let e = Request::get(format!("http://127.0.0.1:{port}/"))
        .proxy(Proxy::Direct)
        .send()
        .unwrap_err();
    assert!(matches!(e, Error::Network { .. }), "{e}");
    assert!(
        e.to_string().starts_with("couldn't reach http://127.0.0.1"),
        "{e}"
    );
}

/// A server reading each request's body too, answering through `route`
/// with (method, target, headers, body).
type EchoRoute = Arc<dyn Fn(&str, &str, &str, &[u8]) -> Vec<u8> + Send + Sync>;

fn serve_bodies(route: EchoRoute) -> String {
    use std::io::Read as _;
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for c in l.incoming() {
            let Ok(mut c) = c else { continue };
            let route = route.clone();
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
                    let mut words = head.split(' ');
                    let method = words.next().unwrap_or("").to_string();
                    let target = words.next().unwrap_or("").to_string();
                    if c.write_all(&route(&method, &target, &head, &body)).is_err() {
                        return;
                    }
                }
            });
        }
    });
    base
}

fn echo_route() -> EchoRoute {
    Arc::new(|method, target, _head, body| match target {
        "/see-other" => answer("303 See Other", &[("Location", "/echo")], b""),
        "/found" => answer("302 Found", &[("Location", "/echo")], b""),
        "/temp" => answer("307 Temporary Redirect", &[("Location", "/echo")], b""),
        _ => {
            let mut out = format!("{method} ").into_bytes();
            out.extend_from_slice(body);
            answer(
                "201 Created",
                &[("X-Thing", "one"), ("Content-Type", "text/plain")],
                &out,
            )
        }
    })
}

#[test]
fn methods_bodies_and_headers() {
    let base = serve_bodies(echo_route());
    let r = Request::new("post", format!("{base}/echo"))
        .header("Content-Type", "application/json")
        .body(b"{\"a\":1}".to_vec())
        .send()
        .unwrap();
    assert_eq!(r.status, 201);
    assert_eq!(r.reason, "Created");
    assert_eq!(r.version, "HTTP/1.1");
    assert_eq!(r.text(), "POST {\"a\":1}");
    assert_eq!(r.header("x-thing"), Some("one"));
    assert!(
        r.headers.iter().any(|(k, _)| k == "Content-Type"),
        "{:?}",
        r.headers
    );
    let r = Request::new("DELETE", format!("{base}/echo"))
        .send()
        .unwrap();
    assert_eq!(r.text(), "DELETE ");
    let r = Request::new("PUT", format!("{base}/echo"))
        .body(b"x".to_vec())
        .send()
        .unwrap();
    assert_eq!(r.text(), "PUT x");
}

#[test]
fn redirects_change_or_keep_the_method() {
    let base = serve_bodies(echo_route());
    let post = |path: &str| {
        Request::new("POST", format!("{base}{path}"))
            .body(b"data".to_vec())
            .send()
            .unwrap()
    };
    // 303 and a POST's 302: a GET without the body.
    assert_eq!(post("/see-other").text(), "GET ");
    assert_eq!(post("/found").text(), "GET ");
    // 307: the same request again.
    let r = post("/temp");
    assert_eq!(r.text(), "POST data");
    assert!(r.url.ends_with("/echo"));
    // Not followed: the 3xx itself.
    let r = Request::new("POST", format!("{base}/temp"))
        .body(b"data".to_vec())
        .follow_redirects(false)
        .send()
        .unwrap();
    assert_eq!(r.status, 307);
    assert_eq!(r.header("location"), Some("/echo"));
}

/// A redirect to another origin (another port here) doesn't carry the
/// request's credentials (curl since 7.58); one to the same origin does.
/// A 303 that turns the request into a GET drops its body's headers.
#[test]
fn redirects_keep_credentials_to_their_origin() {
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let s = seen.clone();
    let other = serve_bodies(Arc::new(move |_m, _t, head, _b| {
        s.lock().unwrap().push(head.to_ascii_lowercase());
        answer("200 OK", &[], b"other")
    }));
    let s = seen.clone();
    let to = other.clone();
    let base = serve_bodies(Arc::new(move |_m, target, head, _b| match target {
        "/away" => answer("302 Found", &[("Location", &format!("{to}/x"))], b""),
        "/home" => answer("302 Found", &[("Location", "/here")], b""),
        "/see" => answer("303 See Other", &[("Location", "/here")], b""),
        _ => {
            s.lock().unwrap().push(head.to_ascii_lowercase());
            answer("200 OK", &[], b"here")
        }
    }));
    let send = |path: &str, method: &str| {
        Request::new(method, format!("{base}{path}"))
            .header("Authorization", "Bearer SECRET")
            .header("Cookie", "s=1")
            .header("Proxy-Authorization", "Basic x")
            .header("Content-Type", "application/json")
            .header("X-Kept", "yes")
            .body(b"{}".to_vec())
            .send()
            .unwrap()
    };
    assert_eq!(send("/away", "PUT").text(), "other");
    let h = seen.lock().unwrap().pop().unwrap();
    assert!(!h.contains("authorization"), "{h}");
    assert!(!h.contains("cookie"), "{h}");
    assert!(h.contains("x-kept: yes"), "{h}");
    assert_eq!(send("/home", "PUT").text(), "here");
    let h = seen.lock().unwrap().pop().unwrap();
    assert!(h.contains("authorization: bearer secret"), "{h}");
    assert!(h.contains("cookie: s=1"), "{h}");
    assert_eq!(send("/see", "POST").text(), "here");
    let h = seen.lock().unwrap().pop().unwrap();
    assert!(h.starts_with("get "), "{h}");
    assert!(!h.contains("content-type"), "{h}");
    assert!(!h.contains("content-length: 2"), "{h}");
    assert!(h.contains("authorization"), "{h}");
}

#[test]
fn origins() {
    assert_eq!(
        crate::origin("http://a.org/x"),
        ("http".into(), "a.org".into(), 80)
    );
    assert_eq!(
        crate::origin("HTTPS://A.org:443/"),
        crate::origin("https://a.org/y")
    );
    assert_ne!(
        crate::origin("http://a.org:81"),
        crate::origin("http://a.org")
    );
    assert_eq!(
        crate::origin("http://u:p@[::1]:8080/x"),
        ("http".into(), "[::1]".into(), 8080)
    );
}

/// Methods outside the standard set (WebDAV's) are sent as written.
#[test]
fn non_standard_methods_are_sent() {
    let base = serve_bodies(echo_route());
    let r = Request::new("PROPFIND", format!("{base}/echo"))
        .send()
        .unwrap();
    assert_eq!(r.text(), "PROPFIND ");
    let r = Request::new("MKCOL", format!("{base}/echo"))
        .send()
        .unwrap();
    assert_eq!(r.text(), "MKCOL ");
}
