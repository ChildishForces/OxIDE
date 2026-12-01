//! Asking before running a program someone else named (ADR 0018 §6,
//! D-379): a plugin's language server. The answer is kept in the data
//! folder's `consent.json` by the plugin's key (its id and version) with
//! the command line it was given for; a new version or another command
//! asks again.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::language::Consent;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Allowed,
    Denied,
    /// Not asked yet (or asked for another version or command).
    Unknown,
}

fn file() -> Option<PathBuf> {
    crate::state::data_dir().map(|d| d.join("consent.json"))
}

fn read(f: &Path) -> Value {
    std::fs::read_to_string(f)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_else(|| json!({ "version": 1, "answers": {} }))
}

fn write(f: &Path, all: &Value) -> std::io::Result<()> {
    if let Some(d) = f.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(f, serde_json::to_string_pretty(all).unwrap_or_default())
}

/// What was answered for `consent` running `command`.
pub fn answer(consent: &Consent, command: &str) -> Answer {
    file().map_or(Answer::Unknown, |f| answer_in(&f, consent, command))
}

fn answer_in(f: &Path, consent: &Consent, command: &str) -> Answer {
    let all = read(f);
    let a = &all["answers"][&consent.key];
    if a["command"].as_str() != Some(command) {
        return Answer::Unknown;
    }
    match a["allowed"].as_bool() {
        Some(true) => Answer::Allowed,
        Some(false) => Answer::Denied,
        None => Answer::Unknown,
    }
}

/// Remember the answer for `consent` running `command`.
pub fn remember(consent: &Consent, command: &str, allowed: bool) -> std::io::Result<()> {
    file().map_or(Ok(()), |f| remember_in(&f, consent, command, allowed))
}

fn remember_in(f: &Path, consent: &Consent, command: &str, allowed: bool) -> std::io::Result<()> {
    let mut all = read(f);
    all["answers"][&consent.key] = json!({ "command": command, "allowed": allowed });
    write(f, &all)
}

/// Forget every answer whose key starts with `prefix` (a plugin's id and
/// `@`): asked again next time.
pub fn forget(prefix: &str) -> std::io::Result<()> {
    file().map_or(Ok(()), |f| forget_in(&f, prefix))
}

fn forget_in(f: &Path, prefix: &str) -> std::io::Result<()> {
    let mut all = read(f);
    let Some(m) = all["answers"].as_object_mut() else {
        return Ok(());
    };
    let before = m.len();
    m.retain(|k, _| !k.starts_with(prefix));
    // Nothing forgotten, nothing written (a plugin removed that was never
    // asked about doesn't make the file).
    if m.len() == before {
        return Ok(());
    }
    write(f, &all)
}

/// The command line as the manifest gives it (what's asked about).
pub fn command_line(program: &str, args: &[&str]) -> String {
    std::iter::once(program)
        .chain(args.iter().copied())
        .collect::<Vec<_>>()
        .join(" ")
}

/// A question waiting to be asked: whose, and what it would run.
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    pub consent: Consent,
    /// As the manifest gives it (the answer is kept by this).
    pub command: String,
    /// The program as found (`/opt/homebrew/bin/zls`), if it was.
    pub resolved: Option<String>,
    /// A download to agree to instead of a program to run (D-463): what
    /// it is, its size, and the language whose server it is.
    pub download: Option<DownloadAsk>,
}

/// What a server's download question says (D-463).
#[derive(Clone, Debug, PartialEq)]
pub struct DownloadAsk {
    pub what: String,
    pub bytes: u64,
    /// The language's name, as its server's: "Java".
    pub language: String,
    /// Where it comes from (the archive's host).
    pub host: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Answers are kept by key and command; another version or command
    /// asks again.
    #[test]
    fn answers_are_remembered_per_key_and_command() {
        let dir = std::env::temp_dir().join(format!("oxide-consent-{}", line!()));
        let _ = std::fs::remove_dir_all(&dir);
        let f = dir.join("consent.json");
        let c = Consent {
            who: "The Zig plugin".into(),
            key: "zig@0.1.0".into(),
        };
        assert_eq!(answer_in(&f, &c, "zls"), Answer::Unknown);
        remember_in(&f, &c, "zls", true).unwrap();
        assert_eq!(answer_in(&f, &c, "zls"), Answer::Allowed);
        assert_eq!(answer_in(&f, &c, "zls --debug"), Answer::Unknown);
        let newer = Consent {
            key: "zig@0.2.0".into(),
            ..c.clone()
        };
        assert_eq!(answer_in(&f, &newer, "zls"), Answer::Unknown);
        remember_in(&f, &newer, "zls", false).unwrap();
        assert_eq!(answer_in(&f, &newer, "zls"), Answer::Denied);
        forget_in(&f, "zig@").unwrap();
        assert_eq!(answer_in(&f, &c, "zls"), Answer::Unknown);
        let _ = std::fs::remove_dir_all(&dir);
        // Forgetting what was never answered writes nothing (a plugin
        // removed in a test made the real data folder's file).
        forget_in(&f, "zig@").unwrap();
        assert!(!f.exists());
    }
}
