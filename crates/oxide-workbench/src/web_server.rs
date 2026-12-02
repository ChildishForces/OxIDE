//! The built-in web server (D-907), IntelliJ's (`localhost:63342`): Open
//! in Browser shows a project's file through it, so the page's relative
//! links (its styles, scripts, images) load as they would from a site.
//! It listens on 127.0.0.1 only, on a port of its own, started the first
//! time it's needed; every address carries a random token as its first
//! segment (`/<token>/path/in/project`), and only files inside the project
//! are served, nothing else.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

/// A running server: its port and token, and the folder it serves.
struct Server {
    port: u16,
    token: String,
    root: PathBuf,
}

static SERVERS: OnceLock<std::sync::Mutex<Vec<Server>>> = OnceLock::new();

/// The address `file` (inside `root`) has on the built-in server, the
/// server started for `root` if it isn't yet; `Err` with why not.
pub fn url_for(root: &Path, file: &Path) -> Result<String, String> {
    let rel = file
        .strip_prefix(root)
        .map_err(|_| "the file isn't in the project".to_string())?;
    let servers = SERVERS.get_or_init(Default::default);
    let mut servers = servers.lock().map_err(|_| "server lock".to_string())?;
    let (port, token) = match servers.iter().find(|s| s.root == root) {
        Some(s) => (s.port, s.token.clone()),
        None => {
            let s = start(root.to_path_buf())?;
            let pt = (s.port, s.token.clone());
            servers.push(s);
            pt
        }
    };
    let path: Vec<String> = rel
        .components()
        .filter_map(|c| match c {
            Component::Normal(n) => Some(encode(&n.to_string_lossy())),
            _ => None,
        })
        .collect();
    Ok(format!(
        "http://127.0.0.1:{port}/{token}/{}",
        path.join("/")
    ))
}

fn start(root: PathBuf) -> Result<Server, String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| format!("no randomness: {e}"))?;
    let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|e| format!("can't listen: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let (r, t) = (root.clone(), token.clone());
    std::thread::Builder::new()
        .name("web-server".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let (r, t) = (r.clone(), t.clone());
                let _ = std::thread::Builder::new()
                    .name("web-request".into())
                    .spawn(move || serve(stream, &r, &t));
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(Server { port, token, root })
}

/// Answer one connection's requests (keep-alive until it closes).
fn serve(stream: TcpStream, root: &Path, token: &str) {
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(30)));
    let Ok(write) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(stream);
    let mut out = write;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).map_or(true, |n| n == 0) {
            return;
        }
        // Headers: only whether to close after (bounded).
        let mut total = 0;
        let mut close = line.ends_with("HTTP/1.0\r\n") || line.ends_with("HTTP/1.0\n");
        loop {
            let mut h = String::new();
            match reader.read_line(&mut h) {
                Ok(0) | Err(_) => return,
                Ok(n) => total += n,
            }
            if h == "\r\n" || h == "\n" || total > 64 * 1024 {
                break;
            }
            let lower = h.to_ascii_lowercase();
            if lower.starts_with("connection:") {
                close = lower.contains("close");
            }
        }
        let mut parts = line.split_whitespace();
        let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
        let (status, kind, body) = answer(method, target, root, token);
        let head = format!(
            "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n{}\r\n",
            body.len(),
            if close { "Connection: close\r\n" } else { "" }
        );
        if out.write_all(head.as_bytes()).is_err()
            || (method != "HEAD" && out.write_all(&body).is_err())
        {
            return;
        }
        if close {
            return;
        }
    }
}

/// What a request gets: its status line, content type and body.
fn answer(method: &str, target: &str, root: &Path, token: &str) -> (&'static str, String, Vec<u8>) {
    let refuse = |s: &'static str| {
        (
            s,
            "text/plain; charset=utf-8".to_string(),
            s.as_bytes().to_vec(),
        )
    };
    if method != "GET" && method != "HEAD" {
        return refuse("405 Method Not Allowed");
    }
    let path = target.split(['?', '#']).next().unwrap_or("");
    let Some(rest) = path
        .strip_prefix('/')
        .and_then(|p| p.strip_prefix(token))
        .and_then(|p| p.strip_prefix('/'))
    else {
        return refuse("404 Not Found");
    };
    let Some(file) = resolve(root, rest) else {
        return refuse("404 Not Found");
    };
    match std::fs::read(&file) {
        Ok(body) => ("200 OK", content_type(&file).to_string(), body),
        Err(_) => refuse("404 Not Found"),
    }
}

/// The project's file a request path names: decoded, only plain names
/// (no `..`, no root), a file inside `root` after links are followed; a
/// folder's `index.html`.
fn resolve(root: &Path, rest: &str) -> Option<PathBuf> {
    let mut p = root.to_path_buf();
    for seg in rest.split('/').filter(|s| !s.is_empty()) {
        let seg = decode(seg)?;
        if seg == "." || seg == ".." || seg.contains(['/', '\\', '\0']) {
            return None;
        }
        p.push(seg);
    }
    if p.is_dir() {
        p.push("index.html");
    }
    let real = std::fs::canonicalize(&p).ok()?;
    let real_root = std::fs::canonicalize(root).ok()?;
    (real.starts_with(&real_root) && real.is_file()).then_some(real)
}

fn content_type(p: &Path) -> &'static str {
    match p
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "html" | "htm" | "xhtml" | "shtml" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" | "cjs" => "text/javascript; charset=utf-8",
        "json" | "map" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "avif" => "image/avif",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "wasm" => "application/wasm",
        "xml" => "application/xml",
        "txt" | "md" => "text/plain; charset=utf-8",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let h = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(h, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn get(url: &str) -> (String, String) {
        let rest = url.strip_prefix("http://").unwrap();
        let (host, path) = rest.split_once('/').unwrap();
        let mut s = TcpStream::connect(host).unwrap();
        write!(
            s,
            "GET /{path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let mut text = String::new();
        s.read_to_string(&mut text).unwrap();
        let (head, body) = text.split_once("\r\n\r\n").unwrap();
        (head.lines().next().unwrap().to_string(), body.to_string())
    }

    /// A project's page and what it links to are served under the token;
    /// nothing without it, nothing outside the project.
    #[test]
    fn serves_the_project_under_its_token_only() {
        let dir = std::env::temp_dir().join(format!("oxide-web-{:?}", std::thread::current().id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("site/css")).unwrap();
        std::fs::write(dir.join("site/index.html"), "<link href=\"css/a b.css\">").unwrap();
        std::fs::write(dir.join("site/css/a b.css"), "body{}").unwrap();
        std::fs::write(dir.with_extension("secret"), "no").unwrap();
        let url = url_for(&dir, &dir.join("site/index.html")).unwrap();
        assert!(url.starts_with("http://127.0.0.1:") && url.ends_with("/site/index.html"));
        assert_eq!(
            get(&url),
            (
                "HTTP/1.1 200 OK".into(),
                "<link href=\"css/a b.css\">".into()
            )
        );
        let css = url.replace("index.html", "css/a%20b.css");
        assert_eq!(get(&css).1, "body{}");
        // The folder's index.
        assert_eq!(get(&url.replace("index.html", "")).0, "HTTP/1.1 200 OK");
        // No token, a wrong one, or out of the project: nothing.
        let (base, _) = url.split_once("/site/").unwrap();
        let token = base.rsplit('/').next().unwrap();
        assert_eq!(get(&url.replace(token, "nope")).0, "HTTP/1.1 404 Not Found");
        let name = dir
            .with_extension("secret")
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert_eq!(
            get(&format!("{base}/../{name}")).0,
            "HTTP/1.1 404 Not Found"
        );
        assert_eq!(
            get(&format!("{base}/%2E%2E/{name}")).0,
            "HTTP/1.1 404 Not Found"
        );
        // The same server for the project next time.
        assert_eq!(url_for(&dir, &dir.join("site/index.html")).unwrap(), url);
        std::fs::remove_dir_all(&dir).unwrap();
        std::fs::remove_file(dir.with_extension("secret")).unwrap();
    }
}
