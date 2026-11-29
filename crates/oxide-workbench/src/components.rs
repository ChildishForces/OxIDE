//! Components (D-570): tools a language can install from Settings ▸
//! Components, its language servers' programs first. A language names
//! where each is published, not a version: Install and Update take the
//! project's latest release from there (GitHub's releases, or HashiCorp's),
//! check it against the SHA-256 the project publishes for it, and keep it
//! in OxIDE's data folder (`components/<id>/<version>/`), where servers
//! look first. A tool installed by a package manager (a language's own,
//! or a system's) is installed by running its command, which updates it
//! too, and is found where that puts it.
//!
//! **Bundles** (D-575): a language's components are its bundle, with the
//! components they require (a runtime such as Go's toolchain, or a tool
//! installer such as uv), wherever those are declared. Installing one
//! installs what it requires first; Install All installs everything a
//! bundle is missing, in order. A command that can put its program in a
//! folder of OxIDE's (`{bin}` in its arguments or environment: `GOBIN`,
//! `gem --bindir`, `UV_TOOL_BIN_DIR`) runs with the required runtime's
//! copy of its program and installs there, so it's found as OxIDE's. A
//! runtime with no release of its own comes from the system's package
//! manager (Homebrew, winget); one that needs an administrator (Nix) is
//! installed by hand from its page.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// A tool a language can install.
#[derive(Clone, Debug)]
pub struct Component {
    /// Its folder and key: `"wgsl-analyzer"`.
    pub id: &'static str,
    pub name: &'static str,
    /// What it's for: "WGSL's language server".
    pub description: &'static str,
    /// The group it's listed under (its language's name).
    pub language: &'static str,
    /// The program it gives, as a language server's `command` names it.
    pub command: &'static str,
    pub source: Source,
    /// Its project's page.
    pub home: &'static str,
    /// What it is in its bundle.
    pub kind: Kind,
    /// The components it needs installed first (their ids; a runtime or a
    /// tool installer, possibly another language's).
    pub requires: Vec<&'static str>,
    /// Other programs it gives, beside `command` (Go's `gofmt`).
    pub provides: Vec<&'static str>,
    /// Folders it's looked for in beyond the usual (`~/` for home; e.g.
    /// Homebrew's keg-only Ruby).
    pub search: Vec<&'static str>,
    /// Folders where a copy doesn't count (macOS's own Ruby 2.6, too old).
    pub not_in: Vec<&'static str>,
}

impl Default for Component {
    fn default() -> Self {
        Self {
            id: "",
            name: "",
            description: "",
            language: "",
            command: "",
            source: Source::Manual { url: "" },
            home: "",
            kind: Kind::default(),
            requires: Vec::new(),
            provides: Vec::new(),
            search: Vec::new(),
            not_in: Vec::new(),
        }
    }
}

/// What a component is in its bundle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Server,
    Debugger,
    /// A toolchain or interpreter others need (Go, Ruby).
    Runtime,
    /// Installs or runs others (uv).
    Tool,
}

impl Kind {
    /// Its place in a bundle's list.
    fn rank(self) -> u8 {
        match self {
            Kind::Runtime => 0,
            Kind::Tool => 1,
            Kind::Server => 2,
            Kind::Debugger => 3,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Kind::Server => "Language server",
            Kind::Debugger => "Debugger",
            Kind::Runtime => "Runtime",
            Kind::Tool => "Tool",
        }
    }
}

/// Where a component comes from.
#[derive(Clone, Debug)]
pub enum Source {
    /// The latest release of a GitHub repository (`owner/name`): the
    /// asset for this machine, checked against GitHub's digest of it.
    GitHub {
        repo: &'static str,
        assets: Vec<Asset>,
    },
    /// HashiCorp's releases (`api.releases.hashicorp.com`): the latest
    /// build for this machine, checked against the release's SHA256SUMS.
    HashiCorp { product: &'static str },
    /// A package manager's command (`go install …`), which installs and
    /// updates it; run with the user's say-so, its output shown. `program`
    /// is looked for beside a required component's first. `{bin}` in
    /// `args` or `env` is OxIDE's folder for it (`components/<id>/bin`):
    /// what's installed there is OxIDE's.
    Command {
        program: &'static str,
        args: Vec<&'static str>,
        env: Vec<(&'static str, &'static str)>,
    },
    /// The system's package manager: Homebrew's formula on macOS,
    /// winget's package id on Windows, apt's package on Linux (named for
    /// the user to install: it needs an administrator).
    Package {
        brew: Option<&'static str>,
        winget: Option<&'static str>,
        apt: Option<&'static str>,
    },
    /// The latest release as the language finds it (a project with its
    /// own listing, such as go.dev's): a file with its SHA-256, installed
    /// as a GitHub release's is.
    Latest {
        find: fn(os: &str, arch: &str) -> Result<Release, String>,
    },
    /// Installed by hand from `url` (it needs an administrator).
    Manual { url: &'static str },
}

/// A release's file for one platform.
#[derive(Clone, Debug)]
pub struct Asset {
    /// `std::env::consts::OS` (`macos`, `linux`, `windows`).
    pub os: &'static str,
    /// `std::env::consts::ARCH` (`aarch64`, `x86_64`).
    pub arch: &'static str,
    /// Its name; `{version}` stands for the release's (its tag without a
    /// leading `v`).
    pub name: &'static str,
    /// The program in what's unpacked (`bin/x`); for a lone program or a
    /// `.gz` of one, the name it's given.
    pub bin: &'static str,
}

impl Component {
    /// Downloaded by OxIDE (into its data folder) from a release.
    pub fn downloads(&self) -> bool {
        matches!(
            self.source,
            Source::GitHub { .. } | Source::HashiCorp { .. } | Source::Latest { .. }
        )
    }

    /// OxIDE can install it (it isn't one to install by hand).
    pub fn installable(&self) -> bool {
        !matches!(self.source, Source::Manual { .. })
    }

    /// The command line a `Command` or `Package` source runs, as shown.
    pub fn command_line(&self) -> Option<String> {
        match &self.source {
            Source::Command { program, args, .. } => Some(
                std::iter::once(*program)
                    .chain(args.iter().copied())
                    .collect::<Vec<_>>()
                    .join(" "),
            ),
            Source::Package { .. } => package_command(&self.source)
                .map(|(p, a)| std::iter::once(p).chain(a).collect::<Vec<_>>().join(" ")),
            _ => None,
        }
    }
}

/// A `Package` source's command on this system: the program and its
/// arguments.
fn package_command(source: &Source) -> Option<(String, Vec<String>)> {
    let Source::Package { brew, winget, apt } = source else {
        return None;
    };
    let own = |v: &[&str]| v.iter().map(|s| s.to_string()).collect();
    if cfg!(target_os = "macos") {
        brew.map(|f| ("brew".to_string(), own(&["install", f])))
    } else if cfg!(windows) {
        winget.map(|id| {
            (
                "winget".to_string(),
                own(&[
                    "install",
                    "--exact",
                    "--id",
                    id,
                    "--accept-source-agreements",
                    "--accept-package-agreements",
                ]),
            )
        })
    } else {
        apt.map(|p| ("sudo".to_string(), own(&["apt", "install", p])))
    }
}

// ── The registry: every language's components, and where servers are
// found ───────────────────────────────────────────────────────────────

struct Registry {
    components: Vec<Component>,
    /// Each server program's own folders under home (`LanguageServer::
    /// home_dirs`), where a package manager puts it.
    home_dirs: HashMap<String, Vec<&'static str>>,
}

static REGISTRY: Mutex<Option<Registry>> = Mutex::new(None);

/// The languages' components (`language::contributions` registers them).
pub fn register(components: Vec<Component>) {
    let mut r = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    let home_dirs = r.take().map(|r| r.home_dirs).unwrap_or_default();
    *r = Some(Registry {
        components,
        home_dirs,
    });
}

/// Where a server's program is looked for beyond the usual folders.
pub fn register_home_dirs(command: &str, dirs: &[&'static str]) {
    let mut r = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    let r = r.get_or_insert_with(|| Registry {
        components: Vec::new(),
        home_dirs: HashMap::new(),
    });
    r.home_dirs
        .entry(command.to_string())
        .or_default()
        .extend(dirs.iter().copied());
}

/// Every registered component, by language then name.
pub fn registered() -> Vec<Component> {
    let r = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    let mut list = r.as_ref().map(|r| r.components.clone()).unwrap_or_default();
    list.sort_by(|a, b| (a.language, a.name).cmp(&(b.language, b.name)));
    list
}

// ── What's installed ─────────────────────────────────────────────────

/// OxIDE's components folder.
pub fn dir() -> Option<PathBuf> {
    crate::state::data_dir().map(|d| d.join("components"))
}

/// A component OxIDE installed.
#[derive(Clone, Debug, PartialEq)]
pub struct Installed {
    pub version: String,
    /// The program, absolute.
    pub program: PathBuf,
}

/// What OxIDE installed of `id`, if its program is there.
pub fn installed(id: &str) -> Option<Installed> {
    installed_in(&dir()?, id)
}

fn installed_in(root: &Path, id: &str) -> Option<Installed> {
    let folder = root.join(id);
    let text = std::fs::read_to_string(folder.join("installed.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let program = folder.join(v["program"].as_str()?);
    program.is_file().then(|| Installed {
        version: v["version"].as_str().unwrap_or_default().to_string(),
        program,
    })
}

/// The program `command` as OxIDE installed it (servers look here first).
pub fn program(command: &str) -> Option<PathBuf> {
    let root = dir()?;
    let r = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    r.as_ref()?.components.iter().find_map(|c| {
        let i = installed_in(&root, c.id)?;
        if c.command == command {
            return Some(i.program);
        }
        // A program it gives beside its own (Go's `gofmt`).
        c.provides
            .contains(&command)
            .then(|| i.program.with_file_name(exe(command)))
            .filter(|p| p.is_file())
    })
}

/// Where `c`'s program is, however it was installed: OxIDE's, else on
/// `PATH`, the usual folders or its server's own.
pub fn found(c: &Component) -> Option<PathBuf> {
    if let Some(i) = installed(c.id) {
        return Some(i.program);
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut dirs: Vec<PathBuf> = c
        .search
        .iter()
        .filter_map(|d| match d.strip_prefix("~/") {
            Some(rest) => home.as_ref().map(|h| h.join(rest)),
            None => Some(PathBuf::from(d)),
        })
        .collect();
    dirs.extend(crate::agents::program_dirs());
    if let Some(home) = &home {
        let r = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(extra) = r.as_ref().and_then(|r| r.home_dirs.get(c.command)) {
            dirs.extend(extra.iter().map(|d| home.join(d)));
        }
    }
    dirs.retain(|d| !c.not_in.iter().any(|n| d == Path::new(n)));
    crate::agents::find_program_in(&dirs, &exe(c.command))
}

/// The component with id `id`, among the registered.
pub fn by_id(id: &str) -> Option<Component> {
    let r = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    r.as_ref()?.components.iter().find(|c| c.id == id).cloned()
}

/// The parts of `language`'s bundle: its components and, before each,
/// what it requires (another language's too), each once, in the order
/// they're installed.
pub fn bundle(language: &str, all: &[Component]) -> Vec<Component> {
    let mut own: Vec<&Component> = all.iter().filter(|c| c.language == language).collect();
    // Runtimes and tools first, then servers, then debuggers.
    own.sort_by_key(|c| (c.kind.rank(), c.name.to_lowercase()));
    let mut out: Vec<Component> = Vec::new();
    for c in own {
        with_requirements(c, all, &mut out, 0);
    }
    out
}

/// `c` after what it requires (depth-first; each once).
fn with_requirements(c: &Component, all: &[Component], out: &mut Vec<Component>, depth: usize) {
    if depth > 8 || out.iter().any(|o| o.id == c.id) {
        return;
    }
    for r in &c.requires {
        if let Some(rc) = all.iter().find(|a| a.id == *r) {
            with_requirements(rc, all, out, depth + 1);
        }
    }
    if !out.iter().any(|o| o.id == c.id) {
        out.push(c.clone());
    }
}

/// What installing `c` installs, in order: what it requires (each run
/// only if it isn't there yet), then itself.
pub fn plan(c: &Component, all: &[Component]) -> Vec<Component> {
    let mut out = Vec::new();
    with_requirements(c, all, &mut out, 0);
    out
}

fn exe(name: &str) -> String {
    if cfg!(windows) && !name.ends_with(".exe") {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

/// Delete what OxIDE installed of `id`.
pub fn remove(id: &str) -> Result<(), String> {
    let Some(root) = dir() else { return Ok(()) };
    match std::fs::remove_dir_all(root.join(id)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

// ── The latest release ───────────────────────────────────────────────

/// A release's file for this machine.
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub url: String,
    /// The file's name (it says how to unpack it).
    pub file: String,
    pub sha256: String,
    pub size: u64,
    /// The program in what's unpacked.
    pub bin: String,
}

/// `url`'s body, through curl (as the server downloads, D-463).
fn get(url: &str) -> Result<Vec<u8>, String> {
    let out = std::process::Command::new("curl")
        .args(["--fail", "--location", "--silent", "--show-error"])
        .args(["--header", "User-Agent: OxIDE"])
        .args(["--header", "Accept: application/vnd.github+json"])
        .arg(url)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("can't run curl: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "asking {url} failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(out.stdout)
}

/// `url`'s JSON, through curl (for a `Latest` source's listing).
pub fn json(url: &str) -> Result<serde_json::Value, String> {
    serde_json::from_slice(&get(url)?).map_err(|e| format!("{url} answered oddly: {e}"))
}

/// `c`'s latest release for this machine (asks its source; on a worker).
pub fn latest(c: &Component) -> Result<Release, String> {
    let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
    match &c.source {
        Source::GitHub { repo, assets } => {
            let v = json(&format!(
                "https://api.github.com/repos/{repo}/releases/latest"
            ))?;
            github_release(&v, assets, os, arch)
        }
        Source::HashiCorp { product } => {
            let v = json(&format!(
                "https://api.releases.hashicorp.com/v1/releases/{product}/latest"
            ))?;
            let (mut r, sums) = hashicorp_release(&v, product, os, arch)?;
            let sums = String::from_utf8_lossy(&get(&sums)?).into_owned();
            r.sha256 = sum_for(&sums, &r.file)
                .ok_or_else(|| format!("{} isn't in the release's checksums", r.file))?;
            Ok(r)
        }
        Source::Latest { find } => find(os, arch),
        Source::Command { .. } | Source::Package { .. } => {
            Err("it's installed by its package manager".into())
        }
        Source::Manual { url } => Err(format!("it's installed by hand, from {url}")),
    }
}

/// The file for `os` and `arch` in a GitHub release (its API's JSON).
fn github_release(
    v: &serde_json::Value,
    assets: &[Asset],
    os: &str,
    arch: &str,
) -> Result<Release, String> {
    let tag = v["tag_name"].as_str().ok_or("the release has no tag")?;
    let version = tag.strip_prefix('v').unwrap_or(tag).to_string();
    let want = assets
        .iter()
        .find(|a| a.os == os && a.arch == arch)
        .ok_or_else(|| format!("there's no build for this machine ({os} {arch})"))?;
    let name = want.name.replace("{version}", &version);
    let a = v["assets"]
        .as_array()
        .and_then(|list| list.iter().find(|a| a["name"].as_str() == Some(&name)))
        .ok_or_else(|| format!("release {tag} has no {name}"))?;
    let sha256 = a["digest"]
        .as_str()
        .and_then(|d| d.strip_prefix("sha256:"))
        .ok_or_else(|| format!("release {tag} publishes no checksum for {name}"))?;
    Ok(Release {
        version,
        url: a["browser_download_url"]
            .as_str()
            .ok_or("the asset has no address")?
            .to_string(),
        file: name,
        sha256: sha256.to_string(),
        size: a["size"].as_u64().unwrap_or(0),
        bin: want.bin.to_string(),
    })
}

/// The build for `os` and `arch` in a HashiCorp release, and its sums'
/// address (the digest is filled in from them).
fn hashicorp_release(
    v: &serde_json::Value,
    product: &str,
    os: &str,
    arch: &str,
) -> Result<(Release, String), String> {
    let version = v["version"].as_str().ok_or("the release has no version")?;
    let (hos, harch) = (
        match os {
            "macos" => "darwin",
            o => o,
        },
        match arch {
            "aarch64" => "arm64",
            "x86_64" => "amd64",
            a => a,
        },
    );
    let url = v["builds"]
        .as_array()
        .and_then(|b| {
            b.iter()
                .find(|b| b["os"].as_str() == Some(hos) && b["arch"].as_str() == Some(harch))
        })
        .and_then(|b| b["url"].as_str())
        .ok_or_else(|| format!("there's no build for this machine ({os} {arch})"))?;
    let sums = v["url_shasums"]
        .as_str()
        .ok_or("the release publishes no checksums")?;
    Ok((
        Release {
            version: version.to_string(),
            url: url.to_string(),
            file: url.rsplit('/').next().unwrap_or(url).to_string(),
            sha256: String::new(),
            size: 0,
            bin: exe(product),
        },
        sums.to_string(),
    ))
}

/// `file`'s digest in a SHA256SUMS file (`<hex>  <name>` lines).
fn sum_for(sums: &str, file: &str) -> Option<String> {
    sums.lines().find_map(|l| {
        let (hex, name) = l.split_once(char::is_whitespace)?;
        (name.trim() == file).then(|| hex.to_string())
    })
}

// ── Installing ───────────────────────────────────────────────────────

/// A job's state, as the page shows it.
#[derive(Clone, Debug, PartialEq)]
pub enum Job {
    /// Queued behind what it requires.
    Waiting,
    /// Asking for the latest release.
    Checking,
    /// How much has come (0 to 1), when the size is known.
    Downloading(Option<f32>),
    /// A package manager's command running.
    Running,
    Done(String),
    Failed(String),
}

/// Download `r` for `c`, check it, unpack it, and make it the installed
/// one (older versions deleted).
pub fn install(
    c: &Component,
    r: &Release,
    root: &Path,
    progress: &dyn Fn(Option<f32>),
) -> Result<Installed, String> {
    let folder = root.join(c.id);
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let file = folder.join(format!("{}.download", r.file));
    download(&r.url, &file, r.size, progress)?;
    let digest = crate::downloads::sha256(&file)?;
    if !digest.eq_ignore_ascii_case(&r.sha256) {
        let _ = std::fs::remove_file(&file);
        return Err(format!(
            "{} didn't match its published checksum (got {digest})",
            r.file
        ));
    }
    let staging = folder.join(format!("{}.unpacking", r.version));
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    let unpacked = unpack_any(&file, &r.file, &staging, &r.bin);
    let _ = std::fs::remove_file(&file);
    if let Err(e) = unpacked {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(e);
    }
    let program = staging.join(&r.bin);
    if !program.is_file() {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(format!("{} has no {}", r.file, r.bin));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755));
    }
    let place = folder.join(&r.version);
    let _ = std::fs::remove_dir_all(&place);
    std::fs::rename(&staging, &place).map_err(|e| e.to_string())?;
    let rel = format!("{}/{}", r.version, r.bin);
    let record = serde_json::json!({ "version": r.version, "program": rel, "command": c.command });
    std::fs::write(folder.join("installed.json"), record.to_string()).map_err(|e| e.to_string())?;
    // Older versions go.
    for e in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() && p != place {
            let _ = std::fs::remove_dir_all(p);
        }
    }
    installed_in(root, c.id).ok_or_else(|| "it isn't there after installing".into())
}

fn download(url: &str, to: &Path, size: u64, progress: &dyn Fn(Option<f32>)) -> Result<(), String> {
    let mut child = std::process::Command::new("curl")
        .args([
            "--fail",
            "--location",
            "--silent",
            "--show-error",
            "--output",
        ])
        .arg(to)
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("can't run curl: {e}"))?;
    let ok = loop {
        if let Some(code) = child.try_wait().map_err(|e| e.to_string())? {
            break code.success();
        }
        let got = std::fs::metadata(to).map_or(0, |m| m.len());
        progress((size > 0).then(|| (got as f32 / size as f32).min(1.0)));
        std::thread::sleep(std::time::Duration::from_millis(250));
    };
    if !ok {
        let mut err = String::new();
        if let Some(mut e) = child.stderr.take() {
            let _ = e.read_to_string(&mut err);
        }
        let _ = std::fs::remove_file(to);
        return Err(format!("downloading {url} failed: {}", err.trim()));
    }
    Ok(())
}

/// Unpack `archive` (named `name`) into `into`: a zip or tarball as it
/// is, a `.gz` of one program as `bin`, anything else as the program.
fn unpack_any(archive: &Path, name: &str, into: &Path, bin: &str) -> Result<(), String> {
    if name.ends_with(".zip") || name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        return crate::downloads::unpack(archive, name, into);
    }
    let out = into.join(bin);
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    if name.ends_with(".gz") {
        let f = std::fs::File::open(archive).map_err(|e| e.to_string())?;
        let mut gz = flate2::read::GzDecoder::new(f);
        let mut w = std::fs::File::create(&out).map_err(|e| e.to_string())?;
        std::io::copy(&mut gz, &mut w).map_err(|e| format!("couldn't unpack {name}: {e}"))?;
        Ok(())
    } else {
        std::fs::copy(archive, &out)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

/// `program` beside a required component's (the `gem` beside the Ruby
/// it needs, OxIDE's Go's `go`).
fn beside_requirement(c: &Component, program: &str, all: &[Component]) -> Option<PathBuf> {
    c.requires.iter().find_map(|r| {
        let p = found(all.iter().find(|a| a.id == *r)?)?.with_file_name(exe(program));
        p.is_file().then_some(p)
    })
}

/// Run a `Command` or `Package` source's command (in `root`'s folder for
/// it when it takes one); its output's last lines on failure.
/// `all`: the components, for finding what it requires.
pub fn run_command(
    c: &Component,
    root: Option<&Path>,
    all: &[Component],
) -> Result<String, String> {
    let bin = root.map(|r| r.join(c.id).join("bin"));
    let fill = |s: &str| match &bin {
        Some(b) => s.replace("{bin}", &b.to_string_lossy()),
        None => s.to_string(),
    };
    let mut into_ours = false;
    let (program, args, env) = match &c.source {
        Source::Command { program, args, env } => {
            into_ours = args
                .iter()
                .chain(env.iter().map(|(_, v)| v))
                .any(|a| a.contains("{bin}"));
            if into_ours && bin.is_none() {
                return Err("there's no data folder to install it in".into());
            }
            (
                program.to_string(),
                args.iter().map(|a| fill(a)).collect::<Vec<_>>(),
                env.iter()
                    .map(|(k, v)| (k.to_string(), fill(v)))
                    .collect::<Vec<_>>(),
            )
        }
        Source::Package { .. } => {
            let (p, a) = package_command(&c.source)
                .ok_or_else(|| format!("{} has no package for this system", c.name))?;
            if p == "sudo" {
                return Err(format!(
                    "it needs an administrator: run `{}` in a terminal",
                    c.command_line().unwrap_or_default()
                ));
            }
            (p, a, Vec::new())
        }
        _ => return Err("it isn't installed by a command".into()),
    };
    let path = beside_requirement(c, &program, all)
        .or_else(|| crate::agents::find_program(&exe(&program)))
        .ok_or_else(|| format!("{program} isn't installed, so {} can't be", c.name))?;
    if let Some(b) = bin.as_ref().filter(|_| into_ours) {
        std::fs::create_dir_all(b).map_err(|e| e.to_string())?;
    }
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut cmd = crate::agents::command_at(&path, &refs);
    let out = std::process::Command::new(&cmd.program)
        .args(std::mem::take(&mut cmd.args))
        .envs(cmd.env)
        .envs(env)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("can't run {program}: {e}"))?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let tail: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let tail = tail[tail.len().saturating_sub(3)..].join("\n");
    if !out.status.success() {
        return Err(if tail.is_empty() {
            format!("{program} failed ({})", out.status)
        } else {
            tail
        });
    }
    // Installed into OxIDE's folder: recorded as OxIDE's.
    if let (true, Some(root)) = (into_ours, root) {
        let rel = format!("bin/{}", exe(c.command));
        if root.join(c.id).join(&rel).is_file() {
            let record = serde_json::json!({ "version": "", "program": rel, "command": c.command });
            std::fs::write(root.join(c.id).join("installed.json"), record.to_string())
                .map_err(|e| e.to_string())?;
        } else {
            return Err(format!(
                "{program} finished, but {} isn't in OxIDE's folder",
                c.command
            ));
        }
    }
    Ok(tail)
}

/// Each component's job, shared with the workers that run them.
type JobTable = Arc<Mutex<HashMap<&'static str, Arc<Mutex<Job>>>>>;

/// The installs under way or done this session, and the latest versions
/// asked for, by component.
#[derive(Default)]
pub struct Jobs {
    table: JobTable,
    latest: Arc<Mutex<HashMap<&'static str, Result<String, String>>>>,
    asked: bool,
}

impl Jobs {
    pub fn job(&self, id: &str) -> Option<Job> {
        let t = self.table.lock().ok()?;
        t.get(id)
            .map(|j| j.lock().map(|j| j.clone()).unwrap_or(Job::Checking))
    }

    /// The latest version, once asked (`check_latest`).
    pub fn latest(&self, id: &str) -> Option<Result<String, String>> {
        self.latest.lock().ok()?.get(id).cloned()
    }

    /// Ask, once a session, for every downloadable component's latest
    /// version (on a worker; `wake` when each answer comes).
    pub fn check_latest(&mut self, components: &[Component], wake: impl Fn() + Send + 'static) {
        if std::mem::replace(&mut self.asked, true) {
            return;
        }
        let list: Vec<Component> = components
            .iter()
            .filter(|c| c.downloads())
            .cloned()
            .collect();
        let latest = self.latest.clone();
        let _ = std::thread::Builder::new()
            .name("components-latest".into())
            .spawn(move || {
                for c in list {
                    let r = latest_version(&c);
                    if let Ok(mut l) = latest.lock() {
                        l.insert(c.id, r);
                    }
                    wake();
                }
            });
    }

    /// Whether `id` is being installed (or waits to be).
    pub fn busy(&self, id: &str) -> bool {
        matches!(
            self.job(id),
            Some(Job::Waiting | Job::Checking | Job::Downloading(_) | Job::Running)
        )
    }

    /// Install (or update) `c` on a worker, after what it requires that
    /// isn't there yet; `wake` as it goes. A finished or failed job can be
    /// started again.
    pub fn start(
        &mut self,
        c: &Component,
        all: &[Component],
        wake: impl Fn() + Send + Sync + 'static,
    ) {
        let steps = plan(c, all)
            .into_iter()
            .map(|p| {
                let explicit = p.id == c.id;
                (p, explicit)
            })
            .collect();
        self.run(steps, wake);
    }

    /// Install everything `parts` (a bundle, in order) is missing.
    pub fn start_all(&mut self, parts: &[Component], wake: impl Fn() + Send + Sync + 'static) {
        self.run(parts.iter().map(|p| (p.clone(), false)).collect(), wake);
    }

    /// Run `steps` in order on one worker: each explicit one, and each
    /// other that isn't there yet; one whose requirements aren't there
    /// fails saying so.
    fn run(&mut self, steps: Vec<(Component, bool)>, wake: impl Fn() + Send + Sync + 'static) {
        let steps: Vec<(Component, bool, Arc<Mutex<Job>>)> = steps
            .into_iter()
            .filter(|(c, _)| !self.busy(c.id))
            .map(|(c, explicit)| {
                let job = Arc::new(Mutex::new(Job::Waiting));
                (c, explicit, job)
            })
            .collect();
        if steps.is_empty() {
            return;
        }
        // Each shows as waiting; one that's already there is dropped when
        // its turn comes (the worker asks the disk).
        let shared = self.jobs_shared();
        if let Ok(mut t) = shared.lock() {
            for (c, _, job) in &steps {
                t.insert(c.id, job.clone());
            }
        }
        let versions = self.latest.clone();
        let _ = std::thread::Builder::new()
            .name("component-install".into())
            .spawn(move || {
                for (c, explicit, job) in steps {
                    if !explicit && found(&c).is_some() {
                        if let Ok(mut t) = shared.lock()
                            && t.get(c.id).is_some_and(|j| Arc::ptr_eq(j, &job))
                        {
                            t.remove(c.id);
                        }
                        wake();
                        continue;
                    }
                    let set = |j: Job| {
                        if let Ok(mut s) = job.lock() {
                            *s = j;
                        }
                        wake();
                    };
                    set(Job::Checking);
                    let result = install_one(&c, &versions, &|j| set(j));
                    set(match result {
                        Ok(v) => Job::Done(v),
                        Err(e) => Job::Failed(e),
                    });
                }
            });
    }

    /// The table of jobs, shared with workers (they add the steps they
    /// run).
    fn jobs_shared(&mut self) -> JobTable {
        self.table.clone()
    }

    /// Forget `id`'s finished job (after Remove).
    pub fn forget(&mut self, id: &str) {
        if let Ok(mut t) = self.table.lock() {
            t.remove(id);
        }
    }
}

/// Install `c` (its requirements already there, or it fails saying
/// which isn't): a download, or its command.
fn install_one(
    c: &Component,
    versions: &Arc<Mutex<HashMap<&'static str, Result<String, String>>>>,
    set: &dyn Fn(Job),
) -> Result<String, String> {
    for r in &c.requires {
        let Some(rc) = by_id(r) else { continue };
        if found(&rc).is_none() {
            return Err(match rc.source {
                Source::Manual { url } => format!(
                    "it needs {}, which is installed by hand from {url}",
                    rc.name
                ),
                _ => format!("it needs {}, which isn't installed", rc.name),
            });
        }
    }
    let root = dir();
    if c.downloads() {
        let root = root.ok_or("there's no data folder to keep it in")?;
        let r = latest(c)?;
        set(Job::Downloading(None));
        if let Ok(mut l) = versions.lock() {
            l.insert(c.id, Ok(r.version.clone()));
        }
        install(c, &r, &root, &|p| set(Job::Downloading(p))).map(|i| i.version)
    } else if let Source::Manual { url } = c.source {
        Err(format!("it's installed by hand, from {url}"))
    } else {
        set(Job::Running);
        run_command(c, root.as_deref(), &registered())
    }
}

fn latest_version(c: &Component) -> Result<String, String> {
    latest(c).map(|r| r.version)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let d = std::env::temp_dir().join(format!("oxide-comp-{name}-{nanos}"));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn assets() -> Vec<Asset> {
        vec![
            Asset {
                os: "macos",
                arch: "aarch64",
                name: "tool-{version}-darwin-arm64.tar.gz",
                bin: "bin/tool",
            },
            Asset {
                os: "linux",
                arch: "x86_64",
                name: "tool-linux.gz",
                bin: "tool",
            },
        ]
    }

    /// The asset for the machine, its version from the tag, GitHub's
    /// digest; none for another machine; a release without a digest is
    /// refused.
    #[test]
    fn reads_a_github_release() {
        let v = serde_json::json!({
            "tag_name": "v1.2.3",
            "assets": [
                { "name": "tool-1.2.3-darwin-arm64.tar.gz", "size": 10,
                  "browser_download_url": "https://x/a.tar.gz", "digest": "sha256:abc" },
                { "name": "tool-linux.gz", "size": 5, "browser_download_url": "https://x/b.gz" }
            ]
        });
        let r = github_release(&v, &assets(), "macos", "aarch64").unwrap();
        assert_eq!(
            (
                r.version.as_str(),
                r.file.as_str(),
                r.sha256.as_str(),
                r.bin.as_str()
            ),
            ("1.2.3", "tool-1.2.3-darwin-arm64.tar.gz", "abc", "bin/tool")
        );
        assert!(github_release(&v, &assets(), "windows", "x86_64").is_err());
        let e = github_release(&v, &assets(), "linux", "x86_64").unwrap_err();
        assert!(e.contains("no checksum"), "{e}");
    }

    #[test]
    fn reads_a_hashicorp_release_and_its_sums() {
        let v = serde_json::json!({
            "version": "0.39.1",
            "url_shasums": "https://r/SUMS",
            "builds": [
                { "os": "darwin", "arch": "arm64", "url": "https://r/tls_0.39.1_darwin_arm64.zip" },
                { "os": "linux", "arch": "amd64", "url": "https://r/tls_0.39.1_linux_amd64.zip" }
            ]
        });
        let (r, sums) = hashicorp_release(&v, "tls", "macos", "aarch64").unwrap();
        assert_eq!(r.file, "tls_0.39.1_darwin_arm64.zip");
        assert_eq!(sums, "https://r/SUMS");
        let text = "aaa  tls_0.39.1_darwin_amd64.zip\nbbb  tls_0.39.1_darwin_arm64.zip\n";
        assert_eq!(sum_for(text, &r.file).as_deref(), Some("bbb"));
    }

    /// The whole way through curl (`file://`): a `.gz` of one program and
    /// a zip with it in `bin/`, checked, placed, recorded and found; an
    /// update replaces the older version; a wrong digest leaves nothing.
    #[test]
    fn installs_updates_and_refuses_bad_digests() {
        use std::io::Write;
        let d = temp("install");
        let root = d.join("components");
        let c = Component {
            id: "tool",
            name: "tool",
            description: "",
            language: "Test",
            command: "tool",
            source: Source::GitHub {
                repo: "x/y",
                assets: Vec::new(),
            },
            ..Default::default()
        };
        // A .gz of the program.
        let gz = d.join("tool.gz");
        {
            let f = std::fs::File::create(&gz).unwrap();
            let mut e = flate2::write::GzEncoder::new(f, flate2::Compression::fast());
            e.write_all(b"#!/bin/sh\necho hi\n").unwrap();
            e.finish().unwrap();
        }
        let release = |path: &Path, file: &str, version: &str, bin: &str, sha: String| Release {
            version: version.into(),
            url: format!("file://{}", path.display()),
            file: file.into(),
            sha256: sha,
            size: 0,
            bin: bin.into(),
        };
        let r1 = release(
            &gz,
            "tool.gz",
            "1.0",
            "tool",
            crate::downloads::sha256(&gz).unwrap(),
        );
        let i = install(&c, &r1, &root, &|_| {}).unwrap();
        assert_eq!(i.version, "1.0");
        assert_eq!(
            std::fs::read_to_string(&i.program).unwrap(),
            "#!/bin/sh\necho hi\n"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&i.program).unwrap().permissions().mode();
            assert_eq!(mode & 0o111, 0o111);
        }
        assert_eq!(installed_in(&root, "tool"), Some(i));

        // A zip with bin/tool: version 2 replaces 1.
        let zip = d.join("tool.zip");
        {
            let mut z = zip::ZipWriter::new(std::fs::File::create(&zip).unwrap());
            z.start_file("bin/tool", zip::write::SimpleFileOptions::default())
                .unwrap();
            z.write_all(b"two").unwrap();
            z.finish().unwrap();
        }
        let r2 = release(
            &zip,
            "tool.zip",
            "2.0",
            "bin/tool",
            crate::downloads::sha256(&zip).unwrap(),
        );
        let i = install(&c, &r2, &root, &|_| {}).unwrap();
        assert_eq!(i.version, "2.0");
        assert!(!root.join("tool/1.0").exists(), "the older version went");

        let bad = release(&zip, "tool.zip", "3.0", "bin/tool", "00".into());
        let e = install(&c, &bad, &root, &|_| {}).unwrap_err();
        assert!(e.contains("checksum"), "{e}");
        assert!(!root.join("tool/3.0").exists());
        assert_eq!(installed_in(&root, "tool").unwrap().version, "2.0");
        std::fs::remove_dir_all(d).unwrap();
    }

    /// A bundle lists runtimes first, then servers, then debuggers, each
    /// after what it requires (another language's too), each once.
    #[test]
    fn bundles_put_requirements_first() {
        let c =
            |id: &'static str, language: &'static str, kind: Kind, requires: Vec<&'static str>| {
                Component {
                    id,
                    name: id,
                    language,
                    kind,
                    requires,
                    ..Default::default()
                }
            };
        let all = vec![
            c("dbg", "L", Kind::Debugger, vec!["rt"]),
            c("server", "L", Kind::Server, vec!["rt", "installer"]),
            c("rt", "L", Kind::Runtime, Vec::new()),
            c("installer", "Other", Kind::Tool, Vec::new()),
        ];
        let ids = |v: Vec<Component>| v.into_iter().map(|c| c.id).collect::<Vec<_>>();
        assert_eq!(ids(bundle("L", &all)), ["rt", "installer", "server", "dbg"]);
        assert_eq!(ids(plan(&all[0], &all)), ["rt", "dbg"]);
    }

    /// A command with `{bin}` runs with the program beside what it
    /// requires (not one on PATH), installs into OxIDE's folder, and is
    /// recorded there as OxIDE's.
    #[cfg(unix)]
    #[test]
    fn a_command_installs_into_oxides_folder() {
        use std::os::unix::fs::PermissionsExt;
        let d = temp("command");
        let runtime = d.join("runtime");
        std::fs::create_dir_all(&runtime).unwrap();
        let script = |path: &Path, body: &str| {
            std::fs::write(path, body).unwrap();
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        script(&runtime.join("rt-oxide-test"), "#!/bin/sh\n");
        script(
            &runtime.join("pm-oxide-test"),
            "#!/bin/sh\nmkdir -p \"$OUT\" && printf x > \"$OUT/tool-oxide-test\" && echo \"put $1\"\n",
        );
        let dir: &'static str = Box::leak(runtime.to_string_lossy().into_owned().into_boxed_str());
        let rt = Component {
            id: "rt",
            name: "Runtime",
            command: "rt-oxide-test",
            kind: Kind::Runtime,
            search: vec![dir],
            ..Default::default()
        };
        let tool = Component {
            id: "tool",
            name: "tool",
            command: "tool-oxide-test",
            source: Source::Command {
                program: "pm-oxide-test",
                args: vec!["it"],
                env: vec![("OUT", "{bin}")],
            },
            requires: vec!["rt"],
            ..Default::default()
        };
        let root = d.join("components");
        let all = vec![rt, tool.clone()];
        assert_eq!(run_command(&tool, Some(&root), &all).unwrap(), "put it");
        let i = installed_in(&root, "tool").unwrap();
        assert_eq!(i.version, "");
        assert_eq!(i.program, root.join("tool/bin/tool-oxide-test"));
        // Without what it requires, its program isn't found.
        let e = run_command(&tool, Some(&root), &all[1..]).unwrap_err();
        assert!(e.contains("isn't installed"), "{e}");
        std::fs::remove_dir_all(d).unwrap();
    }
}
