//! Java's runnables (D-462): what the gutter's ▶ runs, as IntelliJ's.
//! - **Main:** `static void main(String[] args)`, and Java 25's instance
//!   `void main()` (in a class, or a compact source file's own);
//! - **Tests:** methods annotated as JUnit 4's or 5's or TestNG's tests
//!   (`@Test`, `@ParameterizedTest`, `@RepeatedTest`, `@TestFactory`,
//!   `@TestTemplate`), and each class with such methods.
//!
//! A test's path is its class's binary name (package, nested classes
//! joined with `$`, as JUnit and Gradle name them) and the method. Found
//! from the parsed tree; plain text in, so it runs on any thread.

use std::path::Path;
use std::sync::{Arc, OnceLock};

use oxide_syntax::tree_sitter::Node;
use oxide_syntax::{Languages, Rope, SyntaxDoc};
use oxide_workbench::language::{Runnable, RunnableKind};

fn grammar() -> Arc<oxide_syntax::Grammar> {
    static G: OnceLock<Arc<oxide_syntax::Grammar>> = OnceLock::new();
    G.get_or_init(|| Arc::new(crate::grammar().expect("the Java grammar loads")))
        .clone()
}

/// The annotations that make a method a test (their simple names).
const TEST_ANNOTATIONS: &[&str] = &[
    "Test",
    "ParameterizedTest",
    "RepeatedTest",
    "TestFactory",
    "TestTemplate",
];

const CLASS_LIKE: &[&str] = &[
    "class_declaration",
    "record_declaration",
    "enum_declaration",
    "interface_declaration",
];

fn text_of<'a>(n: Node, text: &'a str) -> &'a str {
    &text[n.byte_range()]
}

/// The runnables in a Java file.
pub fn find(_path: &Path, text: &str) -> Vec<Runnable> {
    let rope = Rope::from_str(text);
    let doc = SyntaxDoc::new(grammar(), &Languages::none(), &rope);
    let Some(tree) = doc.tree() else {
        return Vec::new();
    };
    let root = tree.root_node();
    let mut package = String::new();
    let mut out = Vec::new();
    let mut cursor = root.walk();
    for child in root.children(&mut cursor) {
        match child.kind() {
            "package_declaration" => {
                let mut c = child.walk();
                if let Some(name) = child
                    .children(&mut c)
                    .find(|n| matches!(n.kind(), "scoped_identifier" | "identifier"))
                {
                    package = text_of(name, text).to_string();
                }
            }
            k if CLASS_LIKE.contains(&k) => class(child, text, &package, "", &mut out),
            // A compact source file's own `void main()` (Java 25).
            "method_declaration" if is_main(child, text) => out.push(Runnable {
                line: child.start_position().row,
                kind: RunnableKind::Main,
            }),
            _ => {}
        }
    }
    out.sort_by_key(|r| r.line);
    out
}

/// A class's `main` and tests, then its nested classes'.
fn class(n: Node, text: &str, package: &str, outer: &str, out: &mut Vec<Runnable>) {
    let Some(name) = n.child_by_field_name("name").map(|c| text_of(c, text)) else {
        return;
    };
    let binary = if !outer.is_empty() {
        format!("{outer}${name}")
    } else if package.is_empty() {
        name.to_string()
    } else {
        format!("{package}.{name}")
    };
    let Some(body) = n.child_by_field_name("body") else {
        return;
    };
    let mut tests = 0;
    let mut cursor = body.walk();
    for member in body.children(&mut cursor) {
        match member.kind() {
            "method_declaration" => {
                let Some(method) = member.child_by_field_name("name").map(|c| text_of(c, text))
                else {
                    continue;
                };
                if is_test(member, text) {
                    tests += 1;
                    out.push(Runnable {
                        line: member.start_position().row,
                        kind: RunnableKind::Test {
                            path: vec![binary.clone(), method.to_string()],
                        },
                    });
                } else if is_main(member, text) {
                    out.push(Runnable {
                        line: member.start_position().row,
                        kind: RunnableKind::Main,
                    });
                }
            }
            k if CLASS_LIKE.contains(&k) => class(member, text, package, &binary, out),
            _ => {}
        }
    }
    if tests > 0 {
        out.push(Runnable {
            line: n.start_position().row,
            kind: RunnableKind::TestGroup { path: vec![binary] },
        });
    }
}

fn modifiers(method: Node) -> Option<Node> {
    let mut c = method.walk();
    method.children(&mut c).find(|n| n.kind() == "modifiers")
}

/// `@Test`, `@org.junit.jupiter.api.Test`, `@ParameterizedTest(...)`.
fn is_test(method: Node, text: &str) -> bool {
    let Some(mods) = modifiers(method) else {
        return false;
    };
    let mut c = mods.walk();
    mods.children(&mut c)
        .filter(|a| matches!(a.kind(), "marker_annotation" | "annotation"))
        .filter_map(|a| a.child_by_field_name("name"))
        .any(|name| {
            let n = text_of(name, text);
            TEST_ANNOTATIONS.contains(&n.rsplit('.').next().unwrap_or(n))
        })
}

/// A `main` the launcher runs (Java 25's rules, JEP 512): `void`, named
/// `main`, not private, with no parameters or one `String[]`; static or
/// an instance method, in a class or a compact source file.
fn is_main(method: Node, text: &str) -> bool {
    let named = method
        .child_by_field_name("name")
        .is_some_and(|n| text_of(n, text) == "main");
    let void = method
        .child_by_field_name("type")
        .is_some_and(|t| t.kind() == "void_type");
    let params = method
        .child_by_field_name("parameters")
        .map(|p| p.named_child_count())
        .unwrap_or(0);
    let private = modifiers(method).is_some_and(|m| text_of(m, text).contains("private"));
    named && void && params <= 1 && !private
}
