use std::path::{Path, PathBuf};
use std::sync::Arc;

use oxide_syntax::{Languages, Rope, SyntaxDoc};
use oxide_workbench::language::RunnableKind;

use super::*;

const SAMPLE: &str = r#"package shop;

import java.util.ArrayList;
import java.util.List;

/** A cart. */
public class Cart<T> {
    public static final int MAX_ITEMS = 10;
    private final List<T> items = new ArrayList<>();

    public Cart() {
        var count = 0;
    }

    @Override
    public String toString() {
        String label = "cart";
        return label + this.items.size() + MAX_ITEMS;
    }

    enum Kind { SMALL, LARGE }
}
"#;

fn doc(text: &str) -> (Rope, SyntaxDoc) {
    let rope = Rope::from_str(text);
    let doc = SyntaxDoc::new(Arc::new(grammar().unwrap()), &Languages::none(), &rope);
    (rope, doc)
}

#[test]
fn grammar_and_queries_load() {
    for g in Java.contributions().grammars {
        (g.make)().expect("grammar and queries load");
    }
}

/// Types and their members are symbols; locals aren't.
#[test]
fn structure_has_members_not_locals() {
    let (rope, doc) = doc(SAMPLE);
    assert!(!doc.tree().unwrap().root_node().has_error());
    let top = doc.symbol_children(&rope, None);
    assert_eq!(
        top.iter().map(|s| s.label.as_str()).collect::<Vec<_>>(),
        ["Cart"]
    );
    let members: Vec<String> = doc
        .symbol_children(&rope, Some(top[0].start))
        .into_iter()
        .map(|s| s.label)
        .collect();
    assert_eq!(
        members,
        ["MAX_ITEMS", "items", "Cart()", "toString()", "Kind"],
        "no `count` or `label`"
    );
}

/// What the curated query colours (first-match), each word's first place.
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
    assert_eq!(cap("public"), Some("keyword"), "{all:?}");
    assert_eq!(cap("T"), Some("type.parameter"), "{all:?}");
    assert_eq!(cap("int"), Some("keyword"), "{all:?}");
    assert_eq!(cap("MAX_ITEMS"), Some("constant.static"), "{all:?}");
    assert_eq!(cap("items"), Some("field"), "{all:?}");
    assert_eq!(cap("var"), Some("keyword"), "{all:?}");
    assert_eq!(cap("@Override"), Some("annotation"), "{all:?}");
    assert_eq!(cap("toString"), Some("function"), "{all:?}");
    assert_eq!(cap("\"cart\""), Some("string"), "{all:?}");
    assert_eq!(cap("this"), Some("keyword"), "{all:?}");
    assert_eq!(cap("SMALL"), Some("constant.static"), "{all:?}");
    assert_eq!(
        cap("Cart"),
        Some("function"),
        "the constructor, as IntelliJ"
    );
    let class_line = doc.highlight_lines(&rope, 6..7);
    let line = rope.line(6).to_string();
    assert!(
        class_line[0]
            .iter()
            .all(|s| &line[s.bytes.clone()] != "Cart"),
        "class names stay plain, as IntelliJ's"
    );
    assert_eq!(cap("size"), None, "calls stay plain");
}

fn kinds(found: &[oxide_workbench::language::Runnable]) -> Vec<(usize, String)> {
    found
        .iter()
        .map(|r| {
            (
                r.line,
                match &r.kind {
                    RunnableKind::Main => "main".to_string(),
                    RunnableKind::Test { path } => path.join("::"),
                    RunnableKind::TestGroup { path } => format!("group {}", path.join("::")),
                },
            )
        })
        .collect()
}

#[test]
fn runnables() {
    let text = r#"package shop;

import org.junit.jupiter.api.Test;

class CartTest {
    @Test
    void adds() { }

    @org.junit.jupiter.params.ParameterizedTest
    @ValueSource(ints = {1, 2})
    void counts(int n) { }

    void helper() { }

    @Nested
    class Empty {
        @Test void isEmpty() { }
    }

    public static void main(String[] args) { }
    private void main() { }
}
"#;
    assert_eq!(
        kinds(&runnables::find(Path::new("/p/CartTest.java"), text)),
        [
            (4, "group shop.CartTest".to_string()),
            (5, "shop.CartTest::adds".to_string()),
            (8, "shop.CartTest::counts".to_string()),
            (14, "group shop.CartTest$Empty".to_string()),
            (16, "shop.CartTest$Empty::isEmpty".to_string()),
            (19, "main".to_string()),
        ],
        "a private main isn't one"
    );
    // Java 25: an instance main, and a compact source file's own.
    let compact = "void main() {\n    IO.println(\"hi\");\n}\n";
    assert_eq!(
        kinds(&runnables::find(Path::new("/p/Hello.java"), compact)),
        [(0, "main".to_string())]
    );
}

fn temp(name: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("oxide-java-{name}-{nanos}"));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A fake JDK: a `release` file and `bin/java`.
fn fake_jdk(home: &Path, version: &str, vendor: &str) {
    std::fs::create_dir_all(home.join("bin")).unwrap();
    std::fs::write(home.join("bin/java"), "").unwrap();
    std::fs::write(
        home.join("release"),
        format!("IMPLEMENTOR=\"{vendor}\"\nJAVA_VERSION=\"{version}\"\n"),
    )
    .unwrap();
}

/// JDKs in a parent folder (a macOS bundle's `Contents/Home` too) and a
/// home of their own, newest first, each once; Automatic follows the
/// project's `.java-version`.
#[test]
fn jdks_are_found_and_chosen() {
    let dir = temp("jdks");
    let vms = dir.join("JavaVirtualMachines");
    fake_jdk(
        &vms.join("zulu-17.jdk/Contents/Home"),
        "17.0.20.1",
        "Azul Systems, Inc.",
    );
    fake_jdk(&vms.join("temurin-21"), "21.0.5", "Eclipse Adoptium");
    std::fs::create_dir_all(vms.join("not-a-jdk")).unwrap();
    let brew = dir.join("openjdk");
    fake_jdk(
        &brew.join("libexec/openjdk.jdk/Contents/Home"),
        "27.0.1.1",
        "Homebrew",
    );
    let places = jdks::Places {
        parents: vec![vms.clone()],
        homes: vec![brew.clone(), vms.join("temurin-21")],
    };
    let all = jdks::scan(&places);
    assert_eq!(
        all.iter().map(|j| j.major()).collect::<Vec<_>>(),
        [27, 21, 17],
        "newest first, the one listed twice once"
    );
    assert_eq!(all[2].label(), "17 · Azul Systems 17.0.20.1");
    let choices = jdks::choices(&all);
    assert_eq!(choices[0], ("auto".to_string(), "Automatic".to_string()));
    assert_eq!(choices.len(), 4);

    let project = dir.join("app/src");
    std::fs::create_dir_all(&project).unwrap();
    assert_eq!(
        jdks::resolve(&all, "auto", Some(&project)).unwrap().major(),
        27
    );
    std::fs::write(dir.join("app/.java-version"), "temurin64-17.0.2\n").unwrap();
    assert_eq!(
        jdks::resolve(&all, "auto", Some(&project)).unwrap().major(),
        17
    );
    let chosen = all[1].home.to_string_lossy().into_owned();
    assert_eq!(
        jdks::resolve(&all, &chosen, Some(&project))
            .unwrap()
            .major(),
        21
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn versions() {
    assert_eq!(jdks::major("1.8.0_392"), 8);
    assert_eq!(jdks::major("17.0.2"), 17);
    assert_eq!(jdks::major("25"), 25);
    let dir = temp("wanted");
    std::fs::write(dir.join(".sdkmanrc"), "java=21.0.2-tem\n").unwrap();
    assert_eq!(jdks::wanted_major(&dir), Some(21));
    std::fs::remove_file(dir.join(".sdkmanrc")).unwrap();
    std::fs::write(dir.join(".tool-versions"), "nodejs 22\njava zulu-1.8.0\n").unwrap();
    assert_eq!(jdks::wanted_major(&dir), Some(8));
    std::fs::remove_dir_all(dir).unwrap();
}
