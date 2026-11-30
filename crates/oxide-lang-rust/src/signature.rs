//! How Rust's functions and calls read, for Change Signature (D-603):
//! a declaration's receiver and parameters, and a call's arguments, from
//! the syntax tree.

use oxide_syntax::tree_sitter::{Node, Parser, Tree};
use oxide_workbench::language::{CallSite, Declaration};

fn parse(text: &str) -> Option<Tree> {
    let mut p = Parser::new();
    p.set_language(&crate::LANGUAGE.into()).ok()?;
    p.parse(text, None)
}

/// The smallest named node at byte `at`.
fn node_at(tree: &Tree, at: usize) -> Option<Node<'_>> {
    tree.root_node().named_descendant_for_byte_range(at, at)
}

/// Inside a node's delimiters (`(` … `)`).
fn inside(n: Node) -> std::ops::Range<usize> {
    n.start_byte() + 1..n.end_byte().saturating_sub(1).max(n.start_byte() + 1)
}

fn is_comment(n: &Node) -> bool {
    n.kind().ends_with("comment")
}

/// The function declared with its name at byte `at`.
pub fn declaration(text: &str, at: usize) -> Option<Declaration> {
    let tree = parse(text)?;
    let mut n = node_at(&tree, at)?;
    let f = loop {
        if matches!(n.kind(), "function_item" | "function_signature_item") {
            break n;
        }
        n = n.parent()?;
    };
    let name = f.child_by_field_name("name")?;
    if !(name.start_byte() <= at && at <= name.end_byte()) {
        return None; // inside its body, not on its name
    }
    let params = f.child_by_field_name("parameters")?;
    let mut receiver = None;
    let mut list = Vec::new();
    let mut c = params.walk();
    for p in params.named_children(&mut c) {
        if is_comment(&p) {
            continue;
        }
        let t = text[p.byte_range()].to_string();
        if p.kind() == "self_parameter" {
            receiver = Some(t);
        } else {
            list.push(t);
        }
    }
    let ret = f.child_by_field_name("return_type");
    Some(Declaration {
        name: name.byte_range(),
        params: inside(params),
        receiver,
        list,
        ret_span: params.end_byte()..ret.map_or(params.end_byte(), |r| r.end_byte()),
        ret: ret.map(|r| text[r.byte_range()].to_string()),
        ret_format: " -> {}",
    })
}

/// The call whose callee's name starts at byte `at`: `f(…)`, `x.f(…)`,
/// `Type::f(…)`, `f::<T>(…)`.
pub fn call(text: &str, at: usize) -> Option<CallSite> {
    let tree = parse(text)?;
    let name = node_at(&tree, at)?;
    if !matches!(name.kind(), "identifier" | "field_identifier") {
        return None;
    }
    // Up from the name to the callee: a path's or a field's last part.
    let mut callee = name;
    let mut by_path = false;
    loop {
        let parent = callee.parent()?;
        match parent.kind() {
            "scoped_identifier" if parent.child_by_field_name("name") == Some(callee) => {
                by_path = true;
                callee = parent;
            }
            "field_expression" if parent.child_by_field_name("field") == Some(callee) => {
                callee = parent;
            }
            "generic_function" if parent.child_by_field_name("function") == Some(callee) => {
                callee = parent;
            }
            "call_expression" if parent.child_by_field_name("function") == Some(callee) => {
                let args = parent.child_by_field_name("arguments")?;
                let mut c = args.walk();
                let list = args
                    .named_children(&mut c)
                    .filter(|a| !is_comment(a) && a.kind() != "attribute_item")
                    .map(|a| a.byte_range())
                    .collect();
                return Some(CallSite {
                    args: inside(args),
                    list,
                    by_path,
                });
            }
            _ => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn declarations_read_their_parameters() {
        let src = "impl S {\n    pub fn add(&mut self, a: u32, b: &str) -> u32 { 0 }\n}\nfn free(x: Vec<(u8, u8)>) {}\n";
        let at = src.find("add").unwrap() + 1;
        let d = declaration(src, at).unwrap();
        assert_eq!(&src[d.name.clone()], "add");
        assert_eq!(&src[d.params.clone()], "&mut self, a: u32, b: &str");
        assert_eq!(d.receiver.as_deref(), Some("&mut self"));
        assert_eq!(d.list, ["a: u32", "b: &str"]);
        assert_eq!(d.ret.as_deref(), Some("u32"));
        assert_eq!(&src[d.ret_span.clone()], " -> u32");
        let d = declaration(src, src.find("free").unwrap()).unwrap();
        assert_eq!(
            (d.ret_span.is_empty(), d.receiver, d.list),
            (true, None, vec!["x: Vec<(u8, u8)>".to_string()])
        );
        assert!(
            declaration(src, src.find("0 }").unwrap()).is_none(),
            "in its body"
        );
    }

    #[test]
    fn calls_read_their_arguments() {
        let src = "fn m() {\n    free(vec![(1, 2)], g(3));\n    s.add(1, \"x\");\n    S::add(&mut s, 1, \"x\");\n    id::<u8>(4);\n    let f = free;\n}\n";
        let args = |at: usize| {
            let c = call(src, at).unwrap();
            (
                c.list.iter().map(|r| &src[r.clone()]).collect::<Vec<_>>(),
                c.by_path,
            )
        };
        assert_eq!(
            args(src.find("free(").unwrap()),
            (vec!["vec![(1, 2)]", "g(3)"], false)
        );
        assert_eq!(
            args(src.find("add(1").unwrap()),
            (vec!["1", "\"x\""], false)
        );
        assert_eq!(
            args(src.find("add(&mut").unwrap()),
            (vec!["&mut s", "1", "\"x\""], true)
        );
        assert_eq!(args(src.find("id::").unwrap()), (vec!["4"], false));
        assert!(
            call(src, src.rfind("free").unwrap()).is_none(),
            "not a call"
        );
    }
}
