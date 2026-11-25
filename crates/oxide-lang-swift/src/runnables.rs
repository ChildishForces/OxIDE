//! Swift's runnables (D-332): what the gutter's ▶ runs.
//! - **Main:** a type marked `@main`, or a target's `main.swift` (its
//!   first line of code);
//! - **XCTest:** an `XCTestCase` subclass (all its tests) and its
//!   `func test…()` methods;
//! - **swift-testing:** an `@Suite` type, or any type with `@Test`
//!   functions (all its tests), and each `@Test` function, named as
//!   swift-testing names it (`polite()`, `adds(_:to:)`).
//!
//! Found from the parsed symbols (types and functions, as Structure has
//! them), then each one's header (its text up to `{`) for attributes and
//! inheritance. Plain text in, so it runs on any thread.

use std::path::Path;
use std::sync::{Arc, OnceLock};

use oxide_syntax::{Languages, Rope, Symbol, SyntaxDoc};
use oxide_workbench::language::{Runnable, RunnableKind};

fn grammar() -> Arc<oxide_syntax::Grammar> {
    static G: OnceLock<Arc<oxide_syntax::Grammar>> = OnceLock::new();
    G.get_or_init(|| Arc::new(crate::grammar().expect("the Swift grammar loads")))
        .clone()
}

/// The runnables in a Swift file.
pub fn find(path: &Path, text: &str) -> Vec<Runnable> {
    let rope = Rope::from_str(text);
    let doc = SyntaxDoc::new(grammar(), &Languages::none(), &rope);
    let mut out = Vec::new();
    if path.file_name().is_some_and(|n| n == "main.swift")
        && let Some(line) = first_code_line(text)
    {
        out.push(Runnable {
            line,
            kind: RunnableKind::Main,
        });
    }
    walk(&doc, &rope, text, None, &[], &mut out);
    out.sort_by_key(|r| r.line);
    out
}

const TYPES: &[&str] = &["struct", "class", "enum", "actor", "extension"];

/// The symbols under `parent` (the file's top for `None`), inside the
/// types named by `path`.
fn walk(
    doc: &SyntaxDoc,
    rope: &Rope,
    text: &str,
    parent: Option<&Symbol>,
    path: &[String],
    out: &mut Vec<Runnable>,
) {
    let xctest = parent.is_some_and(|p| header(text, p).contains("XCTestCase"));
    for s in doc.symbol_children(rope, parent.map(|p| p.start)) {
        let head = header(text, &s);
        if TYPES.contains(&s.kind) {
            let mut inner = path.to_vec();
            inner.push(s.label.clone());
            if has_attribute(&head, "main") {
                out.push(Runnable {
                    line: s.line,
                    kind: RunnableKind::Main,
                });
            }
            let before = out.len();
            walk(doc, rope, text, Some(&s), &inner, out);
            let has_tests = out[before..]
                .iter()
                .any(|r| matches!(r.kind, RunnableKind::Test { .. }));
            if has_tests || has_attribute(&head, "Suite") || head.contains("XCTestCase") {
                out.push(Runnable {
                    line: s.line,
                    kind: RunnableKind::TestGroup { path: inner },
                });
            }
        } else if s.kind == "function_declaration" {
            let name = s.label.trim_end_matches("()");
            let test = if has_attribute(&head, "Test") {
                Some(testing_name(name, &head))
            } else if xctest && name.starts_with("test") && takes_nothing(&head) {
                Some(name.to_string())
            } else {
                None
            };
            if let Some(t) = test {
                let mut p = path.to_vec();
                p.push(t);
                out.push(Runnable {
                    line: s.line,
                    kind: RunnableKind::Test { path: p },
                });
            }
        }
    }
}

/// A symbol's text up to its body's `{` (its attributes, modifiers,
/// name, parameters and inheritance).
fn header(text: &str, s: &Symbol) -> String {
    let rest = text.get(s.start..).unwrap_or("");
    rest[..rest.find('{').unwrap_or(rest.len()).min(2000)].to_string()
}

/// `@name` as an attribute (not `@Testable…`).
fn has_attribute(head: &str, name: &str) -> bool {
    head.match_indices(&format!("@{name}")).any(|(i, m)| {
        head[i + m.len()..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_alphanumeric() && c != '_')
    })
}

/// An XCTest method takes no arguments.
fn takes_nothing(head: &str) -> bool {
    head.split_once('(')
        .is_some_and(|(_, rest)| rest.trim_start().starts_with(')'))
}

/// swift-testing's name for a function: its name and argument labels,
/// `adds(_:to:)`, or `polite()`.
fn testing_name(name: &str, head: &str) -> String {
    let Some(at) = head.find(&format!("func {name}")) else {
        return format!("{name}()");
    };
    let after = &head[at + 5 + name.len()..];
    let Some(open) = after.find('(') else {
        return format!("{name}()");
    };
    let mut depth = 0;
    let mut params = String::new();
    for c in after[open + 1..].chars() {
        match c {
            '(' | '[' | '<' => depth += 1,
            ')' if depth == 0 => break,
            ')' | ']' | '>' => depth -= 1,
            _ => {}
        }
        params.push(c);
    }
    let labels: String = split_top(&params)
        .iter()
        .filter(|p| !p.trim().is_empty())
        .map(|p| {
            let label = p.trim().split([' ', ':']).next().unwrap_or("_");
            format!("{label}:")
        })
        .collect();
    format!("{name}({labels})")
}

/// `params` split at top-level commas.
fn split_top(params: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut depth, mut from) = (0i32, 0);
    for (i, c) in params.char_indices() {
        match c {
            '(' | '[' | '<' => depth += 1,
            ')' | ']' | '>' => depth -= 1,
            ',' if depth == 0 => {
                out.push(&params[from..i]);
                from = i + 1;
            }
            _ => {}
        }
    }
    out.push(&params[from..]);
    out
}

/// The first line that isn't blank, a comment or an import.
fn first_code_line(text: &str) -> Option<usize> {
    text.lines().position(|l| {
        let t = l.trim();
        !(t.is_empty() || t.starts_with("//") || t.starts_with("import "))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(path: &str, text: &str) -> Vec<(usize, RunnableKind)> {
        find(Path::new(path), text)
            .into_iter()
            .map(|r| (r.line, r.kind))
            .collect()
    }

    fn test(p: &[&str]) -> RunnableKind {
        RunnableKind::Test {
            path: p.iter().map(|s| s.to_string()).collect(),
        }
    }

    fn group(p: &[&str]) -> RunnableKind {
        RunnableKind::TestGroup {
            path: p.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn xctest_classes_and_methods() {
        let src = "import XCTest\n@testable import Greeter\n\nfinal class GreeterXCTests: XCTestCase {\n    func testPolite() {}\n    func helper() {}\n    func testWith(x: Int) {}\n    func testCasual() throws {}\n}\n";
        assert_eq!(
            kinds("Tests/GreeterTests/GreeterXCTests.swift", src),
            [
                (3, group(&["GreeterXCTests"])),
                (4, test(&["GreeterXCTests", "testPolite"])),
                (7, test(&["GreeterXCTests", "testCasual"])),
            ]
        );
    }

    #[test]
    fn swift_testing_suites_and_tests() {
        let src = "import Testing\n\n@Suite struct GreeterTests {\n    @Test func polite() {}\n\n    @Test(\"Casual\")\n    func casual() {}\n\n    @Test(arguments: [1, 2])\n    func adds(_ a: Int, to b: [Int: String]) {}\n}\n\n@Test func free() {}\n\nstruct Plain { func notATest() {} }\n";
        assert_eq!(
            kinds("Tests/GreeterTests/GreeterTests.swift", src),
            [
                (2, group(&["GreeterTests"])),
                (3, test(&["GreeterTests", "polite()"])),
                (5, test(&["GreeterTests", "casual()"])),
                (8, test(&["GreeterTests", "adds(_:to:)"])),
                (12, test(&["free()"])),
            ]
        );
    }

    #[test]
    fn mains() {
        assert_eq!(
            kinds(
                "Sources/greet/main.swift",
                "import Greeter\n\n// Greets.\nprint(1)\n"
            ),
            [(3, RunnableKind::Main)]
        );
        assert_eq!(
            kinds(
                "Sources/App/App.swift",
                "import SwiftUI\n\n@main\nstruct App: SwiftUI.App {\n    var body: some Scene { WindowGroup {} }\n}\n"
            ),
            [(2, RunnableKind::Main)]
        );
    }
}
