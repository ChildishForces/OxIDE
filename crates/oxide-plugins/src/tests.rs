use std::path::PathBuf;
use std::sync::Arc;

use oxide_syntax::{Languages, Rope, SyntaxDoc};

use super::*;

/// The example plugins in the repository (`plugins/`).
fn repo_plugins() -> PathBuf {
    // Tests run in the crate's folder.
    PathBuf::from("../../plugins")
}

fn zig() -> PluginLanguage {
    let plugins = discover(&[repo_plugins()], &State::default());
    let zig = plugins
        .iter()
        .find(|p| p.id() == "zig")
        .expect("the Zig example plugin");
    assert!(zig.manifest.is_ok(), "{:?}", zig.manifest);
    languages(&plugins)
        .into_iter()
        .find(|l| l.def.id == "zig")
        .expect("its language")
}

const SAMPLE: &str = r#"const std = @import("std");

/// Adds two numbers.
pub fn add(a: i32, b: i32) i32 {
    return a + b;
}

test "adds" {
    try std.testing.expect(add(2, 2) == 4);
}
"#;

/// The Zig pack: its grammar (WASM) loads with its Neovim-style queries,
/// and highlighting, symbols and comments come out as a built-in
/// language's would.
#[test]
fn a_language_pack_highlights_and_has_symbols() {
    let lang = zig();
    assert_eq!(lang.id(), "zig");
    let c = lang.contributions();
    assert_eq!(c.grammars[0].extensions, ["zig", "zon"]);
    assert_eq!(c.comments[0].line, Some("//"));
    assert_eq!(c.file_icons.len(), 1, "its icon loads");
    // Its server asks first, by the plugin's id and version.
    let server = &c.language_servers[0];
    assert_eq!(server.command, "zls");
    let consent = server.consent.as_ref().expect("a plugin's server asks");
    assert_eq!(consent.key, "zig@0.1.0");
    assert_eq!(consent.who, "The Zig plugin");
    let grammar = Arc::new((c.grammars[0].make)().expect("the grammar and queries load"));
    let rope = Rope::from_str(SAMPLE);
    let doc = SyntaxDoc::new(grammar.clone(), &Languages::none(), &rope);
    assert!(!doc.tree().unwrap().root_node().has_error());
    let names = grammar.capture_names();
    let lines = doc.highlight_lines(&rope, 0..rope.len_lines());
    let capture_at = |row: usize, text: &str| {
        let line = rope.line(row).to_string();
        let col = line.find(text).unwrap();
        lines[row]
            .iter()
            .find(|s| s.bytes.contains(&col))
            .map(|s| names[s.capture as usize])
    };
    assert_eq!(capture_at(3, "pub"), Some("keyword.modifier"));
    assert_eq!(capture_at(3, "add"), Some("function"));
    assert_eq!(capture_at(0, "@import"), Some("keyword.import"));
    assert!(capture_at(2, "Adds").is_some_and(|c| c.starts_with("comment")));
    // Neovim's precedence: the later, more specific pattern won.
    assert_eq!(capture_at(3, "i32"), Some("type.builtin"));
    let symbols = doc.symbol_children(&rope, None);
    let labels: Vec<&str> = symbols.iter().map(|s| s.label.as_str()).collect();
    assert!(labels.contains(&"add()"), "{labels:?}");
}

#[test]
fn disabled_plugins_contribute_nothing() {
    let mut state = State::default();
    state.disabled.insert("zig".into());
    let plugins = discover(&[repo_plugins()], &state);
    assert!(!plugins.iter().find(|p| p.id() == "zig").unwrap().enabled);
    assert!(languages(&plugins).iter().all(|l| l.def.id != "zig"));
}

/// A broken manifest is listed with its error, not dropped.
#[test]
fn a_broken_plugin_is_listed() {
    let dir = std::env::temp_dir().join(format!("oxide-plugins-broken-{}", line!()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("bad")).unwrap();
    std::fs::write(dir.join("bad/plugin.toml"), "id = \"bad\"\n").unwrap();
    let plugins = discover(std::slice::from_ref(&dir), &State::default());
    assert_eq!(plugins.len(), 1);
    assert_eq!(plugins[0].id(), "bad");
    assert!(plugins[0].manifest.is_err());
    let _ = std::fs::remove_dir_all(&dir);
}
