//! What a link to a code host points at (D-265): an issue's, pull
//! request's or commit's title and state on GitHub, asked of the user's
//! GitHub CLI (`gh api`, with their sign-in), as OpenIDEA fills in its
//! references. Without `gh`, or offline, there's simply no title.
//!
//! Blocking (it's a network call): run it off the UI thread.

use std::process::Command;

/// What a link names on GitHub, for `gh api`.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// An issue or a pull request (GitHub's issues endpoint answers both).
    Issue {
        repo: String,
        number: u64,
    },
    Commit {
        repo: String,
        sha: String,
    },
}

/// The item a GitHub URL names, if it names one.
pub fn item(url: &str) -> Option<Item> {
    let rest = url
        .strip_prefix("https://github.com/")
        .or_else(|| url.strip_prefix("http://github.com/"))?;
    let rest = rest.split(['#', '?']).next()?;
    let parts: Vec<&str> = rest.split('/').filter(|p| !p.is_empty()).collect();
    let repo = format!("{}/{}", parts.first()?, parts.get(1)?);
    match (*parts.get(2)?, *parts.get(3)?) {
        ("issues" | "pull", n) => Some(Item::Issue {
            repo,
            number: n.parse().ok()?,
        }),
        ("commit", sha) if sha.chars().all(|c| c.is_ascii_hexdigit()) => Some(Item::Commit {
            repo,
            sha: sha.to_string(),
        }),
        _ => None,
    }
}

/// Where `gh` may be: `PATH`, then Homebrew's folders (an app opened from
/// the Finder lacks the shell's `PATH`).
/// Use GitHub CLI's account (D-880): the token an installed, signed-in
/// `gh` has for `host` (`gh auth token`), if any.
pub fn gh_token(host: &str) -> Option<String> {
    for gh in gh_paths() {
        let Ok(out) = Command::new(gh)
            .args(["auth", "token", "--hostname", host])
            .env("GH_PROMPT_DISABLED", "1")
            .output()
        else {
            continue;
        };
        let t = String::from_utf8_lossy(&out.stdout).trim().to_string();
        return (out.status.success() && !t.is_empty()).then_some(t);
    }
    None
}

/// GitHub's one-time code for a device's sign-in, and where to enter it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceCode {
    pub code: String,
    pub url: String,
}

/// The GitHub CLI adding scopes to its token (`gh auth refresh --scopes`,
/// D-1149): GitHub's device flow, whose one-time code the user enters on
/// GitHub's page in a browser. Blocking: run it off the UI thread.
pub struct GhRefresh {
    child: std::sync::Mutex<std::process::Child>,
    lines: std::sync::Mutex<std::sync::mpsc::Receiver<String>>,
    /// What `gh` said, for its reason if it fails.
    said: std::sync::Mutex<Vec<String>>,
}

impl GhRefresh {
    /// Start `gh auth refresh` for `host`, adding `scopes` (comma-
    /// separated); back once it has shown its one-time code.
    pub fn start(
        host: &str,
        scopes: &str,
    ) -> Result<(std::sync::Arc<GhRefresh>, DeviceCode), String> {
        Self::start_with(&gh_paths(), host, scopes)
    }

    /// [`start`](Self::start) with the first of `programs` that runs (a
    /// stand-in for `gh` in tests).
    pub fn start_with(
        programs: &[&str],
        host: &str,
        scopes: &str,
    ) -> Result<(std::sync::Arc<GhRefresh>, DeviceCode), String> {
        use std::io::BufRead;
        use std::process::Stdio;
        let child = programs.iter().find_map(|gh| {
            Command::new(gh)
                .args(["auth", "refresh", "--hostname", host, "--scopes", scopes])
                // Not interactive: the code and the page's URL printed,
                // no browser opened and no Enter awaited.
                .env("GH_PROMPT_DISABLED", "1")
                .env("NO_COLOR", "1")
                .env("GH_NO_UPDATE_NOTIFIER", "1")
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .ok()
        });
        let Some(mut child) = child else {
            return Err("The GitHub CLI (gh) isn't installed.".into());
        };
        let (tx, rx) = std::sync::mpsc::channel();
        for out in [
            child
                .stderr
                .take()
                .map(|e| Box::new(e) as Box<dyn std::io::Read + Send>),
            child
                .stdout
                .take()
                .map(|o| Box::new(o) as Box<dyn std::io::Read + Send>),
        ]
        .into_iter()
        .flatten()
        {
            let tx = tx.clone();
            std::thread::spawn(move || {
                for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                    if tx.send(line).is_err() {
                        break;
                    }
                }
            });
        }
        drop(tx);
        let r = std::sync::Arc::new(GhRefresh {
            child: std::sync::Mutex::new(child),
            lines: std::sync::Mutex::new(rx),
            said: Default::default(),
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            let line = r.lines.lock().unwrap().recv_timeout(left);
            match line {
                Ok(line) => {
                    let (code, _) = device_code(&line);
                    r.said.lock().unwrap().push(line);
                    // The page is GitHub's device sign-in, on any host
                    // (gh prints it after the code).
                    if let Some(code) = code {
                        let url = format!("https://{host}/login/device");
                        return Ok((r.clone(), DeviceCode { code, url }));
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    r.cancel();
                    return Err("The GitHub CLI didn't give a code.".into());
                }
                // It ended without a code: its reason.
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    let _ = r.child.lock().unwrap().wait();
                    return Err(r.reason());
                }
            }
        }
    }

    /// Wait for the code's approval in the browser: `Ok` once `gh` has
    /// kept its new token, else its reason.
    pub fn wait(&self) -> Result<(), String> {
        loop {
            if let Some(status) = self
                .child
                .lock()
                .unwrap()
                .try_wait()
                .map_err(|e| e.to_string())?
            {
                // What's left to read of what it said.
                while let Ok(l) = self
                    .lines
                    .lock()
                    .unwrap()
                    .recv_timeout(std::time::Duration::from_millis(100))
                {
                    self.said.lock().unwrap().push(l);
                }
                return if status.success() {
                    Ok(())
                } else {
                    Err(self.reason())
                };
            }
            let line = self
                .lines
                .lock()
                .unwrap()
                .recv_timeout(std::time::Duration::from_millis(250));
            if let Ok(l) = line {
                self.said.lock().unwrap().push(l);
            }
        }
    }

    /// Stop it (the dialog canceled): `gh` keeps the token it had.
    pub fn cancel(&self) {
        let _ = self.child.lock().unwrap().kill();
    }

    /// Why it failed: the last thing it said that isn't the code or URL.
    fn reason(&self) -> String {
        self.said
            .lock()
            .unwrap()
            .iter()
            .rev()
            .map(|l| l.trim())
            .find(|l| !l.is_empty() && device_code(l) == (None, None))
            .map_or_else(
                || "The GitHub CLI stopped without saying why.".to_string(),
                str::to_string,
            )
    }
}

/// A line of `gh`'s device flow: the one-time code it shows ("! First copy
/// your one-time code: ABCD-1234"), or the page to enter it on ("Open
/// this URL to continue in your web browser: https://…").
fn device_code(line: &str) -> (Option<String>, Option<String>) {
    let code = line
        .split_once("one-time code:")
        .map(|(_, c)| c.trim().to_string())
        .filter(|c| !c.is_empty());
    let url = line
        .split_whitespace()
        .find(|w| w.starts_with("https://") || w.starts_with("http://"))
        .map(str::to_string);
    (code, url)
}

fn gh_paths() -> [&'static str; 3] {
    ["gh", "/opt/homebrew/bin/gh", "/usr/local/bin/gh"]
}

/// An item's title and state ("open", "closed"; a commit's is empty), from
/// `gh api`. `None` without `gh`, a sign-in or the network.
pub fn title(item: &Item) -> Option<(String, String)> {
    let (endpoint, jq) = match item {
        Item::Issue { repo, number } => (
            format!("repos/{repo}/issues/{number}"),
            "[.title, .state] | @tsv",
        ),
        Item::Commit { repo, sha } => (
            format!("repos/{repo}/commits/{sha}"),
            "[(.commit.message | split(\"\\n\")[0]), \"\"] | @tsv",
        ),
    };
    let out = gh_paths().into_iter().find_map(|gh| {
        Command::new(gh)
            .args(["api", &endpoint, "--jq", jq])
            .env("GH_PROMPT_DISABLED", "1")
            .output()
            .ok()
    })?;
    if !out.status.success() {
        return None;
    }
    parse(&String::from_utf8_lossy(&out.stdout))
}

/// `gh`'s tab-separated answer: the title, then the state.
fn parse(out: &str) -> Option<(String, String)> {
    let line = out.lines().next()?;
    let (title, state) = line.split_once('\t').unwrap_or((line, ""));
    let title = title.trim();
    (!title.is_empty()).then(|| (title.to_string(), state.trim().to_string()))
}

#[cfg(test)]
mod tests {
    /// A stand-in for `gh`: a script saying `said` and exiting `code`.
    #[cfg(unix)]
    fn fake_gh(name: &str, said: &str, code: i32) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("oxide-fake-gh-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("gh");
        std::fs::write(&p, format!("#!/bin/sh\n{said}\nexit {code}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    #[cfg(unix)]
    #[test]
    fn gh_refresh_shows_its_code_then_waits_for_approval() {
        let ok = fake_gh(
            "ok",
            "[ \"$*\" = \"auth refresh --hostname github.com --scopes read:org\" ] || exit 9\n\
             echo '! First copy your one-time code: ABCD-1234' >&2\n\
             echo 'Open this URL to continue in your web browser: https://github.com/login/device' >&2\n\
             sleep 0.3\necho 'Authentication complete.' >&2",
            0,
        );
        let (r, code) =
            GhRefresh::start_with(&[ok.to_str().unwrap()], "github.com", "read:org").unwrap();
        assert_eq!(code.code, "ABCD-1234");
        assert_eq!(code.url, "https://github.com/login/device");
        assert_eq!(r.wait(), Ok(()));

        // Refused: its reason.
        let no = fake_gh(
            "no",
            "echo '! First copy your one-time code: ABCD-1234' >&2\n\
             echo 'error refreshing credentials: the code expired' >&2",
            1,
        );
        let (r, _) =
            GhRefresh::start_with(&[no.to_str().unwrap()], "github.com", "read:org").unwrap();
        assert_eq!(
            r.wait().unwrap_err(),
            "error refreshing credentials: the code expired"
        );

        // Ended before a code (GH_TOKEN set, say).
        let env = fake_gh(
            "env",
            "echo 'The value of the GH_TOKEN environment variable is being used' >&2",
            1,
        );
        let e = GhRefresh::start_with(&[env.to_str().unwrap()], "github.com", "read:org").err();
        assert!(e.unwrap().contains("GH_TOKEN"));

        // Canceled while waiting: gh stopped.
        let slow = fake_gh(
            "slow",
            "echo '! First copy your one-time code: X' >&2\nsleep 30",
            0,
        );
        let (r, _) =
            GhRefresh::start_with(&[slow.to_str().unwrap()], "github.com", "read:org").unwrap();
        r.cancel();
        assert!(r.wait().is_err());
        assert!(GhRefresh::start_with(&["/no/such/gh"], "github.com", "x").is_err());
    }

    #[test]
    fn gh_device_flow_lines_read() {
        assert_eq!(
            device_code("! First copy your one-time code: ABCD-1234"),
            (Some("ABCD-1234".into()), None)
        );
        assert_eq!(
            device_code(
                "Open this URL to continue in your web browser: https://github.com/login/device"
            ),
            (None, Some("https://github.com/login/device".into()))
        );
        assert_eq!(device_code("error refreshing credentials"), (None, None));
    }

    use super::*;

    #[test]
    fn links_name_items_and_answers_parse() {
        assert_eq!(
            item("https://github.com/tokio-rs/axum/issues/1"),
            Some(Item::Issue {
                repo: "tokio-rs/axum".into(),
                number: 1
            })
        );
        assert_eq!(
            item("https://github.com/a/b/pull/12#discussion_r1"),
            Some(Item::Issue {
                repo: "a/b".into(),
                number: 12
            })
        );
        assert!(matches!(
            item("https://github.com/a/b/commit/0123abc"),
            Some(Item::Commit { .. })
        ));
        assert_eq!(item("https://github.com/a/b"), None);
        assert_eq!(item("https://gitlab.com/a/b/-/issues/1"), None);
        assert_eq!(
            parse("Add a health route\topen\n"),
            Some(("Add a health route".into(), "open".into()))
        );
        assert_eq!(parse("\n"), None);
    }
}
