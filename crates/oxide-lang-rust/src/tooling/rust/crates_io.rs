//! crates.io for Cargo.toml (D-720): a crate's published versions and
//! their features from the sparse index (`index.crates.io`), and crate
//! names from the API's search, fetched with `curl` off the UI thread (as
//! OxIDE's downloads are, D-463: no C TLS library in the app), under a
//! User-Agent naming OxIDE and its version, at most one API request a
//! second (crates.io's crawler policy) and four fetches at once. Answers
//! are kept in memory and in OxIDE's cache folder (`cache/crates-io/`,
//! a temporary one in snapshots) for an hour; asking for what isn't there
//! yet starts its fetch and says it's pending, and the caller is woken when
//! it comes. Offline (or behind a captive portal answering with a page of
//! its own), an older answer from the cache is used; an answer that isn't
//! the registry's is never kept as "no such crate" (D-728). Names that
//! can't be a crate's (`[A-Za-z0-9_-]`, up to 64) aren't looked up.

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
/// crates.io's data access policy asks for a User-Agent that names the
/// application (contact details are recommended; OxIDE has no public
/// address yet, D-728).
const USER_AGENT: &str = concat!(
    "OxIDE/",
    env!("CARGO_PKG_VERSION"),
    " (Cargo.toml completion and version hints)"
);
/// At most this many fetches at once (D-728).
const MAX_FETCHES: usize = 4;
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

type Job = Box<dyn FnOnce() + Send>;

pub struct Client {
    fetch: Fetch,
    cache: Option<PathBuf>,
    crates: Mutex<HashMap<String, State<Option<Arc<Crate>>>>>,
    searches: Mutex<HashMap<String, State<Arc<Vec<Found>>>>>,
    api_at: Arc<Mutex<Option<Instant>>>,
    /// Fetches waiting, and how many workers run them (D-728).
    jobs: Mutex<(std::collections::VecDeque<Job>, usize)>,
}

/// Whether a name can be a crate's: ASCII letters, digits, `-` and `_`,
/// up to 64 (crates.io's rule; anything else isn't looked up, D-728).
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The sparse index's path for a crate (lower-cased): `1/a`, `2/ab`,
/// `3/a/abc`, `se/rd/serde` (by characters, whatever the name).
pub fn index_path(name: &str) -> String {
    let n = name.to_lowercase();
    let c: Vec<char> = n.chars().collect();
    let part = |r: std::ops::Range<usize>| c[r].iter().collect::<String>();
    match c.len() {
        0 => String::new(),
        1 => format!("1/{n}"),
        2 => format!("2/{n}"),
        3 => format!("3/{}/{n}", part(0..1)),
        _ => format!("{}/{}/{n}", part(0..2), part(2..4)),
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

/// The API's search answer (`None` if it isn't one: a captive portal's
/// page).
pub fn parse_search(text: &str) -> Option<Vec<Found>> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    Some(
        v["crates"]
            .as_array()?
            .iter()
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
            .collect(),
    )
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

/// A key as a file's name: what isn't a letter, digit, `-` or `_`
/// written `%XX`, so different keys never share a file (`serde json`,
/// `serde_json`).
fn file_name(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

/// An answer kept until a retry: a failure's stale copy is trusted for
/// [`RETRY`], then fetched again.
fn until_retry() -> Instant {
    Instant::now()
        .checked_sub(FRESH - RETRY)
        .unwrap_or_else(Instant::now)
}

impl Client {
    pub fn new(fetch: Fetch, cache: Option<PathBuf>) -> Self {
        Self {
            fetch,
            cache,
            crates: Mutex::default(),
            searches: Mutex::default(),
            api_at: Arc::default(),
            jobs: Mutex::default(),
        }
    }

    /// Run a fetch on one of at most [`MAX_FETCHES`] workers.
    fn spawn(&'static self, job: Job) {
        let mut q = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        q.0.push_back(job);
        if q.1 >= MAX_FETCHES {
            return;
        }
        q.1 += 1;
        drop(q);
        let worker = move || {
            loop {
                let job = {
                    let mut q = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
                    match q.0.pop_front() {
                        Some(j) => j,
                        None => {
                            q.1 -= 1;
                            return;
                        }
                    }
                };
                job();
            }
        };
        if std::thread::Builder::new()
            .name("crates-io".into())
            .spawn(worker)
            .is_err()
        {
            self.jobs.lock().unwrap_or_else(|e| e.into_inner()).1 -= 1;
        }
    }

    /// The most fetches that ran at once (tests).
    #[cfg(test)]
    pub fn workers(&self) -> usize {
        self.jobs.lock().unwrap_or_else(|e| e.into_inner()).1
    }

    /// The app's client: `curl`, cached in OxIDE's data folder.
    pub fn shared() -> &'static Client {
        static CLIENT: OnceLock<Client> = OnceLock::new();
        CLIENT.get_or_init(|| {
            Client::new(
                Arc::new(curl),
                oxide_workbench::state::cache_dir().map(|d| d.join("crates-io")),
            )
        })
    }

    /// A kept answer, if it's fresh (or `stale` is fine: offline).
    fn disk(cache: &Option<PathBuf>, kind: &str, key: &str, stale: bool) -> Option<String> {
        let path = cache.as_ref()?.join(kind).join(file_name(key));
        let age = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| SystemTime::now().duration_since(t).ok())?;
        (stale || age < FRESH)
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
        if !valid_name(name) {
            return Lookup::Ready(None);
        }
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
            if let Some(text) = Self::disk(&self.cache, "index", &key, false) {
                let c = parse_index(&text).map(Arc::new);
                map.insert(key, State::Ready(c.clone(), Instant::now()));
                return Lookup::Ready(c);
            }
            map.insert(key.clone(), State::Pending(wake.into_iter().collect()));
        }
        let url = format!("{INDEX}/{}", index_path(&key));
        self.spawn(Box::new(move || {
            let got = (self.fetch)(&url);
            let state = match got {
                // The index's lines, or something else (a portal's
                // page): not kept.
                Ok(Some(text)) => match parse_index(&text) {
                    Some(c) => {
                        Self::keep(&self.cache, "index", &key, &text);
                        State::Ready(Some(Arc::new(c)), Instant::now())
                    }
                    None => State::Failed("not an index answer".into(), Instant::now()),
                },
                Ok(None) => {
                    Self::keep(&self.cache, "index", &key, "");
                    State::Ready(None, Instant::now())
                }
                Err(e) => State::Failed(e, Instant::now()),
            };
            // Offline: an older answer kept, if there's one.
            let state = match state {
                State::Failed(e, t) => match Self::disk(&self.cache, "index", &key, true) {
                    Some(text) if !text.is_empty() => match parse_index(&text) {
                        Some(c) => State::Ready(Some(Arc::new(c)), until_retry()),
                        None => State::Failed(e, t),
                    },
                    _ => State::Failed(e, t),
                },
                s => s,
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
        }));
        Lookup::Pending
    }

    /// Crates whose names match `query`.
    pub fn search(&'static self, query: &str, wake: Option<Wake>) -> Lookup<Arc<Vec<Found>>> {
        if query.trim().is_empty() || query.len() > 64 {
            return Lookup::Ready(Arc::default());
        }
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
            if let Some(found) =
                Self::disk(&self.cache, "search", &key, false).and_then(|t| parse_search(&t))
            {
                let found = Arc::new(found);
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
        self.spawn(Box::new(move || {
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
                Ok(Some(text)) => match parse_search(&text) {
                    Some(found) => {
                        Self::keep(&self.cache, "search", &key, &text);
                        State::Ready(Arc::new(found), Instant::now())
                    }
                    None => State::Failed("not a search answer".into(), Instant::now()),
                },
                Ok(None) => State::Ready(Arc::new(Vec::new()), Instant::now()),
                Err(e) => State::Failed(e, Instant::now()),
            };
            let state = match state {
                State::Failed(e, t) => match Self::disk(&self.cache, "search", &key, true)
                    .and_then(|t| parse_search(&t))
                {
                    Some(found) => State::Ready(Arc::new(found), until_retry()),
                    None => State::Failed(e, t),
                },
                s => s,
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
        }));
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

    /// D-728: names that can't be a crate's aren't looked up (the review's
    /// `café` panicked slicing bytes), and the index path is by
    /// characters whatever it's given.
    #[test]
    fn names_are_checked_before_any_lookup() {
        assert_eq!(index_path("café"), "ca/fé/café");
        assert_eq!(index_path("éa"), "2/éa");
        assert!(valid_name("serde_json") && valid_name("md-5"));
        assert!(!valid_name("café") && !valid_name("") && !valid_name("a b"));
        let c = fake(vec![]);
        assert_eq!(c.crate_info("café", None), Lookup::Ready(None));
        assert_eq!(c.crate_info("\u{e9}a", None), Lookup::Ready(None));
        // Different keys, different files.
        assert_ne!(file_name("serde json"), file_name("serde_json"));
        assert_eq!(file_name("serde_json"), "serde_json");
    }

    /// D-728: offline, an older answer is used; a captive portal's page
    /// (HTML with a 200) is never kept as "no such crate".
    #[test]
    fn offline_and_portal_answers() {
        let dir = std::env::temp_dir().join(format!("oxide-crates-io-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // A portal: HTML for everything.
        let portal: Fetch = Arc::new(|_: &str| Ok(Some("<html>Log in</html>".into())));
        let c: &'static Client = Box::leak(Box::new(Client::new(portal, Some(dir.clone()))));
        assert!(matches!(
            c.crate_wait("serde", Duration::from_secs(2)),
            Lookup::Failed(_)
        ));
        assert!(!dir.join("index").join("serde").exists());
        assert!(matches!(
            c.search_wait("serde", Duration::from_secs(2)),
            Lookup::Failed(_)
        ));
        // A stale copy, an hour old and more, then offline: it's used.
        std::fs::create_dir_all(dir.join("index")).unwrap();
        let kept = dir.join("index").join("serde");
        std::fs::write(&kept, SERDE).unwrap();
        let old = SystemTime::now() - Duration::from_secs(7200);
        std::fs::File::options()
            .write(true)
            .open(&kept)
            .unwrap()
            .set_modified(old)
            .unwrap();
        let offline: Fetch = Arc::new(|_: &str| Err("Could not resolve host".into()));
        let c: &'static Client = Box::leak(Box::new(Client::new(offline, Some(dir.clone()))));
        match c.crate_wait("serde", Duration::from_secs(2)) {
            Lookup::Ready(Some(k)) => assert_eq!(k.versions.len(), 4),
            l => panic!("{l:?}"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// D-728: a hundred dependencies ask at once; at most four fetches
    /// run.
    #[test]
    fn fetches_are_capped() {
        let running = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let most = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (r, m) = (running.clone(), most.clone());
        let fetch: Fetch = Arc::new(move |_: &str| {
            use std::sync::atomic::Ordering::SeqCst;
            let now = r.fetch_add(1, SeqCst) + 1;
            m.fetch_max(now, SeqCst);
            std::thread::sleep(Duration::from_millis(5));
            r.fetch_sub(1, SeqCst);
            Ok(None)
        });
        let c: &'static Client = Box::leak(Box::new(Client::new(fetch, None)));
        for i in 0..100 {
            c.crate_info(&format!("crate{i}"), None);
        }
        assert!(c.workers() <= MAX_FETCHES);
        for i in 0..100 {
            assert_eq!(
                c.crate_wait(&format!("crate{i}"), Duration::from_secs(10)),
                Lookup::Ready(None)
            );
        }
        let most = most.load(std::sync::atomic::Ordering::SeqCst);
        assert!((1..=MAX_FETCHES).contains(&most), "{most}");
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
        )
        .unwrap();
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
