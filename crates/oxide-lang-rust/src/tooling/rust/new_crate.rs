//! New ▸ Cargo Crate (D-752), as RustRover's: a binary or library crate
//! in the folder New ▸ was asked in, written as `cargo new` writes one
//! (without running it), and made a member of the workspace it's in,
//! as `cargo new` does: added to `[workspace] members` unless a glob
//! there or `exclude` covers it.

use std::path::{Path, PathBuf};

use oxide_workbench::language::NewItem;
use toml_edit::{Array, DocumentMut, Item, TableLike, Value};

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
        std::fs::read_to_string(m)
            .ok()
            .and_then(|t| t.parse::<DocumentMut>().ok())
            .is_some_and(|d| d.get("workspace").is_some_and(Item::is_table_like))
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

/// The strings of the workspace's array `key`.
fn strings(ws: &dyn TableLike, key: &str) -> Vec<String> {
    ws.get(key)
        .and_then(Item::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// `text` (a workspace manifest) with `rel` among its members, or
/// `None` if they cover it already (or exclude it), or it isn't one.
/// Edited with `toml_edit` (D-761), keeping the file's own layout and
/// comments: one line or one member a line as the array is.
pub fn add_member(text: &str, rel: &str) -> Option<String> {
    let mut doc = text.parse::<DocumentMut>().ok()?;
    let ws = doc.get_mut("workspace")?.as_table_like_mut()?;
    if strings(ws, "exclude").iter().any(|p| covers(p, rel)) {
        return None;
    }
    if strings(ws, "members").iter().any(|m| covers(m, rel)) {
        return None;
    }
    match ws.get_mut("members").and_then(Item::as_array_mut) {
        Some(arr) if arr.is_empty() => {
            arr.push(rel);
            arr.set_trailing("");
            arr.set_trailing_comma(false);
        }
        Some(arr) => push_member(arr, rel),
        None => {
            if ws.contains_key("members") {
                // Not an array: left as it is.
                return None;
            }
            let mut arr = Array::new();
            arr.push(rel);
            ws.insert("members", Item::Value(Value::Array(arr)));
        }
    }
    Some(doc.to_string())
}

/// Add `rel` to a non-empty `members` in its style.
fn push_member(arr: &mut Array, rel: &str) {
    let prefix = |v: &Value| {
        v.decor()
            .prefix()
            .and_then(|p| p.as_str())
            .unwrap_or("")
            .to_string()
    };
    let suffix = |v: &Value| {
        v.decor()
            .suffix()
            .and_then(|p| p.as_str())
            .unwrap_or("")
            .to_string()
    };
    let multiline = arr.iter().any(|v| prefix(v).contains('\n'))
        || arr.trailing().as_str().is_some_and(|t| t.contains('\n'));
    let last = arr.len() - 1;
    if !multiline {
        // One line: `["a", "b"]` gets `, "c"`.
        let mut v = Value::from(rel);
        v.decor_mut().set_prefix(" ");
        let s = suffix(arr.get(last).expect("not empty"));
        if let Some(l) = arr.get_mut(last) {
            l.decor_mut().set_suffix("");
        }
        v.decor_mut().set_suffix(s);
        arr.push_formatted(v);
        return;
    }
    // One a line: the members' indent, and what came after the last one
    // (a comment, then the closing bracket's line) after the new one.
    let indent = arr
        .iter()
        .map(prefix)
        .find_map(|p| p.rfind('\n').map(|i| p[i + 1..].to_string()))
        .unwrap_or_else(|| "    ".into());
    let mut carry = String::new();
    if let Some(l) = arr.get_mut(last) {
        let s = suffix(l);
        if s.contains('#') || s.contains('\n') {
            // A comment after the last member (before any comma) stays on
            // its line, after the comma.
            carry.push_str(&s);
            l.decor_mut().set_suffix("");
        }
    }
    carry.push_str(arr.trailing().as_str().unwrap_or(""));
    let (head, close) = match carry.rfind('\n') {
        Some(i) => (carry[..=i].to_string(), carry[i + 1..].to_string()),
        None => (format!("{carry}\n"), String::new()),
    };
    let mut v = Value::from(rel);
    v.decor_mut().set_prefix(format!("{head}{indent}"));
    v.decor_mut().set_suffix("");
    arr.push_formatted(v);
    arr.set_trailing_comma(true);
    arr.set_trailing(format!("\n{close}"));
}

/// Whether the workspace sets an edition its members inherit.
fn workspace_edition(text: &str) -> bool {
    text.parse::<DocumentMut>().is_ok_and(|d| {
        d.get("workspace")
            .and_then(|w| w.get("package"))
            .and_then(|p| p.get("edition"))
            .is_some()
    })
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
        // The review's (D-761): a comment after the last member, a `]`
        // in a comment, a comment on the header.
        assert_eq!(
            add_member("[workspace]\nmembers = [\n    \"a\" # the app\n]\n", "c").unwrap(),
            "[workspace]\nmembers = [\n    \"a\", # the app\n    \"c\",\n]\n"
        );
        assert_eq!(
            add_member("[workspace]\nmembers = [\n    \"a\", # the app\n]\n", "c").unwrap(),
            "[workspace]\nmembers = [\n    \"a\", # the app\n    \"c\",\n]\n"
        );
        assert_eq!(
            add_member(
                "[workspace]\nmembers = [\n    \"a\", # see [x]\n    \"b\",\n]\n",
                "c"
            )
            .unwrap(),
            "[workspace]\nmembers = [\n    \"a\", # see [x]\n    \"b\",\n    \"c\",\n]\n"
        );
        assert_eq!(
            add_member("[workspace] # root\nmembers = [\"a\"] # all\n", "c").unwrap(),
            "[workspace] # root\nmembers = [\"a\", \"c\"] # all\n"
        );
        assert_eq!(
            add_member("[workspace] # root\nresolver = \"2\"\n", "c").unwrap(),
            "[workspace] # root\nresolver = \"2\"\nmembers = [\"c\"]\n"
        );
        // Whatever it writes parses, with the member added.
        for text in [
            "[workspace]\nmembers = [ # list\n  \"a\" , # x ]\n  # \"old\",\n]\n",
            "[workspace]\nmembers = [\"a\" # x\n]\n",
            "[workspace]\nmembers = [\n\t\"a\"\n\t]\n",
        ] {
            let out = add_member(text, "z").unwrap();
            let d: DocumentMut = out.parse().unwrap_or_else(|e| panic!("{out}: {e}"));
            assert_eq!(
                strings(d["workspace"].as_table_like().unwrap(), "members"),
                ["a", "z"],
                "{out}"
            );
        }
        // Not a workspace: nothing.
        assert_eq!(add_member("[package]\nname = \"p\"\n", "c"), None);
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
