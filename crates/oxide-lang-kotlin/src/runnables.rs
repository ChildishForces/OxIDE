//! Kotlin's runnables (D-462): what the gutter's ▶ runs, as IntelliJ's.
//! - **Main:** a top-level `fun main()` (with or without `args`), and an
//!   object's `@JvmStatic fun main`;
//! - **Tests:** functions annotated `@Test` (kotlin.test's, JUnit's,
//!   TestNG's) or `@ParameterizedTest` in classes, and each such class.
//!
//! A test's path is its class's binary name (package, nested classes
//! joined with `$`) and the function. From the parsed tree; plain text in.

use std::path::Path;
use std::sync::{Arc, OnceLock};

use oxide_syntax::tree_sitter::Node;
use oxide_syntax::{Languages, Rope, SyntaxDoc};
use oxide_workbench::language::{Runnable, RunnableKind};

fn grammar() -> Arc<oxide_syntax::Grammar> {
    static G: OnceLock<Arc<oxide_syntax::Grammar>> = OnceLock::new();
    G.get_or_init(|| Arc::new(crate::grammar().expect("the Kotlin grammar loads")))
        .clone()
}

const TEST_ANNOTATIONS: &[&str] = &["Test", "ParameterizedTest", "RepeatedTest", "TestFactory"];

fn text_of<'a>(n: Node, text: &'a str) -> &'a str {
    &text[n.byte_range()]
}

/// The runnables in a Kotlin file.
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
            "package_header" => {
                let mut c = child.walk();
                if let Some(q) = child
                    .children(&mut c)
                    .find(|n| n.kind() == "qualified_identifier")
                {
                    package = text_of(q, text).to_string();
                }
            }
            "function_declaration" if name_of(child, text) == Some("main") => out.push(Runnable {
                line: child.start_position().row,
                kind: RunnableKind::Main,
            }),
            "class_declaration" | "object_declaration" => {
                class(child, text, &package, "", &mut out)
            }
            _ => {}
        }
    }
    out.sort_by_key(|r| r.line);
    out
}

fn name_of<'a>(n: Node, text: &'a str) -> Option<&'a str> {
    n.child_by_field_name("name").map(|c| text_of(c, text))
}

fn annotations<'a>(n: Node, text: &'a str) -> Vec<&'a str> {
    let mut c = n.walk();
    let Some(mods) = n.children(&mut c).find(|m| m.kind() == "modifiers") else {
        return Vec::new();
    };
    let mut c = mods.walk();
    mods.children(&mut c)
        .filter(|a| a.kind() == "annotation")
        .map(|a| {
            let t = text_of(a, text).trim_start_matches('@');
            let t = t.split('(').next().unwrap_or(t).trim();
            t.rsplit('.').next().unwrap_or(t)
        })
        .collect()
}

fn class(n: Node, text: &str, package: &str, outer: &str, out: &mut Vec<Runnable>) {
    let Some(name) = name_of(n, text) else {
        return;
    };
    let binary = if !outer.is_empty() {
        format!("{outer}${name}")
    } else if package.is_empty() {
        name.to_string()
    } else {
        format!("{package}.{name}")
    };
    let mut c = n.walk();
    let Some(body) = n.children(&mut c).find(|b| b.kind() == "class_body") else {
        return;
    };
    let mut tests = 0;
    let mut c = body.walk();
    for member in body.children(&mut c) {
        match member.kind() {
            "function_declaration" => {
                let Some(fname) = name_of(member, text) else {
                    continue;
                };
                let marks = annotations(member, text);
                if marks.iter().any(|a| TEST_ANNOTATIONS.contains(a)) {
                    tests += 1;
                    out.push(Runnable {
                        line: member.start_position().row,
                        kind: RunnableKind::Test {
                            path: vec![binary.clone(), fname.to_string()],
                        },
                    });
                } else if fname == "main" && marks.contains(&"JvmStatic") {
                    out.push(Runnable {
                        line: member.start_position().row,
                        kind: RunnableKind::Main,
                    });
                }
            }
            "class_declaration" | "object_declaration" => {
                class(member, text, package, &binary, out)
            }
            "companion_object" => {
                // A companion's `@JvmStatic fun main` is its class's main.
                let mut cc = member.walk();
                if let Some(cbody) = member.children(&mut cc).find(|b| b.kind() == "class_body") {
                    let mut c3 = cbody.walk();
                    for f in cbody.children(&mut c3) {
                        if f.kind() == "function_declaration"
                            && name_of(f, text) == Some("main")
                            && annotations(f, text).contains(&"JvmStatic")
                        {
                            out.push(Runnable {
                                line: f.start_position().row,
                                kind: RunnableKind::Main,
                            });
                        }
                    }
                }
            }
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
