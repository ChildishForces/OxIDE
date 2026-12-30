//! Running the user's `jj` and reading what it prints: a line of JSON for
//! each thing, from templates. What's given to it is quoted for the
//! language it's in: revisions and files are expressions, not names.

use std::io;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

/// Said when there's no `jj` to run.
pub const NOT_INSTALLED: &str = "Jujutsu isn't installed: there's no `jj` on the PATH";

/// What a command does about the files on disk (ADR 0028).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// Reads the repository as jj last saw it: the disk isn't looked at.
    Seen,
    /// Reads the files as they are, and adds nothing to the user's
    /// operation log.
    Fresh,
    /// Something the user asked for: jj takes the files in and logs it.
    Write,
}

/// Why a command failed: what jj said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure(pub String);

impl Failure {
    /// jj won't read the files: Git, or another workspace, moved on
    /// without it.
    pub fn stale(&self) -> bool {
        self.0.contains("working copy is stale")
    }

    /// The file asked for isn't there.
    pub fn no_file(&self) -> bool {
        self.0.contains("No such path")
    }

    /// The server's bookmark isn't where it was last seen, or was moved
    /// here and there.
    pub fn moved_on(&self) -> bool {
        self.0.contains("unexpectedly moved on the remote") || self.0.contains("is conflicted")
    }
}

impl From<Failure> for String {
    fn from(f: Failure) -> String {
        f.0
    }
}

/// `jj args…` in the repository at `root`, to be run.
pub fn command(root: &Path, how: How, args: &[&str]) -> Command {
    let mut command = Command::new("jj");
    command.args(["--no-pager", "--color=never"]);
    // It would break JSON lines too.
    command.args(["--config", "ui.log-word-wrap=false"]);
    match how {
        How::Seen => {
            command.arg("--ignore-working-copy");
        }
        How::Fresh => {
            command.arg("--no-integrate-operation");
        }
        How::Write => {}
    }
    command
        .args(args)
        .current_dir(root)
        .stdin(Stdio::null())
        // The `git` it fetches and pushes with never asks: nobody would
        // see it.
        .env("GIT_TERMINAL_PROMPT", "0");
    // Not the user's own settings.
    #[cfg(test)]
    command
        .env("HOME", crate::tests::home())
        .env("JJ_CONFIG", crate::tests::home().join("jj.toml"))
        .env("GIT_CONFIG_GLOBAL", "/dev/null");
    command
}

/// What jj printed, on each of its outputs.
#[derive(Clone, Debug, Default)]
pub struct Said {
    pub out: Vec<u8>,
    pub err: String,
}

/// Run `jj` in the repository at `root`.
pub fn run(root: &Path, how: How, args: &[&str]) -> Result<Said, Failure> {
    let output = command(root, how, args).output().map_err(|e| {
        Failure(match e.kind() {
            io::ErrorKind::NotFound => NOT_INSTALLED.into(),
            _ => format!("Can't run Jujutsu: {e}"),
        })
    })?;
    let err = String::from_utf8_lossy(&output.stderr);
    match output.status.success() {
        true => Ok(Said {
            out: output.stdout,
            err: err.into_owned(),
        }),
        false => Err(Failure(why(&err))),
    }
}

/// What went wrong, from what jj printed: the hints are for its command
/// line.
fn why(err: &str) -> String {
    // A hint goes on, further in.
    let mut hint = false;
    let lines = err.lines().filter(|l| {
        hint = l.starts_with("Hint: ") || (hint && l.starts_with("  "));
        if hint {
            return false;
        }
        let other = ["Snapshot operation left", "Changes to push", "See "];
        !l.trim().is_empty() && !other.iter().any(|o| l.starts_with(o)) && !l.starts_with("  book")
    });
    let mut said = lines.collect::<Vec<_>>().join("\n");
    if let Some(rest) = said.strip_prefix("Error: ") {
        said = rest.to_string();
    }
    if said.contains("unexpected argument") {
        said.push_str("\nOxIDE is tested with Jujutsu 0.48: yours may be older");
    }
    match said.is_empty() {
        true => "Jujutsu failed and didn't say why".into(),
        false => said,
    }
}

/// The lines of a template's JSON.
pub fn json(said: &Said) -> Result<Vec<Value>, String> {
    let text = String::from_utf8_lossy(&said.out);
    let lines = text.lines().filter(|l| !l.is_empty());
    lines
        .map(|l| {
            serde_json::from_str(l).map_err(|e| format!("Jujutsu's answer can't be read: {e}"))
        })
        .collect()
}

/// `text` as a string in a revset, a fileset or a template.
pub fn quoted(text: &str) -> String {
    let mut out = String::from('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0' => out.push_str("\\0"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `path` (absolute) from the root, with `/`.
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
    parts.filter(|p| !p.is_empty()).map(|p| p.join("/"))
}

/// A path jj printed, absolute.
pub fn absolute(root: &Path, path: &str) -> PathBuf {
    let parts = path.split('/').filter(|p| !p.is_empty());
    parts.fold(root.to_path_buf(), |at, part| at.join(part))
}

/// Exactly this file, as a fileset.
pub fn file(rel: &str) -> String {
    format!("root-file:{}", quoted(rel))
}

/// This file, or all that's in this folder.
pub fn under(rel: &str) -> String {
    format!("root:{}", quoted(rel))
}

/// Whether there's a `jj` to run.
pub fn installed() -> bool {
    let name = format!("jj{}", std::env::consts::EXE_SUFFIX);
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(&name).is_file()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_went_wrong() {
        let err = "Error: Revision `nope` doesn't exist\nHint: Did you mean `main`?\n";
        assert_eq!(why(err), "Revision `nope` doesn't exist");
        let err = "Changes to push to origin:\n  bookmark: main [move forward from a to b]\n\
                   Warning: The following references unexpectedly moved on the remote:\n\
                   \x20 refs/heads/main (reason: stale info)\nHint: Try fetching.\n\
                   Error: Failed to push some bookmarks\n";
        let failed = Failure(why(err));
        assert!(failed.moved_on() && !failed.stale());
        assert!(!failed.0.contains("Hint") && failed.0.contains("stale info"));
        let old = why("error: unexpected argument '--no-integrate-operation' found\n");
        assert!(old.contains("0.48"), "{old}");
        let fixed = "Error: Commit 9f2a is immutable\nHint: More:\n      - https://x\nHint: y\n";
        assert_eq!(why(fixed), "Commit 9f2a is immutable");
        assert_eq!(why(""), "Jujutsu failed and didn't say why");
        let stale = why("Error: The working copy is stale (not updated since operation 1).\n");
        assert!(Failure(stale).stale());
    }

    #[test]
    fn names_are_quoted() {
        assert_eq!(quoted(r#"a "b" \c"#), r#""a \"b\" \\c""#);
        assert_eq!(file("a b"), r#"root-file:"a b""#);
        assert_eq!(under("d"), r#"root:"d""#);
        let root = Path::new("/p");
        assert_eq!(
            relative(root, Path::new("/p/a/-b")).as_deref(),
            Some("a/-b")
        );
        assert_eq!(relative(root, Path::new("/p")), None);
        assert_eq!(relative(root, Path::new("/p/../q")), None);
        assert_eq!(absolute(root, "a/b"), Path::new("/p/a/b"));
    }
}
