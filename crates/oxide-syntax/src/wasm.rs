//! Grammars compiled to WebAssembly (ADR 0018, D-378): a plugin's
//! tree-sitter grammar, built with `tree-sitter build --wasm` and run in
//! wasmtime through tree-sitter's `wasm` feature. A parser for such a
//! language carries a `WasmStore` of its own; native grammars need none.

use std::sync::OnceLock;

use tree_sitter::wasmtime::Engine;
use tree_sitter::{Language, Parser, WasmStore};

/// The engine every WASM grammar runs on.
fn engine() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(Engine::default)
}

/// Load the grammar `name` (its tree-sitter name, e.g. `zig`) from the
/// WASM module `bytes`. Compiling it takes some tens of ms (D-373).
pub fn load_wasm_language(name: &str, bytes: &[u8]) -> Result<Language, String> {
    let mut store = WasmStore::new(engine()).map_err(|e| e.to_string())?;
    store
        .load_language(name, bytes)
        .map_err(|e| format!("can't load the {name} grammar: {e}"))
}

/// A parser for `language`, with a WASM store if it needs one: every
/// parser comes from here (a plugin's grammar needs the store).
pub fn parser_for(language: &Language) -> Parser {
    let mut parser = Parser::new();
    if language.is_wasm()
        && let Ok(store) = WasmStore::new(engine())
    {
        let _ = parser.set_wasm_store(store);
    }
    parser
        .set_language(language)
        .expect("grammar matches the tree-sitter runtime");
    parser
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn zig() -> Vec<u8> {
        // Tests run in the crate's folder.
        std::fs::read("../../plugins/lang-zig/grammar/zig.wasm")
            .expect("the example plugin's grammar")
    }

    /// A language loaded once parses in any number of parsers, each with
    /// its own store, on any thread.
    #[test]
    fn a_wasm_grammar_parses() {
        let t = Instant::now();
        let lang = load_wasm_language("zig", &zig()).unwrap();
        let load = t.elapsed();
        assert!(lang.is_wasm());
        let src = "const std = @import(\"std\");\npub fn main() void {\n    std.debug.print(\"hi\\n\", .{});\n}\n";
        let t = Instant::now();
        let mut p = parser_for(&lang);
        let made = t.elapsed();
        let tree = p.parse(src, None).unwrap();
        assert!(
            !tree.root_node().has_error(),
            "{}",
            tree.root_node().to_sexp()
        );
        let l2 = lang.clone();
        let other = std::thread::spawn(move || {
            let mut p = parser_for(&l2);
            p.parse("const x = 1;", None)
                .unwrap()
                .root_node()
                .kind()
                .to_string()
        })
        .join()
        .unwrap();
        assert_eq!(other, "source_file");
        eprintln!("load {load:?}, a parser {made:?}");
    }
}
