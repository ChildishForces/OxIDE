use std::time::Instant;

use super::*;

fn rust() -> Arc<Grammar> {
    // tree-sitter-rust 0.24's query has a stray `'` in its constant regex,
    // so ALL_CAPS never match; the Rust profile ships the same fix (D-077).
    let query = tree_sitter_rust::HIGHLIGHTS_QUERY.replace(r#"\\d_]+$'""#, r#"\\d_]+$""#);
    assert_ne!(
        query,
        tree_sitter_rust::HIGHLIGHTS_QUERY,
        "the upstream fix applied"
    );
    Arc::new(Grammar::new("rust", tree_sitter_rust::LANGUAGE.into(), &query).unwrap())
}

/// (text, capture name) for each span on a row.
fn named(doc: &SyntaxDoc, rope: &Rope, row: usize) -> Vec<(String, String)> {
    let line = rope.line(row).to_string();
    doc.highlight_lines(rope, row..row + 1)[0]
        .iter()
        .map(|s| {
            (
                line[s.bytes.clone()].to_string(),
                doc.grammar().capture_names()[s.capture as usize].to_string(),
            )
        })
        .collect()
}

#[test]
fn highlights_rust_with_standard_capture_names() {
    let src = "/// Docs.\npub fn list(&self, q: &Query) -> Vec<Todo> {\n    let s = \"hi\\n\"; // note\n    MAX_ITEMS + 42\n}\n";
    let rope = Rope::from_str(src);
    let doc = SyntaxDoc::new(rust(), &rope);
    let l1 = named(&doc, &rope, 1);
    assert!(l1.contains(&("pub".into(), "keyword".into())), "{l1:?}");
    assert!(l1.contains(&("fn".into(), "keyword".into())));
    assert!(
        l1.iter()
            .any(|(t, c)| t == "list" && c.starts_with("function")),
        "{l1:?}"
    );
    assert!(
        l1.iter().any(|(t, c)| t == "Vec" && c.starts_with("type")),
        "{l1:?}"
    );
    let l2 = named(&doc, &rope, 2);
    assert!(
        l2.iter().any(|(t, c)| t.contains("\"hi") && c == "string"),
        "{l2:?}"
    );
    assert!(
        l2.iter().any(|(t, c)| t == "\\n" && c == "escape"),
        "the escape inside the string wins: {l2:?}"
    );
    assert!(
        l2.iter().any(|(t, c)| t == "// note" && c == "comment"),
        "{l2:?}"
    );
    let l3 = named(&doc, &rope, 3);
    assert!(
        l3.iter().any(|(t, c)| t == "MAX_ITEMS" && c == "constant"),
        "#match? predicates work: {l3:?}"
    );
    assert!(
        l3.iter()
            .any(|(t, c)| t == "42" && c.starts_with("constant")),
        "{l3:?}"
    );
    let l0 = named(&doc, &rope, 0);
    assert!(l0.iter().any(|(_, c)| c.contains("comment")), "{l0:?}");
}

#[test]
fn incremental_edits_highlight_like_a_fresh_parse() {
    let mut b =
        oxide_text::Buffer::new("fn main() {\n    let x = 1;\n}\n\nfn other() -> u32 { 2 }\n");
    b.track_changes();
    let g = rust();
    let mut doc = SyntaxDoc::new(g.clone(), b.rope());
    // Open a block comment that swallows everything after it, then more
    // edits, including undo.
    b.set_caret(b.line_col_to_char(1, 4), false);
    b.insert("/* ");
    let rows = doc.edit(&b.take_changes(), b.rope());
    assert!(
        rows.end >= 5,
        "a block comment changes the rows below too: {rows:?}"
    );
    b.insert("é🦀 ");
    b.newline();
    b.backspace();
    assert!(b.undo());
    doc.edit(&b.take_changes(), b.rope());
    let fresh = SyntaxDoc::new(g, b.rope());
    let all = 0..b.rope().len_lines();
    assert_eq!(
        doc.highlight_lines(b.rope(), all.clone()),
        fresh.highlight_lines(b.rope(), all)
    );
}

/// Measurements for D-077 (printed; run with `--nocapture`). Bounds are
/// loose: they catch regressions, not exact numbers.
#[test]
fn measure_parse_edit_and_viewport_highlight() {
    let base = include_str!("lib.rs");
    for &target_lines in &[1_200usize, 10_000, 100_000] {
        let mut text = String::new();
        while text.lines().count() < target_lines {
            text.push_str(base);
        }
        let mut b = oxide_text::Buffer::new(&text);
        b.track_changes();
        let t = Instant::now();
        let mut doc = SyntaxDoc::new(rust(), b.rope());
        let parse_ms = t.elapsed().as_secs_f64() * 1e3;
        // Type one character in the middle, five times.
        let mid = b.line_count() / 2;
        b.set_caret(b.line_col_to_char(mid, 0), false);
        let mut edit_ms = Vec::new();
        for _ in 0..5 {
            b.insert("x");
            let t = Instant::now();
            doc.edit(&b.take_changes(), b.rope());
            edit_ms.push(t.elapsed().as_secs_f64() * 1e3);
        }
        let t = Instant::now();
        let spans = doc.highlight_lines(b.rope(), mid..mid + 60);
        let view_ms = t.elapsed().as_secs_f64() * 1e3;
        let max_edit = edit_ms.iter().cloned().fold(0.0, f64::max);
        eprintln!(
            "{:>7} lines: parse {parse_ms:7.1} ms · keystroke re-parse max {max_edit:5.2} ms · highlight 60 rows {view_ms:5.2} ms ({} spans)",
            b.line_count(),
            spans.iter().map(Vec::len).sum::<usize>()
        );
        // Debug builds are many times slower: bound release builds only.
        if !cfg!(debug_assertions) {
            assert!(max_edit < 50.0 && view_ms < 50.0);
        }
    }
}

#[test]
fn the_service_parses_off_thread_and_local_edits_stay_aligned() {
    use std::sync::mpsc::channel;
    use std::time::Duration;
    let (woke_tx, woke) = channel();
    let service = SyntaxService::new(move || {
        let _ = woke_tx.send(());
    });
    let g = rust();
    let mut b = oxide_text::Buffer::new("fn main() {\n    let s = \"a\";\n}\n");
    b.track_changes();
    let mut doc = DocSyntax::new(g.clone());
    service.open(1, g.clone(), b.rope().clone(), b.version);
    woke.recv_timeout(Duration::from_secs(5)).unwrap();
    for p in service.results() {
        assert!(doc.parsed(p.version, p.tree));
    }
    assert!(doc.ready());

    // Type, sending edits; apply them locally before the parse returns.
    b.set_caret(b.line_col_to_char(1, 4), false);
    b.insert("// ");
    let c = b.take_changes();
    doc.edited(b.version, &c);
    service.edit(1, b.version, c, b.rope().clone());
    let mid_version = b.version;
    // A second edit while the first parse is in flight.
    b.insert("x");
    let c2 = b.take_changes();
    doc.edited(b.version, &c2);
    let fresh = SyntaxDoc::new(g.clone(), b.rope());
    let all = 0..b.rope().len_lines();
    // Before any new parse: edited old tree; then the first parse arrives
    // (older than the text) and the pending edit is re-applied.
    woke.recv_timeout(Duration::from_secs(5)).unwrap();
    for p in service.results() {
        assert_eq!(p.version, mid_version);
        doc.parsed(p.version, p.tree);
    }
    service.edit(1, b.version, c2, b.rope().clone());
    woke.recv_timeout(Duration::from_secs(5)).unwrap();
    for p in service.results() {
        doc.parsed(p.version, p.tree);
    }
    assert_eq!(
        doc.highlight_lines(b.rope(), all.clone()),
        fresh.highlight_lines(b.rope(), all)
    );
    // An out-of-date parse is refused.
    let stale = SyntaxDoc::new(g, &Rope::from_str("fn x() {}"))
        .tree
        .clone()
        .unwrap();
    assert!(!doc.parsed(0, stale));
}
