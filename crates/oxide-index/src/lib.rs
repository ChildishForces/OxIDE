//! A trigram index of a project's text (ADR 0012, D-193), as IntelliJ's
//! for Find in Files: which files contain which 3-byte sequences, so a
//! search reads only the files that can match.
//!
//! - [`grams`]: a file's trigrams (ASCII case folded; none across lines).
//! - [`posting`]: each trigram's files, ascending ids as varint deltas.
//! - [`plan`]: what a query needs: an AND/OR of trigrams, from the
//!   query's literal text (plain, whole words or a regex).
//! - [`index`]: the index: built on every core, updated a file at a
//!   time (an overlay, merged in when it grows), saved and loaded.
//! - [`service`]: the index on its own thread, for the workbench.
//!
//! Candidates are a superset: the caller still matches each file. A
//! query with nothing to narrow by (`\w+`) reads every file.

pub mod grams;
pub mod index;
pub mod plan;
pub mod posting;
pub mod service;

pub use index::Index;
pub use plan::{Q, plan};
pub use service::{Handle, IndexService};

use std::path::Path;

/// Files bigger than this aren't indexed (nor searched): generated or
/// data files.
pub const MAX_FILE: u64 = 2 * 1024 * 1024;

/// Whether the folder at `rel` (its path from the project's root,
/// `/`-separated) is excluded. `excluded` holds folder names, excluded
/// wherever they are (`target`), and folders marked by path, written from
/// the root with a leading `/` (`/crates/gen`; D-382); `!/a/b` keeps a
/// folder in that a name would exclude. `=pattern` is an ignored name
/// (D-732, IntelliJ's Ignored Files and Folders: `*.pyc`, `.DS_Store`),
/// a file's or a folder's, `*` and `?` wildcards, left out wherever it
/// is.
pub fn is_excluded(rel: &str, excluded: &[String]) -> bool {
    // `!/a/b`: that folder isn't, whatever its name (the user unmarked it).
    if excluded
        .iter()
        .any(|x| x.strip_prefix("!/").is_some_and(|p| p == rel))
    {
        return false;
    }
    let name = rel.rsplit('/').next().unwrap_or(rel);
    excluded.iter().any(|x| {
        if let Some(p) = x.strip_prefix('=') {
            return name_glob(p, name);
        }
        match x.strip_prefix('/') {
            Some(path) => path == rel,
            None => x == name,
        }
    })
}

/// Whether a file's `name` is ignored by an `=pattern` in `excluded`.
pub fn is_ignored_name(name: &str, excluded: &[String]) -> bool {
    excluded
        .iter()
        .any(|x| x.strip_prefix('=').is_some_and(|p| name_glob(p, name)))
}

/// Whether `name` matches `pattern`: `*` any run of characters, `?` any
/// one (IntelliJ's ignored-name patterns).
pub fn name_glob(pattern: &str, name: &str) -> bool {
    let (p, n): (Vec<char>, Vec<char>) = (pattern.chars().collect(), name.chars().collect());
    // The classic two-pointer match, backtracking to the last `*`.
    let (mut i, mut j, mut star, mut mark) = (0, 0, None, 0);
    while j < n.len() {
        if i < p.len() && (p[i] == '?' || p[i] == n[j]) {
            i += 1;
            j += 1;
        } else if i < p.len() && p[i] == '*' {
            star = Some(i);
            mark = j;
            i += 1;
        } else if let Some(s) = star {
            i = s + 1;
            mark += 1;
            j = mark;
        } else {
            return false;
        }
    }
    while i < p.len() && p[i] == '*' {
        i += 1;
    }
    i == p.len()
}

/// Whether `rel` (a file or folder) is in an excluded folder, or is one.
pub fn in_excluded(rel: &str, excluded: &[String]) -> bool {
    let mut end = 0;
    for part in rel.split('/') {
        end += part.len();
        if is_excluded(&rel[..end], excluded) {
            return true;
        }
        end += 1;
    }
    false
}

/// Every file under `root` (paths relative to it, `/`-separated, sorted),
/// leaving out excluded folders ([`is_excluded`]).
pub fn walk(root: &Path, excluded: &[String]) -> Vec<String> {
    walk_in(root, root, excluded)
}

/// Every file under `dir`, a folder in `root` (paths relative to `dir`),
/// leaving out excluded folders.
pub fn walk_in(root: &Path, dir: &Path, excluded: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            let Ok(kind) = e.file_type() else { continue };
            let path = e.path();
            if kind.is_dir() {
                let rel = path
                    .strip_prefix(root)
                    .map(|r| r.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_default();
                if !is_excluded(&rel, excluded) {
                    stack.push(path);
                }
            } else if kind.is_file()
                && !is_ignored_name(&e.file_name().to_string_lossy(), excluded)
                && let Ok(rel) = path.strip_prefix(dir)
            {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    out.sort();
    out
}

#[cfg(test)]
mod excluded_tests {
    use super::*;

    #[test]
    fn names_anywhere_and_paths_from_the_root() {
        let ex = vec!["target".to_string(), "/crates/gen".to_string()];
        assert!(is_excluded("target", &ex));
        // Ignored names (D-732): files' and folders', with wildcards.
        let ig = vec!["=*.pyc".to_string(), "=.DS_Store".into(), "=*~".into()];
        assert!(is_excluded("a/b/x.pyc", &ig));
        assert!(is_excluded(".DS_Store", &ig));
        assert!(is_excluded("notes.txt~", &ig));
        assert!(!is_excluded("a/pyc", &ig));
        assert!(in_excluded("a/.DS_Store", &ig));
        assert!(name_glob("vssver?.scc", "vssver2.scc"));
        assert!(name_glob("*", ""));
        assert!(!name_glob("a*b", "ac"));
        assert!(is_ignored_name("m.pyc", &ig) && !is_ignored_name("m.py", &ig));
        assert!(is_excluded("crates/a/target", &ex));
        assert!(is_excluded("crates/gen", &ex));
        assert!(!is_excluded("other/crates/gen", &ex));
        assert!(!is_excluded("gen", &ex));
        assert!(in_excluded("crates/gen/x.rs", &ex));
        assert!(in_excluded("a/target/debug/b", &ex));
        assert!(!in_excluded("src/target.rs", &ex));
        let ex = vec!["target".to_string(), "!/target".to_string()];
        assert!(!is_excluded("target", &ex));
        assert!(is_excluded("a/target", &ex));
    }
}
