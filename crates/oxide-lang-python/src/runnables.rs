//! Python's runnables (D-521): what the gutter's ▶ runs, as PyCharm's.
//! - **Main:** a module-level `if __name__ == "__main__":`;
//! - **Tests,** in a test file (`test*.py` or `*_test.py`, pytest's and
//!   unittest's default patterns): each module-level `test*` function, each
//!   test class (`Test*`, or a `…TestCase` subclass) with its `test*`
//!   methods, nested classes too.
//!
//! Plain text in, so it runs on any thread.

use std::path::Path;

use oxide_syntax::tree_sitter::Node;
use oxide_workbench::language::{Runnable, RunnableKind};

/// Whether pytest and unittest would collect tests from this file.
pub fn is_test_file(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.ends_with(".py") && (n.starts_with("test") || n.ends_with("_test.py")))
}

/// The runnables in a Python file.
pub fn find(path: &Path, text: &str) -> Vec<Runnable> {
    let lang: oxide_syntax::tree_sitter::Language = tree_sitter_python::LANGUAGE.into();
    let mut parser = oxide_syntax::parser_for(&lang);
    let Some(tree) = parser.parse(text, None) else {
        return Vec::new();
    };
    let root = tree.root_node();
    let mut out = Vec::new();
    let mut c = root.walk();
    for stmt in root.named_children(&mut c) {
        if stmt.kind() == "if_statement"
            && stmt
                .child_by_field_name("condition")
                .is_some_and(|cond| is_main_check(&text[cond.byte_range()]))
        {
            out.push(Runnable {
                line: stmt.start_position().row,
                kind: RunnableKind::Main,
            });
        }
    }
    if is_test_file(path) {
        tests_in(root, text, &[], &mut out);
    }
    out.sort_by_key(|r| r.line);
    out
}

/// `__name__ == "__main__"`, either way round, either quote.
fn is_main_check(cond: &str) -> bool {
    let c: String = cond.chars().filter(|c| !c.is_whitespace()).collect();
    let c = c.replace('\'', "\"");
    c == "__name__==\"__main__\"" || c == "\"__main__\"==__name__"
}

/// A definition's own node (under its decorators) and its name.
fn definition<'a>(n: Node<'a>, text: &'a str) -> Option<(Node<'a>, &'a str)> {
    let d = if n.kind() == "decorated_definition" {
        n.child_by_field_name("definition")?
    } else {
        n
    };
    let name = d.child_by_field_name("name")?;
    Some((d, &text[name.byte_range()]))
}

/// Whether a class collects tests: pytest's `Test*` (no `__init__`, as
/// pytest requires), or a unittest `TestCase` subclass.
fn is_test_class(class: Node, name: &str, text: &str) -> bool {
    let case = class.child_by_field_name("superclasses").is_some_and(|s| {
        let mut c = s.walk();
        s.named_children(&mut c)
            .any(|b| text[b.byte_range()].ends_with("TestCase"))
    });
    if case {
        return true;
    }
    name.starts_with("Test")
        && !class.child_by_field_name("body").is_some_and(|b| {
            let mut c = b.walk();
            b.named_children(&mut c)
                .filter_map(|m| definition(m, text))
                .any(|(_, n)| n == "__init__")
        })
}

/// Test functions and classes under `scope` (the module, or a class), at
/// `path`.
fn tests_in(scope: Node, text: &str, path: &[String], out: &mut Vec<Runnable>) {
    let mut c = scope.walk();
    for n in scope.named_children(&mut c) {
        let Some((d, name)) = definition(n, text) else {
            continue;
        };
        let mut p = path.to_vec();
        p.push(name.to_string());
        match d.kind() {
            "function_definition" if name.starts_with("test") => out.push(Runnable {
                line: d.start_position().row,
                kind: RunnableKind::Test { path: p },
            }),
            "class_definition" if is_test_class(d, name, text) => {
                let before = out.len();
                if let Some(body) = d.child_by_field_name("body") {
                    tests_in(body, text, &p, out);
                }
                // A class with tests (or a TestCase, whose tests may be
                // inherited).
                if out.len() > before || name.starts_with("Test") {
                    out.push(Runnable {
                        line: d.start_position().row,
                        kind: RunnableKind::TestGroup { path: p },
                    });
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(path: &str, text: &str) -> Vec<(usize, String)> {
        find(Path::new(path), text)
            .into_iter()
            .map(|r| {
                (
                    r.line,
                    match r.kind {
                        RunnableKind::Main => "main".to_string(),
                        RunnableKind::Command { command } => command,
                        RunnableKind::Entry { name } => name,
                        RunnableKind::Test { path } => format!("test {}", path.join("::")),
                        RunnableKind::TestGroup { path } => format!("group {}", path.join("::")),
                    },
                )
            })
            .collect()
    }

    #[test]
    fn main_and_tests() {
        assert_eq!(
            kinds(
                "/p/app.py",
                "def main():\n    pass\n\nif __name__ == '__main__':\n    main()\n\ndef test_x():\n    pass\n"
            ),
            [(3, "main".to_string())],
            "not a test file: no tests"
        );
        let text = "import unittest\n\
                    def test_add():\n    pass\n\
                    @pytest.mark.slow\n\
                    async def test_slow():\n    pass\n\
                    def helper():\n    pass\n\
                    class TestMath:\n    def test_mul(self):\n        pass\n    def setup_method(self):\n        pass\n    class TestInner:\n        def test_deep(self):\n            pass\n\
                    class Cases(unittest.TestCase):\n    def test_one(self):\n        pass\n\
                    class TestWithInit:\n    def __init__(self):\n        pass\n    def test_no(self):\n        pass\n";
        assert_eq!(
            kinds("/p/tests/test_math.py", text),
            [
                (1, "test test_add".to_string()),
                (4, "test test_slow".to_string()),
                (8, "group TestMath".to_string()),
                (9, "test TestMath::test_mul".to_string()),
                (13, "group TestMath::TestInner".to_string()),
                (14, "test TestMath::TestInner::test_deep".to_string()),
                (16, "group Cases".to_string()),
                (17, "test Cases::test_one".to_string()),
            ]
        );
        assert!(is_test_file(Path::new("/p/math_test.py")));
        assert!(!is_test_file(Path::new("/p/conftest.py")));
    }
}
