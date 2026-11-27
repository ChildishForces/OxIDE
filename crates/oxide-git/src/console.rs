//! The Git console (D-428), IntelliJ's Git tool window's Console tab: every
//! `git` command OxIDE runs through the user's `git` (`cli`), when, where,
//! and what it answered. Reads through gix (ADR 0007) don't run `git` and
//! aren't here. Kept in memory, the last `MAX` commands, for the session.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

/// Commands kept.
pub const MAX: usize = 500;
/// Output kept per command (bytes, at a character boundary).
const OUTPUT_MAX: usize = 16 * 1024;

/// A command run: when, in which folder, the command line as typed, and
/// its output (stdout then stderr), cut to `OUTPUT_MAX`.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub at: SystemTime,
    pub dir: PathBuf,
    pub command: String,
    pub output: String,
    pub ok: bool,
}

static ENTRIES: Mutex<Vec<Entry>> = Mutex::new(Vec::new());
/// Bumped with each command: what the console last showed is stale when
/// it differs.
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// Note a command run in `dir` with `args` (the `-c …` and `--no-pager`
/// OxIDE adds left out, as IntelliJ shows them).
pub fn record(dir: &Path, args: &[&str], output: &str, ok: bool) {
    let mut output = output.trim_end().to_string();
    if output.len() > OUTPUT_MAX {
        let mut cut = OUTPUT_MAX;
        while !output.is_char_boundary(cut) {
            cut -= 1;
        }
        output.truncate(cut);
        output.push_str("\n…");
    }
    let command = std::iter::once("git")
        .chain(args.iter().copied())
        .map(quote)
        .collect::<Vec<_>>()
        .join(" ");
    let mut e = ENTRIES.lock().unwrap_or_else(|e| e.into_inner());
    e.push(Entry {
        at: SystemTime::now(),
        dir: dir.to_path_buf(),
        command,
        output,
        ok,
    });
    if e.len() > MAX {
        let extra = e.len() - MAX;
        e.drain(..extra);
    }
    GENERATION.fetch_add(1, Ordering::Relaxed);
}

/// A word as a shell would need it: quoted when it has spaces or quotes.
fn quote(s: &str) -> String {
    if !s.is_empty() && !s.contains([' ', '\t', '\n', '"', '\'']) {
        return s.to_string();
    }
    format!("\"{}\"", s.replace('"', "\\\""))
}

/// The console's generation (changes with each command).
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Relaxed)
}

/// The commands kept, oldest first.
pub fn entries() -> Vec<Entry> {
    ENTRIES.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Forget them (the console's Clear).
pub fn clear() {
    ENTRIES.lock().unwrap_or_else(|e| e.into_inner()).clear();
    GENERATION.fetch_add(1, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Commands are kept with their output, quoted as typed, cut when
    /// long; `clear` empties it; the generation moves each time.
    #[test]
    fn commands_are_kept_quoted_and_cut() {
        let before = generation();
        record(
            Path::new("/r"),
            &["commit", "-m", "a message"],
            "done\n",
            true,
        );
        assert!(generation() > before);
        let e = entries();
        let last = e.last().unwrap();
        assert_eq!(last.command, "git commit -m \"a message\"");
        assert_eq!(last.output, "done");
        let long = "é".repeat(OUTPUT_MAX);
        record(Path::new("/r"), &["log"], &long, false);
        let last = entries().pop().unwrap();
        assert!(last.output.len() <= OUTPUT_MAX + 4 && last.output.ends_with('…'));
        assert!(!last.ok);
    }
}
