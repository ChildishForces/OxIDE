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

#[test]
fn cargo_root_stops_at_the_workspace() {
    let root = fixture();
    // The fixture declares its own `[workspace]`, so OxIDE's root (which
    // also has a Cargo.toml further up) isn't chosen.
    assert_eq!(cargo_root(&root.join("src/routes/todos.rs")), Some(root));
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
    let settings = json!({ "cachePriming": { "enable": true }, "checkOnSave": false });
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
    assert!(
        wait(&mut |e| matches!(
            e,
            LspEvent::Status {
                quiescent: true,
                ..
            }
        ))
        .is_some(),
        "server became quiescent"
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
        &mut |e| matches!(e, LspEvent::Diagnostics { uri: u, version: Some(1), items } if *u == uri && items.iter().any(|d| d.severity == Severity::Error)),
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
