//! The Rust REPL (D-913), RustRover's Tools ▸ Rust REPL: `evcxr` in a
//! Terminal session in the project's folder, the project's crate added as
//! a dependency first (`:dep`) when it has a library, so its items can be
//! tried; Send Selection to REPL (⌥⇧E) types code into it. Without evcxr,
//! a Terminal tab offers to install it (`cargo install evcxr_repl`),
//! waiting for Enter.

use std::path::{Path, PathBuf};

use oxide_workbench::profile::{Repl, ReplMissing};

pub const TITLE: &str = "Rust REPL";

/// evcxr: on PATH, else in Cargo's bin folder.
fn evcxr() -> Option<PathBuf> {
    let on_path = std::env::var_os("PATH").and_then(|p| {
        std::env::split_paths(&p)
            .map(|d| d.join("evcxr"))
            .find(|f| f.is_file())
    });
    on_path.or_else(|| {
        let home = std::env::var_os("CARGO_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cargo")))?;
        let f = home.join("bin/evcxr");
        f.is_file().then_some(f)
    })
}

/// The project's root crate, if it has a library: its name.
fn library(root: &Path) -> Option<String> {
    let text = std::fs::read_to_string(root.join("Cargo.toml")).ok()?;
    let doc: toml_edit::DocumentMut = text.parse().ok()?;
    let name = doc.get("package")?.get("name")?.as_str()?.to_string();
    let has_lib = doc.get("lib").is_some() || root.join("src/lib.rs").is_file();
    has_lib.then_some(name)
}

/// The first line typed: the crate as a dependency.
pub fn first_lines(root: &Path) -> Vec<String> {
    match library(root) {
        Some(name) => vec![format!(
            ":dep {name} = {{ path = \"{}\" }}",
            root.display()
                .to_string()
                .replace('\\', "/")
                .replace('"', "\\\"")
        )],
        None => Vec::new(),
    }
}

fn start(root: &Path) -> Result<(Vec<String>, Vec<String>), ReplMissing> {
    match evcxr() {
        Some(p) => Ok((vec![p.to_string_lossy().into_owned()], first_lines(root))),
        None => Err(ReplMissing {
            message: "The Rust REPL needs evcxr: the Terminal offers to install it".into(),
            install: Some(vec![
                "/bin/sh".into(),
                "-c".into(),
                "printf 'The Rust REPL runs evcxr, which is not installed.\\nPress Enter to install it (cargo install evcxr_repl), or close this tab. '; read _ && exec cargo install evcxr_repl".into(),
            ]),
        }),
    }
}

pub fn repl() -> Repl {
    Repl {
        title: TITLE,
        extensions: vec!["rs"],
        start,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_library_crate_is_added_first() {
        let dir = std::env::temp_dir().join(format!(
            "oxide-repl-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"todo-app\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
        std::fs::write(dir.join("src/main.rs"), "fn main() {}").unwrap();
        assert!(first_lines(&dir).is_empty(), "a binary only");
        std::fs::write(dir.join("src/lib.rs"), "").unwrap();
        assert_eq!(
            first_lines(&dir),
            [format!(
                ":dep todo-app = {{ path = \"{}\" }}",
                dir.display()
            )]
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
