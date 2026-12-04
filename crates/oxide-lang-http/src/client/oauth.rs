//! OAuth 2.0 (oauth-2-0-authorization, S26): an environment's
//! `Security.Auth` configurations, used as `{{$auth.token("id")}}` and
//! `{{$auth.idToken("id")}}`. A token is acquired when a request first
//! needs it, by the configuration's grant (Authorization Code, with PKCE
//! or not; Implicit; Client Credentials; Password; Device Authorization),
//! kept until OxIDE quits or it expires, then refreshed with its refresh
//! token when there's one, else acquired again.
//!
//! The browser's grants open the system's browser and wait for its
//! redirect on a local port (the `Redirect URL`, which must be
//! `http://localhost:…` or `http://127.0.0.1:…`; none: a free port's
//! `/callback`), as IntelliJ's HTTP Client does with its own browser.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Map, Value};
use sha2::Digest;

/// The variable functions.
pub const TOKEN: &str = "$auth.token";
pub const ID_TOKEN: &str = "$auth.idToken";

/// How long a browser's sign-in, or a device's, may take.
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(5 * 60);
/// A token request's.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grant {
    AuthorizationCode,
    Implicit,
    ClientCredentials,
    Password,
    Device,
}

/// How the client says who it is to the token endpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientAuth {
    /// `Authorization: Basic` (IntelliJ's default).
    Basic,
    /// `client_id` and `client_secret` in the form.
    InBody,
    /// `client_id` only.
    None,
}

/// Where a custom parameter or header goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    Everywhere,
    AuthRequest,
    TokenRequest,
}

/// A configuration: `Security.Auth.<id>` in an environment.
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub id: String,
    pub grant: Grant,
    pub auth_url: String,
    pub token_url: String,
    pub device_url: String,
    pub redirect: String,
    pub client_id: String,
    pub client_secret: String,
    pub client_auth: ClientAuth,
    pub scope: String,
    pub username: String,
    pub password: String,
    /// PKCE: the challenge method (`S256` or `plain`) and a verifier the
    /// configuration gives (else a random one).
    pub pkce: Option<(String, Option<String>)>,
    pub params: Vec<(String, String, Use)>,
    pub headers: Vec<(String, String, Use)>,
    /// `$auth.token` gives the ID token instead (`Use ID Token`).
    pub use_id_token: bool,
    /// The configuration as written (a token is kept for it, not for a
    /// changed one).
    fingerprint: String,
}

fn text(o: &Map<String, Value>, key: &str) -> String {
    match o.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(v) => v.to_string(),
    }
}

fn uses(v: &Value) -> Use {
    match v.as_str().unwrap_or("").to_ascii_lowercase().as_str() {
        "in auth request" => Use::AuthRequest,
        "in token request" => Use::TokenRequest,
        _ => Use::Everywhere,
    }
}

/// `{"name": "value"}`, `{"name": ["a", "b"]}` or
/// `{"name": {"Value": "…", "Use": "In Token Request"}}`.
fn custom(
    o: &Map<String, Value>,
    key: &str,
    resolve: &dyn Fn(&str) -> String,
) -> Vec<(String, String, Use)> {
    let Some(Value::Object(m)) = o.get(key) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (k, v) in m {
        let (values, u) = match v {
            Value::Object(p) => (
                p.get("Value").cloned().unwrap_or(Value::Null),
                p.get("Use").map_or(Use::Everywhere, uses),
            ),
            other => (other.clone(), Use::Everywhere),
        };
        let list = match values {
            Value::Array(a) => a,
            other => vec![other],
        };
        for v in list {
            let s = match v {
                Value::String(s) => s,
                Value::Null => continue,
                other => other.to_string(),
            };
            out.push((k.clone(), resolve(&s), u));
        }
    }
    out
}

impl Config {
    /// Read one, its values' `{{variables}}` filled in by `resolve`.
    pub fn parse(
        id: &str,
        o: &Map<String, Value>,
        resolve: &dyn Fn(&str) -> String,
    ) -> Result<Self, String> {
        let ty = text(o, "Type");
        if !ty.is_empty() && !ty.eq_ignore_ascii_case("OAuth2") {
            return Err(format!("'{id}' is of type {ty}: only OAuth2 is supported"));
        }
        let g = text(o, "Grant Type").to_ascii_lowercase();
        let grant = match g.as_str() {
            "authorization code" | "authorization_code" | "" => Grant::AuthorizationCode,
            "implicit" => Grant::Implicit,
            "client credentials" | "client_credentials" => Grant::ClientCredentials,
            "password" => Grant::Password,
            "device authorization" | "device code" | "device_code" => Grant::Device,
            other => return Err(format!("'{id}': unknown Grant Type '{other}'")),
        };
        let client_auth = match text(o, "Client Credentials").to_ascii_lowercase().as_str() {
            "in body" => ClientAuth::InBody,
            "none" => ClientAuth::None,
            _ => ClientAuth::Basic,
        };
        let pkce = match o.get("PKCE") {
            Some(Value::Bool(true)) => Some(("S256".to_string(), None)),
            Some(Value::Object(p)) => {
                let m = text(p, "Code Challenge Method");
                let method = if m.eq_ignore_ascii_case("plain") {
                    "plain"
                } else {
                    "S256"
                };
                let v = resolve(&text(p, "Code Verifier"));
                Some((method.to_string(), (!v.is_empty()).then_some(v)))
            }
            _ => None,
        };
        let get = |k: &str| resolve(&text(o, k)).trim().to_string();
        let c = Config {
            id: id.to_string(),
            grant,
            auth_url: get("Auth URL"),
            token_url: get("Token URL"),
            device_url: get("Device Auth URL"),
            redirect: get("Redirect URL"),
            client_id: get("Client ID"),
            client_secret: get("Client Secret"),
            client_auth,
            scope: get("Scope"),
            username: get("Username"),
            password: resolve(&text(o, "Password")),
            pkce,
            params: custom(o, "Custom Request Parameters", resolve),
            headers: custom(o, "Custom Request Headers", resolve),
            use_id_token: o
                .get("Use ID Token")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            fingerprint: String::new(),
        };
        let needs = |field: &str, v: &str| {
            if v.is_empty() {
                Err(format!("'{id}' needs a {field}"))
            } else {
                Ok(())
            }
        };
        match grant {
            Grant::AuthorizationCode => {
                needs("Auth URL", &c.auth_url)?;
                needs("Token URL", &c.token_url)?;
            }
            Grant::Implicit => needs("Auth URL", &c.auth_url)?,
            Grant::ClientCredentials | Grant::Password => needs("Token URL", &c.token_url)?,
            Grant::Device => {
                needs("Device Auth URL", &c.device_url)?;
                needs("Token URL", &c.token_url)?;
            }
        }
        if grant != Grant::ClientCredentials {
            needs("Client ID", &c.client_id)?;
        }
        Ok(Config {
            fingerprint: format!("{c:?}"),
            ..c
        })
    }

    fn params_for(&self, token_request: bool) -> impl Iterator<Item = (&str, &str)> {
        self.params
            .iter()
            .filter(move |(_, _, u)| {
                *u == Use::Everywhere || (*u == Use::TokenRequest) == token_request
            })
            .map(|(k, v, _)| (k.as_str(), v.as_str()))
    }
}

/// The `Security.Auth` configurations' ids in an environment's
/// variables (its `Security` value, as `env.rs` keeps an object: JSON).
pub fn ids(env_vars: &[(String, String)]) -> Vec<String> {
    auth_object(env_vars)
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default()
}

fn auth_object(env_vars: &[(String, String)]) -> Option<Map<String, Value>> {
    let (_, s) = env_vars.iter().find(|(k, _)| k == "Security")?;
    match serde_json::from_str::<Value>(s).ok()?.get("Auth")? {
        Value::Object(m) => Some(m.clone()),
        _ => None,
    }
}

/// The configuration `id` in an environment's variables.
pub fn config(
    env_vars: &[(String, String)],
    id: &str,
    resolve: &dyn Fn(&str) -> String,
) -> Result<Config, String> {
    let auth = auth_object(env_vars).ok_or_else(|| {
        format!("No OAuth 2.0 configuration '{id}': the environment has no Security.Auth")
    })?;
    match auth.get(id) {
        Some(Value::Object(o)) => Config::parse(id, o, resolve),
        _ => Err(format!(
            "No OAuth 2.0 configuration '{id}' in the environment's Security.Auth"
        )),
    }
}

/// `$auth.token("id")` (or `'id'`, spaces anywhere): which function and
/// the id. Other names: `None`.
pub fn reference(name: &str) -> Option<(bool, String)> {
    let n: String = name.chars().filter(|c| !c.is_whitespace()).collect();
    let (id_token, rest) = if let Some(r) = n.strip_prefix(TOKEN) {
        (false, r)
    } else {
        (true, n.strip_prefix(ID_TOKEN)?)
    };
    let inner = rest.strip_prefix('(')?.strip_suffix(')')?;
    let id = inner
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .or_else(|| inner.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))?;
    Some((id_token, id.to_string()))
}

/// The variable's name for a reference, as `reference` reads it.
pub fn name(id_token: bool, id: &str) -> String {
    format!("{}(\"{id}\")", if id_token { ID_TOKEN } else { TOKEN })
}

/// A token acquired.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Token {
    pub access: String,
    pub id: Option<String>,
    pub refresh: Option<String>,
    pub expires: Option<Instant>,
}

impl Token {
    fn from_json(v: &Value) -> Result<Self, String> {
        if let Some(e) = v.get("error").and_then(Value::as_str) {
            let d = v
                .get("error_description")
                .and_then(Value::as_str)
                .unwrap_or("");
            return Err(if d.is_empty() {
                e.to_string()
            } else {
                format!("{e}: {d}")
            });
        }
        let access = v
            .get("access_token")
            .and_then(Value::as_str)
            .ok_or("the answer has no access_token")?
            .to_string();
        let secs = match v.get("expires_in") {
            Some(Value::Number(n)) => n.as_u64(),
            Some(Value::String(s)) => s.parse().ok(),
            _ => None,
        };
        Ok(Token {
            access,
            id: v
                .get("id_token")
                .and_then(Value::as_str)
                .map(str::to_string),
            refresh: v
                .get("refresh_token")
                .and_then(Value::as_str)
                .map(str::to_string),
            expires: secs.map(|s| Instant::now() + Duration::from_secs(s)),
        })
    }

    /// Whether it's still good (a few seconds' margin).
    fn fresh(&self) -> bool {
        self.expires
            .is_none_or(|e| e > Instant::now() + Duration::from_secs(10))
    }
}

/// Tokens kept until OxIDE quits: by project, environment and
/// configuration (as written).
static TOKENS: Mutex<Option<HashMap<String, Token>>> = Mutex::new(None);

/// What tokens are kept for: a project and an environment.
pub fn scope(root: &std::path::Path, env: Option<&str>) -> String {
    format!("{}\u{0}{}", root.display(), env.unwrap_or(""))
}

fn key(scope: &str, c: &Config) -> String {
    format!("{scope}\u{0}{}\u{0}{}", c.id, c.fingerprint)
}

/// Forget every token (Forget OAuth 2.0 Tokens).
pub fn forget_all() -> usize {
    let mut t = TOKENS.lock().unwrap_or_else(|e| e.into_inner());
    t.take().map_or(0, |m| m.len())
}

/// A token kept for this configuration, if fresh (no request is made:
/// the UI thread's Copy as cURL).
pub fn kept(scope: &str, c: &Config, id_token: bool) -> Option<String> {
    let t = TOKENS.lock().unwrap_or_else(|e| e.into_inner());
    let tok = t.as_ref()?.get(&key(scope, c))?;
    tok.fresh().then(|| pick(c, tok, id_token).ok()).flatten()
}

fn pick(c: &Config, t: &Token, id_token: bool) -> Result<String, String> {
    if id_token || c.use_id_token {
        t.id.clone()
            .ok_or_else(|| format!("'{}' got no ID token (is `openid` in its Scope?)", c.id))
    } else {
        Ok(t.access.clone())
    }
}

/// What acquiring may do: stop, say something in the run, open a page.
pub struct Ctx<'a> {
    pub cancel: &'a AtomicBool,
    pub say: &'a dyn Fn(&str),
    pub open: &'a dyn Fn(&str) -> bool,
}

/// The token for `$auth.token` (or `idToken`): the one kept, refreshed,
/// or acquired now.
pub fn token(scope: &str, c: &Config, id_token: bool, cx: &Ctx) -> Result<String, String> {
    let k = key(scope, c);
    let kept = TOKENS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|m| m.get(&k).cloned());
    let tok = match kept {
        Some(t) if t.fresh() => t,
        Some(Token {
            refresh: Some(r), ..
        }) => match refresh(c, &r) {
            Ok(t) => {
                (cx.say)(&format!("OAuth 2.0 '{}': token refreshed\n", c.id));
                t
            }
            Err(_) => acquire(c, cx)?,
        },
        _ => acquire(c, cx)?,
    };
    let out = pick(c, &tok, id_token);
    TOKENS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert(k, tok);
    out
}

fn refresh(c: &Config, refresh: &str) -> Result<Token, String> {
    let mut form = vec![("grant_type", "refresh_token"), ("refresh_token", refresh)];
    if !c.scope.is_empty() {
        form.push(("scope", &c.scope));
    }
    token_request(c, form)
}

/// Acquire a token by the configuration's grant.
pub fn acquire(c: &Config, cx: &Ctx) -> Result<Token, String> {
    (cx.say)(&format!("OAuth 2.0 '{}': acquiring a token\n", c.id));
    let t = match c.grant {
        Grant::ClientCredentials => {
            let mut form = vec![("grant_type", "client_credentials")];
            if !c.scope.is_empty() {
                form.push(("scope", &c.scope));
            }
            token_request(c, form)
        }
        Grant::Password => {
            let mut form = vec![
                ("grant_type", "password"),
                ("username", c.username.as_str()),
                ("password", c.password.as_str()),
            ];
            if !c.scope.is_empty() {
                form.push(("scope", &c.scope));
            }
            token_request(c, form)
        }
        Grant::AuthorizationCode | Grant::Implicit => browser(c, cx),
        Grant::Device => device(c, cx),
    }
    .map_err(|e| format!("OAuth 2.0 '{}': {e}", c.id))?;
    if cx.cancel.load(Ordering::Acquire) {
        return Err("stopped".into());
    }
    Ok(t)
}

/// `application/x-www-form-urlencoded`.
pub fn form_encode(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(k, v)| format!("{}={}", pct(k), pct(v)))
        .collect::<Vec<_>>()
        .join("&")
}

fn pct(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// A query string's (or form's) pairs, decoded.
pub fn parse_query(q: &str) -> Vec<(String, String)> {
    q.split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (unpct(k), unpct(v))
        })
        .collect()
}

fn unpct(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                let hex = |c: u8| (c as char).to_digit(16);
                match (hex(b[i + 1]), hex(b[i + 2])) {
                    (Some(h), Some(l)) => {
                        out.push((h * 16 + l) as u8);
                        i += 2;
                    }
                    _ => out.push(b'%'),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn post<'a>(
    c: &'a Config,
    url: &str,
    mut form: Vec<(&'a str, &'a str)>,
    token_request: bool,
) -> Result<Value, String> {
    let basic = c.client_auth == ClientAuth::Basic && !c.client_secret.is_empty();
    if !basic && !c.client_id.is_empty() {
        form.push(("client_id", &c.client_id));
    }
    if c.client_auth == ClientAuth::InBody && !c.client_secret.is_empty() {
        form.push(("client_secret", &c.client_secret));
    }
    form.extend(c.params_for(token_request));
    let mut r = oxide_net::Request::new("POST", url.to_string())
        .timeout(Some(REQUEST_TIMEOUT))
        .header("Content-Type", "application/x-www-form-urlencoded")
        .header("Accept", "application/json")
        .body(form_encode(&form).into_bytes());
    if basic {
        let cred = format!("{}:{}", pct(&c.client_id), pct(&c.client_secret));
        r = r.header(
            "Authorization",
            format!("Basic {}", super::curl::base64(cred.as_bytes())),
        );
    }
    for (k, v, u) in &c.headers {
        if *u != Use::AuthRequest {
            r = r.header(k.clone(), v.clone());
        }
    }
    let res = r.send().map_err(|e| e.to_string())?;
    let body = res.text();
    match serde_json::from_str::<Value>(&body) {
        Ok(v) => Ok(v),
        // Some servers answer a form.
        Err(_) if body.contains('=') && !body.trim_start().starts_with('<') => Ok(Value::Object(
            parse_query(body.trim())
                .into_iter()
                .map(|(k, v)| (k, Value::String(v)))
                .collect(),
        )),
        Err(_) => Err(format!(
            "{} {}: {}",
            res.status,
            res.reason,
            body.chars().take(300).collect::<String>()
        )),
    }
}

fn token_request<'a>(c: &'a Config, form: Vec<(&'a str, &'a str)>) -> Result<Token, String> {
    Token::from_json(&post(c, &c.token_url, form, true)?)
}

fn random_text(n: usize) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~";
    let mut b = vec![0u8; n];
    if getrandom::fill(&mut b).is_err() {
        // No system source: the clock (still unguessable enough to keep
        // requests apart; never seen on supported systems).
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        for (i, x) in b.iter_mut().enumerate() {
            *x = (t >> ((i % 16) * 8)) as u8 ^ i as u8;
        }
    }
    b.iter().map(|x| A[*x as usize % A.len()] as char).collect()
}

/// PKCE's challenge for a verifier.
pub fn challenge(method: &str, verifier: &str) -> String {
    if method == "plain" {
        return verifier.to_string();
    }
    let digest = sha2::Sha256::digest(verifier.as_bytes());
    super::curl::base64(&digest)
        .trim_end_matches('=')
        .replace('+', "-")
        .replace('/', "_")
}

/// Where the browser is sent back to: the address to listen on and the
/// redirect URL to give.
fn listener(redirect: &str) -> Result<(TcpListener, String, String), String> {
    if redirect.is_empty() {
        let l = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
        let port = l.local_addr().map_err(|e| e.to_string())?.port();
        return Ok((
            l,
            format!("http://127.0.0.1:{port}/callback"),
            "/callback".into(),
        ));
    }
    let rest = redirect.strip_prefix("http://").ok_or_else(|| {
        format!("the Redirect URL must be http://localhost:<port>/… for OxIDE to receive the answer (it is {redirect})")
    })?;
    let (host_port, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) => (
            h,
            p.parse::<u16>()
                .map_err(|_| format!("bad port in {redirect}"))?,
        ),
        None => (host_port, 80),
    };
    let ip = match host {
        "localhost" | "127.0.0.1" => "127.0.0.1",
        "[::1]" => "[::1]",
        _ => {
            return Err(format!(
                "the Redirect URL must be on localhost for OxIDE to receive the answer (it is {redirect})"
            ));
        }
    };
    let l = TcpListener::bind(format!("{ip}:{port}"))
        .map_err(|e| format!("can't listen on {redirect}: {e}"))?;
    let path = path.split('?').next().unwrap_or("/").to_string();
    Ok((l, redirect.to_string(), path))
}

const DONE_PAGE: &str = "<!doctype html><meta charset=utf-8><title>OxIDE</title><body style=\"font:15px system-ui;margin:3em\"><h3>Signed in</h3><p>OxIDE has the answer: you can close this tab.</p>";
/// Implicit's answer is in the fragment, which the browser keeps: the page
/// sends it back as a query.
const FRAGMENT_PAGE: &str = "<!doctype html><meta charset=utf-8><title>OxIDE</title><script>if(location.hash.length>1){location.replace(location.pathname+'?'+location.hash.slice(1))}else{document.write('No answer in the address.')}</script>";

fn respond(mut s: &TcpStream, status: &str, body: &str) {
    let _ = write!(
        s,
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n{body}",
        body.len()
    );
    let _ = s.flush();
}

/// Wait for the browser's redirect with the answer: its query's pairs.
fn wait_redirect(
    l: &TcpListener,
    path: &str,
    cancel: &AtomicBool,
    fragment: bool,
) -> Result<Vec<(String, String)>, String> {
    l.set_nonblocking(true).map_err(|e| e.to_string())?;
    let start = Instant::now();
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err("stopped".into());
        }
        if start.elapsed() > SIGN_IN_TIMEOUT {
            return Err("no answer from the browser in 5 minutes".into());
        }
        let (stream, _) = match l.accept() {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(25));
                continue;
            }
            Err(e) => return Err(e.to_string()),
        };
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let mut buf = Vec::new();
        let mut chunk = [0u8; 2048];
        let mut s = &stream;
        while !buf.windows(4).any(|w| w == b"\r\n\r\n") && buf.len() < 16 * 1024 {
            match s.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
            }
        }
        let head = String::from_utf8_lossy(&buf);
        let target = head
            .lines()
            .next()
            .and_then(|l| l.split(' ').nth(1))
            .unwrap_or("");
        let (p, q) = target.split_once('?').unwrap_or((target, ""));
        if p != path {
            respond(&stream, "404 Not Found", "Not found");
            continue;
        }
        let pairs = parse_query(q);
        if pairs.is_empty() && fragment {
            respond(&stream, "200 OK", FRAGMENT_PAGE);
            continue;
        }
        respond(&stream, "200 OK", DONE_PAGE);
        return Ok(pairs);
    }
}

fn get<'a>(pairs: &'a [(String, String)], k: &str) -> Option<&'a str> {
    pairs.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
}

/// Authorization Code and Implicit: the browser.
fn browser(c: &Config, cx: &Ctx) -> Result<Token, String> {
    let implicit = c.grant == Grant::Implicit;
    let (l, redirect, path) = listener(&c.redirect)?;
    let state = random_text(24);
    let verifier = c
        .pkce
        .as_ref()
        .map(|(m, v)| (m.clone(), v.clone().unwrap_or_else(|| random_text(64))));
    let mut q: Vec<(&str, String)> = vec![
        (
            "response_type",
            if implicit { "token" } else { "code" }.into(),
        ),
        ("client_id", c.client_id.clone()),
        ("redirect_uri", redirect.clone()),
        ("state", state.clone()),
    ];
    if !c.scope.is_empty() {
        q.push(("scope", c.scope.clone()));
    }
    if let Some((m, v)) = &verifier {
        q.push(("code_challenge", challenge(m, v)));
        q.push(("code_challenge_method", m.clone()));
    }
    let custom: Vec<(&str, String)> = c
        .params_for(false)
        .map(|(k, v)| (k, v.to_string()))
        .collect();
    q.extend(custom);
    let pairs: Vec<(&str, &str)> = q.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let sep = if c.auth_url.contains('?') { '&' } else { '?' };
    let url = format!("{}{sep}{}", c.auth_url, form_encode(&pairs));
    (cx.say)(&format!(
        "Sign in in the browser; OxIDE waits for its answer on {redirect}\n"
    ));
    if !(cx.open)(&url) {
        (cx.say)(&format!("Open this page to sign in: {url}\n"));
    }
    let answer = wait_redirect(&l, &path, cx.cancel, implicit)?;
    if let Some(e) = get(&answer, "error") {
        let d = get(&answer, "error_description").unwrap_or("");
        return Err(if d.is_empty() {
            e.to_string()
        } else {
            format!("{e}: {d}")
        });
    }
    if get(&answer, "state") != Some(state.as_str()) {
        return Err("the answer's state doesn't match the request's: ignored".into());
    }
    if implicit {
        let v = Value::Object(
            answer
                .into_iter()
                .map(|(k, v)| (k, Value::String(v)))
                .collect(),
        );
        return Token::from_json(&v);
    }
    let code = get(&answer, "code").ok_or("the answer has no code")?;
    let mut form = vec![
        ("grant_type", "authorization_code"),
        ("code", code),
        ("redirect_uri", redirect.as_str()),
    ];
    if let Some((_, v)) = &verifier {
        form.push(("code_verifier", v));
    }
    token_request(c, form)
}

/// Device Authorization (RFC 8628): a code to enter on another page,
/// then the token endpoint asked until it's granted.
fn device(c: &Config, cx: &Ctx) -> Result<Token, String> {
    let mut form = Vec::new();
    if !c.scope.is_empty() {
        form.push(("scope", c.scope.as_str()));
    }
    let v = post(c, &c.device_url, form, false)?;
    if let Some(e) = v.get("error").and_then(Value::as_str) {
        return Err(e.to_string());
    }
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    let device_code = s("device_code").ok_or("the answer has no device_code")?;
    let user_code = s("user_code").unwrap_or_default();
    let page = s("verification_uri_complete")
        .or_else(|| s("verification_uri"))
        .or_else(|| s("verification_url"))
        .ok_or("the answer has no verification_uri")?;
    let mut interval = v
        .get("interval")
        .and_then(Value::as_u64)
        .unwrap_or(5)
        .max(1);
    let expires = v
        .get("expires_in")
        .and_then(Value::as_u64)
        .map_or(SIGN_IN_TIMEOUT, Duration::from_secs);
    (cx.say)(&format!("Enter the code {user_code} at {page}\n"));
    (cx.open)(&page);
    let start = Instant::now();
    loop {
        let wait = Instant::now() + Duration::from_secs(interval);
        while Instant::now() < wait {
            if cx.cancel.load(Ordering::Acquire) {
                return Err("stopped".into());
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        if start.elapsed() > expires {
            return Err("the code expired before it was entered".into());
        }
        let r = post(
            c,
            &c.token_url,
            vec![
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                ("device_code", &device_code),
            ],
            true,
        )?;
        match r.get("error").and_then(Value::as_str) {
            Some("authorization_pending") => {}
            Some("slow_down") => interval += 5,
            _ => return Token::from_json(&r),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn cfg(json: &str) -> Config {
        let v: Value = serde_json::from_str(json).unwrap();
        Config::parse("a", v.as_object().unwrap(), &|s| {
            s.replace("{{secret}}", "s3")
        })
        .unwrap()
    }

    #[test]
    fn references_and_configs() {
        assert_eq!(reference("$auth.token(\"gh\")"), Some((false, "gh".into())));
        assert_eq!(
            reference(" $auth.idToken( 'gh' ) "),
            Some((true, "gh".into()))
        );
        assert_eq!(reference("$auth.token"), None);
        assert_eq!(reference("$uuid"), None);
        let c = cfg(
            r#"{"Type":"OAuth2","Grant Type":"Client Credentials","Token URL":"http://x/t","Client ID":"id","Client Secret":"{{secret}}","Custom Request Parameters":{"audience":{"Value":"api","Use":"In Token Request"},"r":["1","2"]}}"#,
        );
        assert_eq!(c.grant, Grant::ClientCredentials);
        assert_eq!(c.client_secret, "s3");
        assert_eq!(c.client_auth, ClientAuth::Basic);
        assert_eq!(c.params.len(), 3);
        assert_eq!(c.params_for(false).count(), 2);
        let v: Value =
            serde_json::from_str(r#"{"Grant Type":"Device Authorization","Token URL":"http://x"}"#)
                .unwrap();
        assert!(
            Config::parse("d", v.as_object().unwrap(), &|s| s.to_string())
                .unwrap_err()
                .contains("Device Auth URL")
        );
        let env = vec![(
            "Security".to_string(),
            r#"{"Auth":{"gh":{"Token URL":"t","Auth URL":"a","Client ID":"c"}}}"#.to_string(),
        )];
        assert_eq!(ids(&env), ["gh"]);
        assert!(config(&env, "gh", &|s| s.to_string()).is_ok());
        assert!(config(&env, "x", &|s| s.to_string()).is_err());
    }

    #[test]
    fn encodings() {
        assert_eq!(form_encode(&[("a b", "c&d=é")]), "a%20b=c%26d%3D%C3%A9");
        assert_eq!(
            parse_query("a=1+2&b=%2Fx&c"),
            [
                ("a".into(), "1 2".into()),
                ("b".into(), "/x".into()),
                ("c".into(), String::new())
            ]
        );
        // SHA-256, base64url without padding (as Python's hashlib).
        assert_eq!(
            challenge("S256", "dBjftJeZ4CVP-mJ92K1RX5Ld2pxZFwT7Dr3-W1t7XnM"),
            "q7i-Q6vC2AfXS3P0bvF8S2ZmfV4_McLsnRmZKbjHHFU"
        );
        assert_eq!(random_text(40).len(), 40);
    }

    /// A token endpoint: answers each POST with `answer(form, headers)`.
    fn server(
        answer: impl Fn(&[(String, String)], &str) -> String + Send + Sync + 'static,
    ) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let answer = Arc::new(answer);
        std::thread::spawn(move || {
            for s in l.incoming() {
                let Ok(mut s) = s else { break };
                let answer = answer.clone();
                std::thread::spawn(move || {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    loop {
                        let n = s.read(&mut chunk).unwrap_or(0);
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                        let t = String::from_utf8_lossy(&buf).to_string();
                        if let Some(h) = t.find("\r\n\r\n") {
                            let len = t[..h]
                                .lines()
                                .find_map(|l| {
                                    l.to_ascii_lowercase()
                                        .strip_prefix("content-length:")
                                        .map(|v| v.trim().parse::<usize>().unwrap())
                                })
                                .unwrap_or(0);
                            if buf.len() >= h + 4 + len {
                                break;
                            }
                        }
                    }
                    let t = String::from_utf8_lossy(&buf).to_string();
                    let h = t.find("\r\n\r\n").unwrap();
                    let body = answer(&parse_query(&t[h + 4..]), &t[..h]);
                    let _ = write!(
                        s,
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                });
            }
        });
        format!("http://{addr}")
    }

    fn quiet_cx<'a>(cancel: &'a AtomicBool, open: &'a dyn Fn(&str) -> bool) -> Ctx<'a> {
        Ctx {
            cancel,
            say: &|_| {},
            open,
        }
    }

    #[test]
    fn client_credentials_password_and_refresh() {
        let base = server(|f, head| {
            let g = get(f, "grant_type").unwrap_or("");
            match g {
                "client_credentials" => {
                    assert!(head.contains("aWQ6czM="), "{head}");
                    assert_eq!(get(f, "audience"), Some("api"));
                    r#"{"access_token":"cc","expires_in":0,"refresh_token":"r1"}"#.into()
                }
                "password" => {
                    assert_eq!(
                        (get(f, "username"), get(f, "password")),
                        (Some("u"), Some("p w"))
                    );
                    assert_eq!(get(f, "client_id"), Some("id"));
                    r#"{"access_token":"pw","id_token":"idt"}"#.into()
                }
                "refresh_token" => format!(
                    r#"{{"access_token":"refreshed-{}"}}"#,
                    get(f, "refresh_token").unwrap()
                ),
                _ => r#"{"error":"unsupported_grant_type"}"#.into(),
            }
        });
        let cancel = AtomicBool::new(false);
        let cx = quiet_cx(&cancel, &|_| true);
        let c = cfg(&format!(
            r#"{{"Grant Type":"Client Credentials","Token URL":"{base}/t","Client ID":"id","Client Secret":"{{{{secret}}}}","Custom Request Parameters":{{"audience":"api"}}}}"#
        ));
        let scope = format!("test-{base}");
        assert_eq!(token(&scope, &c, false, &cx).unwrap(), "cc");
        // Expired at once: refreshed with its refresh token.
        assert_eq!(token(&scope, &c, false, &cx).unwrap(), "refreshed-r1");
        let p = cfg(&format!(
            r#"{{"Grant Type":"Password","Token URL":"{base}/t","Client ID":"id","Client Credentials":"none","Username":"u","Password":"p w"}}"#
        ));
        assert_eq!(token(&scope, &p, false, &cx).unwrap(), "pw");
        assert_eq!(token(&scope, &p, true, &cx).unwrap(), "idt");
        assert_eq!(kept(&scope, &p, false).as_deref(), Some("pw"));
    }

    #[test]
    fn authorization_code_with_pkce_through_the_browser() {
        let verifier = Arc::new(Mutex::new(String::new()));
        let v2 = verifier.clone();
        let base = server(move |f, _| {
            assert_eq!(get(f, "grant_type"), Some("authorization_code"));
            assert_eq!(get(f, "code"), Some("the-code"));
            assert_eq!(get(f, "client_id"), Some("id"));
            *v2.lock().unwrap() = get(f, "code_verifier").unwrap_or("").to_string();
            r#"{"access_token":"ac","expires_in":3600}"#.into()
        });
        let c = cfg(&format!(
            r#"{{"Grant Type":"Authorization Code","Auth URL":"{base}/auth","Token URL":"{base}/t","Client ID":"id","PKCE":true}}"#
        ));
        let cancel = AtomicBool::new(false);
        let challenge_seen = Arc::new(Mutex::new(String::new()));
        let cs = challenge_seen.clone();
        // The "browser": follows the auth URL's redirect_uri with a code.
        let open = move |url: &str| {
            let q = parse_query(url.split_once('?').unwrap().1);
            let redirect = get(&q, "redirect_uri").unwrap().to_string();
            let state = get(&q, "state").unwrap().to_string();
            *cs.lock().unwrap() = get(&q, "code_challenge").unwrap().to_string();
            assert_eq!(get(&q, "code_challenge_method"), Some("S256"));
            std::thread::spawn(move || {
                let r = oxide_net::Request::get(format!("{redirect}?code=the-code&state={state}"))
                    .send()
                    .unwrap();
                assert!(r.text().contains("Signed in"));
            });
            true
        };
        let cx = quiet_cx(&cancel, &open);
        let t = acquire(&c, &cx).unwrap();
        assert_eq!(t.access, "ac");
        let v = verifier.lock().unwrap().clone();
        assert_eq!(challenge("S256", &v), *challenge_seen.lock().unwrap());
    }

    #[test]
    fn device_authorization_polls() {
        let polls = Arc::new(Mutex::new(0));
        let p2 = polls.clone();
        let base = server(move |f, head| {
            if head.starts_with("POST /device") {
                return r#"{"device_code":"dc","user_code":"ABCD","verification_uri":"http://example.org/dev","interval":1}"#.into();
            }
            assert_eq!(get(f, "device_code"), Some("dc"));
            let mut n = p2.lock().unwrap();
            *n += 1;
            if *n < 2 {
                r#"{"error":"authorization_pending"}"#.into()
            } else {
                r#"{"access_token":"dev"}"#.into()
            }
        });
        let c = cfg(&format!(
            r#"{{"Grant Type":"Device Authorization","Device Auth URL":"{base}/device","Token URL":"{base}/t","Client ID":"id"}}"#
        ));
        let cancel = AtomicBool::new(false);
        let said = Mutex::new(String::new());
        let say = |s: &str| said.lock().unwrap().push_str(s);
        let opened = Mutex::new(String::new());
        let open = |u: &str| {
            *opened.lock().unwrap() = u.to_string();
            true
        };
        let cx = Ctx {
            cancel: &cancel,
            say: &say,
            open: &open,
        };
        assert_eq!(acquire(&c, &cx).unwrap().access, "dev");
        assert!(
            said.lock()
                .unwrap()
                .contains("Enter the code ABCD at http://example.org/dev")
        );
        assert_eq!(*opened.lock().unwrap(), "http://example.org/dev");
        assert_eq!(*polls.lock().unwrap(), 2);
    }

    #[test]
    fn redirect_urls() {
        assert!(listener("https://example.org/cb").is_err());
        assert!(listener("http://example.org:9000/cb").is_err());
        let (_l, url, path) = listener("").unwrap();
        assert!(url.starts_with("http://127.0.0.1:") && url.ends_with("/callback"));
        assert_eq!(path, "/callback");
    }
}
