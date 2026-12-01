//! crates.io for Cargo.toml (D-720): a crate's published versions and
//! their features from the sparse index (`index.crates.io`), and crate
//! names from the API's search, fetched with `curl` off the UI thread (as
//! OxIDE's downloads are, D-463: no C TLS library in the app), under a
//! generic User-Agent, at most one API request a second (crates.io's
//! crawler policy). Answers are kept in memory and in OxIDE's data folder
//! (`cache/crates-io/`) for an hour; asking for what isn't there yet starts
//! its fetch and says it's pending, and the caller is woken when it comes.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use super::semver::{Req, Version};

/// How long an answer is trusted.
const FRESH: Duration = Duration::from_secs(3600);
/// How long after a failure to try again.
const RETRY: Duration = Duration::from_secs(60);
/// The API's pace (crates.io's crawler policy: one request a second).
const API_PACE: Duration = Duration::from_secs(1);
const USER_AGENT: &str = "OxIDE (Cargo.toml completion; https://crates.io/policies)";
const INDEX: &str = "https://index.crates.io";
const API: &str = "https://crates.io/api/v1/crates";

/// Fetch a URL: its body, `None` when it isn't there (404), or why not.
pub type Fetch = Arc<dyn Fn(&str) -> Result<Option<String>, String> + Send + Sync>;
/// Called when something asked for has come.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// A published version.
#[derive(Clone, Debug, PartialEq)]
pub struct Published {
    pub num: String,
    pub version: Option<Version>,
    pub yanked: bool,
    /// Its features: those it declares and its optional dependencies.
    pub features: Vec<String>,
}

/// A crate on the registry, its versions oldest first.
#[derive(Clone, Debug, PartialEq)]
pub struct Crate {
    pub name: String,
    pub versions: Vec<Published>,
}

impl Crate {
    /// The newest version not yanked and not a pre-release (else the
    /// newest not yanked).
    pub fn latest(&self) -> Option<&Published> {
        let ok = |p: &&Published| !p.yanked && p.version.is_some();
        self.versions
            .iter()
            .filter(ok)
            .filter(|p| p.version.as_ref().is_some_and(|v| !v.is_pre()))
            .max_by(|a, b| a.version.cmp(&b.version))
            .or_else(|| {
                self.versions
                    .iter()
                    .filter(ok)
                    .max_by(|a, b| a.version.cmp(&b.version))
            })
    }

    /// The newest version (not yanked) a requirement allows.
    pub fn matching(&self, req: &str) -> Option<&Published> {
        let req = Req::parse(req)?;
        self.versions
            .iter()
            .filter(|p| !p.yanked && p.version.as_ref().is_some_and(|v| req.matches(v)))
            .max_by(|a, b| a.version.cmp(&b.version))
    }

    /// Versions newest first, yanked ones last.
    pub fn newest_first(&self) -> Vec<&Published> {
        let mut v: Vec<&Published> = self
            .versions
            .iter()
            .filter(|p| p.version.is_some())
            .collect();
        v.sort_by(|a, b| a.yanked.cmp(&b.yanked).then(b.version.cmp(&a.version)));
        v
    }
}

/// A crate the search found.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub name: String,
    pub version: String,
    pub description: String,
}

/// What a lookup has: the answer, not yet, or a failure.
#[derive(Clone, Debug, PartialEq)]
pub enum Lookup<T> {
    Ready(T),
    Pending,
    Failed(String),
}

enum State<T> {
    Pending(Vec<Wake>),
    Ready(T, Instant),
    Failed(String, Instant),
}

pub struct Client {
    fetch: Fetch,
    cache: Option<PathBuf>,
    crates: Mutex<HashMap<String, State<Option<Arc<Crate>>>>>,
    searches: Mutex<HashMap<String, State<Arc<Vec<Found>>>>>,
    api_at: Arc<Mutex<Option<Instant>>>,
}

/// The sparse index's path for a crate (lower-cased): `1/a`, `2/ab`,
/// `3/a/abc`, `se/rd/serde`.
pub fn index_path(name: &str) -> String {
    let n = name.to_lowercase();
    match n.len() {
        0 => String::new(),
        1 => format!("1/{n}"),
        2 => format!("2/{n}"),
        3 => format!("3/{}/{n}", &n[..1]),
        _ => format!("{}/{}/{n}", &n[..2], &n[2..4]),
    }
}

/// A crate's index file (one JSON object a line).
pub fn parse_index(text: &str) -> Option<Crate> {
    let mut name = String::new();
    let mut versions = Vec::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let v: serde_json::Value = serde_json::from_str(line).ok()?;
        if name.is_empty() {
            name = v["name"].as_str().unwrap_or_default().to_string();
        }
        let num = v["vers"].as_str().unwrap_or_default().to_string();
        let mut features: Vec<String> = Vec::new();
        for key in ["features", "features2"] {
            if let Some(m) = v[key].as_object() {
                features.extend(m.keys().cloned());
            }
        }
        // Optional dependencies are features too, unless only `dep:`
        // names them.
        let named_dep = |d: &str| {
            v["features"]
                .as_object()
                .into_iter()
                .chain(v["features2"].as_object())
                .flat_map(|m| m.values())
                .flat_map(|a| a.as_array().into_iter().flatten())
                .any(|s| s.as_str() == Some(&format!("dep:{d}")))
        };
        let optional: Vec<String> = v["deps"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|d| d["optional"].as_bool() == Some(true))
            .filter_map(|d| d["name"].as_str().map(str::to_string))
            .filter(|d| !named_dep(d))
            .collect();
        features.extend(optional);
        features.sort();
        features.dedup();
        versions.push(Published {
            version: Version::parse(&num),
            num,
            yanked: v["yanked"].as_bool().unwrap_or(false),
            features,
        });
    }
    (!name.is_empty()).then_some(Crate { name, versions })
}

/// The API's search answer.
pub fn parse_search(text: &str) -> Vec<Found> {
    let v: serde_json::Value = serde_json::from_str(text).unwrap_or_default();
    v["crates"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| {
            Some(Found {
                name: c["name"].as_str()?.to_string(),
                version: c["max_stable_version"]
                    .as_str()
                    .or(c["max_version"].as_str())
                    .unwrap_or_default()
                    .to_string(),
                description: c["description"]
                    .as_str()
                    .unwrap_or_default()
                    .trim()
                    .to_string(),
            })
        })
        .collect()
}

/// `curl` for a URL (see [`Fetch`]).
pub fn curl(url: &str) -> Result<Option<String>, String> {
    let out = std::process::Command::new("curl")
        .args(["--silent", "--show-error", "--location", "--max-time", "15"])
        .args(["--user-agent", USER_AGENT, "--write-out", "\n%{http_code}"])
        .arg(url)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("can't run curl: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let (body, code) = text.rsplit_once('\n').unwrap_or(("", text.as_str()));
    match code.trim() {
        "200" => Ok(Some(body.to_string())),
        "404" | "410" | "451" => Ok(None),
        c => Err(if out.status.success() {
            format!("crates.io answered {c}")
        } else {
            String::from_utf8_lossy(&out.stderr).trim().to_string()
        }),
    }
}

fn file_name(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

impl Client {
    pub fn new(fetch: Fetch, cache: Option<PathBuf>) -> Self {
        Self {
            fetch,
            cache,
            crates: Mutex::default(),
            searches: Mutex::default(),
            api_at: Arc::default(),
        }
    }

    /// The app's client: `curl`, cached in OxIDE's data folder.
    pub fn shared() -> &'static Client {
        static CLIENT: OnceLock<Client> = OnceLock::new();
        CLIENT.get_or_init(|| {
            Client::new(
                Arc::new(curl),
                oxide_workbench::state::data_dir().map(|d| d.join("cache").join("crates-io")),
            )
        })
    }

    fn disk(&self, kind: &str, key: &str) -> Option<String> {
        let path = self.cache.as_ref()?.join(kind).join(file_name(key));
        let age = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| SystemTime::now().duration_since(t).ok())?;
        (age < FRESH)
            .then(|| std::fs::read_to_string(&path).ok())
            .flatten()
    }

    fn keep(cache: &Option<PathBuf>, kind: &str, key: &str, text: &str) {
        if let Some(dir) = cache.as_ref().map(|c| c.join(kind)) {
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(dir.join(file_name(key)), text);
        }
    }

    /// A crate's versions: `Ready(None)` when crates.io has no such crate.
    pub fn crate_info(&'static self, name: &str, wake: Option<Wake>) -> Lookup<Option<Arc<Crate>>> {
        let key = name.to_lowercase();
        {
            let mut map = self.crates.lock().unwrap_or_else(|e| e.into_inner());
            match map.get_mut(&key) {
                Some(State::Ready(c, t)) if t.elapsed() < FRESH => return Lookup::Ready(c.clone()),
                Some(State::Failed(e, t)) if t.elapsed() < RETRY => {
                    return Lookup::Failed(e.clone());
                }
                Some(State::Pending(w)) => {
                    w.extend(wake);
                    return Lookup::Pending;
                }
                _ => {}
            }
            if let Some(text) = self.disk("index", &key) {
                let c = parse_index(&text).map(Arc::new);
                map.insert(key, State::Ready(c.clone(), Instant::now()));
                return Lookup::Ready(c);
            }
            map.insert(key.clone(), State::Pending(wake.into_iter().collect()));
        }
        let url = format!("{INDEX}/{}", index_path(&key));
        let _ = std::thread::Builder::new()
            .name("crates-io".into())
            .spawn(move || {
                let got = (self.fetch)(&url);
                let state = match got {
                    Ok(Some(text)) => {
                        Self::keep(&self.cache, "index", &key, &text);
                        State::Ready(parse_index(&text).map(Arc::new), Instant::now())
                    }
                    Ok(None) => {
                        Self::keep(&self.cache, "index", &key, "");
                        State::Ready(None, Instant::now())
                    }
                    Err(e) => State::Failed(e, Instant::now()),
                };
                let waiting = {
                    let mut map = self.crates.lock().unwrap_or_else(|e| e.into_inner());
                    match map.insert(key, state) {
                        Some(State::Pending(w)) => w,
                        _ => Vec::new(),
                    }
                };
                for w in waiting {
                    w();
                }
            });
        Lookup::Pending
    }

    /// Crates whose names match `query`.
    pub fn search(&'static self, query: &str, wake: Option<Wake>) -> Lookup<Arc<Vec<Found>>> {
        let key = query.to_lowercase();
        {
            let mut map = self.searches.lock().unwrap_or_else(|e| e.into_inner());
            match map.get_mut(&key) {
                Some(State::Ready(c, t)) if t.elapsed() < FRESH => return Lookup::Ready(c.clone()),
                Some(State::Failed(e, t)) if t.elapsed() < RETRY => {
                    return Lookup::Failed(e.clone());
                }
                Some(State::Pending(w)) => {
                    w.extend(wake);
                    return Lookup::Pending;
                }
                _ => {}
            }
            if let Some(text) = self.disk("search", &key) {
                let found = Arc::new(parse_search(&text));
                map.insert(key, State::Ready(found.clone(), Instant::now()));
                return Lookup::Ready(found);
            }
            map.insert(key.clone(), State::Pending(wake.into_iter().collect()));
        }
        let q: String = key
            .bytes()
            .map(|b| {
                if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' {
                    (b as char).to_string()
                } else {
                    format!("%{b:02X}")
                }
            })
            .collect();
        let url = format!("{API}?q={q}&per_page=20");
        let pace = self.api_at.clone();
        let _ = std::thread::Builder::new()
            .name("crates-io".into())
            .spawn(move || {
                // One API request a second, whoever asks.
                {
                    let mut last = pace.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(t) = *last
                        && t.elapsed() < API_PACE
                    {
                        std::thread::sleep(API_PACE - t.elapsed());
                    }
                    *last = Some(Instant::now());
                }
                let state = match (self.fetch)(&url) {
                    Ok(Some(text)) => {
                        Self::keep(&self.cache, "search", &key, &text);
                        State::Ready(Arc::new(parse_search(&text)), Instant::now())
                    }
                    Ok(None) => State::Ready(Arc::new(Vec::new()), Instant::now()),
                    Err(e) => State::Failed(e, Instant::now()),
                };
                let waiting = {
                    let mut map = self.searches.lock().unwrap_or_else(|e| e.into_inner());
                    match map.insert(key, state) {
                        Some(State::Pending(w)) => w,
                        _ => Vec::new(),
                    }
                };
                for w in waiting {
                    w();
                }
            });
        Lookup::Pending
    }

    /// As [`Self::crate_info`], waiting up to `timeout` for it (on a worker).
    pub fn crate_wait(&'static self, name: &str, timeout: Duration) -> Lookup<Option<Arc<Crate>>> {
        let until = Instant::now() + timeout;
        loop {
            match self.crate_info(name, None) {
                Lookup::Pending if Instant::now() < until => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                l => return l,
            }
        }
    }

    /// As [`Self::search`], waiting up to `timeout` for it (on a worker).
    pub fn search_wait(&'static self, query: &str, timeout: Duration) -> Lookup<Arc<Vec<Found>>> {
        let until = Instant::now() + timeout;
        loop {
            match self.search(query, None) {
                Lookup::Pending if Instant::now() < until => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                l => return l,
            }
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A client answering from `pages` (by URL), without the network.
    pub fn fake(pages: Vec<(&'static str, &'static str)>) -> &'static Client {
        let fetch: Fetch = Arc::new(move |url: &str| {
            Ok(pages
                .iter()
                .find(|(u, _)| url.ends_with(u))
                .map(|(_, body)| body.to_string()))
        });
        Box::leak(Box::new(Client::new(fetch, None)))
    }

    pub const SERDE: &str = concat!(
        r#"{"name":"serde","vers":"1.0.100","deps":[],"features":{"derive":["serde_derive"],"std":[]},"yanked":false}"#,
        "\n",
        r#"{"name":"serde","vers":"1.0.219","deps":[{"name":"serde_derive","optional":true}],"features":{"derive":["serde_derive"],"std":[],"rc":[]},"yanked":false}"#,
        "\n",
        r#"{"name":"serde","vers":"1.0.220","deps":[],"features":{},"yanked":true}"#,
        "\n",
        r#"{"name":"serde","vers":"2.0.0-alpha.1","deps":[],"features":{},"yanked":false}"#,
        "\n"
    );

    #[test]
    fn index_paths_and_files() {
        assert_eq!(index_path("a"), "1/a");
        assert_eq!(index_path("ab"), "2/ab");
        assert_eq!(index_path("abc"), "3/a/abc");
        assert_eq!(index_path("Serde"), "se/rd/serde");
        let c = parse_index(SERDE).unwrap();
        assert_eq!(c.latest().unwrap().num, "1.0.219");
        assert_eq!(c.matching("1.0.100").unwrap().num, "1.0.219");
        assert_eq!(c.matching("=1.0.100").unwrap().num, "1.0.100");
        assert!(c.matching("3").is_none());
        let f = &c
            .versions
            .iter()
            .find(|p| p.num == "1.0.219")
            .unwrap()
            .features;
        assert_eq!(f, &["derive", "rc", "serde_derive", "std"]);
        let order: Vec<&str> = c.newest_first().iter().map(|p| p.num.as_str()).collect();
        assert_eq!(order, ["2.0.0-alpha.1", "1.0.219", "1.0.100", "1.0.220"]);
    }

    #[test]
    fn fetched_once_cached_and_missing_crates() {
        let c = fake(vec![("se/rd/serde", SERDE)]);
        match c.crate_wait("serde", Duration::from_secs(2)) {
            Lookup::Ready(Some(k)) => assert_eq!(k.versions.len(), 4),
            l => panic!("{l:?}"),
        }
        assert!(matches!(
            c.crate_info("serde", None),
            Lookup::Ready(Some(_))
        ));
        assert_eq!(
            c.crate_wait("nope", Duration::from_secs(2)),
            Lookup::Ready(None)
        );
        let s = parse_search(
            r#"{"crates":[{"name":"serde_json","max_version":"1.0.140","max_stable_version":"1.0.140","description":" JSON "}]}"#,
        );
        assert_eq!(
            s,
            [Found {
                name: "serde_json".into(),
                version: "1.0.140".into(),
                description: "JSON".into()
            }]
        );
    }
}
