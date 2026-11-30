//! The ported tests' harness (`RsMoveFileTestBase`): fixtures as
//! intellij-rust writes them (`//- main.rs` files under the crate's
//! `src/`), written to a temporary package `test-package`, then moved as
//! the dialog's `doPerformMove` does. References are found as the
//! language server would (`move_items`' harness): every path in the
//! crates that resolves to the module.
//!
//! The files after the move are compared as `FileTree.assertEquals` does:
//! the same files, each text the same but for whitespace at its end.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use oxide_workbench::language::{MoveFilesOutcome, MoveFilesRequest};

use super::super::move_items::harness::{files, references};
use super::{plan_with, start};

struct Project {
    dir: PathBuf,
    texts: BTreeMap<PathBuf, String>,
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn project(files: &[(String, String)]) -> Project {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static N: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "oxide-mvf-{:?}-{}-{}",
        std::thread::current().id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos()),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("Cargo.toml"),
        // The plugin's tests run on the 2021 edition (2015 isn't moved).
        "[package]\nname = \"test-package\"\nedition = \"2021\"\n",
    )
    .unwrap();
    let mut texts = BTreeMap::new();
    for (name, text) in files {
        let path = dir.join("src").join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        texts.insert(path, text.clone());
    }
    Project { dir, texts }
}

/// `doPerformMove`, with `ok` the answer to a question asked.
fn perform(
    p: &Project,
    elements: &[&str],
    target: &str,
    search: bool,
    ok: bool,
) -> Result<MoveFilesOutcome, String> {
    // The plugin's file tests run without `RsUnusedImportInspection`.
    perform_with(p, elements, target, search, ok, false)
}

fn perform_with(
    p: &Project,
    elements: &[&str],
    target: &str,
    search: bool,
    ok: bool,
    remove_unused: bool,
) -> Result<MoveFilesOutcome, String> {
    let src = p.dir.join("src");
    let paths: Vec<PathBuf> = elements.iter().map(|e| src.join(e)).collect();
    let target = if target == "." {
        src.clone()
    } else {
        let t = src.join(target);
        std::fs::create_dir_all(&t).unwrap();
        t
    };
    let texts = p.texts.clone();
    let read = move |f: &Path| texts.get(f).cloned();
    assert!(start(&paths, &read).is_some(), "can't move {elements:?}");
    let texts2 = p.texts.clone();
    let refs = move |f: &Path, at: usize| references(&texts2, f, at);
    let out = plan_with(
        &MoveFilesRequest {
            paths,
            target,
            search,
            read: &read,
            refs: &refs,
        },
        remove_unused,
    )?;
    if out.question.is_some() && !ok {
        return Ok(MoveFilesOutcome::default());
    }
    Ok(out)
}

/// The files after the outcome: texts changed, then the moves.
fn after(p: &Project, out: &MoveFilesOutcome) -> BTreeMap<PathBuf, String> {
    let mut now = p.texts.clone();
    for (f, t) in &out.files {
        now.insert(f.clone(), t.clone());
    }
    for (from, to) in &out.moves {
        let moved: Vec<PathBuf> = now
            .keys()
            .filter(|k| k.starts_with(from))
            .cloned()
            .collect();
        for k in moved {
            let t = now.remove(&k).unwrap();
            let rest = k.strip_prefix(from).unwrap();
            let n = if rest.as_os_str().is_empty() {
                to.clone()
            } else {
                to.join(rest)
            };
            now.insert(n, t);
        }
    }
    now
}

fn compare(p: &Project, now: &BTreeMap<PathBuf, String>, expected: &[(String, String)]) {
    let src = p.dir.join("src");
    let mut problems = Vec::new();
    let want: Vec<PathBuf> = expected.iter().map(|(n, _)| src.join(n)).collect();
    let got: Vec<PathBuf> = now.keys().cloned().collect();
    let mut want_sorted = want.clone();
    want_sorted.sort();
    if want_sorted != got {
        let show = |v: &[PathBuf]| {
            v.iter()
                .map(|p| p.strip_prefix(&src).unwrap_or(p).display().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        };
        problems.push(format!(
            "files: got [{}], expected [{}]",
            show(&got),
            show(&want_sorted)
        ));
    }
    for (name, text) in expected {
        let got = now.get(&src.join(name)).cloned().unwrap_or_default();
        if got.trim_end() != text.trim_end() {
            problems.push(format!("── {name}: got ──\n{got}── expected ──\n{text}"));
        }
    }
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}

/// As RustRover runs it: imports nothing uses removed where the move
/// touched them (OxIDE's own tests).
pub fn check_product(elements: &[&str], target: &str, before: &str, after_text: &str) {
    let p = project(&files(before));
    let out = perform_with(&p, elements, target, true, false, true).expect("the move");
    assert!(out.conflicts.is_empty(), "conflicts: {:?}", out.conflicts);
    let now = after(&p, &out);
    compare(&p, &now, &files(after_text));
}

/// The texts exactly, not just to their ends (OxIDE's own tests).
pub fn check_exact(
    elements: &[&str],
    target: &str,
    before: &[(&str, &str)],
    after_files: &[(&str, &str)],
) {
    let own = |v: &[(&str, &str)]| -> Vec<(String, String)> {
        v.iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    };
    let p = project(&own(before));
    let out = perform(&p, elements, target, true, false).expect("the move");
    let now = after(&p, &out);
    let src = p.dir.join("src");
    for (name, text) in after_files {
        assert_eq!(
            now.get(&src.join(name)).map(String::as_str),
            Some(*text),
            "{name}"
        );
    }
}

/// `doTest(elements, target, before, after)`.
pub fn check(elements: &[&str], target: &str, before: &str, after_text: &str) {
    check_with(elements, target, before, after_text, true, false);
}

/// `searchForReferences = false`.
pub fn check_no_search(elements: &[&str], target: &str, before: &str, after_text: &str) {
    check_with(elements, target, before, after_text, false, false);
}

/// `withTestDialog(TestDialog.OK)`: the question asked, answered OK.
pub fn check_dialog_ok(elements: &[&str], target: &str, before: &str, after_text: &str) {
    check_with(elements, target, before, after_text, true, true);
}

fn check_with(
    elements: &[&str],
    target: &str,
    before: &str,
    after_text: &str,
    search: bool,
    ok: bool,
) {
    let p = project(&files(before));
    let out = perform(&p, elements, target, search, ok).expect("the move");
    assert!(out.question.is_none() || ok, "asked: {:?}", out.question);
    assert!(out.conflicts.is_empty(), "conflicts: {:?}", out.conflicts);
    let now = after(&p, &out);
    compare(&p, &now, &files(after_text));
}

/// `checkByDirectory`: the fixture folders' files, byte for byte.
pub fn check_directory(
    element: &str,
    target: &str,
    before: &[(&str, &str)],
    after_files: &[(&str, &str)],
) {
    let own = |v: &[(&str, &str)]| -> Vec<(String, String)> {
        v.iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    };
    let p = project(&own(before));
    let out = perform(&p, &[element], target, true, false).expect("the move");
    assert!(out.question.is_none(), "asked: {:?}", out.question);
    assert!(out.conflicts.is_empty(), "conflicts: {:?}", out.conflicts);
    let now = after(&p, &out);
    compare(&p, &now, &own(after_files));
}

/// `doTestExpectError` expecting `IncorrectOperationException`: refused.
pub fn check_error(elements: &[&str], target: &str, before: &str) {
    let p = project(&files(before));
    let r = perform(&p, elements, target, true, false);
    assert!(
        r.is_err(),
        "no error; outcome: {:#?}",
        r.ok().map(|o| o.files)
    );
}

/// `doTestExpectError` expecting `ConflictsInTestsException`: problems
/// found to confirm.
pub fn check_conflicts(elements: &[&str], target: &str, before: &str) {
    let p = project(&files(before));
    let out = perform(&p, elements, target, true, false).expect("the move");
    assert!(
        !out.conflicts.is_empty(),
        "no conflicts; files: {:#?}",
        out.files
    );
}

/// `checkCantMove`: the handler's `canMove` says no (the plain move is
/// used).
pub fn check_cant_move(elements: &[&str], target: &str, before: &str) {
    check_cant_move_in(None, elements, target, before);
}

/// [`check_cant_move`] with the package's manifest as given.
pub fn check_cant_move_in(manifest: Option<&str>, elements: &[&str], target: &str, before: &str) {
    let p = project(&files(before));
    if let Some(m) = manifest {
        std::fs::write(p.dir.join("Cargo.toml"), m).unwrap();
    }
    let src = p.dir.join("src");
    let paths: Vec<PathBuf> = elements.iter().map(|e| src.join(e)).collect();
    std::fs::create_dir_all(src.join(target)).unwrap();
    let texts = p.texts.clone();
    let read = move |f: &Path| texts.get(f).cloned();
    assert!(start(&paths, &read).is_none(), "it can move {elements:?}");
}
