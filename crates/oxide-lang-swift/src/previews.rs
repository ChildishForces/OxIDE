//! SwiftUI's `#Preview`s (D-334): finding them in a file, and the source
//! a preview host loads them from.
//!
//! Xcode builds previews with private machinery (its previews pipeline and
//! the `#Preview` macro's registry). OxIDE writes a **thunk** instead: the
//! previewed file copied into a module of its own that `@testable import`s
//! the file's target, its `#Preview` blocks blanked (lines kept, and a
//! `#sourceLocation` so errors point at the real file), then for each
//! preview a view wrapping its body (`@Previewable` declarations become
//! the view's own properties) and an exported entry the host calls:
//! `oxide_preview_<n>` returns a retained `NSHostingView`. Being in the
//! copy's file, the body sees the file's `private` views; the macro and its
//! plugin aren't needed (swift.org toolchains preview too).

use std::ops::Range;
use std::sync::{Arc, OnceLock};

use oxide_syntax::tree_sitter::Node;
use oxide_syntax::{Languages, Rope, SyntaxDoc};

/// A `#Preview` in a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewBlock {
    /// Its first line (0-based).
    pub line: usize,
    /// Its name (`#Preview("Card")`), if it has one.
    pub name: Option<String>,
    /// The whole macro, bytes.
    pub range: Range<usize>,
    /// Its traits' source (`.sizeThatFitsLayout`, `.fixedLayout(width: 300, height: 200)`).
    pub traits: Vec<String>,
    /// Its body's statements: their bytes, and whether each is an
    /// `@Previewable` declaration.
    pub statements: Vec<(Range<usize>, bool)>,
}

fn grammar() -> Arc<oxide_syntax::Grammar> {
    static G: OnceLock<Arc<oxide_syntax::Grammar>> = OnceLock::new();
    G.get_or_init(|| Arc::new(crate::grammar().expect("the Swift grammar loads")))
        .clone()
}

/// Kinds a top-level `#Preview` isn't inside.
const NOT_TOP: &[&str] = &[
    "function_body",
    "computed_property",
    "lambda_literal",
    "class_body",
    "enum_class_body",
    "protocol_body",
];

/// The file's `#Preview`s, in order.
pub fn find(text: &str) -> Vec<PreviewBlock> {
    if !text.contains("#Preview") {
        return Vec::new();
    }
    let rope = Rope::from_str(text);
    let doc = SyntaxDoc::new(grammar(), &Languages::none(), &rope);
    let Some(tree) = doc.tree() else {
        return Vec::new();
    };
    let src = text.as_bytes();
    let node_text = |n: Node| n.utf8_text(src).unwrap_or("").to_string();
    let mut out = Vec::new();
    let mut stack = vec![tree.root_node()];
    while let Some(n) = stack.pop() {
        if NOT_TOP.contains(&n.kind()) {
            continue;
        }
        if n.kind() == "macro_invocation" {
            let mut c = n.walk();
            let is_preview = n
                .named_children(&mut c)
                .any(|ch| ch.kind() == "simple_identifier" && node_text(ch) == "Preview");
            if is_preview {
                out.push(block(n, &node_text));
            }
            continue;
        }
        let mut c = n.walk();
        let kids: Vec<Node> = n.named_children(&mut c).collect();
        stack.extend(kids.into_iter().rev());
    }
    out
}

fn block(n: Node, text: &dyn Fn(Node) -> String) -> PreviewBlock {
    let mut name = None;
    let mut traits = Vec::new();
    let mut statements = Vec::new();
    let mut c = n.walk();
    for suffix in n
        .named_children(&mut c)
        .filter(|x| x.kind() == "call_suffix")
    {
        let mut c2 = suffix.walk();
        for part in suffix.named_children(&mut c2) {
            match part.kind() {
                "value_arguments" => {
                    let mut c3 = part.walk();
                    for arg in part.named_children(&mut c3) {
                        let label = arg.child_by_field_name("name").map(text);
                        let value = arg.child_by_field_name("value");
                        match (label.as_deref(), value) {
                            (None, Some(v))
                                if v.kind() == "line_string_literal" && name.is_none() =>
                            {
                                let t = text(v);
                                name = Some(t.trim_matches('"').to_string());
                            }
                            (Some(_), Some(v)) => traits.push(text(v)),
                            _ => {}
                        }
                    }
                }
                "lambda_literal" => {
                    let mut c3 = part.walk();
                    if let Some(st) = part
                        .named_children(&mut c3)
                        .find(|x| x.kind() == "statements")
                    {
                        let mut c4 = st.walk();
                        for s in st.named_children(&mut c4) {
                            let previewable = s.kind() == "property_declaration" && {
                                let mut c5 = s.walk();
                                let mut attrs = Vec::new();
                                for a in s.named_children(&mut c5) {
                                    if a.kind() == "attribute" {
                                        attrs.push(text(a));
                                    } else if a.kind() == "modifiers" {
                                        let mut c6 = a.walk();
                                        attrs.extend(
                                            a.named_children(&mut c6)
                                                .filter(|m| m.kind() == "attribute")
                                                .map(text),
                                        );
                                    }
                                }
                                attrs.iter().any(|a| a.trim() == "@Previewable")
                            };
                            statements.push((s.byte_range(), previewable));
                        }
                    }
                }
                _ => {}
            }
        }
    }
    PreviewBlock {
        line: n.start_position().row,
        name,
        range: n.byte_range(),
        traits,
        statements,
    }
}

/// Each preview's name, as the picker shows it: its own, else "Preview"
/// (numbered when there are several).
pub fn names(blocks: &[PreviewBlock]) -> Vec<String> {
    let unnamed = blocks.iter().filter(|b| b.name.is_none()).count();
    let mut n = 0;
    blocks
        .iter()
        .map(|b| match &b.name {
            Some(name) => name.clone(),
            None => {
                n += 1;
                if unnamed > 1 {
                    format!("Preview {n}")
                } else {
                    "Preview".to_string()
                }
            }
        })
        .collect()
}

/// The thunk for `text` (the file at `path`, in target `target`): see the
/// module's doc. Every preview gets an entry, so switching between them
/// needs no new build.
pub fn thunk(text: &str, path: &str, target: &str) -> String {
    let blocks = find(text);
    // The copy: previews blanked (newlines kept), `@main` dropped.
    let mut copy = text.to_string();
    for b in &blocks {
        let blank: String = text[b.range.clone()]
            .chars()
            .map(|c| if c == '\n' { '\n' } else { ' ' })
            .collect();
        copy.replace_range(b.range.clone(), &blank);
    }
    let copy = drop_main(&copy);
    let mut out = String::new();
    out.push_str(&format!("@testable import {target}\nimport SwiftUI\n"));
    let file = path.replace('\\', "\\\\").replace('"', "\\\"");
    // Code moved out of the file still reports its own lines.
    let at = |byte: usize| {
        format!(
            "#sourceLocation(file: \"{file}\", line: {})\n",
            text[..byte].matches('\n').count() + 1
        )
    };
    out.push_str(&at(0));
    out.push_str(&copy);
    if !copy.ends_with('\n') {
        out.push('\n');
    }
    // The views are the same everywhere; the entries make the host's kind
    // of view: an NSHostingView on macOS, a UIHostingController on iOS
    // (the simulator's host app, D-343).
    out.push_str(
        "#sourceLocation()\n#if os(macOS)\nimport AppKit\n#elseif os(iOS)\nimport UIKit\n#endif\n",
    );
    for (i, b) in blocks.iter().enumerate() {
        let mut props = String::new();
        let mut body = String::new();
        for (r, previewable) in &b.statements {
            let s = &text[r.clone()];
            if *previewable {
                props.push_str(&at(r.start));
                props.push_str("    ");
                props.push_str(s.replacen("@Previewable", "", 1).trim());
                props.push_str("\n#sourceLocation()\n");
            } else {
                body.push_str(&at(r.start));
                body.push_str("        ");
                body.push_str(s);
                body.push_str("\n#sourceLocation()\n");
            }
        }
        let frame = b
            .traits
            .iter()
            .find_map(|t| {
                let inner = t.trim().strip_prefix(".fixedLayout(")?.strip_suffix(')')?;
                Some(format!(".frame({inner})"))
            })
            .unwrap_or_default();
        out.push_str(&format!(
            "\nprivate struct __OxidePreview{i}: View {{\n{props}    var body: some View {{\n{body}    }}\n}}\n\
             #if os(macOS)\n\
             @MainActor @_cdecl(\"oxide_preview_{i}\")\n\
             public func __oxidePreviewEntry{i}() -> UnsafeMutableRawPointer {{\n    \
             let view = NSHostingView(rootView: __OxidePreview{i}(){frame}\n        \
             .background(Color(nsColor: .windowBackgroundColor)))\n    \
             return Unmanaged.passRetained(view as NSView).toOpaque()\n}}\n\
             #elseif os(iOS)\n\
             @MainActor @_cdecl(\"oxide_preview_{i}\")\n\
             public func __oxidePreviewEntry{i}() -> UnsafeMutableRawPointer {{\n    \
             let controller = UIHostingController(rootView: __OxidePreview{i}(){frame})\n    \
             return Unmanaged.passRetained(controller as UIViewController).toOpaque()\n}}\n\
             #endif\n"
        ));
    }
    out.push_str(&format!(
        "\n@_cdecl(\"oxide_preview_count\")\npublic func __oxidePreviewCount() -> Int {{ {} }}\n",
        blocks.len()
    ));
    out
}

/// `@main` (a type marked as the program's entry) taken out of the copy.
fn drop_main(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find("@main") {
        let after = &rest[i + 5..];
        let whole = after
            .chars()
            .next()
            .is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
        out.push_str(&rest[..i]);
        out.push_str(if whole { "     " } else { "@main" });
        rest = after;
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const CARD: &str = r#"import SwiftUI

public struct Card: View {
    var body: some View { Text("x") }
}

private struct Badge: View {
    let text: String
    var body: some View { Text(text) }
}

#Preview("Card") {
    Card()
}

#Preview(traits: .fixedLayout(width: 200, height: 80)) {
    @Previewable @State var text = "Badge"
    let doubled = text + text
    Badge(text: doubled)
}

struct Inner {
    func f() {
        let x = 1
    }
}
"#;

    #[test]
    fn finds_top_level_previews() {
        let found = find(CARD);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].line, 11);
        assert_eq!(found[0].name.as_deref(), Some("Card"));
        assert_eq!(found[1].name, None);
        assert_eq!(found[1].traits, [".fixedLayout(width: 200, height: 80)"]);
        let st: Vec<(&str, bool)> = found[1]
            .statements
            .iter()
            .map(|(r, p)| (&CARD[r.clone()], *p))
            .collect();
        assert_eq!(
            st,
            [
                ("@Previewable @State var text = \"Badge\"", true),
                ("let doubled = text + text", false),
                ("Badge(text: doubled)", false),
            ]
        );
        assert_eq!(names(&found), ["Card", "Preview"]);
        assert!(find("struct A {}\n").is_empty());
    }

    #[test]
    fn the_thunk_keeps_lines_and_wraps_each_preview() {
        let t = thunk(CARD, "/p/Card.swift", "Cards");
        assert!(t.starts_with("@testable import Cards\nimport SwiftUI\n#sourceLocation(file: \"/p/Card.swift\", line: 1)\nimport SwiftUI\n"));
        // The copy keeps every line where it was (errors point at them).
        let copy_start = t.find("line: 1)\n").unwrap() + "line: 1)\n".len();
        let copy_end = t.find("#sourceLocation()").unwrap();
        let copy = &t[copy_start..copy_end];
        assert_eq!(copy.lines().count(), CARD.lines().count());
        assert!(!copy.contains("#Preview"));
        assert!(copy.contains("private struct Badge"));
        // Each preview: a view and an entry.
        assert!(t.contains("private struct __OxidePreview0: View {\n    var body: some View {\n#sourceLocation(file: \"/p/Card.swift\", line: 13)\n        Card()\n#sourceLocation()\n"));
        assert!(t.contains("private struct __OxidePreview1: View {\n#sourceLocation(file: \"/p/Card.swift\", line: 17)\n    @State var text = \"Badge\"\n#sourceLocation()\n"));
        assert!(t.contains("#sourceLocation(file: \"/p/Card.swift\", line: 18)\n        let doubled = text + text\n"));
        assert!(t.contains("__OxidePreview1().frame(width: 200, height: 80)"));
        assert!(t.contains("@_cdecl(\"oxide_preview_1\")"));
        assert!(t.contains("public func __oxidePreviewCount() -> Int { 2 }"));
    }

    #[test]
    fn main_is_dropped_but_not_mainactor() {
        assert_eq!(drop_main("@main\nstruct App {}"), "     \nstruct App {}");
        assert_eq!(
            drop_main("@MainActor @main struct A"),
            "@MainActor       struct A"
        );
        assert_eq!(drop_main("@mainly"), "@mainly");
    }
}
