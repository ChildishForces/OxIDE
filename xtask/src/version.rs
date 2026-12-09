//! The workspace's version: every crate inherits it, and the app reads it
//! (its About box, Info.plist, the DMG's name). A release's tag sets it
//! for the build (D-1115).

use crate::{Result, root};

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
    let path = root().join("Cargo.toml");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let new = with_version(&text, &version).ok_or(
        "couldn't set the workspace's version: Cargo.toml has no [workspace.package] version",
    )?;
    if version_in(&new).as_deref() != Some(version.as_str()) {
        return Err("couldn't set the workspace's version in Cargo.toml".into());
    }
    std::fs::write(&path, new).map_err(|e| format!("{}: {e}", path.display()))?;
    println!("{version}");
    Ok(())
}

/// A version as given (a tag, a field): spaces and a leading `v` dropped,
/// then `X.Y.Z` with an optional prerelease of letters, digits, dots and
/// hyphens.
fn normalize(given: &str) -> Option<String> {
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

    #[test]
    fn the_repositorys_version_reads() {
        assert!(normalize(&workspace_version().unwrap()).is_some());
    }
}
