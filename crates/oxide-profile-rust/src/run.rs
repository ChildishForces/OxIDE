//! Cargo commands for the Rust language's runnables (D-142, ADR 0006), as
//! RustRover's gutter ▶: `fn main` in a binary or example runs it (`cargo
//! run`), a test runs that test, and a test module runs them all (`cargo
//! test`).
//!
//! The language finds the runnables and their paths within the file
//! (`oxide_lang_rust::runnables`); here the target comes from where the
//! file sits in its package (`src/main.rs`, `src/bin/*`, `src/lib.rs`,
//! `tests/*`, `examples/*`), and the module path from its place under
//! `src/`.

use std::path::{Path, PathBuf};

use oxide_workbench::language::{Runnable, RunnableKind};
use oxide_workbench::profile::RunConfig;

/// What `cargo` calls the target a file belongs to.
#[derive(Clone, Debug, PartialEq)]
enum Target {
    Lib,
    Bin(String),
    Test(String),
    Example(String),
}

impl Target {
    fn args(&self) -> Vec<String> {
        match self {
            Target::Lib => vec!["--lib".into()],
            Target::Bin(b) => vec!["--bin".into(), b.clone()],
            Target::Test(t) => vec!["--test".into(), t.clone()],
            Target::Example(e) => vec!["--example".into(), e.clone()],
        }
    }
}

/// The package a file is in: its folder and name.
fn package(file: &Path) -> Option<(PathBuf, String)> {
    let mut dir = file.parent();
    while let Some(d) = dir {
        if let Ok(toml) = std::fs::read_to_string(d.join("Cargo.toml")) {
            let mut in_package = false;
            for line in toml.lines() {
                let l = line.trim();
                if l.starts_with('[') {
                    in_package = l == "[package]";
                } else if in_package
                    && let Some(v) = l.strip_prefix("name")
                    && let Some(v) = v.trim_start().strip_prefix('=')
                {
                    return Some((d.to_path_buf(), v.trim().trim_matches('"').to_string()));
                }
            }
        }
        dir = d.parent();
    }
    None
}

/// The file's target and its module path within it.
fn locate(pkg_dir: &Path, pkg: &str, file: &Path) -> Option<(Target, Vec<String>)> {
    let rel = file.strip_prefix(pkg_dir).ok()?;
    let parts: Vec<String> = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    let stem = |s: &str| s.trim_end_matches(".rs").to_string();
    let module = |rest: &[String]| -> Vec<String> {
        let mut m: Vec<String> = rest.iter().map(|s| stem(s)).collect();
        if m.last().is_some_and(|l| l == "mod") {
            m.pop();
        }
        m
    };
    match parts
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["src", "main.rs"] => Some((Target::Bin(pkg.into()), Vec::new())),
        ["src", "lib.rs"] => Some((Target::Lib, Vec::new())),
        ["src", "bin", f] if f.ends_with(".rs") => Some((Target::Bin(stem(f)), Vec::new())),
        ["src", "bin", b, "main.rs"] => Some((Target::Bin((*b).into()), Vec::new())),
        ["tests", f] if f.ends_with(".rs") => Some((Target::Test(stem(f)), Vec::new())),
        ["examples", f] if f.ends_with(".rs") => Some((Target::Example(stem(f)), Vec::new())),
        ["src", ..] => {
            let target = if pkg_dir.join("src/lib.rs").exists() {
                Target::Lib
            } else {
                Target::Bin(pkg.into())
            };
            Some((target, module(&parts[1..])))
        }
        _ => None,
    }
}

/// The Cargo command for `runnable` in `file`, if Cargo can run it.
pub fn run(file: &Path, runnable: &Runnable) -> Option<RunConfig> {
    let (pkg_dir, pkg) = package(file)?;
    let (target, base) = locate(&pkg_dir, &pkg, file)?;
    let full = |path: &[String]| -> String {
        base.iter()
            .chain(path)
            .cloned()
            .collect::<Vec<_>>()
            .join("::")
    };
    let (name, args) = match &runnable.kind {
        RunnableKind::Main => {
            let (title, which) = match &target {
                Target::Bin(b) => (format!("Run {b}"), vec!["--bin".into(), b.clone()]),
                Target::Example(e) => (format!("Run {e}"), vec!["--example".into(), e.clone()]),
                _ => return None,
            };
            let mut args = vec!["run".into(), "--package".into(), pkg.clone()];
            args.extend(which);
            (title, args)
        }
        RunnableKind::Test { path } => {
            let mut args = vec!["test".into(), "--package".into(), pkg.clone()];
            args.extend(target.args());
            args.extend(["--".into(), full(path), "--exact".into()]);
            (format!("Test {}", path.last()?), args)
        }
        RunnableKind::TestGroup { path } => {
            let mut args = vec!["test".into(), "--package".into(), pkg.clone()];
            args.extend(target.args());
            args.extend(["--".into(), full(path)]);
            (format!("Tests in {}", full(path)), args)
        }
    };
    Some(RunConfig {
        name,
        program: "cargo".into(),
        args,
        cwd: pkg_dir,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Rust language's runnables, as Cargo runs them.
    fn markers(file: &Path, text: &str) -> Vec<(usize, RunConfig)> {
        oxide_lang_rust::runnables::find(file, text)
            .iter()
            .filter_map(|r| Some((r.line, run(file, r)?)))
            .collect()
    }

    fn package_dir(lib: bool) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("oxide-run-markers-{}-{lib}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src/routes")).unwrap();
        std::fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"svc\"\nversion = \"0.1.0\"\n\n[dependencies]\nname = \"not this\"\n",
        )
        .unwrap();
        if lib {
            std::fs::write(dir.join("src/lib.rs"), "").unwrap();
        }
        dir
    }

    #[test]
    fn main_in_a_binary_runs_it() {
        let dir = package_dir(false);
        let m = markers(
            &dir.join("src/main.rs"),
            "use x;\n\nfn main() {\n    run();\n}\n",
        );
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].0, 2);
        assert_eq!(m[0].1.name, "Run svc");
        assert_eq!(m[0].1.args, ["run", "--package", "svc", "--bin", "svc"]);
        assert_eq!(m[0].1.cwd, dir);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tests_and_their_module_by_full_path() {
        let dir = package_dir(true);
        let src = "pub fn add() {}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn adds() {\n        assert!(true);\n    }\n\n    #[tokio::test]\n    async fn later() {}\n}\n";
        let m = markers(&dir.join("src/routes/mod.rs"), src);
        let names: Vec<(usize, &str)> = m.iter().map(|(l, c)| (*l, c.name.as_str())).collect();
        assert_eq!(
            names,
            [
                (3, "Tests in routes::tests"),
                (7, "Test adds"),
                (12, "Test later")
            ]
        );
        assert_eq!(
            m[1].1.args,
            [
                "test",
                "--package",
                "svc",
                "--lib",
                "--",
                "routes::tests::adds",
                "--exact"
            ]
        );
        assert_eq!(
            m[0].1.args,
            ["test", "--package", "svc", "--lib", "--", "routes::tests"]
        );
        // A plain fn isn't a marker; neither is `main` inside a module.
        assert!(markers(&dir.join("src/routes/mod.rs"), "fn main() {}\n").is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
