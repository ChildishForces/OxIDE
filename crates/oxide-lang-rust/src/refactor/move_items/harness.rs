//! The ported tests' harness (`RsMoveTopLevelItemsTestBase`): fixtures as
//! intellij-rust writes them (`//- lib.rs` files, `/*caret*/`,
//! `<selection>`, `/*target*/`), a package `test-package` around them, and
//! references found as the language server would: every path in the
//! crates that resolves to the item.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::super::model::{Fs, Model, VALUES};
use super::*;

/// Lines without their common indentation, the first and last blank ones
/// dropped (Kotlin's `trimIndent`).
pub(in crate::refactor) fn dedent(s: &str) -> String {
    let lines: Vec<&str> = s.lines().collect();
    let start = lines
        .iter()
        .position(|l| !l.trim().is_empty())
        .unwrap_or(lines.len());
    let end = lines
        .iter()
        .rposition(|l| !l.trim().is_empty())
        .map_or(start, |i| i + 1);
    let lines = &lines[start..end];
    let indent = lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.len() - l.trim_start().len())
        .min()
        .unwrap_or(0);
    lines
        .iter()
        .map(|l| if l.len() >= indent { &l[indent..] } else { "" })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The fixture's files: path (under `src/`) and text, each ending in a
/// line break unless empty.
pub(in crate::refactor) fn files(fixture: &str) -> Vec<(String, String)> {
    let text = dedent(fixture);
    let mut out: Vec<(String, Vec<&str>)> = Vec::new();
    for line in text.lines() {
        if let Some(name) = line.strip_prefix("//- ") {
            out.push((name.trim().to_string(), Vec::new()));
        } else if let Some(last) = out.last_mut() {
            last.1.push(line);
        }
    }
    out.into_iter()
        .map(|(n, lines)| {
            let t = dedent(&lines.join("\n"));
            let t = if t.is_empty() { t } else { format!("{t}\n") };
            (n, t)
        })
        .collect()
}

struct Project {
    dir: PathBuf,
    texts: BTreeMap<PathBuf, String>,
    carets: Vec<(PathBuf, Vec<std::ops::Range<usize>>)>,
    target: Option<Target>,
}

fn project(before: &str) -> Project {
    project_with(before, &[])
}

/// With dependencies from crates.io named in its manifest.
fn project_with(before: &str, deps: &[&str]) -> Project {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static N: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "oxide-mv-{:?}-{}-{}",
        std::thread::current().id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos()),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let mut manifest = "[package]\nname = \"test-package\"\n".to_string();
    if !deps.is_empty() {
        manifest.push_str("\n[dependencies]\n");
        for d in deps {
            manifest.push_str(&format!("{d} = \"1\"\n"));
        }
    }
    std::fs::write(dir.join("Cargo.toml"), manifest).unwrap();
    let mut p = Project {
        dir: dir.clone(),
        texts: BTreeMap::new(),
        carets: Vec::new(),
        target: None,
    };
    for (name, mut text) in files(before) {
        let path = dir.join("src").join(&name);
        let mut ranges = Vec::new();
        while let Some(i) = text.find("/*caret*/") {
            text.replace_range(i..i + 9, "");
            ranges.push(i..i);
        }
        if let Some(a) = text.find("<selection>") {
            text.replace_range(a..a + 11, "");
            let b = text.find("</selection>").expect("a selection's end");
            text.replace_range(b..b + 12, "");
            ranges.push(a..b);
        }
        if let Some(i) = text.find("/*target*/") {
            text.replace_range(i..i + 10, "");
            p.target = Some(target_at(&text, &path, i));
        }
        if !ranges.is_empty() {
            p.carets.push((path.clone(), ranges));
        }
        p.texts.insert(path, text);
    }
    p
}

/// The module at a `/*target*/` marker: the `mod` item it's in, else the
/// file's.
fn target_at(text: &str, path: &Path, at: usize) -> Target {
    let tree = parse(text).unwrap();
    let mut n = tree.root_node().descendant_for_byte_range(at, at).unwrap();
    loop {
        if n.kind() == "mod_item" && n.child_by_field_name("body").is_some() {
            return Target::Inline(path.to_path_buf(), n.start_byte());
        }
        match n.parent() {
            Some(p) => n = p,
            None => return Target::File(path.to_path_buf()),
        }
    }
}

/// What the language server would say: the paths in the crates' files
/// naming the item whose name is at `at` of `file`.
pub(in crate::refactor) fn references(
    texts: &BTreeMap<PathBuf, String>,
    file: &Path,
    at: usize,
) -> Vec<(PathBuf, std::ops::Range<usize>)> {
    let read = |p: &Path| texts.get(p).cloned();
    let fs = Fs::new(&read);
    let files: Vec<&Path> = texts.keys().map(PathBuf::as_path).collect();
    let m = Model::new(&fs, &files);
    let mut out = Vec::new();
    for (f, t) in texts {
        let Some(tree) = parse(t) else { continue };
        let consty = |name: &str, pos: usize| {
            m.module_at(f, pos)
                .and_then(|md| m.resolve(&md, &[name.to_string()], VALUES))
                .is_some_and(|d| {
                    matches!(d.kind, "variant" | "const" | "static")
                        || (d.kind == "struct" && d.ns & VALUES != 0)
                })
        };
        for o in occurrences(tree.root_node(), t, f, &consty) {
            let Some(md) = m.module_at(f, o.segs[0].1.start) else {
                continue;
            };
            for k in 1..=o.segs.len() {
                let Some(d) =
                    m.resolve_at(&md, (f, t, &tree), o.segs[0].1.start, &o.names(k), o.ns(k))
                else {
                    continue;
                };
                if d.file == file
                    && d.name_at == at
                    && !matches!(o.segs[k - 1].0.as_str(), "self" | "super" | "crate")
                {
                    out.push((f.clone(), o.segs[k - 1].1.clone()));
                }
            }
        }
    }
    out
}

fn run(p: &Project, target: Option<Target>) -> Result<Outcome, String> {
    let (source, ranges) = p.carets.first().cloned().expect("a caret");
    let text = &p.texts[&source];
    let items = items_at(text, &ranges);
    assert!(!items.is_empty(), "no items at the caret");
    let texts = p.texts.clone();
    let read = move |f: &Path| texts.get(f).cloned();
    let texts2 = p.texts.clone();
    let refs = move |f: &Path, at: usize| references(&texts2, f, at);
    plan(&Request {
        source,
        items,
        target: target.or_else(|| p.target.clone()).expect("a /*target*/"),
        read: &read,
        refs: &refs,
        files: None,
        remove_unused: true,
    })
}

fn compare(p: &Project, out: &Outcome, after: &str) {
    let mut now = p.texts.clone();
    for (f, t) in &out.files {
        now.insert(f.clone(), t.clone());
    }
    let mut problems = Vec::new();
    for (name, expected) in files(after) {
        let path = p.dir.join("src").join(&name);
        let got = now.get(&path).cloned().unwrap_or_default();
        if got != expected {
            problems.push(format!(
                "── {name}: got ──\n{got}── expected ──\n{expected}"
            ));
        }
    }
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}

pub fn check(before: &str, after: &str) {
    let p = project(before);
    let out = run(&p, None).expect("the move");
    assert!(out.conflicts.is_empty(), "conflicts: {:?}", out.conflicts);
    compare(&p, &out, after);
    let _ = std::fs::remove_dir_all(&p.dir);
}

pub fn check_conflicts(before: &str) {
    let p = project(before);
    // An error refuses the move: a conflict too.
    if let Ok(out) = run(&p, None) {
        assert!(
            !out.conflicts.is_empty(),
            "no conflicts; files: {:#?}",
            out.files
        );
    }
    let _ = std::fs::remove_dir_all(&p.dir);
}

pub fn check_no_conflicts(before: &str) {
    let p = project(before);
    let out = run(&p, None).expect("the move");
    assert!(out.conflicts.is_empty(), "conflicts: {:?}", out.conflicts);
    let _ = std::fs::remove_dir_all(&p.dir);
}

/// Into a new file (`getOrCreateTargetMod`): its `mod` declared in its
/// parent module's file, unless it's a crate root.
pub fn check_create_file(target: &str, before: &str, after: &str) {
    let mut p = project(before);
    let path = p.dir.join("src").join(target);
    let read = |f: &Path| p.texts.get(f).cloned();
    let (file, edits) = create_target(&path, &read).expect("the new file");
    for (f, t) in edits {
        // Carets after what was added there move along.
        if let Some(old) = p.texts.get(&f) {
            let at = old
                .bytes()
                .zip(t.bytes())
                .take_while(|(a, b)| a == b)
                .count();
            let delta = t.len() as isize - old.len() as isize;
            for (cf, ranges) in &mut p.carets {
                if *cf == f {
                    for r in ranges.iter_mut() {
                        if r.start >= at {
                            *r = (r.start as isize + delta) as usize
                                ..(r.end as isize + delta) as usize;
                        }
                    }
                }
            }
        }
        p.texts.insert(f, t);
    }
    p.texts.entry(file.clone()).or_default();
    let out = run(&p, Some(Target::File(file))).expect("the move");
    assert!(out.conflicts.is_empty(), "conflicts: {:?}", out.conflicts);
    compare(&p, &out, after);
    let _ = std::fs::remove_dir_all(&p.dir);
}

/// `check` in a package with these dependencies.
pub fn check_with(deps: &[&str], before: &str, after: &str) {
    let p = project_with(before, deps);
    let out = run(&p, None).expect("the move");
    assert!(out.conflicts.is_empty(), "conflicts: {:?}", out.conflicts);
    compare(&p, &out, after);
    let _ = std::fs::remove_dir_all(&p.dir);
}
