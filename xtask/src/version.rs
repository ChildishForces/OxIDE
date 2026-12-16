//! The workspace's version: every crate inherits it, and the app reads it
//! (its About box, Info.plist, the DMG's name). A release's tag sets it
//! for the build (D-1115), and the release's run commits it back to the
//! release's branch, `[skip ci]` (D-1131).

use crate::{Args, Result, cargo, output, root, run as run_cmd, temp_dir};
use std::path::Path;
use std::process::Command;

/// The workspace's version: the first `version = "…"` line of the root's
/// `Cargo.toml` (`[workspace.package]`'s).
pub fn workspace_version() -> Result<String> {
    let path = root().join("Cargo.toml");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    version_in(&text).ok_or_else(|| format!("no version in {}", path.display()))
}

fn version_in(manifest: &str) -> Option<String> {
    manifest.lines().find_map(|l| {
        l.strip_prefix("version = \"")
            .and_then(|v| v.strip_suffix('"'))
            .map(str::to_string)
    })
}

pub fn print() -> Result {
    println!("{}", workspace_version()?);
    Ok(())
}

/// `set-version VERSION`.
pub fn set(args: &[String]) -> Result {
    let [given] = args else {
        return Err("set-version takes the version: cargo xtask set-version 0.3.0".into());
    };
    let version = normalize(given).ok_or_else(|| {
        format!("{given:?} isn't a version: give 1.2.3 (or 1.2.3-rc.1, or v1.2.3)")
    })?;
    set_in(&root(), &version)?;
    println!("{version}");
    Ok(())
}

/// Sets the version of the workspace at `dir`: its `Cargo.toml`, then its
/// `Cargo.lock`'s entries for its own crates (`cargo update --workspace`,
/// which leaves every other crate as locked).
fn set_in(dir: &Path, version: &str) -> Result {
    let path = dir.join("Cargo.toml");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let new = with_version(&text, version).ok_or(
        "couldn't set the workspace's version: Cargo.toml has no [workspace.package] version",
    )?;
    if version_in(&new).as_deref() != Some(version) {
        return Err("couldn't set the workspace's version in Cargo.toml".into());
    }
    std::fs::write(&path, new).map_err(|e| format!("{}: {e}", path.display()))?;
    // cargo's progress to stderr; stdout stays the version alone, which the
    // workflows read.
    output(
        cargo()
            .current_dir(dir)
            .args(["update", "--workspace", "--quiet"]),
    )?;
    Ok(())
}

/// What one attempt at committing the version did.
#[derive(Debug, PartialEq)]
enum Committed {
    Pushed,
    /// The branch has the version already.
    Unchanged,
    /// The push was refused (most likely the branch moved meanwhile).
    Refused,
}

/// `commit-version VERSION --branch BRANCH [--remote REMOTE]`: commits the
/// version to the branch's newest commit on the remote, `[skip ci]`, and
/// pushes it, trying again from a new fetch if the push is refused.
pub fn commit(args: &[String]) -> Result {
    let a = Args::parse(args, &["branch", "remote"], &[])?;
    let [given] = a.positional.as_slice() else {
        return Err("usage: cargo xtask commit-version VERSION --branch BRANCH".into());
    };
    let version = normalize(given).ok_or_else(|| format!("{given:?} isn't a version"))?;
    let branch = a.need("branch")?;
    // A release made from a commit names the commit, not a branch.
    if branch.len() == 40 && branch.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!(
            "the release was made from commit {branch}, not a branch: \
             nothing to commit the version to; set it in Cargo.toml by hand"
        ));
    }
    let remote = a.get("remote").unwrap_or("origin");
    commit_in(&root(), remote, branch, &version)
}

fn commit_in(repo: &Path, remote: &str, branch: &str, version: &str) -> Result {
    for attempt in 1..=3 {
        match commit_once(repo, remote, branch, version)? {
            Committed::Pushed => {
                println!("committed version {version} to {remote}/{branch}");
                return Ok(());
            }
            Committed::Unchanged => {
                println!("{remote}/{branch} is at version {version} already");
                return Ok(());
            }
            Committed::Refused if attempt < 3 => {
                eprintln!("the push to {remote}/{branch} was refused; trying again");
            }
            Committed::Refused => {}
        }
    }
    Err(format!(
        "couldn't push version {version} to {remote}/{branch}: refused three times \
         (is the branch protected from the workflow's token?)"
    ))
}

fn git(dir: &Path) -> Command {
    let mut c = Command::new("git");
    c.current_dir(dir);
    c
}

/// One attempt, in a worktree of its own, so the checkout it runs in (the
/// release's tag on CI, someone's work locally) is never touched.
fn commit_once(repo: &Path, remote: &str, branch: &str, version: &str) -> Result<Committed> {
    let mut fetch = git(repo);
    fetch.args(["fetch", "--quiet", "--no-tags"]);
    // A shallow checkout (CI's) needs only the branch's newest commit;
    // `--depth` would make a full clone shallow.
    let shallow = output(git(repo).args(["rev-parse", "--is-shallow-repository"]))?;
    if shallow.trim() == "true" {
        fetch.arg("--depth=1");
    }
    run_cmd(fetch.args([remote, &format!("refs/heads/{branch}")]))?;
    let tree = temp_dir("version-commit")?;
    run_cmd(
        git(repo)
            .args(["worktree", "add", "--quiet", "--detach"])
            .arg(&tree)
            .arg("FETCH_HEAD"),
    )?;
    let result = (|| -> Result<Committed> {
        set_in(&tree, version)?;
        let unchanged = git(&tree)
            .args(["diff", "--quiet"])
            .status()
            .map_err(|e| format!("couldn't run git: {e}"))?
            .success();
        if unchanged {
            return Ok(Committed::Unchanged);
        }
        let mut commit = git(&tree);
        // On GitHub Actions, as its bot; elsewhere, as whoever runs it.
        if std::env::var_os("GITHUB_ACTIONS").is_some() {
            commit.args([
                "-c",
                "user.name=github-actions[bot]",
                "-c",
                "user.email=41898583+github-actions[bot]@users.noreply.github.com",
            ]);
        }
        run_cmd(commit.args([
            "commit",
            "--quiet",
            "--all",
            "--message",
            &format!("Version {version}, set by its release [skip ci]"),
        ]))?;
        let pushed = git(&tree)
            .args([
                "push",
                "--quiet",
                remote,
                &format!("HEAD:refs/heads/{branch}"),
            ])
            .status()
            .map_err(|e| format!("couldn't run git: {e}"))?
            .success();
        Ok(if pushed {
            Committed::Pushed
        } else {
            Committed::Refused
        })
    })();
    let removed = run_cmd(git(repo).args(["worktree", "remove", "--force"]).arg(&tree));
    let outcome = result?;
    removed?;
    Ok(outcome)
}

/// A version as given (a tag, a field): spaces and a leading `v` dropped,
/// then `X.Y.Z` with an optional prerelease of letters, digits, dots and
/// hyphens.
pub(crate) fn normalize(given: &str) -> Option<String> {
    let v: String = given.chars().filter(|c| !c.is_whitespace()).collect();
    let v = v.strip_prefix('v').unwrap_or(&v);
    let (core, pre) = match v.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (v, None),
    };
    let numbers: Vec<&str> = core.split('.').collect();
    let numeric = |s: &&str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if numbers.len() != 3 || !numbers.iter().all(numeric) {
        return None;
    }
    if let Some(pre) = pre
        && (pre.is_empty()
            || !pre
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-'))
    {
        return None;
    }
    Some(v.to_string())
}

/// The manifest with `[workspace.package]`'s version (the line right after
/// the header) set.
fn with_version(manifest: &str, version: &str) -> Option<String> {
    let head = "[workspace.package]\nversion = \"";
    let start = manifest.find(head)? + head.len();
    let end = start + manifest[start..].find('"')?;
    Some(format!(
        "{}{version}{}",
        &manifest[..start],
        &manifest[end..]
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_as_tags_and_fields_give_them() {
        assert_eq!(normalize("v0.3.0").as_deref(), Some("0.3.0"));
        assert_eq!(normalize(" 0.3.0-rc.1\n").as_deref(), Some("0.3.0-rc.1"));
        assert_eq!(
            normalize("1.2.3-beta-2.x").as_deref(),
            Some("1.2.3-beta-2.x")
        );
        for bad in [
            "0.3",
            "0.3.0.1",
            "v",
            "0.3.x",
            "0.3.0-",
            "0.3.0-rc_1",
            "0.3.0+b",
        ] {
            assert_eq!(normalize(bad), None, "{bad}");
        }
    }

    #[test]
    fn only_the_workspace_packages_version_changes() {
        let manifest = "[workspace]\nmembers = []\n\n[workspace.package]\nversion = \"0.2.1\"\nedition = \"2024\"\n\n[dependencies]\nx = { version = \"1\" }\n";
        let new = with_version(manifest, "0.3.0-rc.1").unwrap();
        assert_eq!(new, manifest.replace("0.2.1", "0.3.0-rc.1"));
        assert_eq!(version_in(&new).as_deref(), Some("0.3.0-rc.1"));
        assert_eq!(with_version("[package]\nversion = \"1\"\n", "2"), None);
    }

    fn git_ok(dir: &Path, args: &[&str]) {
        let out = git(dir).args(args).output().unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn git_text(dir: &Path, args: &[&str]) -> String {
        let out = git(dir).args(args).output().unwrap();
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }

    /// A clone of a remote whose `main` holds a one-crate workspace, both
    /// signing nothing and committing as a test identity.
    fn clone(remote: &Path, to: &Path) {
        git_ok(
            remote.parent().unwrap(),
            &[
                "clone",
                "--quiet",
                remote.to_str().unwrap(),
                to.to_str().unwrap(),
            ],
        );
        for (k, v) in [
            ("user.name", "T"),
            ("user.email", "t@t"),
            ("commit.gpgsign", "false"),
        ] {
            git_ok(to, &["config", k, v]);
        }
    }

    /// The version is committed on the branch's newest commit (not the
    /// clone's older one) with `[skip ci]`, Cargo.lock included; a second
    /// run finds nothing to do; the clone's own files aren't touched.
    #[test]
    fn the_version_is_committed_to_the_branch() {
        let dir = temp_dir("commit-version").unwrap();
        let remote = dir.join("remote.git");
        git_ok(
            &dir,
            &[
                "init",
                "--quiet",
                "--bare",
                "--initial-branch=main",
                remote.to_str().unwrap(),
            ],
        );
        let seed = dir.join("seed");
        clone(&remote, &seed);
        std::fs::create_dir_all(seed.join("a/src")).unwrap();
        std::fs::write(
            seed.join("Cargo.toml"),
            "[workspace]\nresolver = \"3\"\nmembers = [\"a\"]\n\n[workspace.package]\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        )
        .unwrap();
        std::fs::write(
            seed.join("a/Cargo.toml"),
            "[package]\nname = \"a\"\nversion.workspace = true\nedition.workspace = true\n",
        )
        .unwrap();
        std::fs::write(seed.join("a/src/lib.rs"), "").unwrap();
        output(
            cargo()
                .current_dir(&seed)
                .args(["generate-lockfile", "--offline", "--quiet"]),
        )
        .unwrap();
        git_ok(&seed, &["checkout", "--quiet", "-b", "main"]);
        git_ok(&seed, &["add", "."]);
        git_ok(&seed, &["commit", "--quiet", "-m", "one"]);
        git_ok(&seed, &["push", "--quiet", "origin", "main"]);
        // The release's checkout, then main moving on.
        let local = dir.join("local");
        clone(&remote, &local);
        std::fs::write(seed.join("later.txt"), "x").unwrap();
        git_ok(&seed, &["add", "."]);
        git_ok(&seed, &["commit", "--quiet", "-m", "two"]);
        git_ok(&seed, &["push", "--quiet", "origin", "main"]);

        commit_in(&local, "origin", "main", "0.2.0-rc.1").unwrap();
        let log = git_text(&remote, &["log", "--format=%s", "main"]);
        assert_eq!(
            log,
            "Version 0.2.0-rc.1, set by its release [skip ci]\ntwo\none"
        );
        let changed = git_text(&remote, &["show", "--name-only", "--format=", "main"]);
        assert_eq!(changed, "Cargo.lock\nCargo.toml");
        let lock = git_text(&remote, &["show", "main:Cargo.lock"]);
        assert!(
            lock.contains("name = \"a\"\nversion = \"0.2.0-rc.1\""),
            "{lock}"
        );
        assert_eq!(
            version_in(&git_text(&remote, &["show", "main:Cargo.toml"])).as_deref(),
            Some("0.2.0-rc.1")
        );

        commit_in(&local, "origin", "main", "0.2.0-rc.1").unwrap();
        assert_eq!(git_text(&remote, &["rev-list", "--count", "main"]), "3");
        // The clone itself: as it was, and no worktree left behind.
        assert_eq!(git_text(&local, &["status", "--porcelain"]), "");
        assert_eq!(git_text(&local, &["log", "--format=%s"]), "one");
        assert_eq!(git_text(&local, &["worktree", "list"]).lines().count(), 1);
        assert!(commit_in(&local, "origin", "no-such-branch", "0.3.0").is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_repositorys_version_reads() {
        assert!(normalize(&workspace_version().unwrap()).is_some());
    }
}
