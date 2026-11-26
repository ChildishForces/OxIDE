//! Native vs WASM tree-sitter grammars (D-373): would language support as
//! plugins slow parsing down? The same grammar (tree-sitter-rust 0.24.2,
//! tree-sitter-typescript 0.23.2), compiled natively and to WASM with
//! `tree-sitter build --wasm`, loaded with tree-sitter's `wasm` feature
//! (wasmtime, as Zed's extensions do), on the same files.
//!
//! ```text
//! grammar-wasm-spike <rust.wasm> <ts.wasm> <file>...
//! ```
//!
//! Per file (by extension: `.rs` Rust, else TypeScript): a full parse
//! (opening a file), a reparse after a one-character edit in its middle
//! (typing), and the highlight query over the whole tree (the same native
//! query engine either way); medians and p95s over repeated runs. Once per
//! grammar: loading it.

use std::time::{Duration, Instant};

use tree_sitter::{
    InputEdit, Language, Parser, Point, Query, QueryCursor, StreamingIterator, Tree, WasmStore,
};

fn stats(mut v: Vec<Duration>) -> (f64, f64) {
    v.sort();
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    (
        ms(v[v.len() / 2]),
        ms(v[(v.len() * 95 / 100).min(v.len() - 1)]),
    )
}

/// Runs to take for a file of `bytes`: more for small ones.
fn runs(bytes: usize) -> usize {
    (2_000_000 / bytes.max(1)).clamp(15, 400)
}

/// A parser for `lang`, with a WASM store if it's a WASM language.
fn parser(lang: &Language, wasm: Option<(&tree_sitter::wasmtime::Engine, &str, &[u8])>) -> Parser {
    let mut p = Parser::new();
    if let Some((engine, name, bytes)) = wasm {
        let mut store = WasmStore::new(engine).unwrap();
        let l = store.load_language(name, bytes).unwrap();
        p.set_wasm_store(store).unwrap();
        p.set_language(&l).unwrap();
    } else {
        p.set_language(lang).unwrap();
    }
    p
}

fn full_parse(p: &mut Parser, text: &str) -> (Tree, Vec<Duration>) {
    let n = runs(text.len());
    let mut times = Vec::with_capacity(n);
    let mut tree = None;
    for _ in 0..n {
        let t = Instant::now();
        tree = p.parse(text, None);
        times.push(t.elapsed());
    }
    (tree.unwrap(), times)
}

/// A one-character insert in the middle line, then its removal, each
/// reparsed from the last tree: typing.
fn typing(p: &mut Parser, text: &str, tree: &Tree) -> Vec<Duration> {
    let lines: Vec<&str> = text.split('\n').collect();
    let row = lines.len() / 2;
    let byte: usize =
        lines[..row].iter().map(|l| l.len() + 1).sum::<usize>() + lines[row].len().min(4);
    let col = byte - lines[..row].iter().map(|l| l.len() + 1).sum::<usize>();
    let inserted = format!("{}x{}", &text[..byte], &text[byte..]);
    let mut tree = tree.clone();
    let mut times = Vec::new();
    for i in 0..runs(text.len()).max(60) {
        let (edit, new_text) = if i % 2 == 0 {
            (
                InputEdit {
                    start_byte: byte,
                    old_end_byte: byte,
                    new_end_byte: byte + 1,
                    start_position: Point::new(row, col),
                    old_end_position: Point::new(row, col),
                    new_end_position: Point::new(row, col + 1),
                },
                inserted.as_str(),
            )
        } else {
            (
                InputEdit {
                    start_byte: byte,
                    old_end_byte: byte + 1,
                    new_end_byte: byte,
                    start_position: Point::new(row, col),
                    old_end_position: Point::new(row, col + 1),
                    new_end_position: Point::new(row, col),
                },
                text,
            )
        };
        tree.edit(&edit);
        let t = Instant::now();
        tree = p.parse(new_text, Some(&tree)).unwrap();
        times.push(t.elapsed());
    }
    times
}

/// The highlight query over the whole tree: captures, and the time.
fn highlight(query: &Query, tree: &Tree, text: &str) -> (usize, Vec<Duration>) {
    let mut count = 0;
    let mut times = Vec::new();
    for _ in 0..runs(text.len()).min(60) {
        let mut cursor = QueryCursor::new();
        let t = Instant::now();
        let mut caps = cursor.captures(query, tree.root_node(), text.as_bytes());
        count = 0;
        while caps.next().is_some() {
            count += 1;
        }
        times.push(t.elapsed());
    }
    (count, times)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 3 {
        eprintln!("usage: grammar-wasm-spike <rust.wasm> <ts.wasm> <file>...");
        std::process::exit(2);
    }
    let rust_wasm = std::fs::read(&args[0]).expect("rust.wasm");
    let ts_wasm = std::fs::read(&args[1]).expect("ts.wasm");
    let engine = tree_sitter::wasmtime::Engine::default();
    let rust: Language = tree_sitter_rust::LANGUAGE.into();
    let ts: Language = tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into();

    println!("== Loading a grammar (WASM: a store, then compiling and loading the module)");
    for (name, bytes) in [("rust", &rust_wasm), ("typescript", &ts_wasm)] {
        for attempt in ["first", "again"] {
            let t = Instant::now();
            let mut store = WasmStore::new(&engine).unwrap();
            store.load_language(name, bytes).unwrap();
            println!(
                "  {name:<10} {attempt:<5}: {:7.1} ms   ({} KB of WASM)",
                t.elapsed().as_secs_f64() * 1000.0,
                bytes.len() / 1024
            );
        }
    }
    println!("  native: 0 ms (linked in)");
    println!();
    println!(
        "{:<34} {:>7} | {:>17} {:>17} {:>6} | {:>17} {:>17} {:>6} | {:>13} {:>13}",
        "file",
        "lines",
        "open native",
        "open WASM",
        "×",
        "type native",
        "type WASM",
        "×",
        "query native",
        "query WASM"
    );
    println!(
        "{:<34} {:>7} | {:>17} {:>17} {:>6} | {:>17} {:>17} {:>6} | {:>13} {:>13}",
        "",
        "",
        "median / p95 ms",
        "median / p95 ms",
        "",
        "median / p95 ms",
        "median / p95 ms",
        "",
        "median ms",
        "median ms"
    );
    for file in &args[2..] {
        let text = std::fs::read_to_string(file).expect("file");
        let is_rust = file.ends_with(".rs");
        let (lang, name, bytes, hl) = if is_rust {
            (
                &rust,
                "rust",
                &rust_wasm,
                tree_sitter_rust::HIGHLIGHTS_QUERY,
            )
        } else {
            (
                &ts,
                "typescript",
                &ts_wasm,
                tree_sitter_typescript::HIGHLIGHTS_QUERY,
            )
        };
        let mut native = parser(lang, None);
        let mut wasm = parser(lang, Some((&engine, name, bytes)));
        // Warm both.
        native.parse(&text, None);
        wasm.parse(&text, None);
        let (tn, open_n) = full_parse(&mut native, &text);
        let (tw, open_w) = full_parse(&mut wasm, &text);
        assert_eq!(
            tn.root_node().to_sexp().len(),
            tw.root_node().to_sexp().len(),
            "the same tree"
        );
        let type_n = typing(&mut native, &text, &tn);
        let type_w = typing(&mut wasm, &text, &tw);
        let query = Query::new(lang, hl).expect("query");
        let wasm_lang = tw.language().to_owned();
        let query_w = Query::new(&wasm_lang, hl).expect("query for the WASM language");
        let (cn, q_n) = highlight(&query, &tn, &text);
        let (cw, q_w) = highlight(&query_w, &tw, &text);
        assert_eq!(cn, cw, "the same captures");
        let (on, on95) = stats(open_n);
        let (ow, ow95) = stats(open_w);
        let (yn, yn95) = stats(type_n);
        let (yw, yw95) = stats(type_w);
        let short = std::path::Path::new(file)
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default();
        println!(
            "{:<34} {:>7} | {:>8.3} / {:>6.3} {:>8.3} / {:>6.3} {:>5.1}× | {:>8.3} / {:>6.3} {:>8.3} / {:>6.3} {:>5.1}× | {:>13.3} {:>13.3}",
            short,
            text.lines().count(),
            on,
            on95,
            ow,
            ow95,
            ow / on,
            yn,
            yn95,
            yw,
            yw95,
            yw / yn,
            stats(q_n).0,
            stats(q_w).0,
        );
    }
}
