//! Setting up the Git servers bookmarks are shared through. An address is
//! tried with `git`, as jj saves any it's given.

use oxide_vcs::{RemoteAddress, Remotes, check_remote, unreachable_remote};

use crate::Jj;
use crate::cli::How;

/// A line of `jj git remote list`: `origin url`, with ` (push: url)` after
/// it if pushes go elsewhere, and a name that isn't plain in quotes.
fn remote(line: &str) -> Option<RemoteAddress> {
    let (name, rest) = match line.starts_with('"') {
        true => {
            let mut read = serde_json::Deserializer::from_str(line).into_iter::<String>();
            let name = read.next()?.ok()?;
            (name, line[read.byte_offset()..].trim_start())
        }
        false => {
            let (name, rest) = line.split_once(' ')?;
            (name.to_string(), rest)
        }
    };
    let push = rest
        .strip_suffix(')')
        .and_then(|r| r.rsplit_once(" (push: "));
    let (url, push_url) = match push {
        Some((url, push)) => (url, Some(push.to_string())),
        None => (rest, None),
    };
    Some(RemoteAddress {
        name,
        url: url.to_string(),
        push_url,
    })
}

impl Jj {
    /// Whether git can reach a repository at `url`.
    fn try_address(&self, url: &str) -> Result<(), String> {
        self.git(&["ls-remote", "--heads", "--", url])
            .map(drop)
            .map_err(|e| unreachable_remote(&e))
    }

    fn change_remotes(&self, args: &[&str]) -> Result<(), String> {
        self.run(How::Write, &[&["git", "remote"], args].concat())?;
        Ok(())
    }
}

impl Remotes for Jj {
    fn list(&self) -> Result<Vec<RemoteAddress>, String> {
        let said = self.run(How::Seen, &["git", "remote", "list"])?;
        let text = String::from_utf8_lossy(&said.out).into_owned();
        Ok(text.lines().filter_map(remote).collect())
    }

    fn add(&self, name: &str, url: &str) -> Result<(), String> {
        check_remote(&Remotes::list(self)?, None, name, url)?;
        self.try_address(url)?;
        self.change_remotes(&["add", "--", name, url])
    }

    fn edit(&self, old: &RemoteAddress, name: &str, url: &str) -> Result<(), String> {
        check_remote(&Remotes::list(self)?, Some(&old.name), name, url)?;
        if url != old.url {
            self.try_address(url)?;
        }
        if name != old.name {
            self.change_remotes(&["rename", "--", &old.name, name])?;
        }
        if url != old.url {
            self.change_remotes(&["set-url", "--", name, url])?;
        }
        Ok(())
    }

    fn remove(&self, name: &str) -> Result<(), String> {
        self.change_remotes(&["remove", "--", name])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remotes_are_read() {
        let of = |line: &str| {
            let r = remote(line).unwrap();
            (r.name, r.url, r.push_url)
        };
        let made = |n: &str, u: &str, p: Option<&str>| (n.into(), u.into(), p.map(str::to_string));
        assert_eq!(
            of("origin git@x:a.git"),
            made("origin", "git@x:a.git", None)
        );
        assert_eq!(
            of("origin /a b/c (push: https://x/y)"),
            made("origin", "/a b/c", Some("https://x/y"))
        );
        assert_eq!(of(r#""-x" /a (b)"#), made("-x", "/a (b)", None));
        assert_eq!(remote(""), None);
    }
}
