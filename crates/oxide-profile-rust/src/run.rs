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
use oxide_workbench::profile::{DebugPlan, RunConfig};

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

/// How to debug a runnable (D-167): build its binary or test executable
/// (`--message-format=json-render-diagnostics`: JSON on standard output,
/// cargo's own messages on standard error for the Debug console), then
/// launch it with the toolchain's Rust pretty-printers loaded.
pub fn debug(file: &Path, runnable: &Runnable) -> Option<DebugPlan> {
    let (pkg_dir, pkg) = package(file)?;
    let (target, base) = locate(&pkg_dir, &pkg, file)?;
    let full = |path: &[String]| -> String {
        base.iter()
            .chain(path)
            .cloned()
            .collect::<Vec<_>>()
            .join("::")
    };
    let (name, mut args, test_args) = match &runnable.kind {
        RunnableKind::Main => {
            let which = match &target {
                Target::Bin(b) => vec!["--bin".to_string(), b.clone()],
                Target::Example(e) => vec!["--example".to_string(), e.clone()],
                _ => return None,
            };
            let mut a = vec!["build".to_string(), "--package".into(), pkg.clone()];
            a.extend(which);
            let label = match &target {
                Target::Bin(b) | Target::Example(b) => b.clone(),
                _ => pkg.clone(),
            };
            (format!("Debug {label}"), a, Vec::new())
        }
        RunnableKind::Test { path } => {
            let mut a = vec![
                "test".to_string(),
                "--no-run".into(),
                "--package".into(),
                pkg.clone(),
            ];
            a.extend(target.args());
            (
                format!("Debug {}", path.last()?),
                a,
                vec![full(path), "--exact".into(), "--nocapture".into()],
            )
        }
        RunnableKind::TestGroup { path } => {
            let mut a = vec![
                "test".to_string(),
                "--no-run".into(),
                "--package".into(),
                pkg.clone(),
            ];
            a.extend(target.args());
            (
                format!("Debug tests in {}", full(path)),
                a,
                vec![full(path), "--nocapture".into()],
            )
        }
    };
    args.push("--message-format=json-render-diagnostics".into());
    let test = !test_args.is_empty();
    let cwd = pkg_dir.clone();
    Some(DebugPlan {
        name,
        language: "rust",
        build: Some(RunConfig {
            name: "Build".into(),
            program: "cargo".into(),
            args,
            cwd: pkg_dir,
        }),
        launch: Box::new(move |stdout: &str| {
            let program = executable(stdout, test).ok_or("Cargo built no executable to debug")?;
            Ok(serde_json::json!({
                "program": program,
                "args": test_args,
                "cwd": cwd,
                "initCommands": pretty_printers(&cwd),
            }))
        }),
    })
}

/// The executable cargo built (the last one; a test harness when `test`),
/// from its JSON messages.
fn executable(stdout: &str, test: bool) -> Option<String> {
    stdout
        .lines()
        .rev()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|v| v["reason"] == "compiler-artifact")
        .filter(|v| !test || v["profile"]["test"] == true)
        .find_map(|v| v["executable"].as_str().map(str::to_string))
}

/// LLDB commands loading the toolchain's Rust formatters (what
/// `rust-lldb` does), so values read as Rust (`vec![1, 2]`, not raw
/// pointers). The toolchain is the one `rustc` resolves to in `dir`
/// (`rust-toolchain.toml` respected). None if it can't be found.
fn pretty_printers(dir: &Path) -> Vec<String> {
    let Ok(out) = std::process::Command::new("rustc")
        .args(["--print", "sysroot"])
        .current_dir(dir)
        .output()
    else {
        return Vec::new();
    };
    let sysroot = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let etc = PathBuf::from(&sysroot).join("lib/rustlib/etc");
    if !etc.join("lldb_lookup.py").is_file() {
        return Vec::new();
    }
    let mut v = vec![format!(
        "command script import \"{}\"",
        etc.join("lldb_lookup.py").display()
    )];
    // Older toolchains register the printers in a separate file; newer
    // ones' `lldb_lookup.py` does it when imported.
    if etc.join("lldb_commands").is_file() {
        v.push(format!(
            "command source -s 0 \"{}\"",
            etc.join("lldb_commands").display()
        ));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debugging_builds_then_launches_the_executable() {
        let dir = package_dir(true);
        let t = |path: &[&str]| Runnable {
            line: 0,
            kind: RunnableKind::Test {
                path: path.iter().map(|s| s.to_string()).collect(),
            },
        };
        let plan = debug(&dir.join("src/routes/mod.rs"), &t(&["tests", "adds"])).unwrap();
        let b = plan.build.as_ref().unwrap();
        assert_eq!(b.program, "cargo");
        assert_eq!(
            b.args,
            [
                "test",
                "--no-run",
                "--package",
                "svc",
                "--lib",
                "--message-format=json-render-diagnostics"
            ]
        );
        // The test harness from cargo's messages; its filter as arguments.
        let out = r#"{"reason":"compiler-artifact","profile":{"test":false},"executable":null}
{"reason":"compiler-artifact","profile":{"test":true},"executable":"/t/svc-123"}
{"reason":"build-finished","success":true}"#;
        let launch = (plan.launch)(out).unwrap();
        assert_eq!(launch["program"], "/t/svc-123");
        assert_eq!(
            launch["args"],
            serde_json::json!(["routes::tests::adds", "--exact", "--nocapture"])
        );
        let none = debug(&dir.join("src/routes/mod.rs"), &t(&["x"])).unwrap();
        assert!((none.launch)("").is_err(), "nothing built");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The Rust language's runnables, as Cargo runs them.
    fn markers(file: &Path, text: &str) -> Vec<(usize, RunConfig)> {
        oxide_lang_rust::runnables::find(file, text)
            .iter()
            .filter_map(|r| Some((r.line, run(file, r)?)))
            .collect()
    }

    fn package_dir(lib: bool) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "oxide-run-markers-{}-{lib}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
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
