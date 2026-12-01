//! New ▸ Cargo Crate (D-752), as RustRover's: a binary or library crate
//! in the folder New ▸ was asked in, written as `cargo new` writes one
//! (without running it), and made a member of the workspace it's in,
//! as `cargo new` does: added to `[workspace] members` unless a glob
//! there or `exclude` covers it.

use std::path::{Path, PathBuf};

use oxide_workbench::language::NewItem;

pub fn item() -> NewItem {
    NewItem {
        title: "Cargo Crate",
        icon_for: "Cargo.toml",
        hint: "Crate name",
        kinds: vec!["Binary", "Library"],
        create,
    }
}

fn valid(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        && !name.starts_with(|c: char| c.is_ascii_digit())
}

/// The workspace manifest above `dir` (or in it): the nearest
/// `Cargo.toml` with a `[workspace]` table.
pub fn workspace_manifest(dir: &Path) -> Option<PathBuf> {
    dir.ancestors().map(|d| d.join("Cargo.toml")).find(|m| {
        std::fs::read_to_string(m).is_ok_and(|t| t.lines().any(|l| l.trim() == "[workspace]"))
    })
}

/// A `members`/`exclude` entry (`crates/*`, `tools/x`) covering `rel`.
fn covers(pattern: &str, rel: &str) -> bool {
    let p: Vec<&str> = pattern.trim_end_matches('/').split('/').collect();
    let r: Vec<&str> = rel.split('/').collect();
    p.len() == r.len()
        && p.iter().zip(&r).all(|(p, r)| {
            *p == "*" || p == r || (p.ends_with('*') && r.starts_with(p.trim_end_matches('*')))
        })
}

/// The strings of a top-level array `key = [...]` in the `[workspace]`
/// table of `text`, and the array's byte range (brackets included).
fn array(text: &str, key: &str) -> Option<(Vec<String>, std::ops::Range<usize>)> {
    let ws = text.find("[workspace]")?;
    let rest = &text[ws + "[workspace]".len()..];
    // The table ends at the next header.
    let end = rest
        .match_indices("\n[")
        .next()
        .map_or(rest.len(), |(i, _)| i);
    let table = &rest[..end];
    let mut at = 0;
    for line in table.split_inclusive('\n') {
        let t = line.trim_start();
        if let Some(after) = t.strip_prefix(key)
            && after.trim_start().starts_with('=')
        {
            let open = at + line.find('[')?;
            let close = open + table[open..].find(']')?;
            let inner = &table[open + 1..close];
            let items = inner
                .split(',')
                .map(|s| s.trim().trim_matches('"').to_string())
                .filter(|s| !s.is_empty() && !s.starts_with('#'))
                .collect();
            let base = ws + "[workspace]".len();
            return Some((items, base + open..base + close + 1));
        }
        at += line.len();
    }
    None
}

/// `text` (a workspace manifest) with `rel` among its members, or
/// `None` if they cover it already (or exclude it).
pub fn add_member(text: &str, rel: &str) -> Option<String> {
    if array(text, "exclude").is_some_and(|(e, _)| e.iter().any(|p| covers(p, rel))) {
        return None;
    }
    match array(text, "members") {
        Some((members, _)) if members.iter().any(|m| covers(m, rel)) => None,
        Some((members, range)) => {
            let arr = &text[range.clone()];
            let new = if arr.contains('\n') {
                // One a line: before the closing bracket's line.
                let close = arr.rfind(']').unwrap_or(arr.len());
                let body = arr[..close].trim_end();
                let indent = arr
                    .lines()
                    .nth(1)
                    .map(|l| &l[..l.len() - l.trim_start().len()])
                    .unwrap_or("    ");
                let comma = if body.ends_with(',') || body.ends_with('[') {
                    ""
                } else {
                    ","
                };
                format!("{body}{comma}\n{indent}\"{rel}\",\n]")
            } else if members.is_empty() {
                format!("[\"{rel}\"]")
            } else {
                let body = arr[..arr.len() - 1].trim_end().trim_end_matches(',');
                format!("{body}, \"{rel}\"]")
            };
            Some(format!(
                "{}{new}{}",
                &text[..range.start],
                &text[range.end..]
            ))
        }
        None => {
            let at = text.find("[workspace]")? + "[workspace]".len();
            Some(format!(
                "{}\nmembers = [\"{rel}\"]{}",
                &text[..at],
                &text[at..]
            ))
        }
    }
}

/// Whether the workspace sets an edition its members inherit.
fn workspace_edition(text: &str) -> bool {
    let Some(i) = text.find("[workspace.package]") else {
        return false;
    };
    let rest = &text[i + 1..];
    let end = rest.find("\n[").unwrap_or(rest.len());
    rest[..end]
        .lines()
        .any(|l| l.trim_start().starts_with("edition"))
}

/// Make crate `name` in `dir`: a binary (kind 0) or a library (1); the
/// files to open.
pub fn create(dir: &Path, name: &str, kind: usize) -> Result<Vec<PathBuf>, String> {
    let name = name.trim();
    if !valid(name) {
        return Err(format!(
            "\u{201c}{name}\u{201d} isn't a crate name: use letters, digits, _ and -"
        ));
    }
    let folder = dir.join(name);
    if folder.exists() {
        return Err(format!("{} already exists", folder.display()));
    }
    let ws = workspace_manifest(dir);
    let ws_text = ws.as_ref().and_then(|m| std::fs::read_to_string(m).ok());
    let inherit = ws_text.as_deref().is_some_and(workspace_edition);
    let files = if kind == 1 {
        crate::templates::library(name)
    } else {
        crate::templates::binary(name)
    };
    let mut made = Vec::new();
    for (rel, mut text) in files {
        if rel == ".gitignore" {
            continue;
        }
        if rel == "Cargo.toml" && inherit {
            text = text.replace("edition = \"2024\"", "edition.workspace = true");
        }
        let path = folder.join(&rel);
        if let Some(p) = path.parent() {
            std::fs::create_dir_all(p).map_err(|e| format!("Can't create {}: {e}", p.display()))?;
        }
        std::fs::write(&path, text).map_err(|e| format!("Can't write {}: {e}", path.display()))?;
        made.push(path);
    }
    if let (Some(m), Some(text)) = (&ws, &ws_text)
        && let Some(root) = m.parent()
        && let Ok(rel) = folder.strip_prefix(root)
    {
        let rel = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        if let Some(new) = add_member(text, &rel) {
            std::fs::write(m, new).map_err(|e| format!("Can't write {}: {e}", m.display()))?;
        }
    }
    // The source first, then the manifest.
    made.sort_by_key(|p| p.file_name().is_some_and(|n| n == "Cargo.toml"));
    Ok(made)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn members_are_added_in_the_manifests_style() {
        assert_eq!(
            add_member("[workspace]\nmembers = [\"a\", \"b\"]\n", "c").unwrap(),
            "[workspace]\nmembers = [\"a\", \"b\", \"c\"]\n"
        );
        assert_eq!(
            add_member(
                "[workspace]\nmembers = [\n    \"a\",\n]\nresolver = \"2\"\n",
                "x/c"
            )
            .unwrap(),
            "[workspace]\nmembers = [\n    \"a\",\n    \"x/c\",\n]\nresolver = \"2\"\n"
        );
        assert_eq!(
            add_member("[workspace]\nmembers = [\n  \"a\"\n]\n", "c").unwrap(),
            "[workspace]\nmembers = [\n  \"a\",\n  \"c\",\n]\n"
        );
        assert_eq!(
            add_member("[workspace]\nmembers = []\n", "c").unwrap(),
            "[workspace]\nmembers = [\"c\"]\n"
        );
        assert_eq!(
            add_member("[package]\nname = \"p\"\n\n[workspace]\n", "c").unwrap(),
            "[package]\nname = \"p\"\n\n[workspace]\nmembers = [\"c\"]\n"
        );
        assert_eq!(
            add_member("[workspace]\nmembers = [\"crates/*\"]\n", "crates/c"),
            None
        );
        assert_eq!(
            add_member(
                "[workspace]\nmembers = [\"a\"]\nexclude = [\"tmp\"]\n",
                "tmp"
            ),
            None
        );
        // Another table's `members` isn't the workspace's.
        assert_eq!(
            add_member("[workspace]\n\n[x]\nmembers = [\"q\"]\n", "c").unwrap(),
            "[workspace]\nmembers = [\"c\"]\n\n[x]\nmembers = [\"q\"]\n"
        );
    }

    #[test]
    fn crates_join_their_workspace() {
        let d = std::env::temp_dir().join(format!("oxide-new-crate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("crates")).unwrap();
        std::fs::write(
            d.join("Cargo.toml"),
            "[workspace]\nmembers = [\"app\"]\n\n[workspace.package]\nedition = \"2024\"\n",
        )
        .unwrap();
        let made = create(&d.join("crates"), "util", 1).unwrap();
        assert_eq!(
            made,
            vec![
                d.join("crates/util/src/lib.rs"),
                d.join("crates/util/Cargo.toml")
            ]
        );
        let manifest = std::fs::read_to_string(d.join("crates/util/Cargo.toml")).unwrap();
        assert!(manifest.contains("name = \"util\""));
        assert!(manifest.contains("edition.workspace = true"));
        assert!(
            std::fs::read_to_string(d.join("Cargo.toml"))
                .unwrap()
                .contains("members = [\"app\", \"crates/util\"]")
        );
        let made = create(&d, "tool", 0).unwrap();
        assert_eq!(made[0], d.join("tool/src/main.rs"));
        assert!(create(&d, "tool", 0).is_err());
        assert!(create(&d, "bad name", 0).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }
}
