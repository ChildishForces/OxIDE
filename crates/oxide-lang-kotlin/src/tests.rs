use std::path::Path;
use std::sync::Arc;

use oxide_syntax::{Languages, Rope, SyntaxDoc};
use oxide_workbench::language::RunnableKind;

use super::*;

const SAMPLE: &str = r#"package shop

import kotlin.math.max

/** A cart. */
@Serializable
data class Cart<T>(val owner: String, private var count: Int = 0) : Base(), Sized {
    val items = mutableListOf<T>()
    override fun size(): Int = items.size

    fun add(item: T) {
        val ok = true && null == null
        println("added $item, ${items.size}")
        items.add(item)
    }

    companion object {
        const val MAX = 10
    }
}

object Registry
fun main() { Cart<String>("me").add("x") }
"#;

fn doc(text: &str) -> (Rope, SyntaxDoc) {
    let rope = Rope::from_str(text);
    let doc = SyntaxDoc::new(Arc::new(grammar().unwrap()), &Languages::none(), &rope);
    (rope, doc)
}

#[test]
fn grammar_and_queries_load() {
    for g in Kotlin.contributions().grammars {
        (g.make)().expect("grammar and queries load");
    }
}

#[test]
fn structure_has_members_not_locals() {
    let (rope, doc) = doc(SAMPLE);
    assert!(!doc.tree().unwrap().root_node().has_error());
    let top = doc.symbol_children(&rope, None);
    let names: Vec<&str> = top.iter().map(|s| s.label.as_str()).collect();
    assert_eq!(names, ["Cart", "Registry", "main()"], "{names:?}");
    let members: Vec<String> = doc
        .symbol_children(&rope, Some(top[0].start))
        .into_iter()
        .map(|s| s.label)
        .collect();
    assert_eq!(
        members,
        ["items", "size()", "add()", "companion object"],
        "no `ok`"
    );
}

#[test]
fn highlights() {
    let (rope, doc) = doc(SAMPLE);
    let mut all = Vec::new();
    for (row, spans) in doc
        .highlight_lines(&rope, 0..rope.len_lines())
        .iter()
        .enumerate()
    {
        let line = rope.line(row).to_string();
        for s in spans {
            all.push((
                line[s.bytes.clone()].to_string(),
                doc.grammar().capture_names()[s.capture as usize].to_string(),
            ));
        }
    }
    let cap = |t: &str| all.iter().find(|(x, _)| x == t).map(|(_, c)| c.as_str());
    assert_eq!(
        cap("/** A cart. */"),
        Some("comment.documentation"),
        "{all:?}"
    );
    assert_eq!(cap("@Serializable"), Some("annotation"), "{all:?}");
    assert_eq!(cap("data"), Some("keyword"), "{all:?}");
    assert_eq!(cap("T"), Some("type.parameter"), "{all:?}");
    assert_eq!(cap("owner"), Some("field"), "a val parameter: {all:?}");
    assert_eq!(cap("items"), Some("field"), "{all:?}");
    assert_eq!(cap("size"), Some("function"), "{all:?}");
    assert_eq!(cap("true"), Some("keyword"), "{all:?}");
    assert_eq!(cap("null"), Some("keyword"), "{all:?}");
    // A simple `$item` is the string's text to this grammar (only `${…}`
    // is a template node).
    assert_eq!(cap("${"), Some("punctuation.special"), "{all:?}");
    assert_eq!(cap("MAX"), Some("constant.static"), "{all:?}");
    assert_eq!(cap("10"), Some("number"), "{all:?}");
    assert_eq!(cap("Cart"), None, "class names stay plain");
    assert_eq!(cap("println"), None, "calls stay plain");
    assert!(
        all.iter().any(|(t, c)| t == "add" && c == "variable"),
        "a call through `.` isn't a property: {all:?}"
    );
}

#[test]
fn runnables() {
    let text = r#"package shop

import kotlin.test.Test

class CartTest {
    @Test
    fun adds() { }

    fun helper() { }

    inner class Empty {
        @Test fun isEmpty() { }
    }

    companion object {
        @JvmStatic fun main(args: Array<String>) { }
    }
}

fun main() { }
"#;
    let got: Vec<(usize, String)> = runnables::find(Path::new("/p/CartTest.kt"), text)
        .into_iter()
        .map(|r| {
            (
                r.line,
                match r.kind {
                    RunnableKind::Main => "main".to_string(),
                    RunnableKind::Command { command } => command,
                    RunnableKind::Entry { name } => name,
                    RunnableKind::Test { path } => path.join("::"),
                    RunnableKind::TestGroup { path } => format!("group {}", path.join("::")),
                },
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            (4, "group shop.CartTest".to_string()),
            (5, "shop.CartTest::adds".to_string()),
            (10, "group shop.CartTest$Empty".to_string()),
            (11, "shop.CartTest$Empty::isEmpty".to_string()),
            (15, "main".to_string()),
            (19, "main".to_string()),
        ]
    );
}

/// kotlin-lsp runs over stdio with a system folder per project, no
/// telemetry, and a download for this machine.
#[test]
fn server_command() {
    let sys = server::system_path(Path::new("/data"), Path::new("/w/shop"));
    assert!(sys.starts_with("/data/kotlin-lsp"));
    assert!(
        sys.file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("shop-")
    );
    let (exe, args) = server::command(Path::new("/dl/kotlin-lsp"), &sys);
    assert!(exe.starts_with("/dl/kotlin-lsp/bin/intellij-server"));
    assert_eq!(args[0], "--stdio");
    assert!(args[1].starts_with("--system-path=/data/kotlin-lsp/shop-"));
    assert_eq!(args[2], "--data-sharing=none");
    assert!(
        server::download().file().is_some(),
        "a build for this machine"
    );
}
