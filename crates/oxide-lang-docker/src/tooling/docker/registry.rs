//! Container registries (D-899): which ones you're logged in to (Docker's
//! own `config.json`), their credentials (as Docker keeps them: in the
//! file, or its credential helper), and their repositories and tags over
//! the registry API (Docker Registry HTTP API V2, through `oxide-net`):
//! Docker Hub's through its own API (it lists no catalog), the others'
//! through `/v2/_catalog`.

use std::path::PathBuf;
use std::time::Duration;

use base64::Engine;
use serde_json::Value;

/// Docker Hub, as Docker names it in `config.json`.
pub const HUB: &str = "https://index.docker.io/v1/";

/// A registry's user and password or token.
#[derive(Clone, Debug, PartialEq)]
pub struct Creds {
    pub user: String,
    pub secret: String,
}

fn config_path() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("DOCKER_CONFIG") {
        return Some(PathBuf::from(d).join("config.json"));
    }
    Some(PathBuf::from(std::env::var_os("HOME")?).join(".docker/config.json"))
}

fn config() -> Value {
    config_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(Value::Null)
}

/// `docker.io`, `index.docker.io` and Hub's URL are all Docker Hub; a
/// URL's scheme and path go.
pub fn normalize(server: &str) -> String {
    let s = server.trim();
    let bare = s
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_end_matches('/');
    let host = bare.split('/').next().unwrap_or(bare);
    match host {
        "docker.io" | "index.docker.io" | "registry-1.docker.io" | "registry.hub.docker.com" => {
            "docker.io".into()
        }
        h => h.to_string(),
    }
}

/// The name a registry has in `config.json` (Docker Hub's URL for it).
fn config_key(server: &str) -> String {
    let n = normalize(server);
    if n == "docker.io" { HUB.to_string() } else { n }
}

/// The registries Docker has credentials for (logged in), normalized.
pub fn logged_in() -> Vec<String> {
    let c = config();
    let mut out: Vec<String> = c["auths"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(k, _)| normalize(k))
        .collect();
    out.extend(
        c["credHelpers"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(k, _)| normalize(k)),
    );
    out.sort();
    out.dedup();
    out
}

/// What `config.json` says of a registry's credentials: written in it
/// (`auth`, base64 `user:password`), or the helper that keeps them.
#[derive(Clone, Debug, PartialEq)]
pub enum Stored {
    Inline(Creds),
    Helper(String),
    None,
}

pub fn stored(config: &Value, server: &str) -> Stored {
    let key = config_key(server);
    let entry = config["auths"]
        .as_object()
        .and_then(|a| a.iter().find(|(k, _)| config_key(k) == key).map(|(_, v)| v));
    if let Some(auth) = entry.and_then(|e| e["auth"].as_str())
        && let Ok(raw) = base64::engine::general_purpose::STANDARD.decode(auth)
        && let Some((user, secret)) = String::from_utf8_lossy(&raw).split_once(':')
    {
        return Stored::Inline(Creds {
            user: user.to_string(),
            secret: secret.to_string(),
        });
    }
    let helper = config["credHelpers"]
        .as_object()
        .and_then(|h| h.iter().find(|(k, _)| config_key(k) == key))
        .and_then(|(_, v)| v.as_str())
        .or_else(|| entry.and(config["credsStore"].as_str()));
    match helper {
        Some(h) => Stored::Helper(h.to_string()),
        None => Stored::None,
    }
}

/// A registry's credentials as Docker keeps them (asking its credential
/// helper, `docker-credential-<name> get`, when that's where they are).
pub fn credentials(server: &str) -> Option<Creds> {
    match stored(&config(), server) {
        Stored::Inline(c) => Some(c),
        Stored::Helper(h) => {
            use std::io::Write;
            let mut child = std::process::Command::new(format!("docker-credential-{h}"))
                .arg("get")
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null())
                .spawn()
                .ok()?;
            child
                .stdin
                .take()?
                .write_all(config_key(server).as_bytes())
                .ok()?;
            let out = child.wait_with_output().ok()?;
            let v: Value = serde_json::from_slice(&out.stdout).ok()?;
            Some(Creds {
                user: v["Username"].as_str()?.to_string(),
                secret: v["Secret"].as_str()?.to_string(),
            })
        }
        Stored::None => None,
    }
}

/// The registry API's base: Docker Hub's registry host, plain HTTP for a
/// registry on this machine (as Docker allows), else HTTPS.
pub fn api_base(server: &str) -> String {
    let n = normalize(server);
    if n == "docker.io" {
        return "https://registry-1.docker.io".into();
    }
    let local = n.starts_with("localhost") || n.starts_with("127.0.0.1") || n.starts_with("[::1]");
    format!("{}://{n}", if local { "http" } else { "https" })
}

fn basic(c: &Creds) -> String {
    let raw = format!("{}:{}", c.user, c.secret);
    format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(raw)
    )
}

/// A `WWW-Authenticate` header's scheme and parameters.
pub fn challenge(header: &str) -> (String, Vec<(String, String)>) {
    let (scheme, rest) = header.trim().split_once(' ').unwrap_or((header.trim(), ""));
    let mut params = Vec::new();
    let mut s = rest;
    while let Some(eq) = s.find('=') {
        let key = s[..eq].trim().trim_start_matches(',').trim().to_string();
        let after = &s[eq + 1..];
        let (value, next) = if let Some(q) = after.strip_prefix('"') {
            let end = q.find('"').unwrap_or(q.len());
            (q[..end].to_string(), q.get(end + 1..).unwrap_or(""))
        } else {
            let end = after.find(',').unwrap_or(after.len());
            (after[..end].trim().to_string(), &after[end..])
        };
        params.push((key, value));
        s = next;
    }
    (scheme.to_ascii_lowercase(), params)
}

fn request(url: &str, auth: Option<&str>) -> Result<oxide_net::Response, String> {
    let mut r = oxide_net::Request::get(url)
        .header("Accept", "application/json")
        .timeout(Some(Duration::from_secs(20)));
    if let Some(a) = auth {
        r = r.header("Authorization", a);
    }
    r.send().map_err(|e| e.to_string())
}

/// GET `url`, answering the registry's challenge: Basic with the
/// credentials, or a Bearer token from its token service (with them, if
/// any).
pub fn get_json(url: &str, creds: Option<&Creds>) -> Result<Value, String> {
    let first = request(url, None)?;
    let res = if first.status == 401 {
        let header = first.header("www-authenticate").unwrap_or("").to_string();
        let (scheme, params) = challenge(&header);
        let auth = if scheme == "bearer" {
            let param = |k: &str| {
                params
                    .iter()
                    .find(|(key, _)| key == k)
                    .map(|(_, v)| v.clone())
            };
            let realm =
                param("realm").ok_or("the registry asked for a token but named no service")?;
            let mut q = Vec::new();
            for k in ["service", "scope"] {
                if let Some(v) = param(k) {
                    q.push(format!("{k}={}", encode(&v)));
                }
            }
            let token_url = if q.is_empty() {
                realm
            } else {
                format!("{realm}?{}", q.join("&"))
            };
            let t = request(&token_url, creds.map(basic).as_deref())?;
            if !t.ok() {
                return Err(if t.status == 401 {
                    "not allowed: log in first".into()
                } else {
                    format!("the token service said {} {}", t.status, t.reason)
                });
            }
            let v: Value = serde_json::from_slice(&t.body).map_err(|e| e.to_string())?;
            let token = v["token"]
                .as_str()
                .or_else(|| v["access_token"].as_str())
                .ok_or("the token service gave no token")?;
            format!("Bearer {token}")
        } else {
            creds.map(basic).ok_or("not allowed: log in first")?
        };
        request(url, Some(&auth))?
    } else {
        first
    };
    if !res.ok() {
        return Err(match res.status {
            401 | 403 => "not allowed: log in first".into(),
            404 => "this registry doesn't list its repositories".into(),
            s => format!("{s} {}", res.reason),
        });
    }
    serde_json::from_slice(&res.body).map_err(|e| e.to_string())
}

/// `%`-encode a query value.
fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// A registry's repositories (Docker Hub: your own, for which it needs
/// your login).
pub fn repositories(server: &str, creds: Option<&Creds>) -> Result<Vec<String>, String> {
    if normalize(server) == "docker.io" {
        let user = creds
            .map(|c| c.user.clone())
            .ok_or("log in to list your repositories")?;
        let v = get_json(
            &format!(
                "https://hub.docker.com/v2/repositories/{}/?page_size=100",
                encode(&user)
            ),
            None,
        )?;
        let mut names: Vec<String> = v["results"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| Some(format!("{user}/{}", r["name"].as_str()?)))
            .collect();
        names.sort();
        return Ok(names);
    }
    let v = get_json(&format!("{}/v2/_catalog?n=500", api_base(server)), creds)?;
    let mut names: Vec<String> = v["repositories"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| r.as_str().map(str::to_string))
        .collect();
    names.sort();
    Ok(names)
}

/// A repository's tags.
pub fn tags(server: &str, repo: &str, creds: Option<&Creds>) -> Result<Vec<String>, String> {
    let v = get_json(&format!("{}/v2/{repo}/tags/list", api_base(server)), creds)?;
    let mut tags: Vec<String> = v["tags"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| t.as_str().map(str::to_string))
        .collect();
    tags.sort();
    Ok(tags)
}

/// What `docker pull` takes for a repository's tag on a registry (Docker
/// Hub's without its host).
pub fn reference(server: &str, repo: &str, tag: &str) -> String {
    let n = normalize(server);
    if n == "docker.io" {
        format!("{repo}:{tag}")
    } else {
        format!("{n}/{repo}:{tag}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};

    #[test]
    fn names_and_stored_credentials() {
        assert_eq!(normalize("https://index.docker.io/v1/"), "docker.io");
        assert_eq!(normalize("ghcr.io"), "ghcr.io");
        assert_eq!(normalize("http://localhost:5000/"), "localhost:5000");
        assert_eq!(api_base("localhost:5000"), "http://localhost:5000");
        assert_eq!(api_base("docker.io"), "https://registry-1.docker.io");
        assert_eq!(reference("docker.io", "me/app", "1"), "me/app:1");
        assert_eq!(reference("ghcr.io", "me/app", "1"), "ghcr.io/me/app:1");
        let auth = base64::engine::general_purpose::STANDARD.encode("me:pw:with:colons");
        let c: Value = serde_json::json!({
            "auths": {"ghcr.io": {"auth": auth}, "https://index.docker.io/v1/": {}},
            "credsStore": "osxkeychain",
            "credHelpers": {"gcr.io": "gcloud"}
        });
        assert_eq!(
            stored(&c, "ghcr.io"),
            Stored::Inline(Creds {
                user: "me".into(),
                secret: "pw:with:colons".into()
            })
        );
        assert_eq!(
            stored(&c, "docker.io"),
            Stored::Helper("osxkeychain".into())
        );
        assert_eq!(stored(&c, "gcr.io"), Stored::Helper("gcloud".into()));
        assert_eq!(stored(&c, "quay.io"), Stored::None);
        let (scheme, p) = challenge(
            r#"Bearer realm="https://auth.example/token",service="registry.example",scope="registry:catalog:*""#,
        );
        assert_eq!(scheme, "bearer");
        assert_eq!(p[0], ("realm".into(), "https://auth.example/token".into()));
        assert_eq!(p[2].1, "registry:catalog:*");
    }

    /// A registry on a local port that asks for a token, and a token
    /// service that wants Basic credentials.
    #[test]
    fn the_token_handshake() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let base = format!("http://127.0.0.1:{port}");
        let realm = format!("{base}/token");
        let want = basic(&Creds {
            user: "me".into(),
            secret: "pw".into(),
        });
        std::thread::spawn(move || {
            for stream in listener.incoming().take(5) {
                let mut s = stream.unwrap();
                let mut reader = BufReader::new(s.try_clone().unwrap());
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                let mut auth = String::new();
                loop {
                    let mut l = String::new();
                    reader.read_line(&mut l).unwrap();
                    if l.trim().is_empty() {
                        break;
                    }
                    if let Some(v) = l
                        .strip_prefix("authorization: ")
                        .or_else(|| l.strip_prefix("Authorization: "))
                    {
                        auth = v.trim().to_string();
                    }
                }
                let path = first.split(' ').nth(1).unwrap_or("").to_string();
                let (status, extra, body) = if path.starts_with("/token") {
                    if auth == want {
                        ("200 OK", String::new(), r#"{"token":"T1"}"#.to_string())
                    } else {
                        ("401 Unauthorized", String::new(), "{}".into())
                    }
                } else if auth == "Bearer T1" {
                    (
                        "200 OK",
                        String::new(),
                        r#"{"repositories":["b/app","a/web"]}"#.into(),
                    )
                } else {
                    (
                        "401 Unauthorized",
                        format!(
                            "WWW-Authenticate: Bearer realm=\"{realm}\",service=\"reg\",scope=\"registry:catalog:*\"\r\n"
                        ),
                        "{}".into(),
                    )
                };
                write!(
                    s,
                    "HTTP/1.1 {status}\r\n{extra}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        let creds = Creds {
            user: "me".into(),
            secret: "pw".into(),
        };
        let v = get_json(&format!("{base}/v2/_catalog"), Some(&creds)).unwrap();
        assert_eq!(v["repositories"][0], "b/app");
        // Without credentials the token service refuses.
        let e = get_json(&format!("{base}/v2/_catalog"), None).unwrap_err();
        assert!(e.contains("log in"), "{e}");
    }
}
