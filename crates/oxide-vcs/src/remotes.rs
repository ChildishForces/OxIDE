//! The servers a repository's commits are shared through, set up by the
//! user: Manage Remotes and Define Remote ([`Remotes`]).

/// A remote: its name and address, and where it pushes to when that
/// differs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RemoteAddress {
    pub name: String,
    pub url: String,
    pub push_url: Option<String>,
}

/// Setting up a repository's remotes ([`Repository::remotes`]). A new or
/// changed address is tried first, so a mistyped one is caught before it's
/// saved, and never asks for a password.
///
/// [`Repository::remotes`]: crate::Repository::remotes
pub trait Remotes {
    /// In the system's order.
    fn list(&self) -> Result<Vec<RemoteAddress>, String>;

    fn add(&self, name: &str, url: &str) -> Result<(), String>;

    /// `old`, now called `name` and at `url`. Its branches here, and those
    /// that follow them, go with it.
    fn edit(&self, old: &RemoteAddress, name: &str, url: &str) -> Result<(), String>;

    /// Remove it and what's known here of its branches.
    fn remove(&self, name: &str) -> Result<(), String>;
}

/// Whether a remote (`old`, if it's one of `all` already) can be called
/// `name`, with an address given.
pub fn check_remote(
    all: &[RemoteAddress],
    old: Option<&str>,
    name: &str,
    url: &str,
) -> Result<(), String> {
    if name.is_empty() {
        return Err("Enter the remote's name".into());
    }
    if name.contains(char::is_whitespace) || name.starts_with('-') {
        return Err(format!("'{name}' isn't a valid remote name"));
    }
    if url.is_empty() {
        return Err("Enter the remote's URL".into());
    }
    if old != Some(name) && all.iter().any(|r| r.name == name) {
        return Err(format!("Remote '{name}' already exists"));
    }
    Ok(())
}

/// Why an address can't be used, from what the program that tried it said.
pub fn unreachable_remote(said: &str) -> String {
    let first = said.lines().map(str::trim).find(|l| !l.is_empty());
    let first = first.unwrap_or("").trim_start_matches("fatal: ");
    format!("Remote URL test failed: {first}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_addresses_are_checked() {
        let origin = RemoteAddress {
            name: "origin".into(),
            ..Default::default()
        };
        let check = |old, name: &str, url: &str| {
            check_remote(std::slice::from_ref(&origin), old, name, url).err()
        };
        assert_eq!(check(None, "mine", "u"), None);
        assert_eq!(check(Some("origin"), "origin", "u"), None);
        for (name, url, why) in [
            ("", "u", "Enter the remote's name"),
            ("a b", "u", "'a b' isn't a valid remote name"),
            ("-f", "u", "'-f' isn't a valid remote name"),
            ("mine", "", "Enter the remote's URL"),
            ("origin", "u", "Remote 'origin' already exists"),
        ] {
            assert_eq!(check(None, name, url).as_deref(), Some(why));
        }
        assert_eq!(
            unreachable_remote("\nfatal: no such place\nmore"),
            "Remote URL test failed: no such place"
        );
    }
}
