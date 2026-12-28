//! A crate's modules, read from its files (S21: the Modules diagram):
//! from the crate's root (`lib.rs`, `main.rs`), each `mod name;` found in
//! `name.rs` or `name/mod.rs` (or its `#[path]`), each `mod name { … }`
//! inline, and which other modules of the crate each one uses (`use
//! crate::…`, `super::…`, `self::…`, and such paths in code).
//!
//! A light reading of the text, not the compiler's: macros that make
//! modules, and `cfg`s, aren't followed (a `#[cfg(test)]` module is
//! marked as a test's).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Module {
    /// Its path from the crate (`[]` is the crate itself).
    pub path: Vec<String>,
    /// The file it's in (an inline module's is its parent's).
    pub file: PathBuf,
    /// Only for tests (`#[cfg(test)]`).
    pub test: bool,
    /// The paths it names in the crate (`crate::a::b` as `[a, b]`),
    /// resolved from `super` and `self`.
    pub uses: BTreeSet<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Ident(String),
    Punct(char),
    /// `::`
    Path,
    /// `#[…]`'s text.
    Attr(String),
}

/// The tokens of Rust source that matter here: comments, strings and
/// characters left out.
fn tokens(src: &str) -> Vec<Tok> {
    let c: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if ch == '/' && c.get(i + 1) == Some(&'/') {
            while i < c.len() && c[i] != '\n' {
                i += 1;
            }
        } else if ch == '/' && c.get(i + 1) == Some(&'*') {
            let mut depth = 0;
            while i < c.len() {
                if c[i] == '/' && c.get(i + 1) == Some(&'*') {
                    depth += 1;
                    i += 2;
                } else if c[i] == '*' && c.get(i + 1) == Some(&'/') {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    i += 1;
                }
            }
        } else if ch == 'r' && matches!(c.get(i + 1), Some('"') | Some('#')) && {
            let mut j = i + 1;
            while c.get(j) == Some(&'#') {
                j += 1;
            }
            c.get(j) == Some(&'"')
        } {
            // A raw string: r"…", r#"…"#.
            let mut hashes = 0;
            i += 1;
            while c.get(i) == Some(&'#') {
                hashes += 1;
                i += 1;
            }
            i += 1;
            while i < c.len() {
                if c[i] == '"' && (0..hashes).all(|k| c.get(i + 1 + k) == Some(&'#')) {
                    i += 1 + hashes;
                    break;
                }
                i += 1;
            }
        } else if ch == '"' {
            i += 1;
            while i < c.len() && c[i] != '"' {
                if c[i] == '\\' {
                    i += 1;
                }
                i += 1;
            }
            i += 1;
        } else if ch == '\'' {
            // A character ('a', '\n') or a lifetime ('a).
            if c.get(i + 2) == Some(&'\'') {
                i += 3;
            } else if c.get(i + 1) == Some(&'\\') {
                i += 2;
                while i < c.len() && c[i] != '\'' {
                    i += 1;
                }
                i += 1;
            } else {
                i += 1;
                while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_') {
                    i += 1;
                }
            }
        } else if ch == '#' && (c.get(i + 1) == Some(&'[') || c.get(i + 1) == Some(&'!')) {
            let start = i;
            let mut depth = 0;
            while i < c.len() {
                if c[i] == '[' {
                    depth += 1;
                } else if c[i] == ']' {
                    depth -= 1;
                    if depth == 0 {
                        i += 1;
                        break;
                    }
                }
                i += 1;
            }
            out.push(Tok::Attr(c[start..i].iter().collect()));
        } else if ch.is_alphabetic() || ch == '_' {
            let start = i;
            while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_') {
                i += 1;
            }
            out.push(Tok::Ident(c[start..i].iter().collect()));
        } else if ch == ':' && c.get(i + 1) == Some(&':') {
            out.push(Tok::Path);
            i += 2;
        } else {
            if !ch.is_whitespace() {
                out.push(Tok::Punct(ch));
            }
            i += 1;
        }
    }
    out
}

/// The crate's modules from its root file `root`, the crate first.
pub fn modules(root: &Path) -> Vec<Module> {
    let mut out = Vec::new();
    let Ok(src) = std::fs::read_to_string(root) else {
        return out;
    };
    let dir = root.parent().map(Path::to_path_buf).unwrap_or_default();
    let toks = tokens(&src);
    let mut seen = BTreeSet::new();
    read(&toks, Vec::new(), root, &dir, false, &mut out, &mut seen);
    out
}

/// The module `path` made of `toks`, in `file`, its children's files in
/// `dir`.
fn read(
    toks: &[Tok],
    path: Vec<String>,
    file: &Path,
    dir: &Path,
    test: bool,
    out: &mut Vec<Module>,
    seen: &mut BTreeSet<PathBuf>,
) {
    let me = out.len();
    out.push(Module {
        path: path.clone(),
        file: file.to_path_buf(),
        test,
        uses: BTreeSet::new(),
    });
    let mut attrs: Vec<String> = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        match &toks[i] {
            Tok::Attr(a) => {
                attrs.push(a.clone());
                i += 1;
                continue;
            }
            Tok::Ident(w) if w == "mod" => {
                if let Some(Tok::Ident(name)) = toks.get(i + 1) {
                    let child_test = test || attrs.iter().any(|a| a.contains("cfg(test)"));
                    let mut child = path.clone();
                    child.push(name.clone());
                    match toks.get(i + 2) {
                        Some(Tok::Punct(';')) => {
                            let explicit = attrs.iter().find_map(|a| {
                                let a = a.strip_prefix("#[")?.trim_end_matches(']').trim();
                                let v = a.strip_prefix("path")?.trim().strip_prefix('=')?;
                                Some(v.trim().trim_matches('"').to_string())
                            });
                            let found = match explicit {
                                Some(p) => Some(file.parent().unwrap_or(dir).join(p)),
                                None => [
                                    dir.join(format!("{name}.rs")),
                                    dir.join(name).join("mod.rs"),
                                ]
                                .into_iter()
                                .find(|p| p.is_file()),
                            };
                            if let Some(f) = found
                                && seen.insert(f.clone())
                                && let Ok(src) = std::fs::read_to_string(&f)
                            {
                                let stem = f.file_stem().map(|s| s.to_string_lossy().into_owned());
                                let child_dir = if stem.as_deref() == Some("mod") {
                                    f.parent().map(Path::to_path_buf).unwrap_or_default()
                                } else {
                                    dir.join(name)
                                };
                                read(&tokens(&src), child, &f, &child_dir, child_test, out, seen);
                            }
                            i += 3;
                        }
                        Some(Tok::Punct('{')) => {
                            let end = matching(toks, i + 2);
                            read(
                                &toks[i + 3..end],
                                child,
                                file,
                                &dir.join(name),
                                child_test,
                                out,
                                seen,
                            );
                            i = end + 1;
                        }
                        _ => i += 1,
                    }
                    attrs.clear();
                    continue;
                }
            }
            Tok::Ident(w) if w == "use" => {
                let end = (i..toks.len())
                    .find(|&j| toks[j] == Tok::Punct(';'))
                    .unwrap_or(toks.len());
                for p in use_paths(&toks[i + 1..end]) {
                    if let Some(r) = resolve(&p, &path) {
                        out[me].uses.insert(r);
                    }
                }
                i = end + 1;
                attrs.clear();
                continue;
            }
            Tok::Ident(w)
                if (w == "crate" || w == "super" || w == "self")
                    && toks.get(i + 1) == Some(&Tok::Path)
                    && i.checked_sub(1).is_none_or(|j| toks[j] != Tok::Path) =>
            {
                // A path in code: `crate::a::f()`.
                let mut p = vec![w.clone()];
                let mut j = i + 1;
                while toks.get(j) == Some(&Tok::Path) {
                    match toks.get(j + 1) {
                        Some(Tok::Ident(s)) => {
                            p.push(s.clone());
                            j += 2;
                        }
                        _ => break,
                    }
                }
                if let Some(r) = resolve(&p, &path) {
                    out[me].uses.insert(r);
                }
                i = j;
                continue;
            }
            _ => {}
        }
        if !matches!(toks[i], Tok::Attr(_)) {
            attrs.clear();
        }
        i += 1;
    }
}

/// The index of the `}` matching the `{` at `open`.
fn matching(toks: &[Tok], open: usize) -> usize {
    let mut depth = 0;
    for (j, t) in toks.iter().enumerate().skip(open) {
        match t {
            Tok::Punct('{') => depth += 1,
            Tok::Punct('}') => {
                depth -= 1;
                if depth == 0 {
                    return j;
                }
            }
            _ => {}
        }
    }
    toks.len()
}

/// The paths a `use` names (its tree flattened): `crate::{a, b::c}` is
/// `crate::a` and `crate::b::c`.
fn use_paths(toks: &[Tok]) -> Vec<Vec<String>> {
    fn walk(toks: &[Tok], prefix: Vec<String>, out: &mut Vec<Vec<String>>) {
        let mut cur = prefix.clone();
        let mut i = 0;
        while i < toks.len() {
            match &toks[i] {
                Tok::Ident(s) if s != "as" => cur.push(s.clone()),
                Tok::Ident(_) => {
                    // `as name`: the alias isn't a path.
                    i += 2;
                    continue;
                }
                Tok::Punct('{') => {
                    let end = matching(toks, i);
                    // Each item between commas at this depth.
                    let inner = &toks[i + 1..end.min(toks.len())];
                    let mut start = 0;
                    let mut depth = 0;
                    for (j, t) in inner.iter().enumerate() {
                        match t {
                            Tok::Punct('{') => depth += 1,
                            Tok::Punct('}') => depth -= 1,
                            Tok::Punct(',') if depth == 0 => {
                                walk(&inner[start..j], cur.clone(), out);
                                start = j + 1;
                            }
                            _ => {}
                        }
                    }
                    walk(&inner[start..], cur.clone(), out);
                    return;
                }
                Tok::Punct(',') => {
                    out.push(std::mem::replace(&mut cur, prefix.clone()));
                }
                _ => {}
            }
            i += 1;
        }
        if cur.len() > prefix.len() || (!cur.is_empty() && prefix.is_empty()) {
            out.push(cur);
        }
    }
    let mut out = Vec::new();
    walk(toks, Vec::new(), &mut out);
    out
}

/// `p` (starting `crate`, `super` or `self`) from the module `here`, as a
/// path from the crate; other paths (other crates) aren't the crate's.
fn resolve(p: &[String], here: &[String]) -> Option<Vec<String>> {
    let mut base: Vec<String> = match p.first()?.as_str() {
        "crate" => Vec::new(),
        "self" => here.to_vec(),
        "super" => here.to_vec(),
        _ => return None,
    };
    let mut rest = &p[1..];
    if p[0] == "super" {
        base.pop()?;
        while rest.first().is_some_and(|s| s == "super") {
            base.pop()?;
            rest = &rest[1..];
        }
    }
    base.extend(rest.iter().filter(|s| *s != "self" && *s != "*").cloned());
    Some(base)
}

/// The module each of `m`'s uses goes to: the deepest module whose path
/// starts it (not `m` itself or its ancestors).
pub fn dependencies(all: &[Module], m: &Module) -> BTreeSet<Vec<String>> {
    let mut out = BTreeSet::new();
    for u in &m.uses {
        let target = all
            .iter()
            .filter(|o| !o.path.is_empty() && u.starts_with(&o.path))
            .max_by_key(|o| o.path.len());
        if let Some(t) = target
            && !m.path.starts_with(&t.path)
            && !t.path.starts_with(&m.path)
        {
            out.insert(t.path.clone());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crates_modules() {
        let dir = std::env::temp_dir().join(format!(
            "oxide-modules-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src/net")).unwrap();
        std::fs::write(
            dir.join("src/lib.rs"),
            "//! mod fake;\npub mod net;\nmod model;\n/* mod gone; */\n#[cfg(test)]\nmod tests { use super::model::Item; }\n\
             mod util { pub fn f() { let s = \"mod nope;\"; crate::model::make(); } }\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("src/net/mod.rs"),
            "mod client;\nuse crate::{model::Item, util};\npub use self::client::Client;\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("src/net/client.rs"),
            "use super::super::model;\nuse std::io;\nfn f<'a>(x: &'a str) -> char { 'x' }\n",
        )
        .unwrap();
        std::fs::write(dir.join("src/model.rs"), "pub struct Item;\n").unwrap();
        let ms = modules(&dir.join("src/lib.rs"));
        let paths: Vec<String> = ms.iter().map(|m| m.path.join("::")).collect();
        assert_eq!(
            paths,
            ["", "net", "net::client", "model", "tests", "util"],
            "comments and strings don't count"
        );
        let get = |p: &str| ms.iter().find(|m| m.path.join("::") == p).unwrap();
        assert!(get("tests").test && !get("model").test);
        assert_eq!(get("net::client").file, dir.join("src/net/client.rs"));
        assert_eq!(get("util").file, dir.join("src/lib.rs"));
        let deps = |p: &str| {
            dependencies(&ms, get(p))
                .into_iter()
                .map(|d| d.join("::"))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            deps("net"),
            ["model", "util"],
            "its own child isn't a dependency"
        );
        assert_eq!(deps("net::client"), ["model"]);
        assert_eq!(deps("util"), ["model"]);
        assert_eq!(deps("tests"), ["model"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn use_trees() {
        let t = tokens("crate::{a, b::{c, d as e}, f::*}");
        let p: Vec<String> = use_paths(&t).iter().map(|p| p.join("::")).collect();
        assert_eq!(p, ["crate::a", "crate::b::c", "crate::b::d", "crate::f"]);
        assert_eq!(
            resolve(&["super".into(), "x".into()], &["a".into(), "b".into()]),
            Some(vec!["a".into(), "x".into()])
        );
        assert_eq!(resolve(&["std".into()], &[]), None);
    }
}
