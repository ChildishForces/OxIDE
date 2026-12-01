//! Manage Remotes (S15), IntelliJ's Git Remotes dialog: the repository's
//! remotes, and adding, editing and removing one. A new or changed URL is
//! tried first (`git ls-remote`), as IntelliJ's Define Remote does, so a
//! mistyped one is caught before it's saved.

use std::path::Path;

use crate::cli::git;

/// A remote: its name and fetch URL, and its push URL when that differs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Remote {
    pub name: String,
    pub url: String,
    pub push_url: Option<String>,
}

/// The repository's remotes, in git's order (`git remote -v`).
pub fn list(root: &Path) -> Result<Vec<Remote>, String> {
    Ok(parse(&git(root, &["remote", "-v"])?))
}

/// `git remote -v`'s lines (`origin\turl (fetch)`, `origin\turl (push)`).
fn parse(out: &str) -> Vec<Remote> {
    let mut all: Vec<Remote> = Vec::new();
    for line in out.lines() {
        let Some((name, rest)) = line.split_once('\t') else {
            continue;
        };
        let (url, kind) = match rest.rsplit_once(' ') {
            Some((u, k)) if k == "(fetch)" || k == "(push)" => (u, k),
            _ => (rest, "(fetch)"),
        };
        let i = match all.iter().position(|r| r.name == name) {
            Some(i) => i,
            None => {
                all.push(Remote {
                    name: name.to_string(),
                    url: String::new(),
                    push_url: None,
                });
                all.len() - 1
            }
        };
        if kind == "(fetch)" {
            all[i].url = url.to_string();
        } else {
            all[i].push_url = Some(url.to_string());
        }
    }
    for r in &mut all {
        if r.push_url.as_deref() == Some(r.url.as_str()) {
            r.push_url = None;
        }
    }
    all
}

/// Whether `url` is a repository git can reach (IntelliJ's "Checking
/// URL…"): `git ls-remote`, never prompting for a password.
pub fn check_url(root: &Path, url: &str) -> Result<(), String> {
    git(root, &["ls-remote", "--heads", "--", url])
        .map(|_| ())
        .map_err(|e| {
            let first = e
                .lines()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("")
                .trim()
                .trim_start_matches("fatal: ");
            format!("Remote URL test failed: {first}")
        })
}

fn check_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("Enter the remote's name".into());
    }
    if name.contains(char::is_whitespace) {
        return Err(format!("'{name}' isn't a valid remote name"));
    }
    Ok(())
}

/// Define Remote: `name` at `url`, once the URL answers.
pub fn add(root: &Path, name: &str, url: &str) -> Result<String, String> {
    check_name(name)?;
    if url.is_empty() {
        return Err("Enter the remote's URL".into());
    }
    if list(root)?.iter().any(|r| r.name == name) {
        return Err(format!("Remote '{name}' already exists"));
    }
    check_url(root, url)?;
    git(root, &["remote", "add", "--", name, url])
}

/// Edit Remote: `old` renamed to `name` (its remote branches and the
/// branches tracking them follow, git's `remote rename`) and its URL set
/// to `url` (tried first) when they changed.
pub fn edit(root: &Path, old: &Remote, name: &str, url: &str) -> Result<String, String> {
    check_name(name)?;
    if url.is_empty() {
        return Err("Enter the remote's URL".into());
    }
    if url != old.url {
        check_url(root, url)?;
    }
    if name != old.name {
        if list(root)?.iter().any(|r| r.name == name) {
            return Err(format!("Remote '{name}' already exists"));
        }
        git(root, &["remote", "rename", "--", &old.name, name])?;
    }
    if url != old.url {
        git(root, &["remote", "set-url", "--", name, url])?;
    }
    Ok(String::new())
}

/// Remove Remote: it and its remote branches (`git remote remove`).
pub fn remove(root: &Path, name: &str) -> Result<String, String> {
    git(root, &["remote", "remove", "--", name])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_fetch_and_push_urls() {
        let r = parse(
            "origin\thttps://x/a.git (fetch)\norigin\thttps://x/a.git (push)\n\
             fork\tgit@y:b.git (fetch)\nfork\tgit@y:push.git (push)\n",
        );
        assert_eq!(
            r,
            [
                Remote {
                    name: "origin".into(),
                    url: "https://x/a.git".into(),
                    push_url: None
                },
                Remote {
                    name: "fork".into(),
                    url: "git@y:b.git".into(),
                    push_url: Some("git@y:push.git".into())
                }
            ]
        );
    }

    /// Against real repositories: a local bare one as the remote (a URL
    /// git can reach), and a path that isn't one.
    #[test]
    fn add_edit_and_remove_check_urls() {
        let base = std::env::temp_dir().join(format!("oxide-remotes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (repo, bare, other) = (base.join("repo"), base.join("bare.git"), base.join("o.git"));
        for d in [&repo, &bare, &other] {
            std::fs::create_dir_all(d).unwrap();
        }
        git(&repo, &["init", "-q"]).unwrap();
        git(&bare, &["init", "-q", "--bare"]).unwrap();
        git(&other, &["init", "-q", "--bare"]).unwrap();
        let url = bare.to_string_lossy().into_owned();
        let missing = base.join("nothing").to_string_lossy().into_owned();
        let e = add(&repo, "origin", &missing).unwrap_err();
        assert!(e.starts_with("Remote URL test failed"), "{e}");
        assert!(list(&repo).unwrap().is_empty(), "not added");
        add(&repo, "origin", &url).unwrap();
        assert!(
            add(&repo, "origin", &url)
                .unwrap_err()
                .contains("already exists")
        );
        let origin = list(&repo).unwrap().remove(0);
        assert_eq!(
            (origin.name.as_str(), origin.url.as_str()),
            ("origin", url.as_str())
        );
        // Renamed and pointed elsewhere; a bad URL changes nothing.
        assert!(edit(&repo, &origin, "upstream", &missing).is_err());
        assert_eq!(list(&repo).unwrap()[0].name, "origin");
        let o2 = other.to_string_lossy().into_owned();
        edit(&repo, &origin, "upstream", &o2).unwrap();
        let r = list(&repo).unwrap();
        assert_eq!(
            (r[0].name.as_str(), r[0].url.as_str()),
            ("upstream", o2.as_str())
        );
        remove(&repo, "upstream").unwrap();
        assert!(list(&repo).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&base);
    }
}
