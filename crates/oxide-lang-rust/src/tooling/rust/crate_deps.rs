//! Crates not yet depended on, in Rust code (S23, RustRover's):
//!
//! - **Completion:** in a `use` item's first segment (or `extern crate`),
//!   crates.io's crates matching what's typed and not already in the
//!   package's dependencies are offered beside the language server's
//!   names; accepting one also adds it to the package's `[dependencies]`
//!   at its newest version.
//! - **On paste:** pasted code that names a crate the package doesn't
//!   depend on (`use rand::Rng;`, `serde_json::to_string(…)`) and that
//!   crates.io has offers to add each, in the platform's dialog.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use oxide_workbench::profile::{CompletionSource, FileInsert, PasteCheck, PasteOffer, SourceItem};

use super::crates_io::{Client, Lookup, valid_name};
use super::manifest;

/// How long a lookup may wait for crates.io (on a worker).
const WAIT: Duration = Duration::from_secs(4);

/// At most this many crates looked up for one paste.
const MAX_PASTED: usize = 8;

/// The setting that turns the paste check off.
pub const ON_PASTE: &str = "rust.add_dependencies_on_paste";

/// Names that are never a dependency: the toolchain's crates, path
/// keywords and primitive types (`u32::MAX`).
const NEVER: &[&str] = &[
    "std",
    "core",
    "alloc",
    "proc_macro",
    "test",
    "crate",
    "self",
    "super",
    "Self",
    "bool",
    "char",
    "str",
    "i8",
    "i16",
    "i32",
    "i64",
    "i128",
    "isize",
    "u8",
    "u16",
    "u32",
    "u64",
    "u128",
    "usize",
    "f32",
    "f64",
];

/// The package manifest a file belongs to: the nearest `Cargo.toml` above
/// it with a `[package]`.
pub fn manifest_for(file: &Path) -> Option<PathBuf> {
    file.ancestors()
        .skip(1)
        .map(|d| d.join("Cargo.toml"))
        .find(|p| std::fs::read_to_string(p).is_ok_and(|t| manifest::parse(&t).package.is_some()))
}

/// The names code in the package can already use as crates: its
/// dependencies of every kind (as written and as published, `-` read as
/// `_`), and itself.
pub fn known(manifest_text: &str) -> HashSet<String> {
    let m = manifest::parse(manifest_text);
    let norm = |s: &str| s.replace('-', "_");
    let mut names: HashSet<String> = m
        .dependencies
        .iter()
        .flat_map(|e| [norm(&e.key), norm(e.package())])
        .collect();
    if let Some(p) = &m.package {
        names.insert(norm(p));
    }
    if let Some(l) = manifest::lib_name(manifest_text) {
        names.insert(norm(&l));
    }
    names
}

/// Where `name = "version"` goes in `manifest` (its text, at `path`): after
/// the last entry of `[dependencies]`, else under its header, else a new
/// table at the end.
pub fn insert_for(path: &Path, text: &str, name: &str, version: &str) -> FileInsert {
    let m = manifest::parse(text);
    let line_of = |byte: usize| text[..byte.min(text.len())].matches('\n').count();
    let entry = format!("{name} = \"{version}\"\n");
    let last = m
        .dependencies
        .iter()
        .filter(|e| e.table == "dependencies")
        .map(|e| e.span.end)
        .max();
    let header = m
        .tables
        .iter()
        .find(|(t, _)| t == "dependencies")
        .map(|(_, r)| r.end);
    // The line after the one `end` is on (or ends, with its newline).
    let after = |end: usize| {
        if text[..end].ends_with('\n') {
            line_of(end)
        } else {
            line_of(end) + 1
        }
    };
    let (line, text) = match (last, header) {
        (Some(end), _) => (after(end), entry),
        (None, Some(end)) => (after(end), entry),
        (None, None) => (usize::MAX, format!("\n[dependencies]\n{entry}")),
    };
    FileInsert {
        path: path.to_path_buf(),
        line,
        text,
    }
}

/// The bytes of a crate name being typed at `at`: after `use ` (or
/// `pub use `, `use ::`) or `extern crate ` on the caret's line, with
/// nothing but a name between.
pub fn crate_prefix(text: &str, at: usize) -> Option<std::ops::Range<usize>> {
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let before = text[start..at].trim_start();
    let typed_len = before
        .chars()
        .rev()
        .take_while(|c| c.is_alphanumeric() || *c == '_')
        .map(char::len_utf8)
        .sum::<usize>();
    let lead = before[..before.len() - typed_len].trim_end_matches(' ');
    let lead = lead.strip_suffix("::").unwrap_or(lead).trim_end();
    let lead = strip_visibility(lead);
    if typed_len == 0 || !(lead == "use" || lead == "extern crate") {
        return None;
    }
    Some(at - typed_len..at)
}

/// `pub`, `pub(crate)`… taken off the front.
fn strip_visibility(s: &str) -> &str {
    let Some(rest) = s.strip_prefix("pub") else {
        return s;
    };
    let rest = match rest.strip_prefix('(') {
        Some(r) => r.split_once(')').map_or(r, |(_, after)| after),
        None => rest,
    };
    if rest.starts_with(char::is_whitespace) {
        rest.trim_start()
    } else {
        s
    }
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The crates pasted code names that the package may not have: each
/// `use` item's first segment and each path's first segment (`a::b`),
/// lower case, not a keyword, primitive or the toolchain's, not declared
/// or imported as something else in `file_text` or the paste itself, and
/// not a module beside the file. In order of appearance, each once.
pub fn named_crates(pasted: &str, file_text: &str, file: &Path) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for line in pasted.lines() {
        let t = line.trim_start();
        if t.starts_with("//") {
            continue;
        }
        let chars: Vec<(usize, char)> = t.char_indices().collect();
        for (k, &(i, c)) in chars.iter().enumerate() {
            if !is_ident(c)
                || k > 0
                    && (is_ident(chars[k - 1].1)
                        || matches!(chars[k - 1].1, ':' | '.' | '$' | '\'' | '"'))
            {
                continue;
            }
            let word: String = t[i..].chars().take_while(|c| is_ident(*c)).collect();
            let after = &t[i + word.len()..];
            let first_of_use = {
                let lead = strip_visibility(t[..i].trim_end().trim_end_matches("::").trim_end());
                lead == "use" || lead == "extern crate"
            };
            if (after.starts_with("::") || first_of_use)
                && word.starts_with(|c: char| c.is_ascii_lowercase())
                && !found.contains(&word)
            {
                found.push(word);
            }
        }
    }
    let local = locally_named(&format!("{file_text}\n{pasted}"));
    found.retain(|w| {
        !NEVER.contains(&w.as_str())
            && valid_name(w)
            && !local.contains(w)
            && !module_beside(file, w)
    });
    found
}

/// Names `text` declares (`mod a`, `fn a`, `let a`…) or imports as a
/// later segment (`use x::a;`, `use x::{a, b}`, `use x as a`).
fn locally_named(text: &str) -> HashSet<String> {
    let mut names = HashSet::new();
    for line in text.lines() {
        let t = strip_visibility(line.trim_start());
        let words: Vec<&str> = t
            .split(|c: char| !is_ident(c))
            .filter(|w| !w.is_empty())
            .collect();
        for pair in words.windows(2) {
            if matches!(
                pair[0],
                "mod"
                    | "fn"
                    | "let"
                    | "static"
                    | "const"
                    | "struct"
                    | "enum"
                    | "type"
                    | "trait"
                    | "as"
                    | "macro_rules"
                    | "union"
            ) {
                names.insert(pair[1].to_string());
            }
        }
        if let Some(rest) = t.strip_prefix("use ") {
            // Every segment but the first is something brought in.
            let rest = rest.trim_start().trim_start_matches("::");
            let first = rest.chars().take_while(|c| is_ident(*c)).count();
            for w in rest[first..].split(|c: char| !is_ident(c)) {
                if !w.is_empty() {
                    names.insert(w.to_string());
                }
            }
        }
    }
    names
}

/// A module file or folder named `name` beside `file` (or in its crate's
/// `src`).
fn module_beside(file: &Path, name: &str) -> bool {
    let mut dirs: Vec<PathBuf> = file.parent().into_iter().map(Path::to_path_buf).collect();
    if let Some(m) = manifest_for(file) {
        dirs.push(m.with_file_name("src"));
    }
    dirs.iter()
        .any(|d| d.join(format!("{name}.rs")).is_file() || d.join(name).join("mod.rs").is_file())
}

/// A crate's name as crates.io has it and its newest version: `name`, else
/// with `-` for `_` (`tokio_util` is published as `tokio-util`).
fn published(client: &'static Client, name: &str) -> Option<(String, String)> {
    let mut tries = vec![name.to_string()];
    if name.contains('_') {
        tries.push(name.replace('_', "-"));
    }
    tries
        .into_iter()
        .find_map(|n| match client.crate_wait(&n, WAIT) {
            Lookup::Ready(Some(c)) => Some((c.name.clone(), c.latest()?.num.clone())),
            _ => None,
        })
}

/// Completion's items at `at` in `text` (a file at `path`), with `client`.
pub fn complete(
    path: &Path,
    text: &str,
    at: usize,
    client: &'static Client,
) -> Option<Vec<SourceItem>> {
    let typed = crate_prefix(text, at)?;
    let query = &text[typed.clone()];
    if query.len() < 2 {
        return None;
    }
    let manifest = manifest_for(path)?;
    let manifest_text = std::fs::read_to_string(&manifest).ok()?;
    let have = known(&manifest_text);
    let Lookup::Ready(found) = client.search_wait(query, WAIT) else {
        return None;
    };
    let items: Vec<SourceItem> = found
        .iter()
        .filter(|f| {
            let n = f.name.replace('-', "_");
            !have.contains(&n) && !NEVER.contains(&n.as_str())
        })
        .enumerate()
        .map(|(i, f)| {
            let name = f.name.replace('-', "_");
            SourceItem {
                label: name.clone(),
                detail: f.version.clone(),
                documentation: Some(format!(
                    "{}\n\nAdds `{} = \"{}\"` to {}'s `[dependencies]`.",
                    f.description,
                    f.name,
                    f.version,
                    manifest.parent().and_then(|d| d.file_name()).map_or_else(
                        || "the package".to_string(),
                        |n| format!("`{}`", n.to_string_lossy())
                    ),
                )),
                insert: name,
                replace: typed.clone(),
                // A module.
                kind: Some(9),
                // After the server's own names.
                sort: format!("~{i:03}"),
                also: vec![insert_for(&manifest, &manifest_text, &f.name, &f.version)],
                ..Default::default()
            }
        })
        .collect();
    (!items.is_empty()).then_some(items)
}

/// The paste check's offers for `pasted` into `path`, with `client`.
pub fn offers(path: &Path, pasted: &str, client: &'static Client) -> Vec<PasteOffer> {
    let Some(manifest) = manifest_for(path) else {
        return Vec::new();
    };
    let Ok(manifest_text) = std::fs::read_to_string(&manifest) else {
        return Vec::new();
    };
    let have = known(&manifest_text);
    let file_text = std::fs::read_to_string(path).unwrap_or_default();
    named_crates(pasted, &file_text, path)
        .into_iter()
        .filter(|n| !have.contains(n))
        .take(MAX_PASTED)
        .filter_map(|n| published(client, &n))
        .map(|(name, version)| PasteOffer {
            title: format!("{name} = \"{version}\""),
            inserts: vec![insert_for(&manifest, &manifest_text, &name, &version)],
        })
        .collect()
}

/// Rust files' crate completion.
pub fn completion() -> CompletionSource {
    CompletionSource {
        names: Vec::new(),
        extensions: vec!["rs"],
        complete: Arc::new(|path, text, at| complete(path, text, at, Client::shared())),
        adds: true,
    }
}

/// Rust files' paste check.
pub fn paste_check() -> PasteCheck {
    PasteCheck {
        names: Vec::new(),
        extensions: vec!["rs"],
        title: "Add Dependencies",
        prompt: "Pasted code uses crates this package doesn't depend on. Add them to Cargo.toml?",
        setting: Some(ON_PASTE),
        check: Arc::new(|path, pasted| offers(path, pasted, Client::shared())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tooling::rust::crates_io::tests::{SERDE, fake};

    #[test]
    fn crate_names_typed_in_use_items() {
        let at = |s: &str| crate_prefix(s, s.len()).map(|r| s[r].to_string());
        assert_eq!(at("use ser").as_deref(), Some("ser"));
        assert_eq!(
            at("fn f() {}\n    pub(crate) use ::ra").as_deref(),
            Some("ra")
        );
        assert_eq!(at("extern crate rand").as_deref(), Some("rand"));
        assert_eq!(at("use serde::de"), None, "a later segment");
        assert_eq!(at("let x = ser"), None);
        assert_eq!(at("user"), None);
        assert_eq!(at("use "), None);
    }

    #[test]
    fn crates_named_in_pasted_code() {
        let pasted = "use rand::Rng;\nuse std::fmt;\nlet v = serde_json::to_string(&x)?;\nlet n = u32::MAX;\nfmt::Display;\nself::a::b();\nlet s = \"tokio::spawn\";\nlocal::thing();\n// regex::Regex in a comment\nitertools::Itertools::sorted(x.iter());\n";
        let file_text = "mod local;\n";
        let found = named_crates(pasted, file_text, Path::new("/nowhere/src/main.rs"));
        assert_eq!(found, ["rand", "serde_json", "itertools"]);
    }

    #[test]
    fn where_a_dependency_goes() {
        let p = Path::new("/p/Cargo.toml");
        let with = "[package]\nname = \"a\"\n\n[dependencies]\nserde = \"1\"\nanyhow = { version = \"1\" }\n\n[dev-dependencies]\nx = \"1\"\n";
        let i = insert_for(p, with, "rand", "0.9.1");
        assert_eq!((i.line, i.text.as_str()), (6, "rand = \"0.9.1\"\n"));
        let empty = "[package]\nname = \"a\"\n\n[dependencies]\n";
        assert_eq!(insert_for(p, empty, "rand", "0.9.1").line, 4);
        let none = "[package]\nname = \"a\"\n";
        let i = insert_for(p, none, "rand", "0.9.1");
        assert_eq!(i.line, usize::MAX);
        assert_eq!(i.text, "\n[dependencies]\nrand = \"0.9.1\"\n");
        // Known: the dependencies under either spelling, and the package.
        let k = known(
            "[package]\nname = \"my-app\"\n[dependencies]\ntokio-util = \"0.7\"\nj = { package = \"serde_json\", version = \"1\" }\n",
        );
        for n in ["tokio_util", "j", "serde_json", "my_app"] {
            assert!(k.contains(n), "{n}");
        }
    }

    #[test]
    fn completion_offers_crates_not_yet_depended_on() {
        let dir = std::env::temp_dir().join(format!("oxide-crate-deps-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"a\"\n\n[dependencies]\nserde = \"1\"\n",
        )
        .unwrap();
        let file = dir.join("src/main.rs");
        std::fs::write(&file, "").unwrap();
        let client = fake(vec![
            ("se/rd/serde", SERDE),
            (
                "to/ki/tokio-util",
                r#"{"name":"tokio-util","vers":"0.7.15","deps":[],"features":{},"yanked":false}"#,
            ),
            (
                "crates?q=ser&per_page=20",
                r#"{"crates":[{"name":"serde","max_version":"1.0.219","description":"A framework"},{"name":"serde-json","max_version":"1.0.1","description":"JSON"}]}"#,
            ),
        ]);
        let text = "use ser";
        let items = complete(&file, text, text.len(), client).unwrap();
        // serde is a dependency already.
        assert_eq!(items.len(), 1);
        let i = &items[0];
        assert_eq!(
            (i.label.as_str(), i.insert.as_str()),
            ("serde_json", "serde_json")
        );
        assert_eq!(i.replace, 4..7);
        assert_eq!(
            i.also,
            [FileInsert {
                path: dir.join("Cargo.toml"),
                line: 5,
                text: "serde-json = \"1.0.1\"\n".into(),
            }]
        );
        // Pasted: serde known, the rest looked up.
        let offered = offers(&file, "use serde::Serialize;\nuse serde::de;\n", client);
        assert!(offered.is_empty());
        // Not depended on: found under its published name (`-` for `_`);
        // one crates.io doesn't have isn't offered.
        let offered = offers(&file, "use tokio_util::io;\nnothere::f();\n", client);
        assert_eq!(
            offered,
            [PasteOffer {
                title: "tokio-util = \"0.7.15\"".into(),
                inserts: vec![FileInsert {
                    path: dir.join("Cargo.toml"),
                    line: 5,
                    text: "tokio-util = \"0.7.15\"\n".into(),
                }],
            }]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
