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
    let doc = SyntaxDoc::new(rust(), &Languages::none(), &rope);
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
    let mut doc = SyntaxDoc::new(g.clone(), &Languages::none(), &b.rope());
    // Open a block comment that swallows everything after it, then more
    // edits, including undo.
    b.set_caret(b.line_col_to_char(1, 4), false);
    b.insert("/* ");
    let rows = doc.edit(&b.take_changes(), &b.rope());
    assert!(
        rows.end >= 5,
        "a block comment changes the rows below too: {rows:?}"
    );
    b.insert("é🦀 ");
    b.newline();
    b.backspace();
    assert!(b.undo());
    doc.edit(&b.take_changes(), &b.rope());
    let fresh = SyntaxDoc::new(g, &Languages::none(), &b.rope());
    let all = 0..b.rope().len_lines();
    assert_eq!(
        doc.highlight_lines(&b.rope(), all.clone()),
        fresh.highlight_lines(&b.rope(), all)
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
        let mut doc = SyntaxDoc::new(rust(), &Languages::none(), &b.rope());
        let parse_ms = t.elapsed().as_secs_f64() * 1e3;
        // Type one character in the middle, five times.
        let mid = b.line_count() / 2;
        b.set_caret(b.line_col_to_char(mid, 0), false);
        let mut edit_ms = Vec::new();
        for _ in 0..5 {
            b.insert("x");
            let t = Instant::now();
            doc.edit(&b.take_changes(), &b.rope());
            edit_ms.push(t.elapsed().as_secs_f64() * 1e3);
        }
        let t = Instant::now();
        let spans = doc.highlight_lines(&b.rope(), mid..mid + 60);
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
    let service = SyntaxService::new(Languages::none(), move || {
        let _ = woke_tx.send(());
    });
    let g = rust();
    let mut b = oxide_text::Buffer::new("fn main() {\n    let s = \"a\";\n}\n");
    b.track_changes();
    let mut doc = DocSyntax::new(g.clone(), Languages::none());
    service.open(1, g.clone(), b.rope().clone(), b.version());
    woke.recv_timeout(Duration::from_secs(5)).unwrap();
    for p in service.results() {
        assert!(doc.parsed(p.version, p.tree, p.injections));
    }
    assert!(doc.ready());

    // Type, sending edits; apply them locally before the parse returns.
    b.set_caret(b.line_col_to_char(1, 4), false);
    b.insert("// ");
    let c = b.take_changes();
    doc.edited(b.version(), &c);
    service.edit(1, b.version(), c, b.rope().clone());
    let mid_version = b.version();
    // A second edit while the first parse is in flight.
    b.insert("x");
    let c2 = b.take_changes();
    doc.edited(b.version(), &c2);
    let fresh = SyntaxDoc::new(g.clone(), &Languages::none(), &b.rope());
    let all = 0..b.rope().len_lines();
    // Before any new parse: edited old tree; then the first parse arrives
    // (older than the text) and the pending edit is re-applied.
    woke.recv_timeout(Duration::from_secs(5)).unwrap();
    for p in service.results() {
        assert_eq!(p.version, mid_version);
        doc.parsed(p.version, p.tree, p.injections);
    }
    service.edit(1, b.version(), c2, b.rope().clone());
    woke.recv_timeout(Duration::from_secs(5)).unwrap();
    for p in service.results() {
        doc.parsed(p.version, p.tree, p.injections);
    }
    assert_eq!(
        doc.highlight_lines(&b.rope(), all.clone()),
        fresh.highlight_lines(&b.rope(), all)
    );
    // An out-of-date parse is refused.
    let stale = SyntaxDoc::new(g, &Languages::none(), &Rope::from_str("fn x() {}"))
        .tree
        .clone()
        .unwrap();
    assert!(!doc.parsed(0, stale, Vec::new()));
}

// Injections (D-080). The Rust profile ships the same query.
const RUST_INJECTIONS: &str = r#"
((macro_invocation (token_tree) @injection.content)
 (#set! injection.language "rust")
 (#set! injection.include-children))
((line_comment doc: (doc_comment) @injection.content)
 (#set! injection.language "markdown")
 (#set! injection.combined))
((block_comment doc: (doc_comment) @injection.content)
 (#set! injection.language "markdown"))
"#;

fn languages() -> (Arc<Grammar>, Languages) {
    let rust = Arc::new(
        Arc::try_unwrap(rust())
            .ok()
            .unwrap()
            .with_injections(RUST_INJECTIONS)
            .unwrap(),
    );
    let md = Arc::new(
        Grammar::new(
            "markdown",
            tree_sitter_md::LANGUAGE.into(),
            tree_sitter_md::HIGHLIGHT_QUERY_BLOCK,
        )
        .unwrap()
        .with_injections(&tree_sitter_md::INJECTION_QUERY_BLOCK.replace(
            r#"(#set! injection.language "markdown_inline"))"#,
            r#"(#set! injection.language "markdown_inline")
 (#set! injection.include-unnamed-children))"#,
        ))
        .unwrap(),
    );
    let inline = Arc::new(
        Grammar::new(
            "markdown_inline",
            tree_sitter_md::INLINE_LANGUAGE.into(),
            tree_sitter_md::HIGHLIGHT_QUERY_INLINE,
        )
        .unwrap(),
    );
    let r = rust.clone();
    let langs = Languages::new(move |name| match name {
        "rust" | "rs" => Some(r.clone()),
        "markdown" => Some(md.clone()),
        "markdown_inline" => Some(inline.clone()),
        _ => None,
    });
    (rust, langs)
}

/// (text, grammar name, capture) for every injected span on `row`.
fn injected(doc: &SyntaxDoc, rope: &Rope, row: usize) -> Vec<(String, String, String)> {
    let line = rope.line(row).to_string();
    doc.highlight_layers(rope, row..row + 1)
        .into_iter()
        .skip(1)
        .flat_map(|l| {
            let names = l.grammar.capture_names().to_vec();
            let g = l.grammar.name.to_string();
            l.rows[0]
                .iter()
                .map(|s| {
                    (
                        line[s.bytes.clone()].to_string(),
                        g.clone(),
                        names[s.capture as usize].to_string(),
                    )
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn doc_comments_are_markdown_and_macros_are_code() {
    let (rust, langs) = languages();
    let src = "/// Uses **bold** and `code`.\n/// # Heading\nfn x() {\n    println!(\"{}\", total(1));\n}\n\n/// Another block.\nfn y() {}\n";
    let rope = Rope::from_str(src);
    let doc = SyntaxDoc::new(rust, &langs, &rope);
    // Two doc blocks (rows 0–1 and 6) are separate Markdown documents.
    let md: Vec<_> = doc
        .injections()
        .iter()
        .filter(|i| i.grammar.name == "markdown")
        .map(|i| (i.ranges.len(), i.ranges[0].start_point.row))
        .collect();
    assert_eq!(md, vec![(2, 0), (1, 6)], "combined per block");
    let row0 = injected(&doc, &rope, 0);
    assert!(
        row0.contains(&(
            "**bold**".into(),
            "markdown_inline".into(),
            "text.strong".into()
        )) || row0
            .iter()
            .any(|(t, g, c)| t.contains("bold") && g == "markdown_inline" && c == "text.strong"),
        "{row0:?}"
    );
    assert!(
        row0.iter()
            .any(|(t, _, c)| t.contains("code") && c == "text.literal"),
        "{row0:?}"
    );
    // Only the doc text: never the `///` marker.
    assert!(row0.iter().all(|(t, _, _)| !t.contains("///")), "{row0:?}");
    let row1 = injected(&doc, &rope, 1);
    assert!(
        row1.iter()
            .any(|(t, _, c)| t.contains("Heading") && c == "text.title"),
        "{row1:?}"
    );
    // Code inside a macro call is parsed as Rust.
    let row3 = injected(&doc, &rope, 3);
    assert!(
        row3.iter()
            .any(|(t, g, c)| t == "total" && g == "rust" && c.starts_with("function")),
        "{row3:?}"
    );
}

#[test]
fn edits_keep_injections_like_a_fresh_parse() {
    let (rust, langs) = languages();
    let mut b = oxide_text::Buffer::new(
        "/// Plain text.\n/// More.\nfn x() {\n    vec![a(1)];\n}\n\n/// Far away.\nfn z() {}\n",
    );
    b.track_changes();
    let mut doc = SyntaxDoc::new(rust.clone(), &langs, &b.rope());
    let far = |doc: &SyntaxDoc| {
        doc.injections()
            .iter()
            .find(|i| i.ranges[0].start_point.row == 6)
            .map(|i| i.tree.root_node().id())
    };
    let before = far(&doc);
    // Make a word bold, open a code span, and type in the macro.
    for (row, col, text) in [
        (0, 4, "**"),
        (0, 15, "**"),
        (1, 4, "`x` "),
        (3, 9, "b(2), "),
    ] {
        b.set_caret(b.line_col_to_char(row, col), false);
        b.insert(text);
        doc.edit(&b.take_changes(), &b.rope());
    }
    let fresh = SyntaxDoc::new(rust, &langs, &b.rope());
    for row in 0..b.line_count() {
        assert_eq!(
            injected(&doc, &b.rope(), row),
            injected(&fresh, &b.rope(), row),
            "row {row}: {:?}",
            b.rope().line(row).to_string()
        );
    }
    assert!(
        injected(&doc, &b.rope(), 0)
            .iter()
            .any(|(_, _, c)| c == "text.strong")
    );
    // The untouched block kept its tree.
    assert_eq!(far(&doc), before, "not re-parsed");
    // Move every layer down two rows (lazily), then edit inside the moved
    // far block: its pending move is applied first.
    b.set_caret(0, false);
    b.insert("\n\n");
    doc.edit(&b.take_changes(), &b.rope());
    let row = (0..b.line_count())
        .find(|&r| b.rope().line(r).to_string().contains("Far away"))
        .unwrap();
    b.set_caret(b.line_col_to_char(row, 4), false);
    b.insert("*very* ");
    doc.edit(&b.take_changes(), &b.rope());
    let fresh = SyntaxDoc::new(doc.grammar.clone(), &langs, &b.rope());
    for row in 0..b.line_count() {
        assert_eq!(
            injected(&doc, &b.rope(), row),
            injected(&fresh, &b.rope(), row),
            "after moves, row {row}: {:?}",
            b.rope().line(row).to_string()
        );
    }
    assert!(
        injected(&doc, &b.rope(), row)
            .iter()
            .any(|(t, _, c)| t.contains("very") && c == "text.emphasis"),
        "{:?}",
        injected(&doc, &b.rope(), row)
    );
}

#[test]
fn measure_injections() {
    let (rust, langs) = languages();
    let base = include_str!("lib.rs");
    for &target_lines in &[10_000usize, 100_000] {
        let mut text = String::new();
        while text.lines().count() < target_lines {
            text.push_str(base);
        }
        let mut b = oxide_text::Buffer::new(&text);
        b.track_changes();
        let t = Instant::now();
        let plain = SyntaxDoc::new(rust.clone(), &Languages::none(), &b.rope());
        let plain_ms = t.elapsed().as_secs_f64() * 1e3;
        drop(plain);
        let t = Instant::now();
        let mut doc = SyntaxDoc::new(rust.clone(), &langs, &b.rope());
        let parse_ms = t.elapsed().as_secs_f64() * 1e3;
        let count = doc.injections().len();
        // Type into a doc comment in the middle, five times.
        let mid = (b.line_count() / 2..b.line_count())
            .find(|&r| b.rope().line(r).to_string().trim_start().starts_with("///"))
            .unwrap();
        let col = b.line_len(mid);
        b.set_caret(b.line_col_to_char(mid, col), false);
        let mut edit_ms = Vec::new();
        for _ in 0..5 {
            b.insert("x");
            let t = Instant::now();
            doc.edit(&b.take_changes(), &b.rope());
            edit_ms.push(t.elapsed().as_secs_f64() * 1e3);
        }
        // The UI side shifts every layer after a local edit near the top.
        let mut layers_copy = doc.injections().to_vec();
        let e = InputEdit {
            start_byte: 10,
            old_end_byte: 10,
            new_end_byte: 11,
            start_position: Point { row: 0, column: 10 },
            old_end_position: Point { row: 0, column: 10 },
            new_end_position: Point { row: 0, column: 11 },
        };
        let t = Instant::now();
        for i in &mut layers_copy {
            i.edit(&e);
        }
        let shift_ms = t.elapsed().as_secs_f64() * 1e3;
        eprintln!(
            "  shifting {} layers on the UI thread: {shift_ms:.2} ms",
            layers_copy.len()
        );
        let t = Instant::now();
        let layers = doc.highlight_layers(&b.rope(), mid..mid + 60);
        let view_ms = t.elapsed().as_secs_f64() * 1e3;
        let max_edit = edit_ms.iter().cloned().fold(0.0, f64::max);
        eprintln!(
            "{:>7} lines: parse {plain_ms:6.1} ms, with {count} injections {parse_ms:6.1} ms · keystroke max {max_edit:5.2} ms · highlight 60 rows {view_ms:5.2} ms ({} layers)",
            b.line_count(),
            layers.len()
        );
        if !cfg!(debug_assertions) {
            assert!(max_edit < 50.0 && view_ms < 20.0);
        }
    }
}

/// (layer grammar, row, text, capture) for every injected span.
fn all_injected(
    layers: Vec<Layer>,
    rope: &Rope,
    first: usize,
) -> Vec<(String, usize, String, String)> {
    let mut out = Vec::new();
    for l in layers.into_iter().skip(1) {
        let names = l.grammar.capture_names().to_vec();
        for (i, row) in l.rows.iter().enumerate() {
            let line = rope.line(first + i).to_string();
            for s in row {
                out.push((
                    l.grammar.name.to_string(),
                    first + i,
                    line[s.bytes.clone()].to_string(),
                    names[s.capture as usize].to_string(),
                ));
            }
        }
    }
    out.sort();
    out
}

#[test]
fn the_ui_side_keeps_injections_aligned_while_parses_are_in_flight() {
    use std::sync::mpsc::channel;
    use std::time::Duration;
    let (rust, langs) = languages();
    let (woke_tx, woke) = channel();
    let service = SyntaxService::new(langs.clone(), move || {
        let _ = woke_tx.send(());
    });
    let mut b = oxide_text::Buffer::new(
        "/// Some *docs*.\nfn a() {\n    vec![b(1)];\n}\n/// More `code`.\nfn c() {}\n",
    );
    b.track_changes();
    let mut doc = DocSyntax::new(rust.clone(), langs.clone());
    let (tree, injections) = doc
        .parse_now(&b.rope(), b.version(), std::time::Duration::from_secs(10))
        .unwrap();
    service.adopt(1, rust.clone(), tree, injections);
    woke.recv_timeout(Duration::from_secs(5)).unwrap(); // the adopt
    assert!(service.results().is_empty());
    // Edits before, inside and between layers, applied locally first.
    let mut versions = Vec::new();
    for (row, col, text) in [(0, 0, "\n"), (1, 9, "**"), (3, 9, "x, "), (2, 0, "// ")] {
        b.set_caret(b.line_col_to_char(row, col), false);
        b.insert(text);
        let c = b.take_changes();
        doc.edited(b.version(), &c);
        versions.push((b.version(), c, b.rope().clone()));
    }
    let all = 0..b.line_count();
    let fresh = SyntaxDoc::new(rust, &langs, &b.rope());
    let want = all_injected(fresh.highlight_layers(&b.rope(), all.clone()), &b.rope(), 0);
    // Before any parse returns, moved layers already match a fresh parse.
    // (The row typed into shows the edited old tree until its re-parse.)
    let moved = |v: Vec<(String, usize, String, String)>| -> Vec<_> {
        v.into_iter().filter(|(_, row, _, _)| *row != 3).collect()
    };
    assert_eq!(
        moved(all_injected(
            doc.highlight_layers(&b.rope(), all.clone()),
            &b.rope(),
            0
        )),
        moved(want.clone())
    );
    // Then the parses arrive, one per edit, older than the text. With all
    // but the last in, the macro (row 3) is only moved by the pending edit
    // (row 2): it matches too.
    let n = versions.len();
    for (k, (v, c, rope)) in versions.into_iter().enumerate() {
        service.edit(1, v, c, rope);
        woke.recv_timeout(Duration::from_secs(5)).unwrap();
        for p in service.results() {
            doc.parsed(p.version, p.tree, p.injections);
        }
        if k == n - 2 {
            let rows = |v: Vec<(String, usize, String, String)>| -> Vec<_> {
                v.into_iter().filter(|(_, row, _, _)| *row == 3).collect()
            };
            assert_eq!(
                rows(all_injected(
                    doc.highlight_layers(&b.rope(), all.clone()),
                    &b.rope(),
                    0
                )),
                rows(want.clone()),
                "one parse behind"
            );
        }
    }
    assert_eq!(
        all_injected(doc.highlight_layers(&b.rope(), all.clone()), &b.rope(), 0),
        want
    );
    assert!(
        want.iter().any(|(g, _, t, c)| g == "markdown_inline"
            && t.contains("docs")
            && c == "text.emphasis")
    );
}

#[test]
fn a_parse_within_a_budget_gives_up_when_it_runs_out() {
    let (_, langs) = languages();
    let md = langs.get("markdown").unwrap();
    // Markdown with many paragraphs: each is an inline layer.
    let text = "Some *text* with `code` and a [link](x).\n\n".repeat(2_000);
    let rope = Rope::from_str(&text);
    let t = Instant::now();
    assert!(
        SyntaxDoc::new_within(
            md.clone(),
            &langs,
            &rope,
            std::time::Duration::from_millis(2)
        )
        .is_none(),
        "too slow for 2 ms"
    );
    assert!(
        t.elapsed() < std::time::Duration::from_millis(50),
        "{:?}",
        t.elapsed()
    );
    let small = Rope::from_str("# Title\n\nSome *text*.\n");
    let doc = SyntaxDoc::new_within(md, &langs, &small, std::time::Duration::from_secs(5))
        .expect("quick");
    assert!(!doc.injections().is_empty(), "with its inline layers");
}

#[test]
fn blocks_that_fold_start_on_the_lines_asked() {
    let g = Arc::new(
        Arc::try_unwrap(rust())
            .ok()
            .unwrap()
            .with_scopes(&["function_item", "impl_item"]),
    );
    let src = "impl A {\n    fn a() {\n        1;\n    }\n    fn b() {}\n}\nfn c() {\n    2;\n}\n";
    let rope = Rope::from_str(src);
    let doc = SyntaxDoc::new(g, &Languages::none(), &rope);
    let tree = doc.tree.as_ref().unwrap();
    assert_eq!(
        blocks_in(doc.grammar(), tree, &rope, 0..rope.len_lines()),
        [(0, 5), (1, 3), (6, 8)],
        "one-line `fn b` doesn't fold"
    );
    assert_eq!(blocks_in(doc.grammar(), tree, &rope, 1..2), [(1, 3)]);
    assert_eq!(blocks_in(doc.grammar(), tree, &rope, 4..6), []);
}

#[test]
fn folds_from_bodies_and_runs_of_comments_and_imports() {
    let g = Arc::new(
        Arc::try_unwrap(rust())
            .ok()
            .unwrap()
            .with_scopes(&["function_item"])
            .with_folds(&["block_comment"], &["use_declaration", "line_comment"]),
    );
    let src = "use a::b;\nuse c::d;\n\n// one\n// two\n\n// alone\n/* x\n   y */\nfn f(\n    a: u8,\n) {\n    1;\n}\n";
    let rope = Rope::from_str(src);
    let doc = SyntaxDoc::new(g, &Languages::none(), &rope);
    let tree = doc.tree.as_ref().unwrap();
    assert_eq!(
        blocks_in(doc.grammar(), tree, &rope, 0..rope.len_lines()),
        [(0, 1), (3, 4), (7, 8), (11, 13)],
        "the imports, two comments (not the one alone after a blank line), the block comment, fn f from its `{{`"
    );
}

#[test]
fn doc_comments_by_line_prefix_and_block() {
    let g = Arc::try_unwrap(rust())
        .ok()
        .unwrap()
        .with_doc_comments(&["///", "//!"])
        .with_doc_block_comments(&[("/**", "*/"), ("/*!", "*/")]);
    let src = "/// One.\n/// Two.\n//// not docs\nfn a() {}\n/**\n * A **route**.\n *\n * More.\n */\nfn b() {}\n/** Short. */\n/***/\n";
    let rope = Rope::from_str(src);
    let blocks = g.doc_blocks_in(&rope, 0..rope.len_lines());
    assert_eq!(
        blocks,
        [
            (0, 1, "One.\nTwo.\n".to_string()),
            (4, 8, "A **route**.\n\nMore.\n".to_string()),
            (10, 10, "Short.\n".to_string()),
        ]
    );
    // From inside a block: the whole of it.
    assert_eq!(g.doc_blocks_in(&rope, 6..7)[0].0, 4);
}

/// Extend Selection's steps (D-251): the identifier, then its call's
/// arguments inside the brackets, the brackets with them, the call, …
#[test]
fn selection_ranges_grow_through_brackets_and_nodes() {
    let src = "fn main() {\n    let x = f(alpha, beta);\n}\n";
    let rope = Rope::from_str(src);
    let doc = SyntaxDoc::new(rust(), &Languages::none(), &rope);
    let at = src.find("alpha").unwrap() + 2;
    let steps: Vec<&str> = selection_ranges(doc.tree.as_ref().unwrap(), at..at)
        .into_iter()
        .map(|r| &src[r])
        .collect();
    assert_eq!(steps[0], "alpha");
    assert_eq!(steps[1], "alpha, beta", "inside the brackets");
    assert_eq!(steps[2], "(alpha, beta)");
    assert_eq!(steps[3], "f(alpha, beta)");
    assert!(steps.contains(&"let x = f(alpha, beta);"));
    assert_eq!(*steps.last().unwrap(), src);
    // From a selection: only bigger ones.
    let r = src.find("alpha, beta").unwrap();
    let from = selection_ranges(doc.tree.as_ref().unwrap(), r..r + 11);
    assert_eq!(&src[from[0].clone()], "alpha, beta");
    assert_eq!(&src[from[1].clone()], "(alpha, beta)");
}

/// Move Statement's blocks (D-251): a statement and its neighbour, a
/// multi-line one whole from any of its lines, an item with its
/// attribute and doc comment, nothing past a block's first statement.
#[test]
fn statements_swap_with_their_siblings() {
    let src = "\
fn a() {
    let x = 1;
    let y = call(
        2,
    );
}

/// Docs.
#[test]
fn b() {}
";
    let rope = Rope::from_str(src);
    let doc = SyntaxDoc::new(rust(), &Languages::none(), &rope);
    let t = doc.tree.as_ref().unwrap();
    assert_eq!(statement_swap(t, &rope, 1, true), Some((1..=1, 2..=4)));
    assert_eq!(
        statement_swap(t, &rope, 3, false),
        Some((1..=1, 2..=4)),
        "from inside it"
    );
    assert_eq!(
        statement_swap(t, &rope, 1, false),
        None,
        "the block's first"
    );
    // The function with the item below it, docs and attribute included.
    assert_eq!(statement_swap(t, &rope, 0, true), Some((0..=5, 7..=9)));
    assert_eq!(statement_swap(t, &rope, 9, false), Some((0..=5, 7..=9)));
    assert_eq!(statement_swap(t, &rope, 6, true), None, "a blank line");
}

/// Highlighting a whole big document takes time in proportion to it:
/// each capture paints only the rows it covers (D-838). Painting every
/// capture into every row made 20,000 lines take minutes; the result is
/// what painting row by row gives.
#[test]
fn highlighting_many_rows_is_linear() {
    let src = "fn f() { let x = \"s\"; // c\n}\n".repeat(20_000);
    let rope = Rope::from_str(&src);
    let doc = SyntaxDoc::new(rust(), &Languages::none(), &rope);
    let t = Instant::now();
    let all = doc.highlight_lines(&rope, 0..rope.len_lines());
    assert!(t.elapsed().as_secs_f64() < 3.0, "{:?}", t.elapsed());
    for row in [0, 1, 5_000, 19_999] {
        assert_eq!(
            all[row],
            doc.highlight_lines(&rope, row..row + 1)[0],
            "row {row}"
        );
    }
    assert!(!all[0].is_empty());
}

/// An annotator's tokens (D-1797046249): brackets in code, in order, and
/// none from inside strings or comments.
#[test]
fn leaves_of_finds_code_brackets_only() {
    let src = "fn a(x: [u8; 2]) { let s = \"(\"; /* { */ b(x[0]); }\n";
    let doc = SyntaxDoc::new(rust(), &Languages::none(), &Rope::from_str(src));
    let tree = doc.tree().unwrap();
    let kinds = ["(", ")", "[", "]", "{", "}"];
    let got: String = leaves_of(tree, &kinds)
        .into_iter()
        .map(|(r, k)| {
            assert_eq!(&src[r], k);
            k
        })
        .collect();
    assert_eq!(got, "([]){([])}");
    assert!(leaves_of(tree, &[]).is_empty());
}

/// A tree is fresh only while no edit waits for its re-parse.
#[test]
fn fresh_tree_waits_for_the_reparse() {
    let rust = rust();
    let mut b = oxide_text::Buffer::new("fn a() {}\n");
    b.track_changes();
    let mut doc = DocSyntax::new(rust.clone(), Languages::none());
    assert!(doc.fresh_tree().is_none());
    let (tree, injections) = doc
        .parse_now(&b.rope(), b.version(), std::time::Duration::from_secs(10))
        .unwrap();
    doc.parsed(b.version(), tree, injections);
    assert_eq!(doc.fresh_tree().map(|(_, v)| v), Some(b.version()));
    b.set_caret(b.line_col_to_char(0, 8), false);
    b.insert("()");
    let c = b.take_changes();
    doc.edited(b.version(), &c);
    assert!(doc.fresh_tree().is_none());
    let reparsed = SyntaxDoc::new(rust, &Languages::none(), &b.rope());
    doc.parsed(b.version(), reparsed.tree().unwrap().clone(), Vec::new());
    let (tree, v) = doc.fresh_tree().unwrap();
    assert_eq!(v, b.version());
    assert_eq!(leaves_of(&tree, &["("]).len(), 2);
}
