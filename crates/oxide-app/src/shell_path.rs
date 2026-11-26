//! The `PATH` of an app opened from the Dock or the Finder (D-375).
//!
//! The Dock starts an app with `/usr/bin:/bin:/usr/sbin:/sbin`, not the
//! user's shell's `PATH`, so language servers, build tools and coding
//! agents (rustup's, Homebrew's, nvm's) wouldn't be found. Asking the login
//! shell takes about half a second, too long for startup, so the `PATH`
//! starts from the one the login shell gave last time (saved in the data
//! folder) plus the usual install folders, and a thread asks the shell again
//! for next time.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const SAVED: &str = "shell-path";
const MARK: &str = "__OXIDE_PATH__";

/// Widen this process's `PATH`. Call first thing in `main`, while there's
/// only one thread.
pub fn widen() {
    let saved = oxide_workbench::state::data_dir()
        .and_then(|d| std::fs::read_to_string(d.join(SAVED)).ok())
        .unwrap_or_default();
    let mut dirs: Vec<PathBuf> = std::env::split_paths(saved.trim()).collect();
    dirs.extend(usual_dirs());
    if let Some(p) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&p));
    }
    let mut seen = std::collections::HashSet::new();
    dirs.retain(|d| !d.as_os_str().is_empty() && seen.insert(d.clone()));
    if let Ok(path) = std::env::join_paths(dirs) {
        // SAFETY: called at the start of `main`, before any other thread.
        unsafe { std::env::set_var("PATH", path) };
    }
    std::thread::Builder::new()
        .name("shell-path".into())
        .spawn(refresh)
        .ok();
}

/// Where developer tools are usually installed, those that exist.
fn usual_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    // macOS's own list (what `path_helper` gives a shell).
    for file in std::iter::once(PathBuf::from("/etc/paths")).chain(
        std::fs::read_dir("/etc/paths.d")
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path()),
    ) {
        if let Ok(text) = std::fs::read_to_string(file) {
            dirs.extend(
                text.lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .map(PathBuf::from),
            );
        }
    }
    dirs.extend(["/opt/homebrew/bin", "/opt/homebrew/sbin", "/usr/local/bin"].map(PathBuf::from));
    if let Some(home) = std::env::var_os("HOME") {
        let home = Path::new(&home);
        for d in [
            ".cargo/bin",
            ".local/bin",
            ".bun/bin",
            ".deno/bin",
            ".volta/bin",
            ".swiftly/bin",
            "Library/pnpm",
        ] {
            dirs.push(home.join(d));
        }
    }
    dirs.retain(|d| d.is_dir());
    dirs
}

/// Ask the login shell for its `PATH` and save it for the next launch.
fn refresh() {
    let Some(path) = login_shell_path() else {
        return;
    };
    if let Some(dir) = oxide_workbench::state::data_dir() {
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(dir.join(SAVED), path);
    }
}

/// The interactive login shell's `PATH` (what a Terminal window has), or
/// `None` if it fails or takes more than 5 s.
fn login_shell_path() -> Option<String> {
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
    let mut child = Command::new(&shell)
        .args([
            "-l",
            "-i",
            "-c",
            &format!("printf '\\n{MARK}%s\\n' \"$PATH\""),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut out = String::new();
    child.stdout.take()?.read_to_string(&mut out).ok()?;
    parse(&out)
}

/// The `PATH` after the marker (rc files may print before it).
fn parse(out: &str) -> Option<String> {
    let path = out.lines().rev().find_map(|l| l.strip_prefix(MARK))?.trim();
    (!path.is_empty()).then(|| path.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_after_the_marker() {
        let out = format!("Welcome!\n\n{MARK}/a/bin:/usr/bin\n");
        assert_eq!(parse(&out).as_deref(), Some("/a/bin:/usr/bin"));
        assert_eq!(parse("no marker"), None);
        assert_eq!(parse(&format!("{MARK}\n")), None);
    }
}
