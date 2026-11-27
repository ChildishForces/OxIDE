//! C#'s runnables (D-457): what the gutter's ▶ runs, as Rider's.
//! - **Main:** a `static Main` method, or a file's top-level statements
//!   (the ▶ on the first);
//! - **Tests:** methods marked with xUnit's (`[Fact]`, `[Theory]`),
//!   NUnit's (`[Test]`, `[TestCase]`, `[TestCaseSource]`) or MSTest's
//!   (`[TestMethod]`, `[DataTestMethod]`) attributes, and each class with
//!   such methods, for all of them.
//!
//! A test's path is its class's full name (namespace, outer classes with
//! `+`, as the test tools name it) and the method. Found from the parsed
//! tree; plain text in, so it runs on any thread.

use std::path::Path;
use std::sync::{Arc, OnceLock};

use oxide_syntax::tree_sitter::Node;
use oxide_syntax::{Languages, Rope, SyntaxDoc};
use oxide_workbench::language::{Runnable, RunnableKind};

fn grammar() -> Arc<oxide_syntax::Grammar> {
    static G: OnceLock<Arc<oxide_syntax::Grammar>> = OnceLock::new();
    G.get_or_init(|| Arc::new(crate::grammar().expect("the C# grammar loads")))
        .clone()
}

/// The test frameworks' attributes that make a method a test.
const TEST_ATTRIBUTES: &[&str] = &[
    "Fact",
    "Theory",
    "Test",
    "TestCase",
    "TestCaseSource",
    "TestMethod",
    "DataTestMethod",
];

/// The runnables in a C# file.
pub fn find(_path: &Path, text: &str) -> Vec<Runnable> {
    let rope = Rope::from_str(text);
    let doc = SyntaxDoc::new(grammar(), &Languages::none(), &rope);
    let Some(tree) = doc.tree() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let root = tree.root_node();
    // Top-level statements: the program starts at the first.
    let mut cursor = root.walk();
    if let Some(first) = root
        .children(&mut cursor)
        .find(|n| n.kind() == "global_statement")
    {
        out.push(Runnable {
            line: first.start_position().row,
            kind: RunnableKind::Main,
        });
    }
    walk(root, text, "", "", &mut out);
    out.sort_by_key(|r| r.line);
    out
}

fn text_of<'a>(n: Node, text: &'a str) -> &'a str {
    &text[n.byte_range()]
}

/// The types in `n`, under namespace `ns` and class `outer` (a nested
/// class's name joined with `+`).
fn walk(n: Node, text: &str, ns: &str, outer: &str, out: &mut Vec<Runnable>) {
    let mut ns = ns.to_string();
    let mut cursor = n.walk();
    for child in n.children(&mut cursor) {
        match child.kind() {
            "namespace_declaration" => {
                let name = child
                    .child_by_field_name("name")
                    .map_or("", |c| text_of(c, text));
                let inner = join(&ns, name, '.');
                if let Some(body) = child.child_by_field_name("body") {
                    walk(body, text, &inner, "", out);
                }
            }
            // Its types are the namespace's siblings.
            "file_scoped_namespace_declaration" => {
                let name = child
                    .child_by_field_name("name")
                    .map_or("", |c| text_of(c, text));
                ns = join(&ns, name, '.');
                walk(child, text, &ns, outer, out);
            }
            "class_declaration" | "struct_declaration" | "record_declaration" => {
                class(child, text, &ns, outer, out);
            }
            "declaration_list" => walk(child, text, &ns, outer, out),
            _ => {}
        }
    }
}

fn join(a: &str, b: &str, sep: char) -> String {
    if a.is_empty() {
        b.to_string()
    } else {
        format!("{a}{sep}{b}")
    }
}

/// A class's `Main` and tests, then its nested classes'.
fn class(n: Node, text: &str, ns: &str, outer: &str, out: &mut Vec<Runnable>) {
    let Some(name) = n.child_by_field_name("name").map(|c| text_of(c, text)) else {
        return;
    };
    let full = if outer.is_empty() {
        join(ns, name, '.')
    } else {
        format!("{outer}+{name}")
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
                            path: vec![full.clone(), method.to_string()],
                        },
                    });
                } else if method == "Main" && has_modifier(member, text, "static") {
                    out.push(Runnable {
                        line: member.start_position().row,
                        kind: RunnableKind::Main,
                    });
                }
            }
            "class_declaration" | "struct_declaration" | "record_declaration" => {
                class(member, text, ns, &full, out);
            }
            _ => {}
        }
    }
    if tests > 0 {
        out.push(Runnable {
            line: n.start_position().row,
            kind: RunnableKind::TestGroup { path: vec![full] },
        });
    }
}

/// Whether a method has a test attribute (`[Fact]`, `[Xunit.Fact]`,
/// `[TestCase(1)]`, `[Fact(Skip = "…")]`).
fn is_test(method: Node, text: &str) -> bool {
    let mut cursor = method.walk();
    method
        .children(&mut cursor)
        .filter(|c| c.kind() == "attribute_list")
        .any(|list| {
            let mut c = list.walk();
            list.children(&mut c)
                .filter(|a| a.kind() == "attribute")
                .filter_map(|a| a.child_by_field_name("name"))
                .any(|name| {
                    let n = text_of(name, text);
                    let last = n.rsplit('.').next().unwrap_or(n);
                    let last = last.strip_suffix("Attribute").unwrap_or(last);
                    TEST_ATTRIBUTES.contains(&last)
                })
        })
}

fn has_modifier(method: Node, text: &str, word: &str) -> bool {
    let mut cursor = method.walk();
    method
        .children(&mut cursor)
        .any(|c| c.kind() == "modifier" && text_of(c, text) == word)
}
