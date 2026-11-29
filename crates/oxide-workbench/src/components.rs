//! Components (D-570): tools a language can install from Settings ▸
//! Components, its language servers' programs first. A language names
//! where each is published, not a version: Install and Update take the
//! project's latest release from there (GitHub's releases, or HashiCorp's),
//! check it against the SHA-256 the project publishes for it, and keep it
//! in OxIDE's data folder (`components/<id>/<version>/`), where servers
//! look first. A tool installed by a package manager (a language's own,
//! or a system's) is installed by running its command, which updates it
//! too, and is found where that puts it.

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
    /// updates it; run with the user's say-so, its output shown.
    Command {
        program: &'static str,
        args: Vec<&'static str>,
    },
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
    /// Installed by OxIDE (into its data folder), not by a package manager.
    pub fn downloads(&self) -> bool {
        !matches!(self.source, Source::Command { .. })
    }

    /// The command line a `Command` source runs, as shown.
    pub fn command_line(&self) -> Option<String> {
        match &self.source {
            Source::Command { program, args } => Some(
                std::iter::once(*program)
                    .chain(args.iter().copied())
                    .collect::<Vec<_>>()
                    .join(" "),
            ),
            _ => None,
        }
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
    r.as_ref()?
        .components
        .iter()
        .filter(|c| c.command == command)
        .find_map(|c| installed_in(&root, c.id))
        .map(|i| i.program)
}

/// Where `c`'s program is, however it was installed: OxIDE's, else on
/// `PATH`, the usual folders or its server's own.
pub fn found(c: &Component) -> Option<PathBuf> {
    if let Some(i) = installed(c.id) {
        return Some(i.program);
    }
    let mut dirs = crate::agents::program_dirs();
    if let Some(home) = std::env::var_os("HOME") {
        let r = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(extra) = r.as_ref().and_then(|r| r.home_dirs.get(c.command)) {
            dirs.extend(extra.iter().map(|d| Path::new(&home).join(d)));
        }
    }
    crate::agents::find_program_in(&dirs, &exe(c.command))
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

fn json(url: &str) -> Result<serde_json::Value, String> {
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
        Source::Command { .. } => Err("it's installed by its package manager".into()),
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

/// Run a `Command` source's command; its output's last lines on failure.
pub fn run_command(c: &Component) -> Result<String, String> {
    let Source::Command { program, args } = &c.source else {
        return Err("it isn't installed by a command".into());
    };
    let path = crate::agents::find_program(&exe(program))
        .ok_or_else(|| format!("{program} isn't installed, so {} can't be", c.name))?;
    let mut cmd = crate::agents::command_at(&path, args);
    let out = std::process::Command::new(&cmd.program)
        .args(std::mem::take(&mut cmd.args))
        .envs(cmd.env)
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
    if out.status.success() {
        Ok(tail)
    } else {
        Err(if tail.is_empty() {
            format!("{program} failed ({})", out.status)
        } else {
            tail
        })
    }
}

/// The installs under way or done this session, and the latest versions
/// asked for, by component.
#[derive(Default)]
pub struct Jobs {
    jobs: HashMap<&'static str, Arc<Mutex<Job>>>,
    latest: Arc<Mutex<HashMap<&'static str, Result<String, String>>>>,
    asked: bool,
}

impl Jobs {
    pub fn job(&self, id: &str) -> Option<Job> {
        self.jobs
            .get(id)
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

    /// Install (or update) `c` on a worker; `wake` as it goes. A finished
    /// or failed job can be started again.
    pub fn start(&mut self, c: &Component, wake: impl Fn() + Send + Sync + 'static) {
        if self
            .job(c.id)
            .is_some_and(|j| !matches!(j, Job::Done(_) | Job::Failed(_)))
        {
            return;
        }
        let job = Arc::new(Mutex::new(Job::Checking));
        self.jobs.insert(c.id, job.clone());
        let (c, versions) = (c.clone(), self.latest.clone());
        let _ = std::thread::Builder::new()
            .name("component-install".into())
            .spawn(move || {
                let set = |j: Job| {
                    if let Ok(mut s) = job.lock() {
                        *s = j;
                    }
                    wake();
                };
                let result = if c.downloads() {
                    match (latest(&c), dir()) {
                        (Ok(r), Some(root)) => {
                            set(Job::Downloading(None));
                            if let Ok(mut l) = versions.lock() {
                                l.insert(c.id, Ok(r.version.clone()));
                            }
                            install(&c, &r, &root, &|p| set(Job::Downloading(p))).map(|i| i.version)
                        }
                        (Err(e), _) => Err(e),
                        (_, None) => Err("there's no data folder to keep it in".into()),
                    }
                } else {
                    set(Job::Running);
                    run_command(&c)
                };
                set(match result {
                    Ok(v) => Job::Done(v),
                    Err(e) => Job::Failed(e),
                });
            });
    }

    /// Forget `id`'s finished job (after Remove).
    pub fn forget(&mut self, id: &str) {
        self.jobs.remove(id);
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
            home: "",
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
}
