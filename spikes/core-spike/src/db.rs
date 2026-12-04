//! The salsa database for a toy language, shaped like the queries a real
//! IDE needs: parse → per-file symbols → workspace index → name resolution
//! → diagnostics.
//!
//! The toy language is the Rust-like text from `corpus.rs`: `fn name(` starts
//! a function; inside a body, `ident(` is a call that must resolve to some
//! function in the workspace, or it's an "unresolved" diagnostic.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use salsa::{Database, Storage};

#[salsa::input(debug)]
pub struct SourceFile {
    #[returns(ref)]
    pub path: String,
    #[returns(ref)]
    pub text: String,
    /// Library (dependency/std) file: can only see other library files,
    /// like a crate that can't depend on the workspace that uses it.
    pub library: bool,
}

/// The set of files in the project. One per database.
#[salsa::input(debug)]
pub struct Workspace {
    #[returns(ref)]
    pub files: Vec<SourceFile>,
    /// The library subset of `files`, listed separately so library-only
    /// queries never read a workspace file's (low-durability) fields.
    #[returns(ref)]
    pub libraries: Vec<SourceFile>,
}

/// An interned identifier, so `resolve` can be memoized per name.
#[salsa::interned(debug, revisions = usize::MAX)]
pub struct Name<'db> {
    #[returns(ref)]
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, salsa::SalsaValue)]
pub struct FnItem {
    pub name: String,
    pub line: u32,
    /// Every call in the body.
    pub calls: Vec<Call>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, salsa::SalsaValue)]
pub struct Call {
    pub callee: String,
    pub line: u32,
    /// Byte range of the callee name within its line.
    pub start: u32,
    pub end: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, salsa::SalsaValue)]
pub struct Parsed {
    pub fns: Vec<FnItem>,
    pub lines: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, salsa::SalsaValue)]
pub struct Diagnostic {
    pub line: u32,
    /// Byte range within the line.
    pub start: u32,
    pub end: u32,
    pub message: String,
}

/// Where a name is defined: the file and the item's *index* in that file,
/// deliberately not its line. Positions shift on every edit above them;
/// item indices only change when items are added, removed or reordered.
/// Keeping positions out of this high-fan-in data is what lets a body edit
/// stop at `file_symbols` (decisions.md D-031).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, salsa::SalsaValue)]
pub struct Def {
    pub file: SourceFile,
    pub item: u32,
}

#[salsa::db]
pub trait Db: salsa::Database {
    fn workspace(&self) -> Workspace;
    fn counts(&self) -> &ExecCounts;
}

/// Counts query executions (not cache hits) per query, to show what an
/// edit actually recomputed.
#[derive(Default)]
pub struct ExecCounts {
    pub parse: AtomicUsize,
    pub file_symbols: AtomicUsize,
    pub symbol_index: AtomicUsize,
    pub resolve: AtomicUsize,
    pub diagnostics: AtomicUsize,
}

impl ExecCounts {
    pub fn take(&self) -> [usize; 5] {
        [
            self.parse.swap(0, Ordering::Relaxed),
            self.file_symbols.swap(0, Ordering::Relaxed),
            self.symbol_index.swap(0, Ordering::Relaxed),
            self.resolve.swap(0, Ordering::Relaxed),
            self.diagnostics.swap(0, Ordering::Relaxed),
        ]
    }
}

#[salsa::db]
#[derive(Clone)]
pub struct RootDatabase {
    storage: Storage<Self>,
    workspace: Option<Workspace>,
    pub counts: Arc<ExecCounts>,
}

impl RootDatabase {
    pub fn new(files: Vec<(String, String)>) -> Self {
        let n = files.len();
        Self::with_libraries(files, n)
    }

    /// Files from index `library_from` on are "libraries" (dependencies,
    /// std): set with `Durability::HIGH`, because they almost never change.
    /// salsa then skips re-verifying anything that depends only on
    /// high-durability inputs when a low-durability (workspace) file is
    /// edited (decisions.md D-041).
    pub fn with_libraries(files: Vec<(String, String)>, library_from: usize) -> Self {
        use salsa::Durability;
        let mut db = Self {
            storage: Storage::default(),
            workspace: None,
            counts: Arc::default(),
        };
        let files: Vec<SourceFile> = files
            .into_iter()
            .enumerate()
            .map(|(i, (path, text))| {
                let library = i >= library_from;
                let durability = if library {
                    Durability::HIGH
                } else {
                    Durability::LOW
                };
                SourceFile::builder(path, text, library)
                    .durability(durability)
                    .new(&db)
            })
            .collect();
        let libraries = files[library_from.min(files.len())..].to_vec();
        db.workspace = Some(
            Workspace::builder(files, libraries)
                .durability(Durability::HIGH)
                .new(&db),
        );
        db
    }
}

#[salsa::db]
impl salsa::Database for RootDatabase {}

#[salsa::db]
impl Db for RootDatabase {
    fn workspace(&self) -> Workspace {
        self.workspace.expect("workspace initialised in new()")
    }

    fn counts(&self) -> &ExecCounts {
        &self.counts
    }
}

fn count(db: &dyn Db, f: impl FnOnce(&ExecCounts) -> &AtomicUsize) {
    f(db.counts()).fetch_add(1, Ordering::Relaxed);
}

fn is_ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Tokenize a file into functions and calls. Deliberately a real byte-level
/// scan (not a regex) so its cost resembles a lexer's.
#[salsa::tracked(returns(ref))]
pub fn parse(db: &dyn Db, file: SourceFile) -> Parsed {
    count(db, |c| &c.parse);
    let text = file.text(db);
    let mut fns: Vec<FnItem> = Vec::new();
    let mut lines = 0;
    for (n, line) in text.lines().enumerate() {
        lines += 1;
        let b = line.as_bytes();
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed
            .strip_prefix("pub fn ")
            .or_else(|| trimmed.strip_prefix("fn "))
        {
            let name: String = rest
                .bytes()
                .take_while(|&c| is_ident(c))
                .map(char::from)
                .collect();
            fns.push(FnItem {
                name,
                line: n as u32,
                calls: Vec::new(),
            });
            continue;
        }
        if trimmed.starts_with("//") {
            continue;
        }
        let Some(current) = fns.last_mut() else {
            continue;
        };
        let mut i = 0;
        while i < b.len() {
            if is_ident(b[i]) && (i == 0 || !is_ident(b[i - 1])) {
                let start = i;
                while i < b.len() && is_ident(b[i]) {
                    i += 1;
                }
                // `ident(`, but not a method (`.ident(`), path (`Vec::new(`)
                // or macro (`ident!(`) call.
                if b.get(i) == Some(&b'(')
                    && (start == 0 || !matches!(b[start - 1], b'.' | b':'))
                    && !b[start].is_ascii_digit()
                {
                    current.calls.push(Call {
                        callee: line[start..i].to_string(),
                        line: n as u32,
                        start: start as u32,
                        end: i as u32,
                    });
                }
            } else {
                i += 1;
            }
        }
    }
    Parsed { fns, lines }
}

/// Names a file defines, in item order, without positions. Editing a
/// function body leaves this unchanged, so salsa "backdates" it and nothing
/// downstream of it re-runs.
#[salsa::tracked(returns(ref))]
pub fn file_symbols(db: &dyn Db, file: SourceFile) -> Vec<String> {
    count(db, |c| &c.file_symbols);
    parse(db, file).fns.iter().map(|f| f.name.clone()).collect()
}

#[cfg_attr(not(test), allow(dead_code))] // used by go-to-definition later
/// Line of a definition, computed from the (cheap, per-file) parse only
/// when something actually needs a position, e.g. go-to-definition.
pub fn def_line(db: &dyn Db, def: Def) -> u32 {
    parse(db, def.file).fns[def.item as usize].line
}

/// Name → definitions across the workspace.
#[salsa::tracked(returns(ref))]
pub fn symbol_index(db: &dyn Db, ws: Workspace) -> HashMap<String, Vec<Def>> {
    build_index(db, ws, false)
}

/// Name → definitions across library files only. Depends only on
/// high-durability inputs, so editing workspace code never invalidates it,
/// nor anything that depends only on it (decisions.md D-041).
#[salsa::tracked(returns(ref))]
pub fn library_index(db: &dyn Db, ws: Workspace) -> HashMap<String, Vec<Def>> {
    build_index(db, ws, true)
}

fn build_index(db: &dyn Db, ws: Workspace, libraries_only: bool) -> HashMap<String, Vec<Def>> {
    count(db, |c| &c.symbol_index);
    let mut index: HashMap<String, Vec<Def>> = HashMap::new();
    let files = if libraries_only {
        ws.libraries(db)
    } else {
        ws.files(db)
    };
    for &file in files {
        // A long, query-free loop: check for cancellation ourselves, or an
        // edit waits for the whole index to finish (decisions.md D-032).
        db.unwind_if_revision_cancelled();
        for (item, name) in file_symbols(db, file).iter().enumerate() {
            index.entry(name.clone()).or_default().push(Def {
                file,
                item: item as u32,
            });
        }
    }
    index
}

/// Resolve a name. Memoized per name: when the index changes, every
/// `resolve` re-runs, but only callers of names whose answer *changed*
/// re-run after it.
#[salsa::tracked]
pub fn resolve<'db>(db: &'db dyn Db, name: Name<'db>) -> Option<Def> {
    count(db, |c| &c.resolve);
    symbol_index(db, db.workspace())
        .get(name.text(db))
        .and_then(|defs| defs.first().copied())
}

/// Resolution as seen from a library file: library definitions only.
#[salsa::tracked]
pub fn resolve_in_libraries<'db>(db: &'db dyn Db, name: Name<'db>) -> Option<Def> {
    count(db, |c| &c.resolve);
    library_index(db, db.workspace())
        .get(name.text(db))
        .and_then(|defs| defs.first().copied())
}

#[salsa::tracked(returns(ref))]
pub fn diagnostics(db: &dyn Db, file: SourceFile) -> Vec<Diagnostic> {
    count(db, |c| &c.diagnostics);
    let mut out = Vec::new();
    for f in &parse(db, file).fns {
        for call in &f.calls {
            let name = Name::new(db, call.callee.clone());
            let def = if *file.library(db) {
                resolve_in_libraries(db, name)
            } else {
                resolve(db, name)
            };
            if def.is_none() {
                out.push(Diagnostic {
                    line: call.line,
                    start: call.start,
                    end: call.end,
                    message: format!("Unresolved function `{}`", call.callee),
                });
            }
        }
    }
    out
}

/// Unresolved-call count over the whole workspace, file by file. Checks for
/// cancellation between files so a background run stops promptly.
pub fn workspace_diagnostic_count(db: &RootDatabase) -> usize {
    let ws = db.workspace();
    ws.files(db)
        .iter()
        .map(|&f| {
            db.unwind_if_revision_cancelled();
            diagnostics(db, f).len()
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use salsa::Setter;

    use super::*;

    fn db() -> RootDatabase {
        RootDatabase::new(vec![
            (
                "a.rs".into(),
                "fn alpha() {\n    beta();\n    nope();\n}\n".into(),
            ),
            ("b.rs".into(), "fn beta() {\n    alpha();\n}\n".into()),
        ])
    }

    #[test]
    fn diagnostics_find_unresolved_calls() {
        let db = db();
        let [a, _] = db.workspace().files(&db)[..] else {
            panic!()
        };
        let d = diagnostics(&db, a);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].line, 2);
        assert!(d[0].message.contains("nope"));
    }

    #[test]
    fn body_edit_does_not_rebuild_index() {
        let mut db = db();
        let [a, b] = db.workspace().files(&db)[..] else {
            panic!()
        };
        diagnostics(&db, a);
        diagnostics(&db, b);
        db.counts.take();

        a.set_text(&mut db)
            .to("fn alpha() {\n    beta();\n    nope();\n    beta();\n}\n".into());
        diagnostics(&db, a);
        diagnostics(&db, b);
        let [parse, syms, index, resolve, diags] = db.counts.take();
        assert_eq!((parse, syms), (1, 1), "only a.rs re-parses");
        assert_eq!(index, 0, "symbols unchanged → index backdated, not rebuilt");
        assert_eq!(resolve, 0);
        assert_eq!(diags, 1, "only a.rs diagnostics re-run");
    }

    #[test]
    fn inserting_lines_above_items_keeps_index() {
        let mut db = db();
        let [a, b] = db.workspace().files(&db)[..] else {
            panic!()
        };
        diagnostics(&db, a);
        diagnostics(&db, b);
        db.counts.take();
        // Shift every item in b.rs down two lines.
        b.set_text(&mut db)
            .to("// header\n\nfn beta() {\n    alpha();\n}\n".into());
        diagnostics(&db, a);
        diagnostics(&db, b);
        let [_, syms, index, _, diags] = db.counts.take();
        assert_eq!(syms, 1);
        assert_eq!(index, 0, "positions are not part of the index");
        assert_eq!(diags, 1, "a.rs untouched");
        let def = resolve(&db, Name::new(&db, "beta".to_string())).unwrap();
        assert_eq!(def_line(&db, def), 2);
    }

    #[test]
    fn rename_reruns_only_affected_callers() {
        let mut db = db();
        let [a, b] = db.workspace().files(&db)[..] else {
            panic!()
        };
        diagnostics(&db, a);
        diagnostics(&db, b);
        db.counts.take();

        // Rename beta → gamma: a.rs's call to beta() now fails.
        b.set_text(&mut db)
            .to("fn gamma() {\n    alpha();\n}\n".into());
        assert_eq!(diagnostics(&db, a).len(), 2);
        assert_eq!(diagnostics(&db, b).len(), 0);
        let [_, _, index, _, diags] = db.counts.take();
        assert_eq!(index, 1);
        // b.rs re-parsed so its diagnostics re-run; a.rs re-runs because
        // resolve(beta) changed.
        assert_eq!(diags, 2);
    }
}
