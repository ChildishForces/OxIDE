//! New ▸ Rust File and Rust Module (D-752), as RustRover's: a file
//! declared in its parent module (`mod x;`, private or `pub`, or not at
//! all), a path such as `a/b/c` making the modules between, and a module
//! as a file (`x.rs`) or a folder (`x/mod.rs`). Files only: no tool runs.
//! Cargo Crate is the Cargo tooling's (`tooling::rust::new_crate`).

use std::path::{Path, PathBuf};

use oxide_workbench::language::NewItem;

/// New ▸'s Rust items.
pub fn items() -> Vec<NewItem> {
    vec![
        NewItem {
            title: "Rust File",
            icon_for: "new.rs",
            hint: "Name (a/b/c for nested modules)",
            kinds: vec![
                "Attach to module",
                "Attach to module as public",
                "Don't attach to module",
            ],
            create: new_file,
        },
        NewItem {
            title: "Rust Module",
            icon_for: "new.rs",
            hint: "Name",
            kinds: vec![
                "Public file module",
                "Private file module",
                "Public directory module with mod.rs",
                "Private directory module with mod.rs",
            ],
            create: new_module,
        },
    ]
}

/// Whether `name` can name a module: an identifier (`r#` raw ones too).
fn is_ident(name: &str) -> bool {
    let n = name.strip_prefix("r#").unwrap_or(name);
    let mut c = n.chars();
    c.next().is_some_and(|f| f == '_' || f.is_alphabetic())
        && c.all(|c| c == '_' || c.is_alphanumeric())
        && n != "_"
}

fn check(name: &str) -> Result<(), String> {
    if is_ident(name) {
        Ok(())
    } else {
        Err(format!(
            "\u{201c}{name}\u{201d} isn't a module name: use snake_case letters, digits and _"
        ))
    }
}

/// The module file of folder `dir`'s module, if it has one: its
/// `mod.rs`, the crate root there (`lib.rs`, then `main.rs`), or the
/// file beside it of its name (`dir.rs`, Rust 2018's).
pub fn module_file(dir: &Path) -> Option<PathBuf> {
    for f in ["mod.rs", "lib.rs", "main.rs"] {
        let p = dir.join(f);
        if p.is_file() {
            return Some(p);
        }
    }
    let name = dir.file_name()?.to_str()?;
    let beside = dir.parent()?.join(format!("{name}.rs"));
    beside.is_file().then_some(beside)
}

/// The module file declaring the module of `file` (a `.rs` file): its
/// folder's module file, or for a `mod.rs` (and a folder's `x.rs` twin)
/// the module above.
fn parent_module(file: &Path) -> Option<PathBuf> {
    let dir = file.parent()?;
    if file.file_name().is_some_and(|n| n == "mod.rs") {
        return module_file(dir.parent()?).filter(|p| p != file);
    }
    module_file(dir).filter(|p| p != file)
}

/// The module name a file declares as: `x` for `x.rs` and `x/mod.rs`.
fn module_name(file: &Path) -> Option<String> {
    if file.file_name().is_some_and(|n| n == "mod.rs") {
        return file.parent()?.file_name()?.to_str().map(str::to_string);
    }
    file.file_stem()?.to_str().map(str::to_string)
}

/// `text` with `mod name;` (`pub mod` if `public`) declared, as
/// intellij-rust's `AttachFileToModuleFix`: after the last top-level
/// `mod …;`, else after the file's inner attributes and doc comments; or
/// `None` if it's declared already.
pub fn declare_mod(text: &str, name: &str, public: bool) -> Option<String> {
    let decl_name = |l: &str| -> Option<String> {
        // A comment after it isn't part of it.
        let l = l.split("//").next().unwrap_or("").trim_end();
        if l.starts_with(char::is_whitespace) {
            return None;
        }
        let rest = if let Some(r) = l.strip_prefix("pub(") {
            r.split_once(')')?.1.trim_start()
        } else {
            l.strip_prefix("pub ").unwrap_or(l)
        };
        let rest = rest.strip_prefix("mod ")?;
        let n = rest.strip_suffix(';')?.trim();
        is_ident(n).then(|| n.to_string())
    };
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    if lines.iter().any(|l| decl_name(l).as_deref() == Some(name)) {
        return None;
    }
    let line = format!("{}mod {name};\n", if public { "pub " } else { "" });
    let at = match lines.iter().rposition(|l| decl_name(l).is_some()) {
        Some(i) => i + 1,
        None => {
            // Past the inner attributes, doc comments and blank lines at
            // the top.
            let top = lines
                .iter()
                .take_while(|l| {
                    let t = l.trim_start();
                    t.starts_with("//!") || t.starts_with("#![") || t.trim().is_empty()
                })
                .count();
            // Back over the blank lines ending that run.
            let mut at = top;
            while at > 0 && lines[at - 1].trim().is_empty() {
                at -= 1;
            }
            at
        }
    };
    let mut out = String::with_capacity(text.len() + line.len() + 2);
    for l in &lines[..at] {
        out.push_str(l);
    }
    if at > 0 && !out.ends_with('\n') {
        out.push('\n');
    }
    // A blank line between the header and a new first declaration.
    let first = !lines.iter().any(|l| decl_name(l).is_some());
    if first && at > 0 {
        out.push('\n');
    }
    out.push_str(&line);
    if first && at < lines.len() && !lines[at].trim().is_empty() {
        out.push('\n');
    }
    for l in &lines[at..] {
        out.push_str(l);
    }
    Some(out)
}

/// Declare `file`'s module in its parent module, if it has one.
fn attach(file: &Path, public: bool) -> Result<(), String> {
    let (Some(parent), Some(name)) = (parent_module(file), module_name(file)) else {
        return Ok(());
    };
    let text = std::fs::read_to_string(&parent)
        .map_err(|e| format!("Can't read {}: {e}", parent.display()))?;
    if let Some(new) = declare_mod(&text, &name, public) {
        std::fs::write(&parent, new)
            .map_err(|e| format!("Can't write {}: {e}", parent.display()))?;
    }
    Ok(())
}

/// Whether `file` is a crate's root (a target's file: `src/main.rs`,
/// `src/lib.rs`, `src/bin/x.rs`, `build.rs`, `tests/x.rs`…), which no
/// module declares.
fn is_crate_root(file: &Path) -> bool {
    let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let dir = |p: Option<&Path>| {
        p.and_then(|d| d.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string()
    };
    let parent = dir(file.parent());
    let grand = dir(file.parent().and_then(Path::parent));
    let package = |d: Option<&Path>| d.is_some_and(|d| d.join("Cargo.toml").is_file());
    (parent == "src" && (name == "main.rs" || name == "lib.rs"))
        || (name == "build.rs" && package(file.parent()))
        || ["bin", "tests", "examples", "benches"].contains(&parent.as_str())
        || (name == "main.rs" && ["bin", "tests", "examples", "benches"].contains(&grand.as_str()))
}

/// The module that should declare `file`, if it's a Rust file in no
/// module (RustRover's "file is not included in the module tree"): its
/// parent module, found but not declaring it. A crate's root, a file a
/// `#[path]` names, or one whose module can't be found isn't.
pub fn unattached(file: &Path) -> Option<PathBuf> {
    if file.extension().is_none_or(|e| e != "rs") || is_crate_root(file) {
        return None;
    }
    let parent = parent_module(file)?;
    let name = module_name(file)?;
    let text = std::fs::read_to_string(&parent).ok()?;
    let file_name = file.file_name()?.to_str()?;
    if text.contains("#[path") && text.contains(file_name) {
        return None;
    }
    declare_mod(&text, &name, false).map(|_| parent)
}

/// Attach `file` to its module (the banner's Attach file to module):
/// `mod name;` in its parent module.
pub fn attach_file(file: &Path) -> Result<(), String> {
    if parent_module(file).is_none() {
        return Err(format!("No module to attach {} to", file.display()));
    }
    attach(file, false)
}

/// Make `path` (empty), failing if it exists.
fn make(path: &Path) -> Result<(), String> {
    if path.exists() {
        return Err(format!("{} already exists", path.display()));
    }
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("Can't create {}: {e}", d.display()))?;
    }
    std::fs::write(path, "").map_err(|e| format!("Can't create {}: {e}", path.display()))
}

/// New ▸ Rust File: `name` (`.rs` optional; `a/b/c` makes the folders
/// between, each a module with a `mod.rs` where it has none, declared in
/// turn), attached privately (kind 0), publicly (1) or not (2).
pub fn new_file(dir: &Path, name: &str, kind: usize) -> Result<Vec<PathBuf>, String> {
    let name = name.trim().trim_end_matches(".rs");
    let parts: Vec<&str> = name.split('/').filter(|p| !p.is_empty()).collect();
    let Some((last, folders)) = parts.split_last() else {
        return Err("Enter a name".into());
    };
    for p in folders {
        check(p)?;
    }
    if *last != "mod" {
        check(last)?;
    }
    let file = folders
        .iter()
        .fold(dir.to_path_buf(), |d, p| d.join(p))
        .join(format!("{last}.rs"));
    make(&file)?;
    if kind == 2 {
        return Ok(vec![file]);
    }
    let public = kind == 1;
    // The folders between: each a module, declared in the one above.
    let mut here = dir.to_path_buf();
    for p in folders {
        here = here.join(p);
        if module_file(&here).is_none() && here.join("mod.rs") != file {
            let m = here.join("mod.rs");
            make(&m)?;
            attach(&m, public)?;
        } else if let Some(m) = module_file(&here) {
            attach(&m, public)?;
        }
    }
    attach(&file, public)?;
    Ok(vec![file])
}

/// New ▸ Rust Module: `name` as a public file module (kind 0), a private
/// one (1), or a folder with `mod.rs`, public (2) or private (3),
/// declared in the folder's module.
pub fn new_module(dir: &Path, name: &str, kind: usize) -> Result<Vec<PathBuf>, String> {
    let name = name.trim().trim_end_matches(".rs");
    check(name)?;
    let file = if kind >= 2 {
        dir.join(name).join("mod.rs")
    } else {
        dir.join(format!("{name}.rs"))
    };
    if dir.join(name).with_extension("rs").exists() || dir.join(name).join("mod.rs").exists() {
        return Err(format!("A module {name} is there already"));
    }
    make(&file)?;
    attach(&file, kind == 0 || kind == 2)?;
    Ok(vec![file])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "oxide-new-rs-{}-{name}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("src")).unwrap();
        d
    }

    #[test]
    fn declarations_go_after_the_last_or_the_header() {
        assert_eq!(
            declare_mod("mod a;\npub mod b;\n\nfn main() {}\n", "c", false).unwrap(),
            "mod a;\npub mod b;\nmod c;\n\nfn main() {}\n"
        );
        assert_eq!(
            declare_mod("//! Docs.\n#![allow(x)]\n\nuse std::io;\n", "c", true).unwrap(),
            "//! Docs.\n#![allow(x)]\n\npub mod c;\n\nuse std::io;\n"
        );
        assert_eq!(declare_mod("", "c", false).unwrap(), "mod c;\n");
        assert_eq!(
            declare_mod("fn main() {}\n", "c", false).unwrap(),
            "mod c;\n\nfn main() {}\n"
        );
        assert_eq!(
            declare_mod(
                "pub(crate) mod a;\nfn f() {\n    mod inner;\n}\n",
                "b",
                false
            )
            .unwrap(),
            "pub(crate) mod a;\nmod b;\nfn f() {\n    mod inner;\n}\n"
        );
        assert_eq!(declare_mod("pub mod c;\n", "c", false), None);
        assert_eq!(declare_mod("mod a; // x\n", "a", false), None);
    }

    #[test]
    fn files_attach_to_their_module() {
        let d = tmp("file");
        let src = d.join("src");
        std::fs::write(src.join("lib.rs"), "pub fn f() {}\n").unwrap();
        let made = new_file(&src, "util", 0).unwrap();
        assert_eq!(made, vec![src.join("util.rs")]);
        assert_eq!(
            std::fs::read_to_string(src.join("lib.rs")).unwrap(),
            "mod util;\n\npub fn f() {}\n"
        );
        new_file(&src, "api.rs", 1).unwrap();
        assert!(
            std::fs::read_to_string(src.join("lib.rs"))
                .unwrap()
                .starts_with("mod util;\npub mod api;\n")
        );
        // Not attached.
        new_file(&src, "loose", 2).unwrap();
        assert!(
            !std::fs::read_to_string(src.join("lib.rs"))
                .unwrap()
                .contains("loose")
        );
        // Nested: the folders between become modules.
        new_file(&src, "net/http/client", 0).unwrap();
        assert!(src.join("net/http/client.rs").is_file());
        assert_eq!(
            std::fs::read_to_string(src.join("net/mod.rs")).unwrap(),
            "mod http;\n"
        );
        assert_eq!(
            std::fs::read_to_string(src.join("net/http/mod.rs")).unwrap(),
            "mod client;\n"
        );
        assert!(
            std::fs::read_to_string(src.join("lib.rs"))
                .unwrap()
                .contains("mod net;\n")
        );
        // A file in a 2018-style module folder goes into `api.rs`.
        std::fs::create_dir_all(src.join("api")).unwrap();
        new_file(&src.join("api"), "v1", 1).unwrap();
        assert_eq!(
            std::fs::read_to_string(src.join("api.rs")).unwrap(),
            "pub mod v1;\n"
        );
        // `dir/mod` is a folder's module, declared above.
        new_file(&src, "db/mod", 0).unwrap();
        assert!(src.join("db/mod.rs").is_file());
        assert!(
            std::fs::read_to_string(src.join("lib.rs"))
                .unwrap()
                .contains("mod db;\n")
        );
        assert!(
            new_file(&src, "util", 0)
                .unwrap_err()
                .contains("already exists")
        );
        assert!(new_file(&src, "bad-name", 0).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn unattached_files_are_found_and_attached() {
        let d = tmp("unattached");
        let src = d.join("src");
        std::fs::write(d.join("Cargo.toml"), "[package]\nname = \"p\"\n").unwrap();
        std::fs::write(src.join("lib.rs"), "mod a;\n").unwrap();
        std::fs::write(src.join("a.rs"), "").unwrap();
        std::fs::write(src.join("b.rs"), "").unwrap();
        std::fs::create_dir_all(src.join("bin")).unwrap();
        std::fs::write(src.join("bin/tool.rs"), "").unwrap();
        std::fs::write(d.join("build.rs"), "").unwrap();
        assert_eq!(unattached(&src.join("a.rs")), None);
        assert_eq!(unattached(&src.join("lib.rs")), None);
        assert_eq!(unattached(&src.join("bin/tool.rs")), None);
        assert_eq!(unattached(&d.join("build.rs")), None);
        assert_eq!(unattached(&src.join("b.rs")), Some(src.join("lib.rs")));
        attach_file(&src.join("b.rs")).unwrap();
        assert_eq!(unattached(&src.join("b.rs")), None);
        assert_eq!(
            std::fs::read_to_string(src.join("lib.rs")).unwrap(),
            "mod a;\nmod b;\n"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn modules_as_files_or_folders() {
        let d = tmp("module");
        let src = d.join("src");
        std::fs::write(src.join("main.rs"), "fn main() {}\n").unwrap();
        assert_eq!(new_module(&src, "a", 0).unwrap(), vec![src.join("a.rs")]);
        assert_eq!(new_module(&src, "b", 1).unwrap(), vec![src.join("b.rs")]);
        assert_eq!(
            new_module(&src, "c", 2).unwrap(),
            vec![src.join("c/mod.rs")]
        );
        assert_eq!(
            new_module(&src, "d", 3).unwrap(),
            vec![src.join("d/mod.rs")]
        );
        assert_eq!(
            std::fs::read_to_string(src.join("main.rs")).unwrap(),
            "pub mod a;\nmod b;\npub mod c;\nmod d;\n\nfn main() {}\n"
        );
        assert!(new_module(&src, "a", 2).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }
}
