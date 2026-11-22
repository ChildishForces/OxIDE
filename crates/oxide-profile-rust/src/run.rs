//! Run markers for Rust files (D-142), as RustRover's gutter ▶: `fn main`
//! in a binary or example runs it (`cargo run`), a `#[test]` function runs
//! that test, and a `mod` holding tests runs them all (`cargo test`).
//!
//! The target comes from where the file sits in its package (`src/main.rs`,
//! `src/bin/*`, `src/lib.rs`, `tests/*`, `examples/*`); a test's path from
//! the file's module path plus the inline `mod` blocks around it. The scan
//! is line-based with brace counting, which is enough for rustfmt'd code.

use std::path::{Path, PathBuf};

use oxide_workbench::profile::{RunConfig, RunMarker};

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

/// The name after `fn ` on a line (`pub async fn name(`), if any.
fn fn_name(line: &str) -> Option<&str> {
    let i = line.find("fn ")?;
    let before = line[..i].trim();
    if !before
        .split_whitespace()
        .all(|w| ["pub", "pub(crate)", "async", "const", "unsafe", "extern"].contains(&w))
    {
        return None;
    }
    let rest = &line[i + 3..];
    let end = rest.find(|c: char| !(c.is_alphanumeric() || c == '_'))?;
    Some(&rest[..end])
}

/// `mod name {` on a line.
fn mod_name(line: &str) -> Option<&str> {
    let l = line.trim_start();
    let l = l.strip_prefix("pub ").unwrap_or(l);
    let rest = l.strip_prefix("mod ")?;
    let end = rest.find(|c: char| !(c.is_alphanumeric() || c == '_'))?;
    rest[end..]
        .trim_start()
        .starts_with('{')
        .then_some(&rest[..end])
}

/// The run markers in `text` (the file at `file`).
pub fn markers(file: &Path, text: &str) -> Vec<RunMarker> {
    let Some((pkg_dir, pkg)) = package(file) else {
        return Vec::new();
    };
    let Some((target, base)) = locate(&pkg_dir, &pkg, file) else {
        return Vec::new();
    };
    let cargo = |name: String, args: Vec<String>| RunConfig {
        name,
        program: "cargo".into(),
        args,
        cwd: pkg_dir.clone(),
    };
    let mut out = Vec::new();
    // Inline modules open: (name, the brace depth inside it, its line,
    // whether it has tests).
    let mut mods: Vec<(String, i32, usize, bool)> = Vec::new();
    let mut depth = 0i32;
    let mut test_attr = false;
    for (i, line) in text.lines().enumerate() {
        let t = line.trim();
        if t.starts_with("#[") && t.contains("test") && t.ends_with(']') {
            test_attr = true;
        } else if let Some(name) = fn_name(t) {
            let path: Vec<String> = base
                .iter()
                .cloned()
                .chain(mods.iter().map(|m| m.0.clone()))
                .chain([name.to_string()])
                .collect();
            if test_attr {
                let mut args = vec!["test".into(), "--package".into(), pkg.clone()];
                args.extend(target.args());
                args.extend(["--".into(), path.join("::"), "--exact".into()]);
                out.push(RunMarker {
                    line: i,
                    config: cargo(format!("Test {name}"), args),
                });
                for m in &mut mods {
                    m.3 = true;
                }
            } else if name == "main" && mods.is_empty() && depth == 0 {
                let run = match &target {
                    Target::Bin(b) => Some((format!("Run {b}"), vec!["--bin".into(), b.clone()])),
                    Target::Example(e) => {
                        Some((format!("Run {e}"), vec!["--example".into(), e.clone()]))
                    }
                    _ => None,
                };
                if let Some((title, which)) = run {
                    let mut args = vec!["run".into(), "--package".into(), pkg.clone()];
                    args.extend(which);
                    out.push(RunMarker {
                        line: i,
                        config: cargo(title, args),
                    });
                }
            }
            test_attr = false;
        } else if let Some(name) = mod_name(t) {
            mods.push((name.to_string(), depth + 1, i, false));
            test_attr = false;
        } else if !t.is_empty() && !t.starts_with("//") && !t.starts_with("#[") {
            test_attr = false;
        }
        for c in line.chars() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    // A module closing: a marker for it if it had tests.
                    while mods.last().is_some_and(|m| depth < m.1) {
                        let (name, _, at, tests) = mods.pop().unwrap();
                        if tests {
                            let path: Vec<String> = base
                                .iter()
                                .cloned()
                                .chain(mods.iter().map(|m| m.0.clone()))
                                .chain([name.clone()])
                                .collect();
                            let mut args = vec!["test".into(), "--package".into(), pkg.clone()];
                            args.extend(target.args());
                            args.extend(["--".into(), path.join("::")]);
                            out.push(RunMarker {
                                line: at,
                                config: cargo(format!("Tests in {}", path.join("::")), args),
                            });
                        }
                    }
                }
                _ => {}
            }
        }
    }
    out.sort_by_key(|m| m.line);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(m[0].line, 2);
        assert_eq!(m[0].config.name, "Run svc");
        assert_eq!(
            m[0].config.args,
            ["run", "--package", "svc", "--bin", "svc"]
        );
        assert_eq!(m[0].config.cwd, dir);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tests_and_their_module_by_full_path() {
        let dir = package_dir(true);
        let src = "pub fn add() {}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn adds() {\n        assert!(true);\n    }\n\n    #[tokio::test]\n    async fn later() {}\n}\n";
        let m = markers(&dir.join("src/routes/mod.rs"), src);
        let names: Vec<(usize, &str)> =
            m.iter().map(|m| (m.line, m.config.name.as_str())).collect();
        assert_eq!(
            names,
            [
                (3, "Tests in routes::tests"),
                (7, "Test adds"),
                (12, "Test later")
            ]
        );
        assert_eq!(
            m[1].config.args,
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
            m[0].config.args,
            ["test", "--package", "svc", "--lib", "--", "routes::tests"]
        );
        // A plain fn isn't a marker; neither is `main` inside a module.
        assert!(markers(&dir.join("src/routes/mod.rs"), "fn main() {}\n").is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
