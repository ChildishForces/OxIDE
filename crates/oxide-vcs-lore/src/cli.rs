//! Running the user's `lore` and reading its events: with `--json` it
//! prints one a line, ending in `complete` with an error code and message.

use std::io;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

/// Lore's error codes OxIDE tells apart.
pub mod code {
    /// The server hasn't what's asked for (sign-in, for one).
    pub const NOT_SUPPORTED: i32 = 9;
    /// The server can't be reached.
    pub const DISCONNECTED: i32 = 28;
    /// The branch has revisions the push or commit isn't on.
    pub const MOVED_ON: i32 = 41;
    /// Local changes are in the way of a sync or a switch.
    pub const LOCAL_CHANGES: i32 = 44;
    /// A branch of that name is here or at the server.
    pub const BRANCH_EXISTS: i32 = 57;
    /// A file isn't in the revision asked for.
    pub const FILE_NOT_FOUND: i32 = 82;
    /// A file isn't in the current revision.
    pub const NODE_NOT_FOUND: i32 = 83;
}

/// Said when there's no `lore` to run.
pub const NOT_INSTALLED: &str = "Lore isn't installed: there's no `lore` on the PATH";

/// A command's events.
#[derive(Debug, Default)]
pub struct Events(pub Vec<Value>);

impl Events {
    /// The data of each event called `name`, in order.
    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Value> {
        let events = self.0.iter().filter(move |e| e["tagName"] == name);
        events.map(|e| &e["data"])
    }

    pub fn first<'a>(&'a self, name: &'a str) -> Option<&'a Value> {
        self.all(name).next()
    }

    pub fn parse(output: &str) -> Events {
        Events(
            output
                .lines()
                .filter_map(|line| serde_json::from_str(line).ok())
                .collect(),
        )
    }

    /// The files a sync or switch says local changes keep it from writing.
    fn in_the_way(&self) -> Vec<String> {
        let said = self.all("log").filter_map(|l| l["message"].as_str());
        let mut files: Vec<String> = said
            .filter_map(|m| {
                let deleted = "Deleted file is currently modified in file system: ";
                if let Some(file) = m.strip_prefix(deleted) {
                    return Some(file.trim().to_string());
                }
                let rest = m.strip_prefix("File has local changes: ")?;
                let end = rest.rfind(" (incoming size").unwrap_or(rest.len());
                Some(rest[..end].to_string())
            })
            .collect();
        files.sort();
        files.dedup();
        files
    }
}

/// Why a command failed.
#[derive(Debug)]
pub struct Failure {
    /// Lore's error code.
    pub code: i32,
    pub message: String,
    /// The files in the way, for [`code::LOCAL_CHANGES`].
    pub files: Vec<String>,
}

impl From<Failure> for String {
    fn from(f: Failure) -> String {
        match (f.code, f.files.is_empty()) {
            (code::DISCONNECTED, _) => "Lore's server can't be reached".into(),
            (code::LOCAL_CHANGES, false) => {
                format!("{}: {}", f.message, f.files.join(", "))
            }
            _ => f.message,
        }
    }
}

/// The events of a finished command, or why it failed.
fn answer(exit: Option<i32>, stdout: &str, stderr: &str) -> Result<Events, Failure> {
    let events = Events::parse(stdout);
    let complete = events.first("complete");
    let status = complete.and_then(|c| c["status"].as_i64());
    if exit == Some(0) && status.unwrap_or(0) == 0 {
        return Ok(events);
    }
    let message = complete.and_then(|c| c["error"]["message"].as_str());
    let message = message.filter(|m| !m.is_empty()).map(str::to_string);
    let said = stderr.trim();
    Err(Failure {
        code: status.map(|s| s as i32).or(exit).unwrap_or(-1),
        message: message.unwrap_or_else(|| match said {
            "" => "Lore failed and didn't say why".into(),
            _ => said.to_string(),
        }),
        files: events.in_the_way(),
    })
}

/// `lore args…` in the repository at `root`, to be run.
pub fn command(root: &Path, args: &[&str]) -> Command {
    let mut command = Command::new("lore");
    command
        .args(["--json", "--non-interactive"])
        .args(args)
        .current_dir(root)
        .stdin(Stdio::null());
    // Not the user's own settings and stores.
    #[cfg(test)]
    command
        .env("HOME", crate::tests::home())
        .env("LORE_USE_SERVICE", "0")
        .env("LORE_LOG_FILE", "0");
    command
}

/// Run `lore` in the repository at `root`.
pub fn run(root: &Path, args: &[&str]) -> Result<Events, Failure> {
    let output = command(root, args).output().map_err(|e| Failure {
        code: -1,
        message: match e.kind() {
            io::ErrorKind::NotFound => NOT_INSTALLED.into(),
            _ => format!("Can't run lore: {e}"),
        },
        files: Vec::new(),
    })?;
    answer(
        output.status.code(),
        &String::from_utf8_lossy(&output.stdout),
        &String::from_utf8_lossy(&output.stderr),
    )
}

/// The most bytes of paths given to one command: Windows takes 32,767
/// characters in all.
const PATHS: usize = 24_000;

/// Run `lore args… -- paths…`, as many times as the paths need. A failure
/// leaves the rest undone.
pub fn run_paths(root: &Path, args: &[&str], paths: &[String]) -> Result<Events, Failure> {
    let mut all = Events::default();
    for some in batches(paths) {
        let mut line = args.to_vec();
        line.push("--");
        line.extend(some.iter().map(String::as_str));
        all.0.extend(run(root, &line)?.0);
    }
    Ok(all)
}

fn batches(paths: &[String]) -> Vec<&[String]> {
    let mut out = Vec::new();
    let (mut start, mut size) = (0, 0);
    for (i, path) in paths.iter().enumerate() {
        if i > start && size + path.len() > PATHS {
            out.push(&paths[start..i]);
            (start, size) = (i, 0);
        }
        size += path.len() + 1;
    }
    if start < paths.len() {
        out.push(&paths[start..]);
    }
    out
}

/// `path` (absolute) as Lore's commands take it: from the root, with `/`.
/// Lore refuses a name that starts with `-`, even after `--`.
pub fn relative(root: &Path, path: &Path) -> Option<String> {
    let parts: Option<Vec<&str>> = path
        .strip_prefix(root)
        .ok()?
        .components()
        .map(|c| match c {
            Component::Normal(name) => name.to_str(),
            _ => None,
        })
        .collect();
    let rel = parts.filter(|p| !p.is_empty())?.join("/");
    Some(match rel.starts_with('-') {
        true => format!("./{rel}"),
        false => rel,
    })
}

/// A path in an event, absolute.
pub fn absolute(root: &Path, path: &str) -> PathBuf {
    let parts = path.split('/').filter(|p| !p.is_empty());
    parts.fold(root.to_path_buf(), |at, part| at.join(part))
}

/// An id in an event; all zeros is none.
pub fn id(value: &Value) -> Option<String> {
    let id = value.as_str()?;
    (id.bytes().any(|b| b != b'0')).then(|| id.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_and_failures() {
        let ok = r#"{"tagName":"branchArchive","data":{"name":"x"}}
{"tagName":"complete","data":{"status":0,"error":{"errorCode":0,"message":""}}}"#;
        let events = answer(Some(0), ok, "").unwrap();
        assert_eq!(events.first("branchArchive").unwrap()["name"], "x");

        let blocked = r#"{"tagName":"log","data":{"message":"File has local changes: a (b).txt (incoming size 17 bytes, file system size 20 bytes)"}}
{"tagName":"log","data":{"message":"Deleted file is currently modified in file system: f2.txt"}}
{"tagName":"complete","data":{"status":44,"error":{"errorCode":44,"message":"Local modifications prevent synchronization"}}}"#;
        let failed = answer(Some(44), blocked, "").unwrap_err();
        assert_eq!(failed.code, code::LOCAL_CHANGES);
        assert_eq!(failed.files, ["a (b).txt", "f2.txt"]);
        assert_eq!(
            String::from(failed),
            "Local modifications prevent synchronization: a (b).txt, f2.txt"
        );

        // Arguments it doesn't know: no events, only text.
        let failed = answer(Some(2), "", "error: unrecognized subcommand\n").unwrap_err();
        assert_eq!(failed.code, 2);
        assert_eq!(String::from(failed), "error: unrecognized subcommand");
    }

    #[test]
    fn paths_as_lore_takes_them() {
        let root = Path::new("/p");
        let rel = |p: &str| relative(root, Path::new(p));
        assert_eq!(rel("/p/a/b.txt").as_deref(), Some("a/b.txt"));
        assert_eq!(rel("/p/-x").as_deref(), Some("./-x"));
        assert_eq!(rel("/p"), None);
        assert_eq!(rel("/q/a"), None);
        assert_eq!(rel("/p/../q"), None);
        assert_eq!(absolute(root, "a/b.txt"), Path::new("/p/a/b.txt"));
        assert_eq!(id(&"000".into()), None);
        assert_eq!(id(&"0a0".into()).as_deref(), Some("0a0"));
    }

    #[test]
    fn many_paths_in_several_commands() {
        let paths: Vec<String> = (0..5000)
            .map(|i| format!("folder/file{i:05}.txt"))
            .collect();
        let split = batches(&paths);
        assert!(split.len() > 1);
        assert!(split.iter().all(|b| !b.is_empty()));
        assert_eq!(split.concat(), paths);
        assert!(batches(&[]).is_empty());
    }
}
