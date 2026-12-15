//! The agent registry (S11, D-695), as JetBrains' IDEs use it: the ACP
//! registry's catalogue of agents (`registry.json`, from the Agent Client
//! Protocol's CDN, or an organization's own at another address), browsed
//! in Settings ▸ Tools ▸ AI Agents ▸ Agent Registry, each installed,
//! updated or removed from there.
//!
//! - **Fetching** runs on a worker through OxIDE's HTTP client
//!   (`oxide-net`, D-767), as the servers' downloads do (D-463): a plain
//!   GET of the catalogue and the archives,
//!   with nothing about the user in it, over HTTPS only (redirects too;
//!   D-707). A catalogue read from a local file may name local archives.
//! - **Installing** follows the entry's distribution: a **binary** for
//!   this machine is downloaded, checked against its SHA-256 when the
//!   registry gives one (when it doesn't, the user is asked first), and
//!   unpacked into OxIDE's data folder (`agents/<id>/<version>/`): a zip,
//!   a tar (gzip or bzip2) or a lone program; an **npx** package is
//!   installed there with `npm install` (its version pinned, so it starts
//!   without a download); a **uvx** one runs through `uvx` with its pinned
//!   version. What's installed is recorded beside it
//!   (`agents/<id>/installed.json`). An id, a version or a program's path
//!   that could reach outside its folder is refused (D-707).
//! - **The runners** (`npm`, `uvx`) are the ACP registry's distribution
//!   kinds, the same for every agent, not a language's tooling: the
//!   platform runs them here, deliberately (D-708).
//! - **Agents:** each installed one is an agent like the built-in ones
//!   (on in Settings ▸ Tools ▸ AI Agents, new sessions, the + menu), its
//!   command the installed program. An update installs the new version
//!   and the agent starts it from its next session.
//!
//! Nothing here names an agent.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use crate::agents::AgentCommand;

/// The ACP registry's catalogue.
pub const DEFAULT_URL: &str =
    "https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json";
/// Where the catalogue is read from (an organization's own, if set).
pub const URL_KEY: &str = "agents.registry_url";
/// Registry agents' ids in OxIDE: `acp-<their id>`.
pub const ID_PREFIX: &str = "acp-";

/// How an agent is distributed.
#[derive(Clone, Debug, PartialEq)]
pub enum Dist {
    /// An archive for this machine: its URL, the program in it, its
    /// arguments and environment, and its SHA-256 if given.
    Binary {
        archive: String,
        cmd: String,
        args: Vec<String>,
        env: Vec<(String, String)>,
        sha256: Option<String>,
    },
    /// An npm package (`name@version`), run with these arguments.
    Npx {
        package: String,
        args: Vec<String>,
        env: Vec<(String, String)>,
    },
    /// A Python package run through `uvx`.
    Uvx {
        package: String,
        args: Vec<String>,
        env: Vec<(String, String)>,
    },
    /// None for this machine.
    Unavailable,
}

impl Dist {
    pub fn kind(&self) -> &'static str {
        match self {
            Dist::Binary { .. } => "binary",
            Dist::Npx { .. } => "npm",
            Dist::Uvx { .. } => "uv",
            Dist::Unavailable => "unavailable",
        }
    }
}

/// An agent in the catalogue.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub authors: Vec<String>,
    pub license: String,
    pub website: String,
    pub dist: Dist,
}

/// This machine's key in a binary distribution: `darwin-aarch64` and so
/// on.
pub fn platform_key() -> String {
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        o => o,
    };
    let arch = match std::env::consts::ARCH {
        "arm64" => "aarch64",
        a => a,
    };
    format!("{os}-{arch}")
}

fn env_of(v: &Value) -> Vec<(String, String)> {
    v.as_object()
        .map(|o| {
            o.iter()
                .map(|(k, x)| (k.clone(), x.as_str().unwrap_or("").to_string()))
                .collect()
        })
        .unwrap_or_default()
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Read the catalogue, for machine `platform` (as [`platform_key`]).
pub fn parse(text: &str, platform: &str) -> Result<Vec<Entry>, String> {
    let v: Value =
        serde_json::from_str(text).map_err(|e| format!("the registry isn't JSON: {e}"))?;
    let agents = v["agents"]
        .as_array()
        .ok_or("the registry lists no agents")?;
    let mut out: Vec<Entry> = agents
        .iter()
        .filter_map(|a| {
            let d = &a["distribution"];
            let bin = &d["binary"][platform];
            let dist = if bin.is_object() {
                Dist::Binary {
                    archive: bin["archive"].as_str()?.to_string(),
                    cmd: bin["cmd"].as_str()?.to_string(),
                    args: strings(&bin["args"]),
                    env: env_of(&bin["env"]),
                    sha256: bin["sha256"].as_str().map(str::to_string),
                }
            } else if d["npx"].is_object() {
                Dist::Npx {
                    package: d["npx"]["package"].as_str()?.to_string(),
                    args: strings(&d["npx"]["args"]),
                    env: env_of(&d["npx"]["env"]),
                }
            } else if d["uvx"].is_object() {
                Dist::Uvx {
                    package: d["uvx"]["package"].as_str()?.to_string(),
                    args: strings(&d["uvx"]["args"]),
                    env: env_of(&d["uvx"]["env"]),
                }
            } else {
                Dist::Unavailable
            };
            Some(Entry {
                id: a["id"].as_str()?.to_string(),
                name: a["name"].as_str().unwrap_or("?").to_string(),
                version: a["version"].as_str().unwrap_or("").to_string(),
                description: a["description"].as_str().unwrap_or("").to_string(),
                authors: strings(&a["authors"]),
                license: a["license"].as_str().unwrap_or("").to_string(),
                website: a["website"]
                    .as_str()
                    .or(a["repository"].as_str())
                    .unwrap_or("")
                    .to_string(),
                dist,
            })
        })
        .collect();
    out.sort_by_key(|e| e.name.to_lowercase());
    Ok(out)
}

/// An installed agent.
#[derive(Clone, Debug, PartialEq)]
pub struct Installed {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    /// How it runs: a program (absolute, or a name such as `uvx`) and its
    /// arguments and environment.
    pub program: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

impl Installed {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id, "name": self.name, "version": self.version,
            "description": self.description, "program": self.program,
            "args": self.args,
            "env": self.env.iter().map(|(k, v)| (k.clone(), Value::String(v.clone()))).collect::<serde_json::Map<_, _>>(),
        })
    }

    fn from_json(v: &Value) -> Option<Self> {
        Some(Self {
            id: v["id"].as_str()?.to_string(),
            name: v["name"].as_str()?.to_string(),
            version: v["version"].as_str().unwrap_or("").to_string(),
            description: v["description"].as_str().unwrap_or("").to_string(),
            program: v["program"].as_str()?.to_string(),
            args: strings(&v["args"]),
            env: env_of(&v["env"]),
        })
    }

    /// How to start it.
    pub fn command(&self) -> Result<AgentCommand, String> {
        let path = if Path::new(&self.program).is_absolute() {
            let p = PathBuf::from(&self.program);
            if !p.is_file() {
                return Err(format!("{} is missing: install it again", p.display()));
            }
            p
        } else {
            crate::agents::find_program(&self.program)
                .ok_or_else(|| format!("needs {} to run it", self.program))?
        };
        let args: Vec<&str> = self.args.iter().map(String::as_str).collect();
        let mut c = crate::agents::command_at(&path, &args);
        c.env.extend(self.env.iter().cloned());
        Ok(c)
    }
}

/// Where registry agents are installed: `agents/` in the data folder.
pub fn agents_dir() -> Option<PathBuf> {
    crate::state::data_dir().map(|d| d.join("agents"))
}

/// The agents installed in `dir`.
pub fn installed_in(dir: &Path) -> Vec<Installed> {
    let mut out: Vec<Installed> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let t = std::fs::read_to_string(e.path().join("installed.json")).ok()?;
            Installed::from_json(&serde_json::from_str(&t).ok()?)
        })
        .collect();
    out.sort_by_key(|i| i.name.to_lowercase());
    out
}

/// Whether `s` is a safe name for a folder of its own (an id, a
/// version): not empty, no separator, not `.`-led (so not `.` or `..`),
/// no control characters, not too long (D-707).
pub fn safe_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && !s.starts_with('.')
        && !s.contains(['/', '\\', ':'])
        && !s.contains("..")
        && !s.chars().any(char::is_control)
}

/// The program a binary distribution's `cmd` names in `at`: a relative
/// path with no `..`, found in `at` or in its one top folder, and after
/// links still inside `at` (D-707).
pub fn program_in(at: &Path, cmd: &str) -> Result<PathBuf, String> {
    use std::path::Component;
    let rel = Path::new(cmd.trim_start_matches("./"));
    let plain = !cmd.is_empty()
        && rel
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
    if !plain {
        return Err(format!("the registry names an odd program ({cmd})"));
    }
    let mut program = at.join(rel);
    // An archive with one folder at the top: the program in it.
    if !program.is_file()
        && let Some(inner) = std::fs::read_dir(at)
            .into_iter()
            .flatten()
            .flatten()
            .map(|d| d.path().join(rel))
            .find(|p| p.is_file())
    {
        program = inner;
    }
    if !program.is_file() {
        return Err(format!("the archive has no {cmd}"));
    }
    let real = std::fs::canonicalize(&program).map_err(|e| e.to_string())?;
    let home = std::fs::canonicalize(at).map_err(|e| e.to_string())?;
    if !real.starts_with(&home) {
        return Err(format!("{cmd} leads out of the agent's folder"));
    }
    Ok(real)
}

/// Remove an installed agent (its folder).
pub fn remove(dir: &Path, id: &str) -> Result<(), String> {
    if !safe_name(id) {
        return Err("not one of OxIDE's agents".into());
    }
    let d = dir.join(id);
    if std::fs::symlink_metadata(&d).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err("not one of OxIDE's agents".into());
    }
    std::fs::remove_dir_all(&d).map_err(|e| e.to_string())
}

/// `url`'s request: over HTTPS only, redirects too (D-707), a file too if
/// `local` (a catalogue read from a file may name local files), ten
/// minutes at most.
fn request(url: &str, local: bool) -> oxide_net::Request {
    crate::downloads::download(url)
        .https_only(true)
        .allow_file(local)
        .timeout(Some(std::time::Duration::from_secs(600)))
}

/// The catalogue at `url` (over HTTPS; 16 MB at most).
fn get(url: &str) -> Result<Vec<u8>, String> {
    request(url, false)
        .timeout(Some(std::time::Duration::from_secs(60)))
        .max_bytes(16 << 20)
        .bytes()
        .map_err(|e| format!("asking {url} failed: {e}"))
}

/// Install `e` into `dir` (on a worker): its program in
/// `dir/<id>/<version>/`, recorded in `dir/<id>/installed.json`. `local`:
/// the catalogue came from a file, and its archives may too.
pub fn install(e: &Entry, dir: &Path, local: bool) -> Result<Installed, String> {
    if !safe_name(&e.id) || !safe_name(&e.version) {
        return Err("the registry's entry has an odd id or version".into());
    }
    let home = dir.join(&e.id);
    let at = home.join(&e.version);
    let (program, args, env) = match &e.dist {
        Dist::Unavailable => return Err("it has no build for this computer".into()),
        Dist::Binary {
            archive,
            cmd,
            args,
            env,
            sha256,
        } => {
            std::fs::create_dir_all(&home).map_err(|x| x.to_string())?;
            let file = home.join(format!("{}.download", e.version));
            request(archive, local)
                .download(&file, &mut |_| {})
                .map_err(|x| format!("downloading {archive} failed: {x}"))?;
            if let Some(want) = sha256 {
                let got = crate::downloads::sha256(&file)?;
                if !got.eq_ignore_ascii_case(want) {
                    let _ = std::fs::remove_file(&file);
                    return Err(format!(
                        "the download didn't match its checksum (got {got})"
                    ));
                }
            }
            let staging = home.join(format!("{}.unpacking", e.version));
            let _ = std::fs::remove_dir_all(&staging);
            // An archive, or the program itself (named as `cmd` says).
            let unpacked = if crate::downloads::is_archive(&file, archive) {
                crate::downloads::unpack(&file, archive, &staging)
            } else {
                let name = Path::new(cmd.trim_start_matches("./"))
                    .file_name()
                    .map(|n| n.to_os_string())
                    .ok_or_else(|| format!("the registry names an odd program ({cmd})"));
                name.and_then(|n| {
                    std::fs::create_dir_all(&staging).map_err(|x| x.to_string())?;
                    std::fs::copy(&file, staging.join(n))
                        .map(|_| ())
                        .map_err(|x| x.to_string())
                })
            };
            let _ = std::fs::remove_file(&file);
            unpacked?;
            let _ = std::fs::remove_dir_all(&at);
            std::fs::rename(&staging, &at).map_err(|x| x.to_string())?;
            let program = match program_in(&at, cmd) {
                Ok(p) => p,
                Err(x) => {
                    let _ = std::fs::remove_dir_all(&at);
                    return Err(x);
                }
            };
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755));
            }
            (program.display().to_string(), args.clone(), env.clone())
        }
        Dist::Npx { package, args, env } => {
            let npm =
                crate::agents::find_program("npm").ok_or("it needs Node.js (npm) to install it")?;
            std::fs::create_dir_all(&at).map_err(|x| x.to_string())?;
            let out = std::process::Command::new(&npm)
                .args(["install", "--no-audit", "--no-fund", "--prefix"])
                .arg(&at)
                .arg(package)
                .env("PATH", path_with(npm.parent()))
                .stdin(std::process::Stdio::null())
                .output()
                .map_err(|x| format!("can't run npm: {x}"))?;
            if !out.status.success() {
                return Err(format!(
                    "npm install failed: {}",
                    String::from_utf8_lossy(&out.stderr)
                        .lines()
                        .last()
                        .unwrap_or("")
                        .trim()
                ));
            }
            let program = npm_bin(&at, package).ok_or("the package has no program to run")?;
            (program.display().to_string(), args.clone(), env.clone())
        }
        Dist::Uvx { package, args, env } => {
            crate::agents::find_program("uvx").ok_or("it needs uv (uvx) to run it")?;
            std::fs::create_dir_all(&at).map_err(|x| x.to_string())?;
            let mut all = vec![package.clone()];
            all.extend(args.iter().cloned());
            ("uvx".to_string(), all, env.clone())
        }
    };
    let i = Installed {
        id: e.id.clone(),
        name: e.name.clone(),
        version: e.version.clone(),
        description: e.description.clone(),
        program,
        args,
        env,
    };
    std::fs::write(
        home.join("installed.json"),
        serde_json::to_string_pretty(&i.to_json()).unwrap_or_default(),
    )
    .map_err(|x| x.to_string())?;
    // Older versions go (folders only, not links: never anything else).
    for old in std::fs::read_dir(&home).into_iter().flatten().flatten() {
        let p = old.path();
        if old.file_type().is_ok_and(|t| t.is_dir()) && p != at {
            let _ = std::fs::remove_dir_all(p);
        }
    }
    Ok(i)
}

/// `PATH` with `first` before it (npm finds its `node`).
fn path_with(first: Option<&Path>) -> std::ffi::OsString {
    let mut dirs: Vec<PathBuf> = first.map(Path::to_path_buf).into_iter().collect();
    if let Some(p) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&p));
    }
    std::env::join_paths(dirs).unwrap_or_default()
}

/// The program an installed npm package gives (`package.json`'s `bin`).
fn npm_bin(prefix: &Path, package: &str) -> Option<PathBuf> {
    // `@scope/name@1.2` → `@scope/name`.
    let name = match package.rfind('@') {
        Some(i) if i > 0 => &package[..i],
        _ => package,
    };
    let pj: Value = serde_json::from_str(
        &std::fs::read_to_string(prefix.join("node_modules").join(name).join("package.json"))
            .ok()?,
    )
    .ok()?;
    let bin = match &pj["bin"] {
        Value::String(_) => name.rsplit('/').next()?.to_string(),
        Value::Object(o) => o.keys().next()?.clone(),
        _ => return None,
    };
    let p = prefix.join("node_modules/.bin").join(if cfg!(windows) {
        format!("{bin}.cmd")
    } else {
        bin
    });
    p.exists().then_some(p)
}

/// An install's (or removal's) progress.
#[derive(Clone, Debug, PartialEq)]
pub enum Job {
    Running,
    Removing,
    Failed(String),
}

#[derive(Default)]
struct State {
    listing: Option<Result<Vec<Entry>, String>>,
    /// The catalogue came from a local file (its archives may too).
    local: bool,
    loading: bool,
    jobs: HashMap<String, Job>,
    /// Bumped as anything changes (the page redraws).
    generation: u64,
    /// Installs finished since the workbench last asked.
    finished: bool,
    /// What's installed, read at a generation (not from disk each frame).
    installed: Option<(u64, Vec<Installed>)>,
    /// A removal's outcome, for the page to say.
    said: Option<(String, bool)>,
}

/// The catalogue as fetched, and installs under way; shared with workers.
#[derive(Clone, Default)]
pub struct Registry {
    state: Arc<Mutex<State>>,
    /// Where agents are installed (`None`: no data folder).
    pub dir: Option<PathBuf>,
}

impl Registry {
    pub fn new(dir: Option<PathBuf>) -> Self {
        Self {
            state: Arc::default(),
            dir,
        }
    }

    /// What's installed: read from disk once per generation (an install
    /// or a removal bumps it).
    pub fn installed(&self) -> Vec<Installed> {
        let Some(dir) = self.dir.as_deref() else {
            return Vec::new();
        };
        let Ok(mut s) = self.state.lock() else {
            return installed_in(dir);
        };
        let generation = s.generation;
        match &s.installed {
            Some((g, list)) if *g == generation => list.clone(),
            _ => {
                let list = installed_in(dir);
                s.installed = Some((generation, list.clone()));
                list
            }
        }
    }

    /// A removal's outcome since the last call.
    pub fn take_said(&self) -> Option<(String, bool)> {
        self.state.lock().ok()?.said.take()
    }

    pub fn generation(&self) -> u64 {
        self.state.lock().map_or(0, |s| s.generation)
    }

    pub fn listing(&self) -> Option<Result<Vec<Entry>, String>> {
        self.state.lock().ok()?.listing.clone()
    }

    pub fn loading(&self) -> bool {
        self.state.lock().is_ok_and(|s| s.loading)
    }

    pub fn job(&self, id: &str) -> Option<Job> {
        self.state.lock().ok()?.jobs.get(id).cloned()
    }

    /// Installs finished since the last call.
    pub fn take_finished(&self) -> bool {
        self.state
            .lock()
            .is_ok_and(|mut s| std::mem::take(&mut s.finished))
    }

    /// Fetch the catalogue from `url` on a worker.
    pub fn refresh(&self, url: &str, wake: impl Fn() + Send + 'static) {
        {
            let Ok(mut s) = self.state.lock() else { return };
            if s.loading {
                return;
            }
            s.loading = true;
            s.generation += 1;
        }
        let (state, url) = (self.state.clone(), url.to_string());
        std::thread::spawn(move || {
            let local = url.starts_with("file://");
            let r = if let Some(p) = url.strip_prefix("file://") {
                std::fs::read_to_string(p).map_err(|e| e.to_string())
            } else {
                get(&url).map(|b| String::from_utf8_lossy(&b).into_owned())
            }
            .and_then(|t| parse(&t, &platform_key()));
            if let Ok(mut s) = state.lock() {
                s.listing = Some(r);
                s.local = local;
                s.loading = false;
                s.generation += 1;
            }
            wake();
        });
    }

    /// Install (or update) `e` on a worker.
    pub fn install(&self, e: &Entry, wake: impl Fn() + Send + 'static) {
        let Some(dir) = self.dir.clone() else { return };
        let local = {
            let Ok(mut s) = self.state.lock() else { return };
            if matches!(s.jobs.get(&e.id), Some(Job::Running | Job::Removing)) {
                return;
            }
            s.jobs.insert(e.id.clone(), Job::Running);
            s.generation += 1;
            s.local
        };
        let (state, e) = (self.state.clone(), e.clone());
        std::thread::spawn(move || {
            let r = install(&e, &dir, local);
            if let Ok(mut s) = state.lock() {
                match r {
                    Ok(_) => {
                        s.jobs.remove(&e.id);
                        s.finished = true;
                    }
                    Err(x) => {
                        s.jobs.insert(e.id.clone(), Job::Failed(x));
                    }
                }
                s.generation += 1;
            }
            wake();
        });
    }

    /// Remove an installed agent, on a worker (a big folder takes a
    /// while; D-709). Its outcome is said through [`take_said`].
    pub fn remove(&self, id: &str, wake: impl Fn() + Send + 'static) {
        let Some(dir) = self.dir.clone() else {
            if let Ok(mut s) = self.state.lock() {
                s.said = Some((
                    format!("Couldn't remove {id}: there's no data folder"),
                    true,
                ));
                s.generation += 1;
            }
            return;
        };
        {
            let Ok(mut s) = self.state.lock() else { return };
            if matches!(s.jobs.get(id), Some(Job::Running | Job::Removing)) {
                return;
            }
            s.jobs.insert(id.to_string(), Job::Removing);
            s.generation += 1;
        }
        let (state, id) = (self.state.clone(), id.to_string());
        std::thread::spawn(move || {
            let r = remove(&dir, &id);
            if let Ok(mut s) = state.lock() {
                s.jobs.remove(&id);
                s.said = Some(match r {
                    Ok(()) => (format!("Removed {id}."), false),
                    Err(e) => (format!("Couldn't remove {id}: {e}"), true),
                });
                s.generation += 1;
                s.finished = true;
            }
            wake();
        });
    }
}

/// An installed agent as an agent contribution (`acp-<id>`).
pub fn contribution(i: &Installed) -> crate::agents::AgentContribution {
    let id: &'static str = Box::leak(format!("{ID_PREFIX}{}", i.id).into_boxed_str());
    crate::agents::AgentContribution {
        id,
        name: i.name.clone(),
        icon: Some(oxide_ui::icons::tool_window_agents().clone()),
        command: i.command(),
        resolve: None,
        default_enabled: true,
        limits: None,
        subagents: None,
        turn_end: None,
        tasks: None,
        mcp_client: None,
        skills: None,
        api_key_env: None,
        terminal: None,
        phone_modes: &[],
        phone_modes_ask_less: &[],
    }
}

impl crate::Workbench {
    /// Installed registry agents not yet among the agents added (D-695),
    /// and those updated or removed given their new commands.
    pub(crate) fn add_registry_agents(&mut self) {
        let installed = self.registry.installed();
        let mut defs = Vec::new();
        for i in &installed {
            let id = format!("{ID_PREFIX}{}", i.id);
            if self.agents.index_of(&id).is_some() {
                self.agents.set_command(&id, &i.name, i.command());
                continue;
            }
            let c = contribution(i);
            defs.push(
                crate::settings::SettingDef::bool(
                    Box::leak(crate::agents::enabled_key(c.id).into_boxed_str()),
                    Box::leak(format!("Enable {}", c.name).into_boxed_str()),
                    crate::agents::SETTINGS_PAGE,
                    true,
                )
                .section("Agents"),
            );
            self.agents.add_agent(c);
        }
        // Removed: they can't start any more.
        let ids: Vec<String> = self
            .agents
            .contributions()
            .iter()
            .map(|a| a.id.to_string())
            .filter(|id| id.starts_with(ID_PREFIX))
            .collect();
        for id in ids {
            if !installed
                .iter()
                .any(|i| format!("{ID_PREFIX}{}", i.id) == id)
            {
                let name = self
                    .agents
                    .contributions()
                    .iter()
                    .find(|a| a.id == id)
                    .map(|a| a.name.clone())
                    .unwrap_or_default();
                self.agents.set_command(
                    &id,
                    &name,
                    Err("removed: install it again from the Agent Registry".into()),
                );
            }
        }
        if !defs.is_empty() {
            self.settings.declare(defs);
            let settings = &self.settings;
            self.agents
                .set_enabled(|id| settings.bool(&crate::agents::enabled_key(id)));
        }
    }

    /// Installs finished on a worker: their agents added (each frame).
    pub(crate) fn run_registry(&mut self) {
        if self.registry.take_finished() {
            self.add_registry_agents();
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Req {
    Refresh,
    Install(String),
    Remove(String),
    Filter(String),
    Url(String),
    Open(String),
}

/// Settings ▸ Tools ▸ AI Agents ▸ Agent Registry: the catalogue, each
/// agent with Install, Update or Remove.
/// What the page last showed: the registry's generation, the filter,
/// the status and how many are installed.
type Shown = (u64, String, Option<(String, bool)>, usize);

pub struct RegistryPage {
    parent: WidgetId,
    draft: crate::settings_dialog::Draft,
    reqs: std::rc::Rc<std::cell::RefCell<Vec<Req>>>,
    filter: String,
    status: Option<(String, bool)>,
    shown: Option<Shown>,
    list: Option<WidgetId>,
    asked: bool,
    /// Installing a download with no checksum: the question and the
    /// entry (D-707).
    unchecked: Option<(WidgetId, Choice, Entry)>,
}

/// A dialog's answer, when given.
type Choice = std::rc::Rc<std::cell::Cell<Option<usize>>>;

/// Whether `e` is a download the registry gives no checksum for.
pub fn unchecked(e: &Entry) -> bool {
    matches!(&e.dist, Dist::Binary { sha256, .. } if sha256.as_deref().is_none_or(|s| s.trim().is_empty()))
}

use oxide_ui::kit::widgets::{Button, ButtonSize, Label, Panel, SearchField, TextField};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::theme;

use crate::mcp_pages::{body, note, row, section, spacer};

impl RegistryPage {
    pub fn build(
        tree: &mut WidgetTree,
        parent: WidgetId,
        draft: crate::settings_dialog::Draft,
        registry: &Registry,
    ) -> Self {
        let mut p = Self {
            parent,
            draft,
            reqs: Default::default(),
            filter: String::new(),
            status: None,
            shown: None,
            list: None,
            asked: false,
            unchecked: None,
        };
        p.rebuild(tree, registry);
        p
    }

    fn url(&self) -> String {
        let u = self.draft.0.borrow().text(URL_KEY);
        if u.trim().is_empty() {
            DEFAULT_URL.into()
        } else {
            u.trim().to_string()
        }
    }

    fn rebuild(&mut self, tree: &mut WidgetTree, registry: &Registry) {
        for c in tree.children(self.parent).to_vec() {
            tree.remove(c);
        }
        let b = body(tree, self.parent);
        note(
            tree,
            b,
            "Agents that speak the Agent Client Protocol, from the ACP registry (or your organization's). An installed agent is kept in OxIDE's data folder and shows with the others: turn it on or off on the AI Agents page.",
            false,
        );
        let url_row = tree.add_child(b, Panel::new(row(8.0)));
        tree.add_child(url_row, Label::new("Registry:").color(theme::UI_TEXT_LABEL));
        let r = self.reqs.clone();
        let mut f = TextField::new(DEFAULT_URL).width(470.0);
        f.set_text(self.draft.0.borrow().text(URL_KEY));
        tree.add_child(
            url_row,
            f.on_change(move |_, t| r.borrow_mut().push(Req::Url(t.to_string()))),
        );
        let r = self.reqs.clone();
        tree.add_child(
            url_row,
            Button::new("Refresh")
                .size(ButtonSize::Compact)
                .outlined()
                .loading(registry.loading())
                .on_click(move |_| r.borrow_mut().push(Req::Refresh)),
        );
        let r = self.reqs.clone();
        let mut search = SearchField::new("Search agents");
        search.set_text(&self.filter);
        tree.add_child(
            b,
            search.on_change(move |_, t| r.borrow_mut().push(Req::Filter(t.to_string()))),
        );
        let list = tree.add_child(b, Panel::new(crate::mcp_pages::column(8.0)));
        self.list = Some(list);
        self.fill(tree, list, registry);
    }

    /// The agents: installed ones first, then the catalogue's.
    fn fill(&mut self, tree: &mut WidgetTree, list: WidgetId, registry: &Registry) {
        for c in tree.children(list).to_vec() {
            tree.remove(c);
        }
        let installed = registry.installed();
        let listing = registry.listing();
        self.shown = Some((
            registry.generation(),
            self.filter.clone(),
            self.status.clone(),
            installed.len(),
        ));
        if let Some((t, e)) = &self.status {
            note(tree, list, t, *e);
        }
        let entries: Vec<Entry> = match &listing {
            Some(Ok(v)) => v.clone(),
            Some(Err(e)) => {
                note(
                    tree,
                    list,
                    &format!("Couldn't read the registry: {e}"),
                    true,
                );
                Vec::new()
            }
            None if registry.loading() => {
                note(tree, list, "Loading the registry…", false);
                Vec::new()
            }
            None => Vec::new(),
        };
        let f = self.filter.to_lowercase();
        let matches = |name: &str, desc: &str| {
            f.is_empty() || name.to_lowercase().contains(&f) || desc.to_lowercase().contains(&f)
        };
        if !installed.is_empty() {
            section(tree, list, "Installed");
        }
        for i in installed
            .iter()
            .filter(|i| matches(&i.name, &i.description))
        {
            let latest = entries.iter().find(|e| e.id == i.id);
            self.card(
                tree,
                list,
                &i.name,
                &i.description,
                Some(i),
                latest,
                registry,
            );
        }
        if !entries.is_empty() {
            section(tree, list, &format!("Available ({})", entries.len()));
        }
        for e in entries
            .iter()
            .filter(|e| !installed.iter().any(|i| i.id == e.id))
            .filter(|e| matches(&e.name, &e.description))
        {
            self.card(tree, list, &e.name, &e.description, None, Some(e), registry);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn card(
        &self,
        tree: &mut WidgetTree,
        list: WidgetId,
        name: &str,
        description: &str,
        installed: Option<&Installed>,
        entry: Option<&Entry>,
        registry: &Registry,
    ) {
        let card = tree.add_child(
            list,
            Panel::new(oxide_ui::kit::taffy::Style {
                padding: oxide_ui::kit::taffy::Rect {
                    left: oxide_ui::kit::taffy::LengthPercentage::length(12.0),
                    right: oxide_ui::kit::taffy::LengthPercentage::length(12.0),
                    top: oxide_ui::kit::taffy::LengthPercentage::length(8.0),
                    bottom: oxide_ui::kit::taffy::LengthPercentage::length(8.0),
                },
                ..crate::mcp_pages::column(4.0)
            })
            .background(theme::CARD)
            .rounded(8.0),
        );
        let head = tree.add_child(card, Panel::new(row(8.0)));
        tree.add_child(head, Label::new(name).bold());
        let version = match (installed, entry) {
            (Some(i), _) => i.version.clone(),
            (None, Some(e)) => e.version.clone(),
            _ => String::new(),
        };
        tree.add_child(head, Label::new(version).color(theme::UI_TEXT_SECONDARY));
        if let Some(e) = entry {
            tree.add_child(
                head,
                Label::new(e.dist.kind())
                    .size(11.0)
                    .color(theme::UI_TEXT_SUBTLE),
            );
        }
        tree.add_child(head, spacer());
        let id = installed
            .map(|i| i.id.clone())
            .or(entry.map(|e| e.id.clone()))
            .unwrap_or_default();
        let job = registry.job(&id);
        let running = job == Some(Job::Running);
        let r = self.reqs.clone();
        let button = |tree: &mut WidgetTree, title: &str, req: Req, outlined: bool| {
            let r = r.clone();
            let mut b = Button::new(title)
                .size(ButtonSize::Compact)
                .loading(running && !outlined)
                .on_click(move |_| r.borrow_mut().push(req.clone()));
            if outlined {
                b = b.outlined();
            }
            tree.add_child(head, b);
        };
        match (installed, entry) {
            (Some(i), Some(e)) if e.version != i.version && e.dist != Dist::Unavailable => {
                button(
                    tree,
                    &format!("Update to {}", e.version),
                    Req::Install(e.id.clone()),
                    false,
                );
                button(tree, "Remove", Req::Remove(i.id.clone()), true);
            }
            (Some(i), _) => button(tree, "Remove", Req::Remove(i.id.clone()), true),
            (None, Some(e)) if e.dist == Dist::Unavailable => {
                tree.add_child(
                    head,
                    Label::new("Not for this computer").color(theme::UI_TEXT_SECONDARY),
                );
            }
            (None, Some(e)) => button(tree, "Install", Req::Install(e.id.clone()), false),
            (None, None) => {}
        }
        if let Some(e) = entry
            && !e.website.is_empty()
        {
            button(tree, "Website", Req::Open(e.website.clone()), true);
        }
        if !description.is_empty() {
            tree.add_child(
                card,
                Label::new(description)
                    .elide()
                    .color(theme::UI_TEXT_SECONDARY),
            );
        }
        if let Some(e) = entry
            && installed.is_none_or(|i| i.version != e.version)
            && unchecked(e)
        {
            tree.add_child(
                card,
                Label::new("The registry gives no checksum for its download: it can't be checked.")
                    .size(11.0)
                    .elide()
                    .color(theme::WARNING),
            );
        }
        if let Some(e) = entry {
            let by = [e.authors.join(", "), e.license.clone()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
            if !by.is_empty() {
                tree.add_child(
                    card,
                    Label::new(by)
                        .size(11.0)
                        .elide()
                        .color(theme::UI_TEXT_SUBTLE),
                );
            }
        }
        match job {
            Some(Job::Running) => {
                tree.add_child(
                    card,
                    Label::new("Installing…").color(theme::UI_TEXT_SECONDARY),
                );
            }
            Some(Job::Removing) => {
                tree.add_child(
                    card,
                    Label::new("Removing…").color(theme::UI_TEXT_SECONDARY),
                );
            }
            Some(Job::Failed(x)) => {
                tree.add_child(
                    card,
                    Label::new(format!("Couldn't install it: {x}"))
                        .elide()
                        .color(theme::ERROR_TEXT),
                );
            }
            None => {}
        }
    }

    /// Each frame while it shows; whether agents were installed or removed.
    pub fn sync(
        &mut self,
        tree: &mut WidgetTree,
        registry: &mut Registry,
        wake: impl Fn() + Send + Clone + 'static,
    ) -> bool {
        if !self.asked {
            self.asked = true;
            if registry.listing().is_none() {
                registry.refresh(&self.url(), wake.clone());
            }
        }
        let mut changed = false;
        // A download with no checksum: installed only if the user says so.
        if let Some((overlay, choice, _)) = &self.unchecked {
            let (overlay, c) = (*overlay, choice.get());
            if c.is_some() || !tree.is_overlay(overlay) {
                tree.close_overlay(overlay);
                let (_, _, e) = self.unchecked.take().expect("asking");
                if c == Some(0) {
                    self.status = None;
                    registry.install(&e, wake.clone());
                }
            }
        }
        if let Some(said) = registry.take_said() {
            self.status = Some(said);
            changed = true;
        }
        let reqs: Vec<Req> = self.reqs.borrow_mut().drain(..).collect();
        for r in reqs {
            match r {
                Req::Refresh => {
                    self.status = None;
                    registry.refresh(&self.url(), wake.clone());
                }
                Req::Install(id) => {
                    let entry = registry
                        .listing()
                        .and_then(|l| l.ok())
                        .and_then(|l| l.into_iter().find(|e| e.id == id));
                    if let Some(e) = entry {
                        if unchecked(&e) {
                            if self.unchecked.is_none() {
                                let (overlay, choice) = oxide_ui::kit::widgets::Dialog::show(
                                    tree,
                                    "Install Without a Checksum?",
                                    &[
                                        &format!(
                                            "The registry gives no checksum for {}'s download, so OxIDE can't",
                                            e.name
                                        ),
                                        "check that it's the file its authors published. It runs on this computer as you.",
                                    ],
                                    &["Install Anyway", "Cancel"],
                                    1,
                                    1,
                                );
                                self.unchecked = Some((overlay, choice, e));
                            }
                        } else {
                            self.status = None;
                            registry.install(&e, wake.clone());
                        }
                    }
                }
                Req::Remove(id) => {
                    self.status = None;
                    registry.remove(&id, wake.clone());
                }
                Req::Filter(t) => self.filter = t,
                Req::Url(t) => {
                    self.draft.0.borrow_mut().set(
                        URL_KEY,
                        Some(Value::String(t)),
                        crate::settings::Scope::Global,
                    );
                }
                Req::Open(url) => {
                    oxide_ui::open_url(&url);
                }
            }
        }
        let now = (
            registry.generation(),
            self.filter.clone(),
            self.status.clone(),
            registry.installed().len(),
        );
        if self.shown.as_ref() != Some(&now)
            && let Some(list) = self.list
        {
            self.fill(tree, list, registry);
        }
        changed || registry.take_finished()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{"version":"1.0.0","agents":[
      {"id":"zeta","name":"Zeta","version":"0.2.0","description":"A binary one","authors":["Z"],"license":"MIT",
       "distribution":{"binary":{"darwin-aarch64":{"archive":"https://x/z.tar.gz","cmd":"./zeta","args":["acp"],"sha256":"ab"},
                                  "linux-x86_64":{"archive":"https://x/zl.tar.gz","cmd":"./zeta"}}}},
      {"id":"alpha","name":"Alpha","version":"1.3.0","description":"An npm one","authors":[],"license":"",
       "distribution":{"npx":{"package":"alpha-acp@1.3.0","args":["--acp"],"env":{"A":"1"}}}},
      {"id":"py","name":"Py","version":"0.1","description":"","authors":[],"license":"",
       "distribution":{"uvx":{"package":"py-acp==0.1","args":["-x"]}}}
    ]}"#;

    #[test]
    fn the_catalogue_reads_for_this_machine() {
        let mac = parse(SAMPLE, "darwin-aarch64").unwrap();
        assert_eq!(
            mac.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(),
            ["alpha", "py", "zeta"]
        );
        let z = mac.iter().find(|e| e.id == "zeta").unwrap();
        assert_eq!(
            z.dist,
            Dist::Binary {
                archive: "https://x/z.tar.gz".into(),
                cmd: "./zeta".into(),
                args: vec!["acp".into()],
                env: vec![],
                sha256: Some("ab".into()),
            }
        );
        let a = mac.iter().find(|e| e.id == "alpha").unwrap();
        assert!(
            matches!(&a.dist, Dist::Npx { package, env, .. } if package == "alpha-acp@1.3.0" && env[0].0 == "A")
        );
        let win = parse(SAMPLE, "windows-x86_64").unwrap();
        assert_eq!(
            win.iter().find(|e| e.id == "zeta").unwrap().dist,
            Dist::Unavailable
        );
        assert!(parse("{}", "x").is_err());
        assert!(platform_key().contains('-'));
    }

    /// A binary agent installed from a local archive (the HTTP client reads
    /// `file://` when the catalogue was local), checked against its SHA-256, recorded, and removed.
    #[cfg(unix)]
    #[test]
    fn binary_agents_install_update_and_go() {
        let dir = std::env::temp_dir().join(format!("oxide-registry-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let src = dir.join("src");
        std::fs::create_dir_all(src.join("pkg")).unwrap();
        std::fs::write(src.join("pkg/zeta"), "#!/bin/sh\necho hi\n").unwrap();
        let archive = dir.join("zeta.tar.gz");
        let ok = std::process::Command::new("tar")
            .arg("-czf")
            .arg(&archive)
            .arg("-C")
            .arg(&src)
            .arg("pkg")
            .status()
            .unwrap()
            .success();
        assert!(ok);
        let sha = crate::downloads::sha256(&archive).unwrap();
        let into = dir.join("agents");
        let mut e = Entry {
            id: "zeta".into(),
            name: "Zeta".into(),
            version: "0.2.0".into(),
            description: "d".into(),
            authors: vec![],
            license: String::new(),
            website: String::new(),
            dist: Dist::Binary {
                archive: format!("file://{}", archive.display()),
                cmd: "./zeta".into(),
                args: vec!["acp".into()],
                env: vec![("K".into(), "v".into())],
                sha256: Some(sha),
            },
        };
        let i = install(&e, &into, true).unwrap();
        assert!(i.program.ends_with("0.2.0/pkg/zeta"), "{}", i.program);
        let c = i.command().unwrap();
        assert_eq!(c.args, ["acp"]);
        assert!(c.env.contains(&("K".into(), "v".into())));
        assert_eq!(installed_in(&into), std::slice::from_ref(&i));
        // An update replaces the old version.
        e.version = "0.3.0".into();
        let j = install(&e, &into, true).unwrap();
        assert_eq!(installed_in(&into)[0].version, "0.3.0");
        assert!(!into.join("zeta/0.2.0").exists());
        assert!(Path::new(&j.program).is_file());
        // A bad checksum is refused.
        if let Dist::Binary { sha256, .. } = &mut e.dist {
            *sha256 = Some("00".into());
        }
        e.version = "0.4.0".into();
        assert!(install(&e, &into, true).unwrap_err().contains("checksum"));
        assert_eq!(contribution(&j).id, "acp-zeta");
        remove(&into, "zeta").unwrap();
        assert!(installed_in(&into).is_empty());
        assert!(remove(&into, "../x").is_err());
        // Over HTTPS only: a file:// archive from a catalogue that came
        // over the network is refused (D-707).
        e.version = "0.5.0".into();
        if let Dist::Binary { sha256, .. } = &mut e.dist {
            *sha256 = Some(crate::downloads::sha256(&archive).unwrap());
        }
        let err = install(&e, &into, false).unwrap_err();
        assert!(err.contains("isn't allowed"), "{err}");
        // Nor is plain HTTP, local catalogue or not (refused before any
        // connection is made).
        if let Dist::Binary { archive, .. } = &mut e.dist {
            *archive = "http://127.0.0.1:9/zeta.tar.gz".into();
        }
        for local in [false, true] {
            let err = install(&e, &into, local).unwrap_err();
            assert!(err.contains("only HTTPS"), "{err}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Ids, versions and programs that could reach outside the agent's
    /// folder are refused (D-707); "older versions go" removes only the
    /// agent's own version folders.
    #[cfg(unix)]
    #[test]
    fn odd_ids_versions_and_programs_are_refused() {
        for bad in [".", "..", ".hidden", "a/b", "a\\b", "", "x..y", "a\nb"] {
            assert!(!safe_name(bad), "{bad:?}");
        }
        assert!(safe_name("agent-1.2.3") && safe_name("v0.2.0"));
        let dir = std::env::temp_dir().join(format!("oxide-registry-odd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let at = dir.join("agents/x/1.0");
        std::fs::create_dir_all(at.join("pkg")).unwrap();
        std::fs::write(at.join("pkg/run"), "#!/bin/sh\n").unwrap();
        std::fs::write(dir.join("outside"), "x").unwrap();
        std::os::unix::fs::symlink(dir.join("outside"), at.join("link")).unwrap();
        assert!(program_in(&at, "./pkg/run").is_ok());
        assert!(program_in(&at, "../../../outside").is_err());
        assert!(program_in(&at, "/bin/sh").is_err());
        assert!(program_in(&at, "link").is_err(), "a link out of the folder");
        let e = |id: &str, version: &str| Entry {
            id: id.into(),
            name: "X".into(),
            version: version.into(),
            description: String::new(),
            authors: vec![],
            license: String::new(),
            website: String::new(),
            dist: Dist::Uvx {
                package: "x".into(),
                args: vec![],
                env: vec![],
            },
        };
        let into = dir.join("agents");
        std::fs::create_dir_all(into.join("other/1.0")).unwrap();
        for (id, v) in [
            (".", "1"),
            ("..", "1"),
            ("x", "."),
            ("x", ".."),
            ("x", "../y"),
        ] {
            assert!(install(&e(id, v), &into, false).is_err(), "{id} {v}");
        }
        assert!(into.join("other/1.0").is_dir(), "another agent kept");
        assert!(remove(&into, ".").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A lone program as the download (no archive): placed as `cmd`
    /// names it, executable (D-707).
    #[cfg(unix)]
    #[test]
    fn a_lone_program_installs() {
        let dir = std::env::temp_dir().join(format!("oxide-registry-bare-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("muse-code-darwin-arm64");
        std::fs::write(&file, "#!/bin/sh\necho hi\n").unwrap();
        let e = Entry {
            id: "muse".into(),
            name: "Muse".into(),
            version: "1.0".into(),
            description: String::new(),
            authors: vec![],
            license: String::new(),
            website: String::new(),
            dist: Dist::Binary {
                archive: format!("file://{}", file.display()),
                cmd: "./muse".into(),
                args: vec![],
                env: vec![],
                sha256: None,
            },
        };
        let i = install(&e, &dir.join("agents"), true).unwrap();
        assert!(i.program.ends_with("1.0/muse"), "{}", i.program);
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&i.program).unwrap().permissions().mode();
        assert_eq!(mode & 0o111, 0o111);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Downloads with no checksum are marked (installing asks first).
    #[test]
    fn downloads_without_a_checksum_are_marked() {
        let mut e = parse(SAMPLE, "darwin-aarch64").unwrap();
        let z = e.iter_mut().find(|e| e.id == "zeta").unwrap();
        assert!(!unchecked(z));
        let linux = parse(SAMPLE, "linux-x86_64").unwrap();
        assert!(unchecked(linux.iter().find(|e| e.id == "zeta").unwrap()));
        assert!(!unchecked(linux.iter().find(|e| e.id == "alpha").unwrap()));
    }
}
