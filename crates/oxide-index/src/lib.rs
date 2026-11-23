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

/// Every file under `root` (paths relative to it, `/`-separated, sorted),
/// leaving out folders named in `excluded`.
pub fn walk(root: &Path, excluded: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            let Ok(kind) = e.file_type() else { continue };
            let path = e.path();
            if kind.is_dir() {
                let name = e.file_name();
                if !excluded.iter().any(|x| name == x.as_str()) {
                    stack.push(path);
                }
            } else if kind.is_file()
                && let Ok(rel) = path.strip_prefix(root)
            {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    out.sort();
    out
}
