//! Where a Rust file can be run (D-142, ADR 0006): a top-level `fn main`,
//! each `#[test]` function (any `#[…test]` attribute, e.g.
//! `#[tokio::test]`), and each inline `mod` holding tests. Paths are
//! within the file (the inline `mod` blocks around an item, then its
//! name); which crate target the file is in, and the command, are the
//! profile's (Cargo). The scan is line-based with brace counting, which is
//! enough for rustfmt'd code.

use std::path::Path;

use oxide_workbench::language::{Runnable, RunnableKind};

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

/// The runnables in `text`, by line.
pub fn find(_file: &Path, text: &str) -> Vec<Runnable> {
    let mut out = Vec::new();
    // Inline modules open: (name, the brace depth inside it, its line,
    // whether it has tests).
    let mut mods: Vec<(String, i32, usize, bool)> = Vec::new();
    let mut depth = 0i32;
    let mut test_attr = false;
    let path_to = |mods: &[(String, i32, usize, bool)], name: &str| -> Vec<String> {
        mods.iter()
            .map(|m| m.0.clone())
            .chain([name.to_string()])
            .collect()
    };
    for (i, line) in text.lines().enumerate() {
        let t = line.trim();
        if t.starts_with("#[") && t.contains("test") && t.ends_with(']') {
            test_attr = true;
        } else if let Some(name) = fn_name(t) {
            if test_attr {
                out.push(Runnable {
                    line: i,
                    kind: RunnableKind::Test {
                        path: path_to(&mods, name),
                    },
                });
                for m in &mut mods {
                    m.3 = true;
                }
            } else if name == "main" && mods.is_empty() && depth == 0 {
                out.push(Runnable {
                    line: i,
                    kind: RunnableKind::Main,
                });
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
                    // A module closing: runnable if it had tests.
                    while mods.last().is_some_and(|m| depth < m.1) {
                        let (name, _, at, tests) = mods.pop().unwrap();
                        if tests {
                            out.push(Runnable {
                                line: at,
                                kind: RunnableKind::TestGroup {
                                    path: path_to(&mods, &name),
                                },
                            });
                        }
                    }
                }
                _ => {}
            }
        }
    }
    out.sort_by_key(|r| r.line);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(p: &[&str]) -> Vec<String> {
        p.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn main_tests_and_test_modules() {
        let src = "fn main() {\n    run();\n}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn adds() {\n        assert!(true);\n    }\n\n    #[tokio::test]\n    async fn later() {}\n}\n";
        assert_eq!(
            find(Path::new("main.rs"), src),
            [
                Runnable {
                    line: 0,
                    kind: RunnableKind::Main
                },
                Runnable {
                    line: 5,
                    kind: RunnableKind::TestGroup {
                        path: path(&["tests"])
                    }
                },
                Runnable {
                    line: 9,
                    kind: RunnableKind::Test {
                        path: path(&["tests", "adds"])
                    }
                },
                Runnable {
                    line: 14,
                    kind: RunnableKind::Test {
                        path: path(&["tests", "later"])
                    }
                },
            ]
        );
    }

    #[test]
    fn a_plain_fn_or_a_nested_main_is_not_runnable() {
        assert!(find(Path::new("a.rs"), "fn helper() {}\n").is_empty());
        assert!(find(Path::new("a.rs"), "mod m {\n    fn main() {}\n}\n").is_empty());
    }
}
