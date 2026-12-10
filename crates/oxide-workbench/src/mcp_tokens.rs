//! One MCP token per client app (D-777, the maintainer's D-766): each client OxIDE
//! sets up for its MCP server (a coding agent's CLI through Auto-Configure,
//! or another client named when its configuration is copied) gets its own
//! random token, so one app's access can be revoked without touching the
//! others', and the server knows which app a call came from.
//!
//! - **Where:** `mcp-tokens.json` in OxIDE's data folder, owner-only
//!   (0600), keyed by client: its id (`claude-code`), name, how it was set
//!   up, its token (none once revoked), when it was set up and last used.
//! - **The bridge:** a client's configuration names only its id (`oxide
//!   mcp --client claude-code`); the bridge reads that client's token from
//!   here on each message, so tokens never land in other apps' files and a
//!   regenerated token is picked up without restarting the client.
//! - **Before per-app tokens** (D-779, retired by D-866): the old single
//!   token (`mcp-token`) is accepted only until OxIDE, on start, has moved
//!   the clients configured with it to tokens of their own
//!   (`agent_pages::retire_shared_token`), then removed ([`retire_legacy`]).
//!   It's never made again.
//! - **OxIDE's own agent sessions** (D-867): their bridge (`oxide mcp
//!   --session`) sends an internal token made for this run of the app and
//!   kept only in memory ([`session_token`]), handed to the bridge in its
//!   launch environment; it's never written, listed or revocable.
//! - **The server's check** ([`Verifier`]): every token compared in
//!   constant time, the file read again only when it changed; revoking
//!   also closes the client's open connections (`mcp_server::disconnect`).
//!
//! Nothing here names a client.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

/// The clients' tokens, in the data folder.
pub const FILE: &str = "mcp-tokens.json";
/// The single token of before (D-691), kept only until its clients are
/// moved to tokens of their own (D-866).
pub const LEGACY_FILE: &str = "mcp-token";
/// The old token's client, as the server names it.
pub const LEGACY: &str = "(before per-app tokens)";
/// The bridge OxIDE runs for its own agent sessions (`oxide mcp
/// --session`, D-867): its token is internal ([`session_token`]), never in
/// the file; an entry of this id there (D-777 kept one) is ignored, and
/// dropped at the next change.
pub const SESSION_CLIENT: &str = "oxide-sessions";
/// The variable OxIDE's agent sessions' bridge finds the internal token
/// in: set in the stdio server's environment OxIDE gives its sessions.
pub const SESSION_TOKEN_ENV: &str = "OXIDE_MCP_SESSION_TOKEN";
/// Bytes of randomness in a token (D-777: at least 24).
const TOKEN_BYTES: usize = 32;
/// How stale a client's "last used" may get before it's written again.
const TOUCH_EVERY: u64 = 60;

/// How a client was set up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Auto-Configure (a coding agent's CLI).
    Auto,
    /// Copy Stdio Config: it runs `oxide mcp --client <id>`.
    Stdio,
    /// Copy HTTP Stream Config: the token is in its configuration.
    Http,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Kind::Auto => "auto",
            Kind::Stdio => "stdio",
            Kind::Http => "http",
        }
    }

    fn parse(s: &str) -> Self {
        match s {
            "stdio" => Kind::Stdio,
            "http" => Kind::Http,
            _ => Kind::Auto,
        }
    }
}

/// A client app and its token.
#[derive(Clone, Debug, PartialEq)]
pub struct ClientToken {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    /// `None`: revoked.
    pub token: Option<String>,
    /// When it was set up (or its token last made), seconds since the
    /// epoch.
    pub created: u64,
    pub last_used: Option<u64>,
}

/// Everything kept.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Tokens {
    pub clients: Vec<ClientToken>,
    /// The old single token, until it's retired (D-866).
    pub legacy: Option<String>,
}

impl Tokens {
    pub fn get(&self, id: &str) -> Option<&ClientToken> {
        self.clients.iter().find(|c| c.id == id)
    }

    /// The clients a user set up (OxIDE's own sessions' left out).
    pub fn listed(&self) -> impl Iterator<Item = &ClientToken> {
        self.clients.iter().filter(|c| c.id != SESSION_CLIENT)
    }
}

/// Who a request came from, as the server found by its token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Client {
    pub id: String,
    pub name: String,
}

impl Client {
    /// How the IDE names it to the user: "Claude Code wants to run…".
    pub fn who(&self) -> String {
        match self.id.as_str() {
            SESSION_CLIENT => "An agent".into(),
            LEGACY => "An MCP client".into(),
            _ if self.name.trim().is_empty() => "An MCP client".into(),
            _ => self.name.clone(),
        }
    }
}

/// All reads and writes of the file in this process, one at a time.
static LOCK: Mutex<()> = Mutex::new(());
/// Bumped by each change made here, so a [`Verifier`] reads again even
/// where a file's time is coarse.
static GENERATION: AtomicU64 = AtomicU64::new(0);

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// A new token: [`TOKEN_BYTES`] from the system's random source, as hex.
pub fn mint() -> Result<String, String> {
    let mut bytes = [0u8; TOKEN_BYTES];
    getrandom::fill(&mut bytes).map_err(|e| format!("no randomness: {e}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Whether `a` and `b` are equal, in time that depends only on their
/// lengths.
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut d = 0u8;
    for (x, y) in a.iter().zip(b) {
        d |= x ^ y;
    }
    std::hint::black_box(d) == 0
}

/// A client's id from the name it's given: `Cursor` → `cursor`, `Zed
/// Preview` → `zed-preview`; empty if the name has no letter or digit.
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.trim().chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-');
    out.chars().take(48).collect::<String>()
}

/// Whether `id` may name a client: what [`slug`] makes.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
}

fn read(dir: &Path) -> Tokens {
    let mut t = Tokens::default();
    if let Ok(text) = std::fs::read_to_string(dir.join(FILE))
        && let Ok(v) = serde_json::from_str::<Value>(&text)
    {
        for c in v["clients"].as_array().into_iter().flatten() {
            let Some(id) = c["id"].as_str() else { continue };
            // OxIDE's sessions' token is internal now (D-867): one kept
            // on disk by D-777 is never accepted, and goes at the next
            // write.
            if id == SESSION_CLIENT {
                continue;
            }
            t.clients.push(ClientToken {
                id: id.to_string(),
                name: c["name"].as_str().unwrap_or(id).to_string(),
                kind: Kind::parse(c["kind"].as_str().unwrap_or("")),
                token: c["token"]
                    .as_str()
                    .filter(|t| t.len() >= 2 * 24)
                    .map(str::to_string),
                created: c["created"].as_u64().unwrap_or(0),
                last_used: c["lastUsed"].as_u64(),
            });
        }
    }
    if let Ok(l) = std::fs::read_to_string(dir.join(LEGACY_FILE))
        && l.trim().len() >= 32
    {
        t.legacy = Some(l.trim().to_string());
    }
    t
}

fn write(dir: &Path, t: &Tokens) -> Result<(), String> {
    let clients: Vec<Value> = t
        .clients
        .iter()
        .map(|c| {
            json!({
                "id": c.id,
                "name": c.name,
                "kind": c.kind.as_str(),
                "token": c.token,
                "created": c.created,
                "lastUsed": c.last_used,
            })
        })
        .collect();
    let v = json!({ "clients": clients });
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    write_private(
        &dir.join(FILE),
        &(serde_json::to_string_pretty(&v).unwrap_or_default() + "\n"),
    )
}

/// Write `text` to `path` whole, readable and writable by its owner only:
/// a temporary file made 0600, then renamed over it.
pub(crate) fn write_private(path: &Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let result = (|| -> std::io::Result<()> {
        let mut f = o.open(&tmp)?;
        #[cfg(unix)]
        {
            // A file left by a crash keeps its mode: made owner-only again.
            use std::os::unix::fs::PermissionsExt;
            f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        }
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    result.map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("can't write {}: {e}", path.display())
    })
}

/// What's kept in `dir`.
pub fn load(dir: &Path) -> Tokens {
    let _l = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    read(dir)
}

/// Read, change and write back, one change at a time.
fn change<R>(dir: &Path, f: impl FnOnce(&mut Tokens) -> Result<R, String>) -> Result<R, String> {
    let _l = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut t = read(dir);
    let r = f(&mut t)?;
    write(dir, &t)?;
    GENERATION.fetch_add(1, Ordering::SeqCst);
    Ok(r)
}

/// The token of client `id` (made if it has none, or its was revoked),
/// named `name`, set up as `kind`. An Auto-Configured client stays so if
/// it's also copied by hand.
pub fn issue(dir: &Path, id: &str, name: &str, kind: Kind) -> Result<String, String> {
    if !valid_id(id) || id == SESSION_CLIENT {
        return Err(format!("“{id}” can't name a client"));
    }
    change(dir, |t| {
        if let Some(c) = t.clients.iter_mut().find(|c| c.id == id) {
            c.name = name.to_string();
            if c.kind != Kind::Auto {
                c.kind = kind;
            }
            if let Some(tok) = &c.token {
                return Ok(tok.clone());
            }
            let tok = mint()?;
            c.token = Some(tok.clone());
            c.created = now();
            c.last_used = None;
            return Ok(tok);
        }
        let tok = mint()?;
        t.clients.push(ClientToken {
            id: id.to_string(),
            name: name.to_string(),
            kind,
            token: Some(tok.clone()),
            created: now(),
            last_used: None,
        });
        Ok(tok)
    })
}

/// A new token for client `id`, the old one invalid at once (its open
/// connections closed).
pub fn regenerate(dir: &Path, id: &str) -> Result<String, String> {
    let tok = change(dir, |t| {
        let c = t
            .clients
            .iter_mut()
            .find(|c| c.id == id)
            .ok_or_else(|| format!("no client “{id}” is set up"))?;
        let tok = mint()?;
        c.token = Some(tok.clone());
        c.created = now();
        c.last_used = None;
        Ok(tok)
    })?;
    crate::mcp_server::disconnect(id);
    Ok(tok)
}

/// Client `id`'s token invalid at once; it stays listed, revoked.
pub fn revoke(dir: &Path, id: &str) -> Result<(), String> {
    change(dir, |t| {
        if let Some(c) = t.clients.iter_mut().find(|c| c.id == id) {
            c.token = None;
        }
        Ok(())
    })?;
    crate::mcp_server::disconnect(id);
    Ok(())
}

/// Client `id` forgotten, its token with it.
pub fn forget(dir: &Path, id: &str) -> Result<(), String> {
    change(dir, |t| {
        t.clients.retain(|c| c.id != id);
        Ok(())
    })?;
    crate::mcp_server::disconnect(id);
    Ok(())
}

/// Whether the old single token is still kept (and so accepted).
pub fn has_legacy(dir: &Path) -> bool {
    dir.join(LEGACY_FILE).exists()
}

/// The old single token retired (D-866): its file removed (and, with it,
/// a D-777 entry for OxIDE's sessions dropped from the file), its open
/// connections closed. Done once its clients are moved; doing it again
/// changes nothing.
pub fn retire_legacy(dir: &Path) -> Result<(), String> {
    change(dir, |t| {
        match std::fs::remove_file(dir.join(LEGACY_FILE)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("can't remove the old token: {e}")),
        }
        t.legacy = None;
        Ok(())
    })?;
    crate::mcp_server::disconnect(LEGACY);
    Ok(())
}

/// A D-777 entry for OxIDE's sessions dropped from the file, if it has
/// one (it's ignored when read; this takes it off the disk).
pub fn tidy(dir: &Path) -> Result<(), String> {
    let stale = std::fs::read_to_string(dir.join(FILE))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .is_some_and(|v| {
            v["clients"]
                .as_array()
                .is_some_and(|a| a.iter().any(|c| c["id"] == SESSION_CLIENT))
        });
    if stale {
        change(dir, |_| Ok(()))?;
    }
    Ok(())
}

/// OxIDE's own agent sessions' token (D-867): made once per run of the
/// app from the system's random source, kept in memory only, accepted by
/// this process's server and given to the sessions' bridge in its
/// environment ([`SESSION_TOKEN_ENV`]). `None` if there's no randomness.
pub fn session_token() -> Option<&'static str> {
    static TOKEN: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    TOKEN.get_or_init(|| mint().ok()).as_deref()
}

/// The token a stdio bridge sends (`oxide mcp`): OxIDE's sessions' from
/// the environment OxIDE started it with, else [`token_for`] the client.
pub fn bridge_token(dir: &Path, client: Option<&str>) -> Result<String, String> {
    if client == Some(SESSION_CLIENT) {
        return std::env::var(SESSION_TOKEN_ENV)
            .ok()
            .filter(|t| !t.trim().is_empty())
            .ok_or_else(|| {
                "`oxide mcp --session` is for OxIDE's own agent sessions, which OxIDE starts with its token. Other clients: configure them in OxIDE (Settings ▸ Tools ▸ MCP Server).".to_string()
            });
    }
    token_for(dir, client)
}

/// The token the stdio bridge sends for `client` (`None`: a bridge
/// configured before per-app tokens, which names none).
pub fn token_for(dir: &Path, client: Option<&str>) -> Result<String, String> {
    let t = load(dir);
    match client {
        Some(id) => t.get(id).and_then(|c| c.token.clone()).ok_or_else(|| {
            format!(
                "OxIDE has no token for the client “{id}”: it was revoked or removed. Configure the client again in OxIDE (Settings ▸ Tools ▸ MCP Server)."
            )
        }),
        None => t.legacy.ok_or_else(|| {
            "This client was set up before OxIDE gave each app its own token, and that shared token is retired. If OxIDE moved it to its own token, restart the client to reconnect; else connect it again in OxIDE (Settings ▸ Tools ▸ MCP Server: Auto-Configure, or Copy Stdio Config).".to_string()
        }),
    }
}

/// The token files' state: a change to either is read again.
#[derive(Clone, Debug, PartialEq)]
struct Stamp {
    generation: u64,
    files: [Option<(SystemTime, u64)>; 2],
}

fn stamp(dir: &Path) -> Stamp {
    let of = |name: &str| {
        std::fs::metadata(dir.join(name))
            .ok()
            .map(|m| (m.modified().unwrap_or(UNIX_EPOCH), m.len()))
    };
    Stamp {
        generation: GENERATION.load(Ordering::SeqCst),
        files: [of(FILE), of(LEGACY_FILE)],
    }
}

/// The server's check of a request's token.
pub struct Verifier {
    dir: PathBuf,
    cache: Mutex<Option<(Stamp, Tokens)>>,
}

impl Verifier {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            cache: Mutex::new(None),
        }
    }

    /// The client whose token `token` is, if any is valid now. Every
    /// token is compared (in constant time), whichever matches.
    pub fn check(&self, token: &str) -> Option<Client> {
        let now_stamp = stamp(&self.dir);
        let (found, stale) = {
            let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            if cache.as_ref().is_none_or(|(s, _)| *s != now_stamp) {
                *cache = Some((now_stamp, load(&self.dir)));
            }
            let (_, t) = cache.as_ref().expect("loaded");
            let given = token.as_bytes();
            let mut found: Option<(Client, Option<u64>)> = None;
            for c in &t.clients {
                let ok = c
                    .token
                    .as_deref()
                    .is_some_and(|k| ct_eq(k.as_bytes(), given));
                if ok && found.is_none() {
                    found = Some((
                        Client {
                            id: c.id.clone(),
                            name: c.name.clone(),
                        },
                        c.last_used,
                    ));
                }
            }
            // The old token, until it's retired (D-866), and OxIDE's
            // sessions' (D-867): compared too, whatever matched before;
            // neither has a "last used" to write.
            let legacy = t
                .legacy
                .as_deref()
                .is_some_and(|k| ct_eq(k.as_bytes(), given));
            let session = session_token().is_some_and(|k| ct_eq(k.as_bytes(), given));
            let internal = |id: &str, name: &str| {
                Some((
                    Client {
                        id: id.into(),
                        name: name.into(),
                    },
                    None,
                ))
            };
            if legacy && found.is_none() {
                found = internal(LEGACY, "");
            }
            if session && found.is_none() {
                found = internal(SESSION_CLIENT, "OxIDE's agent sessions");
            }
            match found {
                Some((c, last)) => {
                    let ours = c.id == LEGACY || c.id == SESSION_CLIENT;
                    let stale =
                        !ours && last.is_none_or(|l: u64| now().saturating_sub(l) >= TOUCH_EVERY);
                    (Some(c), stale)
                }
                None => (None, false),
            }
        };
        // "Last used" written now and then, not on every request.
        if let Some(c) = &found
            && stale
        {
            let id = c.id.clone();
            let _ = change(&self.dir, |t| {
                if let Some(x) = t.clients.iter_mut().find(|x| x.id == id) {
                    x.last_used = Some(now());
                }
                Ok(())
            });
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("oxide-tokens-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Each app its own token, kept owner-only; each accepted as its
    /// client's, others' not; revoked and regenerated ones invalid at once.
    #[test]
    fn each_client_has_its_own_token() {
        let dir = scratch("own");
        let a = issue(&dir, "app-a", "App A", Kind::Auto).unwrap();
        let b = issue(&dir, "cursor", "Cursor", Kind::Http).unwrap();
        assert_ne!(a, b);
        assert_eq!(a.len(), 2 * TOKEN_BYTES);
        // Asked again: the same token.
        assert_eq!(issue(&dir, "app-a", "App A", Kind::Auto).unwrap(), a);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join(FILE))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let v = Verifier::new(dir.clone());
        assert_eq!(v.check(&a).unwrap().name, "App A");
        assert_eq!(v.check(&b).unwrap().id, "cursor");
        assert!(v.check("nope").is_none());
        assert!(v.check("").is_none());
        // Used: when, recorded.
        assert!(load(&dir).get("cursor").unwrap().last_used.is_some());
        revoke(&dir, "cursor").unwrap();
        assert!(v.check(&b).is_none(), "revoked: refused at once");
        assert!(v.check(&a).is_some(), "the others still work");
        assert!(load(&dir).get("cursor").unwrap().token.is_none());
        // Issued again after a revoke: a new token.
        let b2 = issue(&dir, "cursor", "Cursor", Kind::Http).unwrap();
        assert_ne!(b2, b);
        let a2 = regenerate(&dir, "app-a").unwrap();
        assert!(v.check(&a).is_none() && v.check(&a2).is_some());
        forget(&dir, "cursor").unwrap();
        assert!(v.check(&b2).is_none());
        assert!(load(&dir).get("cursor").is_none());
        assert!(token_for(&dir, Some("cursor")).is_err());
        assert_eq!(token_for(&dir, Some("app-a")).unwrap(), a2);
        assert!(issue(&dir, "../x", "X", Kind::Stdio).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The token of before works, for bridges naming no client, until
    /// it's retired (D-866); it's never made again; retiring twice is
    /// harmless.
    #[test]
    fn the_old_token_works_until_retired() {
        let dir = scratch("legacy");
        assert!(token_for(&dir, None).is_err(), "never made");
        let old = "ab".repeat(24);
        std::fs::write(dir.join(LEGACY_FILE), &old).unwrap();
        assert!(has_legacy(&dir));
        let v = Verifier::new(dir.clone());
        let c = v.check(&old).unwrap();
        assert_eq!((c.id.as_str(), c.who().as_str()), (LEGACY, "An MCP client"));
        assert_eq!(token_for(&dir, None).unwrap(), old);
        retire_legacy(&dir).unwrap();
        assert!(v.check(&old).is_none());
        assert!(!has_legacy(&dir));
        assert!(token_for(&dir, None).unwrap_err().contains("retired"));
        retire_legacy(&dir).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// OxIDE's sessions' token (D-867) is accepted as theirs, made once a
    /// run, never written or listed; a D-777 entry of theirs on disk is
    /// refused and tidied away; no client can take their id.
    #[test]
    fn the_sessions_token_is_internal() {
        let dir = scratch("session");
        let s = session_token().expect("randomness");
        assert_eq!(session_token(), Some(s), "one a run");
        assert_eq!(s.len(), 2 * TOKEN_BYTES);
        let v = Verifier::new(dir.clone());
        let c = v.check(s).unwrap();
        assert_eq!(
            (c.id.as_str(), c.who().as_str()),
            (SESSION_CLIENT, "An agent")
        );
        assert!(!dir.join(FILE).exists(), "nothing written");
        assert!(issue(&dir, SESSION_CLIENT, "OxIDE Sessions", Kind::Stdio).is_err());
        // What D-777 kept on disk: ignored, then dropped.
        let old = "cd".repeat(32);
        let a = issue(&dir, "app-a", "App A", Kind::Auto).unwrap();
        let text = std::fs::read_to_string(dir.join(FILE)).unwrap().replace(
            "\"clients\": [",
            &format!(
                "\"clients\": [{{\"id\": \"{SESSION_CLIENT}\", \"name\": \"x\", \"kind\": \"stdio\", \"token\": \"{old}\", \"created\": 1}},"
            ),
        );
        assert!(text.contains(&old));
        std::fs::write(dir.join(FILE), text).unwrap();
        assert!(v.check(&old).is_none());
        assert!(load(&dir).get(SESSION_CLIENT).is_none());
        assert_eq!(load(&dir).listed().count(), 1);
        tidy(&dir).unwrap();
        let after = std::fs::read_to_string(dir.join(FILE)).unwrap();
        assert!(!after.contains(&old) && after.contains(&a));
        assert!(v.check(&a).is_some());
        // The bridge: the client's token from the file; the sessions'
        // only from the environment it's started with.
        assert_eq!(bridge_token(&dir, Some("app-a")).unwrap(), a);
        if std::env::var_os(SESSION_TOKEN_ENV).is_none() {
            assert!(bridge_token(&dir, Some(SESSION_CLIENT)).is_err());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A change made by another process (the file rewritten) is seen.
    #[test]
    fn the_file_is_read_again_when_it_changes() {
        let dir = scratch("reread");
        let a = issue(&dir, "app-c", "App C", Kind::Auto).unwrap();
        let v = Verifier::new(dir.clone());
        assert!(v.check(&a).is_some());
        // Revoked behind the cache's back: the file differs in length.
        let text = std::fs::read_to_string(dir.join(FILE)).unwrap();
        std::fs::write(dir.join(FILE), text.replace(&a, "")).unwrap();
        assert!(v.check(&a).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn names_make_ids() {
        assert_eq!(slug("Cursor"), "cursor");
        assert_eq!(slug("  Zed  Preview! "), "zed-preview");
        assert_eq!(slug("../.."), "");
        assert!(valid_id("app-a") && !valid_id("a/b") && !valid_id(""));
        assert!(ct_eq(b"abc", b"abc") && !ct_eq(b"abc", b"abd") && !ct_eq(b"a", b"ab"));
    }
}
