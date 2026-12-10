use std::io::Cursor;
use std::time::{Duration, Instant};

use super::*;

#[test]
fn framing_round_trips() {
    let mut buf = Vec::new();
    let a = json!({ "jsonrpc": "2.0", "method": "x", "params": { "s": "héllo 🦀" } });
    let b = json!({ "jsonrpc": "2.0", "id": 7, "result": null });
    write_message(&mut buf, &a).unwrap();
    write_message(&mut buf, &b).unwrap();
    let mut r = Cursor::new(buf);
    assert_eq!(read_message(&mut r).unwrap(), Some(a));
    assert_eq!(read_message(&mut r).unwrap(), Some(b));
    assert_eq!(read_message(&mut r).unwrap(), None);
}

/// Snippet edits (D-600): their text plain, and the final tab stop's
/// place in the document as edited, after edits before it.
#[test]
fn snippet_edits_give_their_cursor() {
    let r = |l0: u32, c0: u32, l1: u32, c1: u32| json!({ "start": { "line": l0, "character": c0 }, "end": { "line": l1, "character": c1 } });
    // rust-analyzer's Extract into variable on `foo(5)`'s `5` (line 2).
    let e = workspace_edit(&json!({ "documentChanges": [{
        "textDocument": { "uri": "file:///a.rs", "version": 3 },
        "edits": [
            { "range": r(2, 4, 2, 4), "newText": "let ${0:var_name} = 5;\n    ", "insertTextFormat": 2 },
            { "range": r(2, 8, 2, 9), "newText": "var_name" },
        ],
    }] }));
    let FileChange::Edit { edits, .. } = &e.changes[0] else {
        panic!()
    };
    assert_eq!(edits[0].1, "let var_name = 5;\n    ");
    let (uri, at) = e.cursor.clone().unwrap();
    assert_eq!(uri, "file:///a.rs");
    assert_eq!(
        (at.start.line, at.start.character, at.end.character),
        (2, 8, 16)
    );
    // An edit before it on its line moves it; LSP 3.18's form.
    let e = workspace_edit(&json!({ "changes": { "file:///b.rs": [
        { "range": r(0, 0, 0, 3), "newText": "abcdef" },
        { "range": r(0, 5, 0, 5), "snippet": { "kind": "snippet", "value": "x$0y" } },
        { "range": r(1, 0, 1, 0), "newText": "z" },
    ] } }));
    let at = e.cursor.unwrap().1;
    assert_eq!(
        (at.start.line, at.start.character),
        (0, 9),
        "5 + 3 more + `x`"
    );
    // Lines added before it move it down.
    let e = workspace_edit(&json!({ "changes": { "file:///c.rs": [
        { "range": r(4, 2, 4, 2), "newText": "$0", "insertTextFormat": 2 },
        { "range": r(1, 0, 1, 0), "newText": "a\nb\n" },
    ] } }));
    assert_eq!(
        e.cursor.unwrap().1.start,
        Position {
            line: 6,
            character: 2
        }
    );
    // Escapes, choices, the first stop without `$0`; plain edits: none.
    assert_eq!(
        expand_snippet("a\\$b ${1|one,two|} ${2:c}"),
        ("a$b one c".into(), 4..7)
    );
    assert_eq!(
        expand_snippet("fn ${1:name}() {}"),
        ("fn name() {}".into(), 3..7)
    );
    assert!(
        workspace_edit(&json!({ "changes": { "file:///d.rs": [
        { "range": r(0, 0, 0, 0), "newText": "$0" },
    ] } }))
        .cursor
        .is_none()
    );
}

/// Tags (unused, deprecated) and the page explaining a problem (D-598).
#[test]
fn diagnostics_decode_tags_and_explanations() {
    let r = json!({ "start": { "line": 1, "character": 0 }, "end": { "line": 3, "character": 1 } });
    let d = diagnostic(&json!({
        "range": r, "severity": 4, "message": "code is inactive due to #[cfg] directives",
        "code": "inactive-code", "tags": [1],
        "codeDescription": { "href": "https://example.com/inactive" },
    }));
    assert!(d.unnecessary && !d.deprecated);
    assert_eq!(d.href.as_deref(), Some("https://example.com/inactive"));
    let d = diagnostic(&json!({ "range": r, "message": "old", "tags": [2] }));
    assert!(d.deprecated && !d.unnecessary && d.href.is_none());
    let d = diagnostic(&json!({ "range": r, "message": "plain" }));
    assert!(!d.deprecated && !d.unnecessary);
}

/// The places a problem involves (S21): each with its file and label; a
/// place in a URI that isn't a file is left out.
#[test]
fn diagnostics_decode_related_places() {
    let r =
        json!({ "start": { "line": 2, "character": 12 }, "end": { "line": 2, "character": 14 } });
    let d = diagnostic(&json!({
        "range": r, "severity": 1, "message": "cannot borrow `v` as mutable",
        "relatedInformation": [
            { "location": { "uri": "file:///p/src/main.rs", "range": r },
              "message": "immutable borrow occurs here" },
            { "location": { "uri": "untitled:x", "range": r }, "message": "elsewhere" },
        ],
    }));
    assert_eq!(d.related.len(), 1);
    assert_eq!(d.related[0].path, std::path::Path::new("/p/src/main.rs"));
    assert_eq!(d.related[0].range.start.character, 12);
    assert_eq!(d.related[0].message, "immutable borrow occurs here");
    assert!(
        diagnostic(&json!({ "range": r, "message": "m" }))
            .related
            .is_empty()
    );
}

#[test]
fn completion_results_decode_lists_and_edits() {
    let result = json!({
        "isIncomplete": false,
        "items": [
            { "label": "list", "kind": 2, "detail": "fn(&self, &ListQuery) -> Vec<Todo>", "sortText": "7fffffff",
              "textEdit": { "range": { "start": { "line": 3, "character": 10 }, "end": { "line": 3, "character": 12 } }, "newText": "list" } },
            { "label": "clone", "insertText": "clone()" },
        ],
    });
    let items = completion_items(&result);
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].insert, "list");
    assert_eq!(items[0].kind, Some(2));
    assert_eq!(
        items[0].replace.unwrap().start,
        Position {
            line: 3,
            character: 10
        }
    );
    assert_eq!(items[1].insert, "clone()");
    assert_eq!(items[1].sort_text, "clone", "defaults to the label");
    // A bare array is a valid result too.
    assert_eq!(completion_items(&json!([{ "label": "x" }])).len(), 1);
}

#[test]
fn semantic_tokens_decode_relative_positions() {
    // (Δline, Δstart, length, type, modifiers): the start is relative only
    // on the same line.
    let data = [0, 4, 3, 1, 0, 0, 5, 2, 2, 1, 2, 3, 4, 0, 3];
    let t = decode_semantic_tokens(&data);
    let pos: Vec<_> = t
        .iter()
        .map(|t| (t.line, t.start, t.length, t.ty, t.mods))
        .collect();
    assert_eq!(pos, vec![(0, 4, 3, 1, 0), (0, 9, 2, 2, 1), (2, 3, 4, 0, 3)]);
}

#[test]
fn goto_results_decode_locations_and_links() {
    let loc = json!({ "uri": "file:///a.rs", "range": { "start": { "line": 1, "character": 2 }, "end": { "line": 1, "character": 5 } } });
    let link = json!({
        "targetUri": "file:///b.rs",
        "targetRange": { "start": { "line": 0, "character": 0 }, "end": { "line": 9, "character": 1 } },
        "targetSelectionRange": { "start": { "line": 3, "character": 7 }, "end": { "line": 3, "character": 10 } },
    });
    assert_eq!(locations(&loc)[0].range.start.character, 2);
    let l = locations(&json!([link]));
    assert_eq!(
        (
            l[0].uri.as_str(),
            l[0].range.start.line,
            l[0].range.start.character
        ),
        ("file:///b.rs", 3, 7),
        "the name, not the whole item"
    );
    assert!(locations(&Value::Null).is_empty());
}

#[test]
fn hover_contents_become_markdown() {
    let md = json!({ "kind": "markdown", "value": "```rust\nfn f()\n```\n\nDocs." });
    assert_eq!(
        hover_markdown(&md).unwrap(),
        "```rust\nfn f()\n```\n\nDocs."
    );
    let marked = json!([{ "language": "rust", "value": "struct S" }, "Plain"]);
    assert_eq!(
        hover_markdown(&marked).unwrap(),
        "```rust\nstruct S\n```\n\nPlain"
    );
    assert_eq!(hover_markdown(&json!("")), None);
}

#[test]
fn signatures_decode_parameter_ranges() {
    let v = json!({
        "signatures": [
            { "label": "fn other()", "parameters": [] },
            {
                "label": "fn route(self, path: &str, r: R) -> Self",
                "parameters": [{ "label": [9, 13] }, { "label": "path: &str" }, { "label": "r: R" }],
                "activeParameter": 1,
                "documentation": { "kind": "markdown", "value": "Adds a route." },
            },
        ],
        "activeSignature": 1,
    });
    let s = signatures(&v);
    assert_eq!(
        s[0].label, "fn route(self, path: &str, r: R) -> Self",
        "active first"
    );
    let parts: Vec<&str> = s[0].params.iter().map(|r| &s[0].label[r.clone()]).collect();
    assert_eq!(parts, ["self", "path: &str", "r: R"]);
    assert_eq!(s[0].active, Some(1));
    assert_eq!(s[0].documentation.as_deref(), Some("Adds a route."));
    assert!(signatures(&Value::Null).is_empty());
}

#[test]
fn workspace_edits_and_code_actions_decode() {
    let r = json!({ "start": { "line": 1, "character": 2 }, "end": { "line": 1, "character": 4 } });
    let doc = json!({ "documentChanges": [
        { "textDocument": { "uri": "file:///a.rs", "version": 3 }, "edits": [{ "range": r, "newText": "x" }] },
        { "kind": "create", "uri": "file:///b.rs", "options": { "ignoreIfExists": true } },
    ] });
    let e = workspace_edit(&doc);
    assert!(!e.unsupported);
    assert_eq!(e.changes.len(), 2);
    assert!(
        matches!(&e.changes[0], FileChange::Edit { version: Some(3), edits, .. } if edits[0].1 == "x")
    );
    assert!(matches!(
        &e.changes[1],
        FileChange::Create {
            ignore_if_exists: true,
            overwrite: false,
            ..
        }
    ));
    // The older map form: no versions.
    let e =
        workspace_edit(&json!({ "changes": { "file:///a.rs": [{ "range": r, "newText": "" }] } }));
    assert!(matches!(
        &e.changes[0],
        FileChange::Edit { version: None, .. }
    ));
    // Renames and deletes aren't done: flagged, not dropped silently.
    let e = workspace_edit(&json!({ "documentChanges": [
        { "kind": "rename", "oldUri": "file:///a.rs", "newUri": "file:///c.rs" },
    ] }));
    assert!(e.unsupported);
    // A bare command is skipped; a lazy action has no edit yet.
    assert!(
        code_action(&json!({ "title": "Run", "command": "rust-analyzer.runSingle" })).is_none()
    );
    let a =
        code_action(&json!({ "title": "Fix", "kind": "quickfix", "isPreferred": true, "data": 1 }))
            .unwrap();
    assert!(a.preferred && a.edit.is_none());
    assert_eq!(a.raw["data"], 1);
    let d = code_action(&json!({ "title": "No", "disabled": { "reason": "not here" } })).unwrap();
    assert_eq!(d.disabled.as_deref(), Some("not here"));
}

#[test]
fn uris_round_trip_to_paths() {
    let p = Path::new("/tmp/My Project/src/naïve.rs");
    assert_eq!(uri_to_path(&path_to_uri(p)).as_deref(), Some(p));
    assert_eq!(uri_to_path("untitled:1"), None);
}

#[test]
fn uris_are_percent_encoded() {
    assert_eq!(
        path_to_uri(Path::new("/a/b c/ü.rs")),
        "file:///a/b%20c/%C3%BC.rs"
    );
}

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/axum-service")
        .canonicalize()
        .unwrap()
}

/// End to end against the real rust-analyzer on the Axum fixture. Skipped
/// when `rust-analyzer` isn't installed.
#[test]
fn rust_analyzer_diagnostics_and_completion() {
    if !available("rust-analyzer") {
        eprintln!("rust-analyzer not found: skipped");
        return;
    }
    let root = fixture();
    let file = root.join("src/routes/todos.rs");
    let text = std::fs::read_to_string(&file).unwrap();
    let uri = path_to_uri(&file);
    let settings = json!({
        "cachePriming": { "enable": true },
        "checkOnSave": false,
        "workspace": { "symbol": { "search": { "kind": "all_symbols" } } },
    });
    let client = LspClient::spawn("rust-analyzer", &root, settings, || {}).unwrap();
    client.did_open(&uri, "rust", 0, &text);

    let wait_for = |secs: u64, pred: &mut dyn FnMut(&LspEvent) -> bool| -> Option<LspEvent> {
        let deadline = Instant::now() + Duration::from_secs(secs);
        while Instant::now() < deadline {
            for e in client.events() {
                if pred(&e) {
                    return Some(e);
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    };
    let wait = |pred: &mut dyn FnMut(&LspEvent) -> bool| wait_for(120, pred);
    let mut legend = None;
    assert!(
        wait(&mut |e| {
            if let LspEvent::Initialized {
                semantic_legend, ..
            } = e
            {
                legend = semantic_legend.clone();
            }
            matches!(
                e,
                LspEvent::Status {
                    quiescent: true,
                    ..
                }
            )
        })
        .is_some(),
        "server became quiescent"
    );

    // Workspace symbols: a struct and a function, with locations.
    let sent = Instant::now();
    let id = client.workspace_symbols("Todo");
    let Some(LspEvent::WorkspaceSymbols { symbols, .. }) =
        wait(&mut |e| matches!(e, LspEvent::WorkspaceSymbols { id: i, .. } if *i == id))
    else {
        panic!("workspace symbols answered");
    };
    let todo = symbols
        .iter()
        .find(|s| s.name == "Todo" && s.kind == 23)
        .unwrap_or_else(|| panic!("struct Todo: {symbols:?}"));
    assert!(todo.uri.ends_with("models.rs"), "{todo:?}");
    assert!(todo.range.is_some());
    let id = client.workspace_symbols("router");
    let Some(LspEvent::WorkspaceSymbols { symbols, ms, .. }) =
        wait(&mut |e| matches!(e, LspEvent::WorkspaceSymbols { id: i, .. } if *i == id))
    else {
        panic!("workspace symbols answered");
    };
    assert!(
        symbols.iter().any(|s| s.name == "router" && s.kind == 12),
        "functions too: {symbols:?}"
    );
    eprintln!(
        "workspace symbols: {} for `router` in {ms:.1} ms (first {:.1} ms)",
        symbols.len(),
        sent.elapsed().as_secs_f32() * 1000.0
    );

    // Go to definition: a type alias used here, defined in another file.
    let row = text
        .lines()
        .position(|l| l.starts_with("async fn fetch"))
        .unwrap();
    let col = text.lines().nth(row).unwrap().find("AppResult").unwrap() as u32;
    let id = client.goto(Goto::Definition, &uri, (row as u32, col + 2));
    let Some(LspEvent::Locations { locations, ms, .. }) =
        wait(&mut |e| matches!(e, LspEvent::Locations { id: i, .. } if *i == id))
    else {
        panic!("definition answered");
    };
    assert_eq!(locations.len(), 1, "{locations:?}");
    assert!(locations[0].uri.ends_with("error.rs"), "{locations:?}");
    eprintln!("definition in {ms:.1} ms");

    // A lookup in a file that was never opened (where a hover popup's
    // names are resolved): `AppError` in `error.rs`'s alias.
    let error_rs = root.join("src/error.rs");
    let err_text = std::fs::read_to_string(&error_rs).unwrap();
    let (erow, eline) = err_text
        .lines()
        .enumerate()
        .find(|(_, l)| l.starts_with("pub type AppResult"))
        .unwrap();
    let ecol = eline.rfind("AppError").unwrap() as u32;
    let id = client.goto(
        Goto::Definition,
        &path_to_uri(&error_rs),
        (erow as u32, ecol + 1),
    );
    let Some(LspEvent::Locations { locations, .. }) =
        wait(&mut |e| matches!(e, LspEvent::Locations { id: i, .. } if *i == id))
    else {
        panic!("definition answered");
    };
    assert!(
        locations
            .first()
            .is_some_and(|l| l.uri.ends_with("error.rs") && l.range.start.line < erow as u32),
        "AppError's enum, above the alias: {locations:?}"
    );

    // The maintainer's case: `StatusCode` next to `NOT_FOUND` in the user's code
    // resolves to `http`'s struct (the constant itself is declared by a
    // macro, with no `StatusCode` near it).
    let (srow, sline) = err_text
        .lines()
        .enumerate()
        .find(|(_, l)| l.contains("StatusCode::NOT_FOUND"))
        .unwrap();
    let scol = sline.find("StatusCode::NOT_FOUND").unwrap() as u32;
    let id = client.goto(
        Goto::Definition,
        &path_to_uri(&error_rs),
        (srow as u32, scol + 2),
    );
    let Some(LspEvent::Locations { locations, .. }) =
        wait(&mut |e| matches!(e, LspEvent::Locations { id: i, .. } if *i == id))
    else {
        panic!("definition answered");
    };
    assert!(
        locations
            .first()
            .is_some_and(|l| l.uri.contains("/http-") && l.uri.ends_with("status.rs")),
        "http's StatusCode: {locations:?}"
    );

    // Signature help inside `.route("/", get(...))`, after the comma: the
    // second parameter is the active one.
    let (rrow, rline) = text
        .lines()
        .enumerate()
        .find(|(_, l)| l.contains(".route(\"/\", "))
        .unwrap();
    let rcol = (rline.find(".route(\"/\", ").unwrap() + ".route(\"/\", ".len()) as u32;
    let id = client.signature_help(&uri, (rrow as u32, rcol), Some(','), false);
    let Some(LspEvent::SignatureHelp { signatures, .. }) =
        wait(&mut |e| matches!(e, LspEvent::SignatureHelp { id: i, .. } if *i == id))
    else {
        panic!("signature help answered");
    };
    let sig = signatures.first().expect("a signature");
    assert!(sig.label.contains("route"), "{sig:?}");
    let active = sig.active.expect("an active parameter");
    eprintln!(
        "signature: {} (active: {})",
        sig.label,
        &sig.label[sig.params[active].clone()]
    );
    // (A method call's `self` isn't listed as a parameter.)
    assert!(sig.label[sig.params[active].clone()].starts_with("method_router"));

    // Hover: the alias's declaration as a Rust code block.
    let sent = Instant::now();
    let id = client.hover(&uri, (row as u32, col + 2));
    let Some(LspEvent::Hover { markdown, .. }) =
        wait(&mut |e| matches!(e, LspEvent::Hover { id: i, .. } if *i == id))
    else {
        panic!("hover answered");
    };
    let markdown = markdown.expect("hover text");
    assert!(
        markdown.contains("```rust") && markdown.contains("type AppResult"),
        "{markdown}"
    );
    eprintln!(
        "hover in {:.1} ms:\n{markdown}",
        sent.elapsed().as_secs_f32() * 1000.0
    );

    // Document highlights (D-586): the alias's uses in this file.
    let id = client.document_highlight(&uri, (row as u32, col + 2));
    let Some(LspEvent::DocumentHighlights { highlights, .. }) =
        wait(&mut |e| matches!(e, LspEvent::DocumentHighlights { id: i, .. } if *i == id))
    else {
        panic!("document highlight answered");
    };
    eprintln!("document highlights: {highlights:?}");
    assert!(!highlights.is_empty(), "uses of the alias");
    assert!(
        highlights.iter().any(|(r, _)| r.start.line == row as u32),
        "including the one asked about: {highlights:?}"
    );

    // Semantic tokens, decoded to absolute positions and named by the
    // legend.
    let legend = legend.expect("rust-analyzer offers semantic tokens");
    let sent = Instant::now();
    client.semantic_tokens(&uri, 0);
    let Some(LspEvent::SemanticTokens {
        tokens, version: 0, ..
    }) = wait(&mut |e| matches!(e, LspEvent::SemanticTokens { .. }))
    else {
        panic!("semantic tokens answered");
    };
    let line = |n: usize| text.lines().nth(n).unwrap();
    let at = |row: usize, word: &str| -> &str {
        let col = line(row).find(word).unwrap() as u32;
        let t = tokens
            .iter()
            .find(|t| t.line as usize == row && t.start == col)
            .unwrap_or_else(|| panic!("a token at {word}"));
        assert_eq!(t.length as usize, word.len());
        &legend.types[t.ty as usize]
    };
    let row = text
        .lines()
        .position(|l| l.starts_with("pub fn router"))
        .unwrap();
    assert_eq!(at(row, "router"), "function");
    assert_eq!(at(row, "Router"), "struct");
    assert_eq!(at(0, "axum"), "namespace");
    let row = text
        .lines()
        .position(|l| l.starts_with("async fn fetch"))
        .unwrap();
    assert_eq!(at(row, "AppResult"), "typeAlias");
    eprintln!(
        "semantic tokens: {} in {:.1} ms",
        tokens.len(),
        sent.elapsed().as_secs_f32() * 1000.0
    );

    // Completion after `state.`.
    let mut b = oxide_text::Buffer::new(&text);
    b.track_changes();
    let at = text.find("state.").unwrap() + "state.".len();
    let at_char = text[..at].chars().count();
    let id = client.completion(&uri, b.utf16_position(at_char), Some('.'));
    let Some(LspEvent::Completion { items, ms, .. }) =
        wait(&mut |e| matches!(e, LspEvent::Completion { id: i, .. } if *i == id))
    else {
        panic!("completion answered");
    };
    let labels: Vec<&str> = items.iter().map(|i| i.label.as_str()).collect();
    assert!(
        labels.contains(&"list") && labels.contains(&"create"),
        "{labels:?}"
    );
    eprintln!("completion: {} items in {ms:.1} ms", items.len());

    // An incremental edit introducing a type error gets a diagnostic for
    // that version.
    let end = b.len_chars();
    b.set_caret(end, false);
    b.insert("fn broken() -> u32 { \"no\" }\n");
    client.did_change(&uri, 1, &b.take_changes());
    client.pull_diagnostics(&uri, 1);
    let found = wait(
        &mut |e| matches!(e, LspEvent::Diagnostics { uri: u, version: Some(1), items, pulled: true } if *u == uri && items.iter().any(|d| d.severity == Severity::Error)),
    );
    let Some(LspEvent::Diagnostics { items, .. }) = found else {
        panic!("type error diagnosed");
    };
    let err = items
        .iter()
        .find(|d| d.severity == Severity::Error)
        .unwrap();
    assert_eq!(
        err.range.start.line as usize,
        text.lines().count(),
        "on the new line"
    );

    // Tokens again for the edited text (warm: what typing costs).
    let sent = Instant::now();
    client.semantic_tokens(&uri, 1);
    let Some(LspEvent::SemanticTokens { tokens, .. }) =
        wait(&mut |e| matches!(e, LspEvent::SemanticTokens { version: 1, .. }))
    else {
        panic!("semantic tokens after an edit");
    };
    eprintln!(
        "semantic tokens after an edit: {} in {:.1} ms",
        tokens.len(),
        sent.elapsed().as_secs_f32() * 1000.0
    );

    // Auto-import: completing `HashM` offers `HashMap` with a `use` edit.
    b.insert("fn demo() { let m = HashM; }\n");
    client.did_change(&uri, 2, &b.take_changes());
    let line = b.line_count() as u32 - 2;
    let col = b.line(line as usize).find("HashM").unwrap() as u32 + 5;
    let id = client.completion(&uri, (line, col), None);
    let Some(LspEvent::Completion { items, .. }) =
        wait(&mut |e| matches!(e, LspEvent::Completion { id: i, .. } if *i == id))
    else {
        panic!("completion answered");
    };
    let labels: Vec<_> = items.iter().map(|i| i.label.as_str()).take(30).collect();
    let hm = items
        .iter()
        .find(|i| i.label.starts_with("HashMap"))
        .unwrap_or_else(|| panic!("HashMap offered: {} items, first {labels:?}", items.len()));
    eprintln!(
        "HashMap: insert {:?} snippet {} additional {:?} label_detail {:?}",
        hm.insert, hm.snippet, hm.additional, hm.label_detail
    );
    // Its import comes with resolve.
    let raw = hm.resolve.clone().expect("resolved lazily");
    let id = client.resolve_completion(&raw);
    let Some(LspEvent::CompletionResolved { additional, .. }) =
        wait(&mut |e| matches!(e, LspEvent::CompletionResolved { id: i, .. } if *i == id))
    else {
        panic!("resolve answered");
    };
    assert!(
        additional
            .iter()
            .any(|(_, t)| t.contains("use std::collections::HashMap")),
        "an import edit: {additional:?}"
    );

    // A word in a comment resolves to nothing (so ⌘-hover won't underline
    // it), even when it names a real type.
    b.insert("// Todo and router are mentioned here\n");
    client.did_change(&uri, 3, &b.take_changes());
    let row = b.line_count() as u32 - 2;
    assert!(b.line(row as usize).starts_with("// Todo"));
    let id = client.goto(Goto::Definition, &uri, (row, 4));
    let Some(LspEvent::Locations { locations, .. }) =
        wait(&mut |e| matches!(e, LspEvent::Locations { id: i, .. } if *i == id))
    else {
        panic!("definition answered");
    };
    assert!(locations.is_empty(), "a comment word: {locations:?}");

    // Code actions (⌥Enter): an unimported type offers an import, whose
    // edit comes with resolve.
    b.insert("fn demo2() { let m: HashMap<u8, u8> = HashMap::new(); }\n");
    client.did_change(&uri, 4, &b.take_changes());
    let row = b.line_count() as u32 - 2;
    let col = b.line(row as usize).find("HashMap").unwrap() as u32 + 2;
    let sent = Instant::now();
    let id = client.code_actions(&uri, ((row, col), (row, col)), &[]);
    let Some(LspEvent::CodeActions { actions, .. }) =
        wait(&mut |e| matches!(e, LspEvent::CodeActions { id: i, .. } if *i == id))
    else {
        panic!("code actions answered");
    };
    let titles: Vec<_> = actions.iter().map(|a| a.title.as_str()).collect();
    eprintln!(
        "code actions in {:.1} ms: {titles:?}",
        sent.elapsed().as_secs_f32() * 1000.0
    );
    let import = actions
        .iter()
        .find(|a| a.title.contains("std::collections::HashMap"))
        .unwrap_or_else(|| panic!("an import offered: {titles:?}"));
    assert_eq!(import.kind.as_deref(), Some("quickfix"));
    let edit = match &import.edit {
        Some(e) => e.clone(),
        None => {
            let id = client.resolve_code_action(&import.raw);
            let Some(LspEvent::CodeActionResolved { action, .. }) =
                wait(&mut |e| matches!(e, LspEvent::CodeActionResolved { id: i, .. } if *i == id))
            else {
                panic!("code action resolved");
            };
            action.and_then(|a| a.edit).expect("an edit")
        }
    };
    assert!(!edit.unsupported);
    let FileChange::Edit {
        uri: u,
        version,
        edits,
    } = &edit.changes[0]
    else {
        panic!("a text edit: {edit:?}");
    };
    assert_eq!(*u, uri);
    assert_eq!(*version, Some(4), "for the version it saw");
    assert!(
        edits
            .iter()
            .any(|(_, t)| t.contains("use std::collections::HashMap")),
        "{edits:?}"
    );

    // Rename: `router` (defined here, called from routes/mod.rs) is
    // renameable at its name; renaming edits both files.
    let row = b
        .text()
        .lines()
        .position(|l| l.starts_with("pub fn router("))
        .map(|r| r as u32)
        .expect("todos.rs defines router");
    {
        let col = b.line(row as usize).find("router").unwrap() as u32 + 1;
        let id = client.prepare_rename(&uri, (row, col));
        let Some(LspEvent::PrepareRename { range, .. }) =
            wait(&mut |e| matches!(e, LspEvent::PrepareRename { id: i, .. } if *i == id))
        else {
            panic!("prepareRename answered");
        };
        let r = range.expect("renameable");
        assert_eq!(
            (r.start.line, r.end.character - r.start.character),
            (row, 6)
        );
        let id = client.rename(&uri, (row, col), "tally");
        let Some(LspEvent::Renamed { edit, .. }) =
            wait(&mut |e| matches!(e, LspEvent::Renamed { id: i, .. } if *i == id))
        else {
            panic!("rename answered");
        };
        let edit = edit.expect("edits");
        let n: usize = edit
            .changes
            .iter()
            .map(|c| match c {
                FileChange::Edit { edits, .. } => edits.len(),
                FileChange::Create { .. } => 0,
            })
            .sum();
        eprintln!("rename: {n} edits in {} files", edit.changes.len());
        assert!(n >= 2, "the definition and its use");
        assert!(edit.changes.len() >= 2, "two files: {edit:?}");
    }
    // A keyword isn't renameable: the server says why.
    let id = client.prepare_rename(&uri, (0, 0));
    match wait(
        &mut |e| matches!(e, LspEvent::PrepareRename { id: i, .. } | LspEvent::RequestFailed { id: i, .. } if *i == id),
    ) {
        Some(LspEvent::PrepareRename { range: None, .. }) => {}
        Some(LspEvent::RequestFailed { message, .. }) => {
            eprintln!("prepareRename at 0:0: {message}")
        }
        other => panic!("nothing renameable at 0:0: {other:?}"),
    }

    // Inlay hints: `let state = AppState::new()`-style bindings get type
    // hints, calls get parameter names.
    b.insert("fn demo3() { let v = vec![1u8]; let n = v.len(); std::thread::sleep(Default::default()); }\n");
    client.did_change(&uri, 5, &b.take_changes());
    let end = b.utf16_position(b.len_chars());
    let sent = Instant::now();
    client.inlay_hints(&uri, 5, (0, 0), end);
    let Some(LspEvent::InlayHints { hints, lines, .. }) =
        wait(&mut |e| matches!(e, LspEvent::InlayHints { version: 5, .. }))
    else {
        panic!("inlay hints answered");
    };
    assert_eq!(lines, (0, end.0));
    let row = end.0 - 1;
    let on_row: Vec<_> = hints.iter().filter(|h| h.position.line == row).collect();
    eprintln!(
        "inlay hints: {} in {:.1} ms; demo3: {:?}",
        hints.len(),
        sent.elapsed().as_secs_f32() * 1000.0,
        on_row
            .iter()
            .map(|h| (&h.label, h.kind))
            .collect::<Vec<_>>()
    );
    assert!(
        on_row
            .iter()
            .any(|h| h.kind == Some(1) && h.label.contains("usize")),
        "a type hint for n: {on_row:?}"
    );
    assert!(
        on_row
            .iter()
            .any(|h| h.kind == Some(2) && h.label.contains("dur")),
        "a parameter hint: {on_row:?}"
    );

    // A cancelled request's answer is never delivered (the id is
    // forgotten whether or not the server answers before the cancel).
    let id = client.completion(&uri, b.utf16_position(at_char), Some('.'));
    client.cancel(id);
    assert!(
        wait_for(
            2,
            &mut |e| matches!(e, LspEvent::Completion { id: i, .. } if *i == id)
        )
        .is_none()
    );
}

#[test]
fn folding_ranges_decode_to_lines() {
    let v = serde_json::json!([
        { "startLine": 4, "endLine": 9, "kind": "region" },
        { "startLine": 0, "endLine": 2, "kind": "imports" },
        { "startLine": 5, "endLine": 5 },
    ]);
    assert_eq!(
        folding_ranges(&v),
        [(0, 2), (4, 9)],
        "one-line ranges left out"
    );
    assert_eq!(
        folding_ranges_with_kinds(&v),
        [
            (0, 2, Some("imports".into())),
            (4, 9, Some("region".into()))
        ]
    );
}

#[test]
fn configuration_answers_each_section() {
    let config = json!({
        "yaml": { "validate": true, "schemaStore": { "enable": true } },
        "http": { "proxyStrictSSL": true },
    });
    let params = json!({ "items": [
        { "section": "yaml" },
        { "section": "http" },
        { "section": "yaml.schemaStore" },
        { "section": "yaml.missing" },
        { "section": "whole" },
        {},
    ]});
    let a = configuration_answer(&config, &params);
    assert_eq!(a[0], config["yaml"]);
    assert_eq!(a[1], config["http"]);
    assert_eq!(a[2], json!({ "enable": true }));
    assert_eq!(a[3], Value::Null);
    assert_eq!(a[4], config);
    assert_eq!(a[5], config);
    assert_eq!(configuration_answer(&config, &json!({})), json!([config]));
}

#[test]
fn full_sync_is_read_from_either_form() {
    assert!(full_sync(&json!({ "textDocumentSync": 1 })));
    assert!(full_sync(
        &json!({ "textDocumentSync": { "openClose": true, "change": 1 } })
    ));
    assert!(!full_sync(&json!({ "textDocumentSync": 2 })));
    assert!(!full_sync(&json!({ "textDocumentSync": { "change": 2 } })));
    assert!(!full_sync(&json!({})));
}

#[test]
fn capabilities_offer_unless_absent_or_false() {
    assert!(offers(&json!(true)));
    assert!(offers(&json!({ "resolveProvider": false })));
    assert!(!offers(&json!(false)));
    assert!(!offers(&Value::Null));
}

/// Files changed on disk (D-478, D-1122): created, changed or deleted.
#[test]
fn file_changes_are_created_changed_or_deleted() {
    let v = file_changes_json(&[
        ("file:///n.java".into(), DiskChange::Created),
        ("file:///a.java".into(), DiskChange::Changed),
        ("file:///b.java".into(), DiskChange::Deleted),
    ]);
    assert_eq!(
        v,
        json!({ "changes": [
            { "uri": "file:///n.java", "type": 1 },
            { "uri": "file:///a.java", "type": 2 },
            { "uri": "file:///b.java", "type": 3 },
        ] })
    );
}

/// A refactoring that's a command (D-519): it runs on the server, which
/// sends its edit back as `workspace/applyEdit`, answered "applied".
#[test]
fn commands_run_and_their_edits_come_back() {
    let a = code_action(&json!({
        "title": "Extract to function in module scope",
        "kind": "refactor.extract.function",
        "command": { "command": "_typescript.applyRefactoring", "arguments": [{ "file": "a.ts" }] },
    }))
    .unwrap();
    assert!(a.edit.is_none());
    assert_eq!(
        a.command().unwrap()["command"],
        "_typescript.applyRefactoring"
    );
    let plain = code_action(&json!({ "title": "Fix", "edit": { "changes": {} } })).unwrap();
    assert!(plain.command().is_none());

    let shared = Shared {
        pending: Mutex::new(HashMap::new()),
        uris: Mutex::new(Vec::new()),
        next_id: AtomicI64::new(1),
        will_rename: std::sync::atomic::AtomicBool::new(false),
        full_sync: std::sync::atomic::AtomicBool::new(false),
        capabilities: Mutex::new(None),
        answered: std::sync::atomic::AtomicBool::new(false),
        indents: Mutex::new(HashMap::new()),
        log: ServerLog::new(),
        watchers: Mutex::new(Vec::new()),
        watchers_changed: std::sync::atomic::AtomicU64::new(0),
    };
    let (reply, replies) = std::sync::mpsc::channel();
    let msg = json!({
        "jsonrpc": "2.0", "id": 7, "method": "workspace/applyEdit",
        "params": { "label": "Extract", "edit": { "changes": { "file:///a.ts": [
            { "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 1 } },
              "newText": "x" }
        ] } } },
    });
    let event = handle(&msg, &shared, &reply, &Value::Null, &mut HashMap::new());
    let Some(LspEvent::ApplyEdit { edit }) = event else {
        panic!("no edit");
    };
    assert_eq!(edit.changes.len(), 1);
    let answer = replies.try_recv().unwrap();
    assert_eq!(answer["id"], 7);
    assert_eq!(answer["result"]["applied"], true);
}

/// A request a language answers (S25): off the reader thread, its result
/// or its error.
#[test]
fn languages_answer_server_requests() {
    let shared = Shared {
        pending: Mutex::new(HashMap::new()),
        uris: Mutex::new(Vec::new()),
        next_id: AtomicI64::new(1),
        will_rename: std::sync::atomic::AtomicBool::new(false),
        full_sync: std::sync::atomic::AtomicBool::new(false),
        capabilities: Mutex::new(None),
        answered: std::sync::atomic::AtomicBool::new(false),
        indents: Mutex::new(HashMap::new()),
        log: ServerLog::new(),
        watchers: Mutex::new(Vec::new()),
        watchers_changed: std::sync::atomic::AtomicU64::new(0),
    };
    register_client_request("test/echo", |p| match p.as_str() {
        Some("bad") => Err("no".into()),
        _ => Ok(json!({ "got": p })),
    });
    let (reply, replies) = std::sync::mpsc::channel();
    for (id, arg) in [(3, "hi"), (4, "bad")] {
        let msg = json!({ "jsonrpc": "2.0", "id": id, "method": "test/echo", "params": arg });
        assert!(handle(&msg, &shared, &reply, &Value::Null, &mut HashMap::new()).is_none());
    }
    let mut answers: Vec<Value> = (0..2)
        .map(|_| {
            replies
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap()
        })
        .collect();
    answers.sort_by_key(|a| a["id"].as_i64());
    assert_eq!(answers[0]["result"]["got"], "hi");
    assert_eq!(answers[1]["error"]["message"], "no");
}

/// A document's indentation, for a server that asks for its
/// `formattingOptions` (D-520); other sections and documents as before.
#[test]
fn documents_indentation_is_answered() {
    let mut indents = HashMap::new();
    indents.insert("file:///a.ts".to_string(), (2, true));
    let config = json!({ "formattingOptions": { "trimTrailingWhitespace": true } });
    let params = json!({ "items": [
        { "section": "formattingOptions", "scopeUri": "file:///a.ts" },
        { "section": "formattingOptions", "scopeUri": "file:///other.ts" },
    ]});
    let a = configuration_answer_with(&config, &params, &indents);
    assert_eq!(
        a[0],
        json!({ "trimTrailingWhitespace": true, "tabSize": 2, "insertSpaces": true })
    );
    assert_eq!(a[1], config["formattingOptions"]);
}

/// A server's own "rename here" request (D-520) becomes an event.
#[test]
fn a_servers_rename_request_is_an_event() {
    let shared = Shared {
        pending: Mutex::new(HashMap::new()),
        uris: Mutex::new(Vec::new()),
        next_id: AtomicI64::new(1),
        will_rename: std::sync::atomic::AtomicBool::new(false),
        full_sync: std::sync::atomic::AtomicBool::new(false),
        capabilities: Mutex::new(None),
        answered: std::sync::atomic::AtomicBool::new(false),
        indents: Mutex::new(HashMap::new()),
        log: ServerLog::new(),
        watchers: Mutex::new(Vec::new()),
        watchers_changed: std::sync::atomic::AtomicU64::new(0),
    };
    let (reply, replies) = std::sync::mpsc::channel();
    let msg = json!({
        "jsonrpc": "2.0", "id": 3, "method": "_server.rename",
        "params": { "textDocument": { "uri": "file:///a.ts" }, "position": { "line": 1, "character": 8 } },
    });
    let event = handle(&msg, &shared, &reply, &Value::Null, &mut HashMap::new());
    assert!(
        matches!(event, Some(LspEvent::RenameAt { ref uri, at: (1, 8) }) if uri == "file:///a.ts")
    );
    assert_eq!(replies.try_recv().unwrap()["id"], 3, "answered");
}

/// A type hint's edit is kept (D-533): what writes it into the code.
#[test]
fn inlay_hints_keep_their_edits() {
    let hints = inlay_hints(&json!([
        {
            "position": { "line": 1, "character": 13 },
            "label": [{ "value": ": " }, { "value": "Vec<String>" }],
            "kind": 1,
            "textEdits": [{
                "range": { "start": { "line": 1, "character": 13 }, "end": { "line": 1, "character": 13 } },
                "newText": ": Vec<String>"
            }]
        },
        { "position": { "line": 2, "character": 4 }, "label": "n:", "kind": 2 }
    ]));
    assert_eq!(hints[0].label, ": Vec<String>");
    assert_eq!(hints[0].text_edits.len(), 1);
    assert_eq!(hints[0].text_edits[0].1, ": Vec<String>");
    assert!(hints[1].text_edits.is_empty());
}

/// An item whose command asks for completion again (D-685).
#[test]
fn completion_items_that_ask_again() {
    let items = completion_items(&serde_json::json!([
        { "label": "docs", "command": { "title": "", "command": "editor.action.triggerSuggest" } },
        { "label": "a.md" },
        { "label": "x", "command": { "title": "", "command": "other.command" } },
    ]));
    let again: Vec<bool> = items.iter().map(|i| i.retrigger).collect();
    assert_eq!(again, [true, false, false]);
}

/// A server that dies leaves why in its log (D-1120): what it wrote to
/// standard error and how it ended, logged before `Exited` is queued.
#[cfg(unix)]
#[test]
fn a_dying_server_leaves_its_stderr_and_exit_code_in_its_log() {
    let cmd = ServerCommand {
        program: "sh".into(),
        args: vec![
            "-c".into(),
            "echo 'fatal: no project here' >&2; head -c 1 >/dev/null; exit 3".into(),
        ],
        env: Vec::new(),
        ..ServerCommand::default()
    };
    let log = ServerLog::new();
    log.set_tracing(true);
    let client = LspClient::spawn_logged(
        &cmd,
        &std::env::temp_dir(),
        serde_json::json!({}),
        None,
        log.clone(),
        || {},
    )
    .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !client.events().contains(&LspEvent::Exited) {
        assert!(std::time::Instant::now() < deadline, "no Exited");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let lines = log.lines();
    let texts: Vec<&str> = lines.iter().map(|l| l.text.as_str()).collect();
    assert!(texts[0].starts_with("Started sh -c"), "{texts:?}");
    assert!(
        lines
            .iter()
            .any(|l| l.kind == LogKind::Stderr && l.text == "fatal: no project here"),
        "{texts:?}"
    );
    let exit = lines
        .iter()
        .find(|l| l.text == "Exited (exit code 3)")
        .expect("its exit code");
    assert!(exit.error);
    // `initialize`, traced.
    assert!(
        lines
            .iter()
            .any(|l| l.kind == LogKind::Sent && l.text.contains("\"initialize\"")),
        "{texts:?}"
    );
    assert_eq!(log.last_error().as_deref(), Some("fatal: no project here"));
}

/// `window/logMessage` goes to the log; `window/showMessage` too, and
/// is an event for a notice.
#[test]
fn log_and_show_messages_are_logged() {
    let shared = test_shared();
    let (tx, _rx) = std::sync::mpsc::channel();
    let mut titles = std::collections::HashMap::new();
    let log_msg = serde_json::json!({"jsonrpc": "2.0", "method": "window/logMessage",
        "params": {"type": 3, "message": "indexing 12 crates"}});
    assert_eq!(
        handle(&log_msg, &shared, &tx, &serde_json::json!({}), &mut titles),
        None
    );
    let show = serde_json::json!({"jsonrpc": "2.0", "method": "window/showMessage",
        "params": {"type": 1, "message": "failed to load workspace"}});
    assert_eq!(
        handle(&show, &shared, &tx, &serde_json::json!({}), &mut titles),
        Some(LspEvent::Message {
            level: 1,
            text: "failed to load workspace".into()
        })
    );
    let kinds: Vec<_> = shared
        .log
        .lines()
        .iter()
        .map(|l| (l.kind, l.text.clone()))
        .collect();
    assert_eq!(
        kinds,
        vec![
            (LogKind::Message(3), "indexing 12 crates".into()),
            (LogKind::Message(1), "failed to load workspace".into())
        ]
    );
}

fn test_shared() -> Shared {
    Shared {
        pending: Mutex::new(HashMap::new()),
        uris: Mutex::new(Vec::new()),
        next_id: AtomicI64::new(1),
        will_rename: std::sync::atomic::AtomicBool::new(false),
        full_sync: std::sync::atomic::AtomicBool::new(false),
        capabilities: Mutex::new(None),
        answered: std::sync::atomic::AtomicBool::new(false),
        indents: Mutex::new(HashMap::new()),
        log: ServerLog::new(),
        watchers: Mutex::new(Vec::new()),
        watchers_changed: std::sync::atomic::AtomicU64::new(0),
    }
}

/// Files a server asks us to watch (D-1122): registered, matched by glob
/// and kind, sent through the notifier, and dropped when unregistered.
#[test]
fn registered_watchers_choose_the_changes_sent() {
    let shared = Arc::new(test_shared());
    let (reply, replies) = std::sync::mpsc::channel();
    let register = json!({
        "jsonrpc": "2.0", "id": "ts3", "method": "client/registerCapability",
        "params": { "registrations": [
            { "id": "w1", "method": "workspace/didChangeWatchedFiles", "registerOptions": { "watchers": [
                { "globPattern": "/p/node_modules/**/*", "kind": 1 },
                { "globPattern": { "baseUri": "file:///p", "pattern": "**/*.json" } },
            ] } },
            { "id": "c", "method": "workspace/didChangeConfiguration", "registerOptions": {} },
        ] },
    });
    let mut titles = HashMap::new();
    assert!(handle(&register, &shared, &reply, &json!({}), &mut titles).is_none());
    assert_eq!(replies.try_recv().unwrap()["id"], "ts3", "answered");
    assert_eq!(shared.watchers.lock().unwrap().len(), 2);
    assert_eq!(shared.watchers_changed.load(Ordering::Relaxed), 1);

    let (out, sent) = std::sync::mpsc::channel();
    let notifier = FileNotifier {
        shared: shared.clone(),
        out,
    };
    let n = notifier.send(&[
        (
            PathBuf::from("/p/node_modules/lib/index.d.ts"),
            DiskChange::Created,
        ),
        (
            PathBuf::from("/p/node_modules/lib/index.d.ts"),
            DiskChange::Changed,
        ),
        (PathBuf::from("/p/tsconfig.json"), DiskChange::Changed),
        (PathBuf::from("/p/src/a.ts"), DiskChange::Changed),
    ]);
    assert_eq!(n, 2, "a created typing, a changed config");
    let msg = sent.try_recv().unwrap();
    assert_eq!(msg["method"], "workspace/didChangeWatchedFiles");
    assert_eq!(
        msg["params"]["changes"],
        json!([
            { "uri": "file:///p/node_modules/lib/index.d.ts", "type": 1 },
            { "uri": "file:///p/tsconfig.json", "type": 2 },
        ])
    );

    let unregister = json!({
        "jsonrpc": "2.0", "id": "ts4", "method": "client/unregisterCapability",
        "params": { "unregisterations": [{ "id": "w1", "method": "workspace/didChangeWatchedFiles" }] },
    });
    handle(&unregister, &shared, &reply, &json!({}), &mut titles);
    assert!(shared.watchers.lock().unwrap().is_empty());
    assert_eq!(
        notifier.send(&[(PathBuf::from("/p/tsconfig.json"), DiskChange::Changed)]),
        0
    );
    assert!(
        sent.try_recv().is_err(),
        "nothing sent when nothing matches"
    );
}
