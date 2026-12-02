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
