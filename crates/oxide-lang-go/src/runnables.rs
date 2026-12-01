//! Go's runnables (D-412): what the gutter's ▶ runs, as GoLand's.
//! - **Main:** `func main()` in a `package main` file;
//! - **Tests** in a `_test.go` file: each `func TestXxx`, `BenchmarkXxx`,
//!   `FuzzXxx` and `ExampleXxx` (the Go tool's own rule: the name after the
//!   prefix doesn't start with a lower-case letter), and the `package`
//!   line for all of the package's tests.
//!
//! Found from the parsed symbols (functions, as Structure has them).
//! Plain text in, so it runs on any thread.

use std::path::Path;
use std::sync::{Arc, OnceLock};

use oxide_syntax::{Languages, Rope, SyntaxDoc};
use oxide_workbench::language::{Runnable, RunnableKind};

fn grammar() -> Arc<oxide_syntax::Grammar> {
    static G: OnceLock<Arc<oxide_syntax::Grammar>> = OnceLock::new();
    G.get_or_init(|| Arc::new(crate::grammar().expect("the Go grammar loads")))
        .clone()
}

/// The test prefixes the Go tool runs.
pub const PREFIXES: &[&str] = &["Test", "Benchmark", "Fuzz", "Example"];

/// Whether `name` is one the Go tool runs as a test, benchmark, fuzz test
/// or example (`TestFoo`, `Test`, `Test_x`; not `Testify`).
pub fn is_test(name: &str) -> bool {
    PREFIXES.iter().any(|p| {
        name.strip_prefix(p)
            .is_some_and(|rest| !rest.starts_with(|c: char| c.is_lowercase()))
    })
}

/// The runnables in a Go file.
pub fn find(path: &Path, text: &str) -> Vec<Runnable> {
    let test_file = path
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.ends_with("_test.go"));
    let rope = Rope::from_str(text);
    let doc = SyntaxDoc::new(grammar(), &Languages::none(), &rope);
    let package_main = package(text).is_some_and(|(_, p)| p == "main");
    let mut out = Vec::new();
    for s in doc.symbol_children(&rope, None) {
        if s.kind != "function_declaration" {
            continue;
        }
        let name = s.label.trim_end_matches("()");
        if package_main && !test_file && name == "main" {
            out.push(Runnable {
                line: s.line,
                kind: RunnableKind::Main,
            });
        } else if test_file && is_test(name) {
            out.push(Runnable {
                line: s.line,
                kind: RunnableKind::Test {
                    path: vec![name.to_string()],
                },
            });
        }
    }
    if test_file
        && !out.is_empty()
        && let Some((line, _)) = package(text)
    {
        out.push(Runnable {
            line,
            kind: RunnableKind::TestGroup { path: Vec::new() },
        });
    }
    out.sort_by_key(|r| r.line);
    out
}

/// The `package` clause's line and name.
fn package(text: &str) -> Option<(usize, &str)> {
    text.lines().enumerate().find_map(|(i, l)| {
        let name = l.trim().strip_prefix("package ")?;
        Some((i, name.split_whitespace().next()?))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mains_tests_and_the_package() {
        let main = find(
            Path::new("/m/main.go"),
            "package main\n\nfunc helper() {}\n\nfunc main() {\n}\n",
        );
        assert_eq!(main.len(), 1);
        assert_eq!((main[0].line, &main[0].kind), (4, &RunnableKind::Main));
        let lib = find(Path::new("/m/lib.go"), "package lib\n\nfunc main() {}\n");
        assert!(lib.is_empty(), "not package main");
        let t = find(
            Path::new("/m/lib_test.go"),
            "package lib\n\nfunc TestAdd(t *testing.T) {}\nfunc Testify() {}\nfunc BenchmarkAdd(b *testing.B) {}\nfunc FuzzAdd(f *testing.F) {}\nfunc ExampleAdd() {}\nfunc helper() {}\n",
        );
        let names: Vec<String> = t
            .iter()
            .map(|r| match &r.kind {
                RunnableKind::Test { path } => path.join(""),
                RunnableKind::TestGroup { .. } => format!("package@{}", r.line),
                RunnableKind::Main => "main".into(),
                RunnableKind::Command { command } => command.clone(),
                RunnableKind::Entry { name } => name.clone(),
            })
            .collect();
        assert_eq!(
            names,
            [
                "package@0",
                "TestAdd",
                "BenchmarkAdd",
                "FuzzAdd",
                "ExampleAdd"
            ]
        );
        assert!(is_test("Test") && is_test("Test_x") && !is_test("Testify"));
    }
}
