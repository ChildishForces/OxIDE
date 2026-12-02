//! The `docker` CLI (D-892): what's listed, parsed from its JSON lines,
//! and the commands for what's asked. Everything runs `docker` as a
//! process, with the context the settings name.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

/// Where `docker` is and which context to use.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Docker {
    pub program: PathBuf,
    /// Empty: the current one.
    pub context: String,
}

/// Places `docker` is installed beyond the `PATH` (an app launched from
/// the Dock gets a short one).
const KNOWN: &[&str] = &[
    "/usr/local/bin/docker",
    "/opt/homebrew/bin/docker",
    "/usr/bin/docker",
    "/Applications/Docker.app/Contents/Resources/bin/docker",
    "/Applications/OrbStack.app/Contents/MacOS/xbin/docker",
];

/// The `docker` program: the setting's, else on the `PATH`, else where
/// the common installs put it. Looked for, never run.
pub fn find(setting: &str) -> Option<PathBuf> {
    let set = setting.trim();
    if !set.is_empty() {
        let p = PathBuf::from(set);
        return p.is_file().then_some(p);
    }
    let name = if cfg!(windows) {
        "docker.exe"
    } else {
        "docker"
    };
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let p = dir.join(name);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        let p = Path::new(&home).join(".orbstack/bin/docker");
        if p.is_file() {
            return Some(p);
        }
    }
    KNOWN.iter().map(PathBuf::from).find(|p| p.is_file())
}

impl Docker {
    /// A `docker` command with the context, if one is set.
    pub fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(&self.program);
        if !self.context.is_empty() {
            c.args(["--context", &self.context]);
        }
        c.args(args);
        c.stdin(Stdio::null());
        c
    }

    /// Run it to the end: its output, or its error's text.
    pub fn run(&self, args: &[&str]) -> Result<String, String> {
        let out = self
            .command(args)
            .output()
            .map_err(|e| format!("can't run {}: {e}", self.program.display()))?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        } else {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            Err(if err.is_empty() {
                format!("docker {} failed", args.join(" "))
            } else {
                err
            })
        }
    }

    /// Run it feeding `input` on its standard input (a password).
    pub fn run_with_input(&self, args: &[&str], input: &str) -> Result<String, String> {
        use std::io::Write;
        let mut child = self
            .command(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("can't run {}: {e}", self.program.display()))?;
        if let Some(mut i) = child.stdin.take() {
            let _ = i.write_all(input.as_bytes());
        }
        let out = child.wait_with_output().map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
        }
    }

    /// Everything listed, or why not (the daemon isn't running).
    pub fn snapshot(&self) -> Result<Snapshot, String> {
        let version = self.run(&["version", "--format", "{{.Server.Version}}"])?;
        let containers =
            parse_containers(&self.run(&["ps", "-a", "--no-trunc", "--format", "json"])?);
        let images = parse_images(&self.run(&["images", "--no-trunc", "--format", "json"])?);
        let networks =
            parse_networks(&self.run(&["network", "ls", "--no-trunc", "--format", "json"])?);
        let volumes = parse_volumes(&self.run(&["volume", "ls", "--format", "json"])?);
        let context = self
            .run(&["context", "show"])
            .map(|c| c.trim().to_string())
            .unwrap_or_default();
        Ok(Snapshot {
            version: version.trim().to_string(),
            context,
            containers,
            images,
            networks,
            volumes,
        })
    }

    /// The contexts (`docker context ls`), for the settings' choice.
    pub fn contexts(&self) -> Vec<String> {
        self.run(&["context", "ls", "--format", "{{.Name}}"])
            .map(|s| s.lines().map(str::to_string).collect())
            .unwrap_or_default()
    }

    /// Call `each` with every line `args` prints until it ends or `each`
    /// returns false (`docker events`, `docker logs -f`). Both output
    /// streams are read; the child is killed when it stops.
    pub fn stream(
        &self,
        args: &[&str],
        stop: &std::sync::atomic::AtomicBool,
        mut each: impl FnMut(String, bool) -> bool + Send,
    ) -> Result<(), String> {
        let mut child = self
            .command(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("can't run {}: {e}", self.program.display()))?;
        let (tx, rx) = std::sync::mpsc::channel::<Option<(String, bool)>>();
        let mut readers = Vec::new();
        for (stream, err) in [
            (
                child
                    .stdout
                    .take()
                    .map(|s| Box::new(s) as Box<dyn std::io::Read + Send>),
                false,
            ),
            (
                child
                    .stderr
                    .take()
                    .map(|s| Box::new(s) as Box<dyn std::io::Read + Send>),
                true,
            ),
        ] {
            let Some(stream) = stream else { continue };
            let tx = tx.clone();
            readers.push(std::thread::spawn(move || {
                for line in BufReader::new(stream).lines() {
                    let Ok(line) = line else { break };
                    if tx.send(Some((line, err))).is_err() {
                        break;
                    }
                }
                let _ = tx.send(None);
            }));
        }
        drop(tx);
        let mut open = readers.len();
        while open > 0 {
            if stop.load(std::sync::atomic::Ordering::Relaxed) {
                break;
            }
            match rx.recv_timeout(std::time::Duration::from_millis(200)) {
                Ok(Some((line, err))) => {
                    if !each(line, err) {
                        break;
                    }
                }
                Ok(None) => open -= 1,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(_) => break,
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        Ok(())
    }
}

/// What Docker has.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub version: String,
    pub context: String,
    pub containers: Vec<Container>,
    pub images: Vec<Image>,
    pub networks: Vec<Network>,
    pub volumes: Vec<Volume>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Container {
    pub id: String,
    pub name: String,
    pub image: String,
    /// `running`, `exited`, `paused`, `created`, `restarting`, `dead`.
    pub state: String,
    /// `Up 3 hours`, `Exited (0) 2 days ago`.
    pub status: String,
    pub ports: String,
    pub labels: Vec<(String, String)>,
}

impl Container {
    pub fn running(&self) -> bool {
        self.state == "running" || self.state == "restarting"
    }

    pub fn paused(&self) -> bool {
        self.state == "paused"
    }

    /// A Compose project's, if it's one: the project and its service.
    pub fn compose(&self) -> Option<(&str, &str)> {
        let get = |k: &str| {
            self.labels
                .iter()
                .find(|(key, _)| key == k)
                .map(|(_, v)| v.as_str())
        };
        Some((
            get("com.docker.compose.project")?,
            get("com.docker.compose.service")?,
        ))
    }

    pub fn label(&self, key: &str) -> Option<&str> {
        self.labels
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Image {
    /// `sha256:…` (full).
    pub id: String,
    pub repository: String,
    pub tag: String,
    pub size: String,
    pub created: String,
    /// Containers using it.
    pub containers: u32,
}

impl Image {
    /// `repo:tag`, or `<none>` with its short id (a dangling image).
    pub fn label(&self) -> String {
        if self.repository == "<none>" || self.repository.is_empty() {
            format!("<none> ({})", short_id(&self.id))
        } else if self.tag == "<none>" || self.tag.is_empty() {
            format!("{} ({})", self.repository, short_id(&self.id))
        } else {
            format!("{}:{}", self.repository, self.tag)
        }
    }

    /// What `docker` takes for it: `repo:tag`, else its id.
    pub fn reference(&self) -> String {
        if self.repository == "<none>" || self.tag == "<none>" || self.repository.is_empty() {
            self.id.clone()
        } else {
            format!("{}:{}", self.repository, self.tag)
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Network {
    pub id: String,
    pub name: String,
    pub driver: String,
    pub labels: Vec<(String, String)>,
}

impl Network {
    /// Docker's own, which can't be removed.
    pub fn builtin(&self) -> bool {
        matches!(self.name.as_str(), "bridge" | "host" | "none")
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Volume {
    pub name: String,
    pub driver: String,
    pub labels: Vec<(String, String)>,
}

/// The first 12 hex digits of an id (`sha256:` dropped), as `docker` shows.
pub fn short_id(id: &str) -> &str {
    let id = id.strip_prefix("sha256:").unwrap_or(id);
    &id[..id.len().min(12)]
}

fn s(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or_default().to_string()
}

/// `a=1,b=2` as `docker` prints labels (values may hold commas: a part
/// without `=` belongs to the value before it).
pub fn parse_labels(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for part in text.split(',') {
        match part.split_once('=') {
            Some((k, v)) if !k.is_empty() && !k.contains(' ') => {
                out.push((k.to_string(), v.to_string()));
            }
            _ => {
                if let Some(last) = out.last_mut() {
                    last.1.push(',');
                    last.1.push_str(part);
                }
            }
        }
    }
    out
}

fn lines(text: &str) -> impl Iterator<Item = Value> + '_ {
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| serde_json::from_str(l).ok())
}

pub fn parse_containers(text: &str) -> Vec<Container> {
    let mut v: Vec<Container> = lines(text)
        .map(|c| Container {
            id: s(&c, "ID"),
            name: s(&c, "Names"),
            image: s(&c, "Image"),
            state: s(&c, "State"),
            status: s(&c, "Status"),
            ports: s(&c, "Ports"),
            labels: parse_labels(&s(&c, "Labels")),
        })
        .collect();
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

pub fn parse_images(text: &str) -> Vec<Image> {
    let mut v: Vec<Image> = lines(text)
        .map(|i| Image {
            id: s(&i, "ID"),
            repository: s(&i, "Repository"),
            tag: s(&i, "Tag"),
            size: s(&i, "Size"),
            created: s(&i, "CreatedSince"),
            containers: s(&i, "Containers").parse().unwrap_or(0),
        })
        .collect();
    // `docker images` lists an image once a tag: keep each.
    v.sort_by_key(|i| i.label());
    v
}

pub fn parse_networks(text: &str) -> Vec<Network> {
    let mut v: Vec<Network> = lines(text)
        .map(|n| Network {
            id: s(&n, "ID"),
            name: s(&n, "Name"),
            driver: s(&n, "Driver"),
            labels: parse_labels(&s(&n, "Labels")),
        })
        .collect();
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

pub fn parse_volumes(text: &str) -> Vec<Volume> {
    let mut v: Vec<Volume> = lines(text)
        .map(|n| Volume {
            name: s(&n, "Name"),
            driver: s(&n, "Driver"),
            labels: parse_labels(&s(&n, "Labels")),
        })
        .collect();
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

/// A container's tables from `docker inspect`: its environment, ports,
/// volume bindings and labels.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inspected {
    /// The whole of it, indented.
    pub json: String,
    pub env: Vec<Vec<String>>,
    pub ports: Vec<Vec<String>>,
    pub mounts: Vec<Vec<String>>,
    pub labels: Vec<Vec<String>>,
}

pub fn parse_inspect(text: &str) -> Inspected {
    let v: Value = serde_json::from_str(text).unwrap_or(Value::Null);
    let item = v.get(0).cloned().unwrap_or(v);
    let json = serde_json::to_string_pretty(&item).unwrap_or_default();
    let env = item["Config"]["Env"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| e.as_str())
        .map(|e| {
            let (k, v) = e.split_once('=').unwrap_or((e, ""));
            vec![k.to_string(), v.to_string()]
        })
        .collect();
    let mut ports = Vec::new();
    if let Some(map) = item["NetworkSettings"]["Ports"].as_object() {
        for (port, binds) in map {
            match binds.as_array() {
                Some(b) if !b.is_empty() => {
                    for bind in b {
                        ports.push(vec![
                            port.clone(),
                            format!("{}:{}", s(bind, "HostIp"), s(bind, "HostPort")),
                        ]);
                    }
                }
                _ => ports.push(vec![port.clone(), String::new()]),
            }
        }
    }
    let mounts = item["Mounts"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|m| {
            let source = match s(m, "Type").as_str() {
                "volume" => s(m, "Name"),
                _ => s(m, "Source"),
            };
            vec![
                source,
                s(m, "Destination"),
                s(m, "Type"),
                if m["RW"].as_bool() == Some(false) {
                    "read-only".into()
                } else {
                    String::new()
                },
            ]
        })
        .collect();
    let mut labels: Vec<Vec<String>> = item["Config"]["Labels"]
        .as_object()
        .or_else(|| item["Labels"].as_object())
        .into_iter()
        .flatten()
        .map(|(k, v)| vec![k.clone(), v.as_str().unwrap_or_default().to_string()])
        .collect();
    labels.sort();
    Inspected {
        json,
        env,
        ports,
        mounts,
        labels,
    }
}

/// `docker top`'s table: its header's columns, and each process (the
/// last column, the command, keeps its spaces).
pub fn parse_top(text: &str) -> (Vec<String>, Vec<Vec<String>>) {
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let Some(header) = lines.next() else {
        return (Vec::new(), Vec::new());
    };
    let columns: Vec<String> = header.split_whitespace().map(str::to_string).collect();
    let n = columns.len();
    let rows = lines
        .map(|l| {
            let mut row: Vec<String> = Vec::with_capacity(n);
            let mut rest = l.trim_start();
            while row.len() + 1 < n {
                let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
                row.push(rest[..end].to_string());
                rest = rest[end..].trim_start();
            }
            row.push(rest.to_string());
            row
        })
        .collect();
    (columns, rows)
}

/// A file in a container's folder (`ls -la`).
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub dir: bool,
    pub size: String,
    pub modified: String,
    pub mode: String,
    /// A link's target.
    pub link: Option<String>,
}

/// `ls -la`'s lines (GNU's and BusyBox's): mode, links, owner, group,
/// size, three parts of a date, then the name (`name -> target` for a
/// link). `.` and `..` are left out.
pub fn parse_ls(text: &str) -> Vec<Entry> {
    let mut out: Vec<Entry> = text
        .lines()
        .filter_map(|l| {
            let mut rest = l.trim_start();
            let mut parts = Vec::new();
            for _ in 0..8 {
                let end = rest.find(char::is_whitespace)?;
                parts.push(&rest[..end]);
                rest = rest[end..].trim_start();
            }
            let mode = parts[0];
            if !mode.starts_with(['-', 'd', 'l', 'c', 'b', 'p', 's']) || rest.is_empty() {
                return None;
            }
            let (name, link) = match rest.split_once(" -> ") {
                Some((n, t)) if mode.starts_with('l') => (n.to_string(), Some(t.to_string())),
                _ => (rest.to_string(), None),
            };
            if name == "." || name == ".." {
                return None;
            }
            Some(Entry {
                name,
                dir: mode.starts_with('d'),
                size: parts[4].to_string(),
                modified: format!("{} {} {}", parts[5], parts[6], parts[7]),
                mode: mode.to_string(),
                link,
            })
        })
        .collect();
    // Folders first, then by name.
    out.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| a.name.cmp(&b.name)));
    out
}

/// `path`'s folder above (`/` stays).
pub fn parent(path: &str) -> String {
    let p = path.trim_end_matches('/');
    match p.rfind('/') {
        Some(0) | None => "/".into(),
        Some(i) => p[..i].to_string(),
    }
}

/// `dir` and `name` joined with one slash.
pub fn join(dir: &str, name: &str) -> String {
    format!("{}/{}", dir.trim_end_matches('/'), name)
}

/// Create Container…'s choices, as `docker run` takes them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RunSpec {
    pub image: String,
    pub name: String,
    /// `8080:80`, `127.0.0.1:5432:5432`.
    pub ports: String,
    /// `KEY=value`, one a line (or comma-separated).
    pub env: String,
    /// `/host/path:/container/path[:ro]`, or `volume:/path`.
    pub volumes: String,
    /// The command and its arguments (shell quoting).
    pub command: String,
    /// Deleted when it stops (`--rm`).
    pub remove: bool,
}

/// A field's list: items a line or comma apart, trimmed, blanks dropped.
pub fn list(text: &str) -> Vec<String> {
    text.split(['\n', ','])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// Words as a shell splits them: spaces apart, `'…'` and `"…"` kept whole,
/// `\` escaping the next character.
pub fn words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut any = false;
    let mut quote: Option<char> = None;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => word.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                any = true;
            }
            (None, '\\') => {
                if let Some(n) = chars.next() {
                    word.push(n);
                    any = true;
                }
            }
            (None, c) if c.is_whitespace() => {
                if any || !word.is_empty() {
                    out.push(std::mem::take(&mut word));
                    any = false;
                }
            }
            (None, c) => word.push(c),
        }
    }
    if any || !word.is_empty() {
        out.push(word);
    }
    out
}

impl RunSpec {
    /// `docker run -d …` for it.
    pub fn args(&self) -> Vec<String> {
        let mut a: Vec<String> = vec!["run".into(), "-d".into()];
        if !self.name.trim().is_empty() {
            a.extend(["--name".into(), self.name.trim().to_string()]);
        }
        if self.remove {
            a.push("--rm".into());
        }
        for p in list(&self.ports) {
            a.extend(["-p".into(), p]);
        }
        for e in list(&self.env) {
            a.extend(["-e".into(), e]);
        }
        for v in list(&self.volumes) {
            a.extend(["-v".into(), v]);
        }
        a.push(self.image.clone());
        a.extend(words(&self.command));
        a
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_parse() {
        let ps = r#"{"Command":"\"./app\"","ID":"458bc6ce","Image":"site","Labels":"com.docker.compose.project=vault,com.docker.compose.service=site,org.opencontainers.image.description=Fast, small,x=1","Names":"vault-site-1","Ports":"0.0.0.0:8080->80/tcp","State":"running","Status":"Up 3 hours"}
{"ID":"1428a266","Image":"alpine","Labels":"","Names":"alone","State":"exited","Status":"Exited (0) 2 days ago"}"#;
        let c = parse_containers(ps);
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].name, "alone");
        assert!(!c[0].running());
        assert_eq!(c[1].compose(), Some(("vault", "site")));
        assert_eq!(
            c[1].label("org.opencontainers.image.description"),
            Some("Fast, small")
        );
        assert!(c[1].running());
        let images = parse_images(
            r#"{"Containers":"1","CreatedSince":"2 weeks ago","ID":"sha256:42a1f12f5bdc0000","Repository":"site","Size":"178MB","Tag":"latest"}
{"Containers":"0","CreatedSince":"1 day ago","ID":"sha256:abcdef1234567890","Repository":"<none>","Size":"5MB","Tag":"<none>"}"#,
        );
        assert_eq!(images[0].label(), "<none> (abcdef123456)");
        assert_eq!(images[0].reference(), "sha256:abcdef1234567890");
        assert_eq!(images[1].label(), "site:latest");
        assert_eq!(images[1].containers, 1);
        let n = parse_networks(r#"{"Driver":"bridge","ID":"f3e6","Labels":"","Name":"bridge"}"#);
        assert!(n[0].builtin());
        let v = parse_volumes(
            r#"{"Driver":"local","Labels":"com.docker.volume.anonymous=","Name":"data"}"#,
        );
        assert_eq!(
            v[0].labels,
            [("com.docker.volume.anonymous".into(), String::new())]
        );
    }

    #[test]
    fn inspect_tables() {
        let text = r#"[{"Config":{"Env":["PATH=/usr/bin","EMPTY="],"Labels":{"b":"2","a":"1"}},
          "NetworkSettings":{"Ports":{"80/tcp":[{"HostIp":"0.0.0.0","HostPort":"8080"}],"443/tcp":null}},
          "Mounts":[{"Type":"bind","Source":"/src","Destination":"/app","RW":false},
                    {"Type":"volume","Name":"data","Source":"/var/lib/x","Destination":"/data","RW":true}]}]"#;
        let i = parse_inspect(text);
        assert_eq!(
            i.env,
            [
                vec!["PATH".to_string(), "/usr/bin".into()],
                vec!["EMPTY".into(), String::new()]
            ]
        );
        assert!(
            i.ports
                .contains(&vec!["80/tcp".to_string(), "0.0.0.0:8080".into()])
        );
        assert!(
            i.ports
                .contains(&vec!["443/tcp".to_string(), String::new()])
        );
        assert_eq!(i.mounts[0], ["/src", "/app", "bind", "read-only"]);
        assert_eq!(i.mounts[1][0], "data");
        assert_eq!(i.labels[0], ["a", "1"]);
        assert!(i.json.contains("\"Env\""));
    }

    #[test]
    fn top_ls_and_run() {
        let (cols, rows) = parse_top(
            "UID   PID   PPID  C  STIME  TTY  TIME      CMD\nroot  1234  1200  0  16:59  ?    00:00:00  sleep 900\n",
        );
        assert_eq!(cols.len(), 8);
        assert_eq!(rows[0][7], "sleep 900");
        let ls = parse_ls(
            "total 8\ndrwxr-xr-x    2 root     root          4096 May 27 16:59 bin\n-rw-r--r--    1 root     root            12 May 27 16:59 my file.txt\nlrwxrwxrwx    1 root     root             7 May 27 16:59 lib64 -> lib\ndrwxr-xr-x    1 root root 4096 May 27 16:59 .\n",
        );
        let names: Vec<&str> = ls.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["bin", "lib64", "my file.txt"]);
        assert!(ls[0].dir);
        assert_eq!(ls[1].link.as_deref(), Some("lib"));
        assert_eq!(ls[2].size, "12");
        assert_eq!(parent("/usr/lib"), "/usr");
        assert_eq!(parent("/usr"), "/");
        assert_eq!(join("/", "bin"), "/bin");
        let spec = RunSpec {
            image: "alpine:3".into(),
            name: "web".into(),
            ports: "8080:80, 127.0.0.1:9000:9000".into(),
            env: "A=1\nB=two words".into(),
            volumes: "/src:/app:ro".into(),
            command: "sh -c 'echo hi; sleep 5'".into(),
            remove: true,
        };
        assert_eq!(
            spec.args(),
            [
                "run",
                "-d",
                "--name",
                "web",
                "--rm",
                "-p",
                "8080:80",
                "-p",
                "127.0.0.1:9000:9000",
                "-e",
                "A=1",
                "-e",
                "B=two words",
                "-v",
                "/src:/app:ro",
                "alpine:3",
                "sh",
                "-c",
                "echo hi; sleep 5"
            ]
        );
        assert_eq!(words(r#"a "b c" d\ e ''"#), ["a", "b c", "d e", ""]);
    }
}
