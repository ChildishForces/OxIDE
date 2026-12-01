//! The platform's spellchecker (D-725) over Rust's grammar: comments,
//! strings and declared names checked, code left alone; and its cost on a
//! 5,000-line file (D-727's numbers).

use std::path::Path;
use std::sync::Arc;

use oxide_workbench::spell::{Region, Spelling};

fn spelling() -> Spelling {
    let sp = Spelling::new();
    let grammar = Arc::new(crate::rust_grammar().unwrap());
    let g = grammar.clone();
    sp.set_grammars(
        Arc::new(move |p: &Path| (p.extension()? == "rs").then(|| g.clone())),
        oxide_syntax::Languages::none(),
    );
    sp
}

#[test]
fn comments_strings_and_declared_names() {
    let sp = spelling();
    let text = "// Recieve the parcel.\nfn calculte_total(itmes: &[u32]) -> u32 {\n    let s = \"Sucessfully\";\n    itmes.iter().sum::<u32>() + unknwn_call()\n}\n";
    let found: Vec<(&str, Region)> = sp
        .typos(Path::new("a.rs"), text)
        .into_iter()
        .map(|(r, k)| (&text[r], k))
        .collect();
    assert_eq!(
        found,
        [
            ("Recieve", Region::Comment),
            ("calculte", Region::Name),
            ("itmes", Region::Name),
            ("Sucessfully", Region::String),
        ]
    );
}

#[test]
fn a_five_thousand_line_file() {
    let sp = spelling();
    let t = std::time::Instant::now();
    oxide_workbench::spell::bundled();
    let load = t.elapsed();
    let unit = "/// Returns the totl of the items.\npub fn total(items: &[u32]) -> u32 {\n    // Add them up.\n    let label = \"a sum of the itmes\";\n    items.iter().sum::<u32>() + label.len() as u32\n}\n\n";
    let text = unit.repeat(5000 / 7 + 1);
    assert!(text.lines().count() >= 5000);
    let t = std::time::Instant::now();
    let found = sp.typos(Path::new("big.rs"), &text);
    let took = t.elapsed();
    assert_eq!(found.len(), 2 * (5000 / 7 + 1));
    sp.0.write().unwrap().code = false;
    let t = std::time::Instant::now();
    let _ = sp.typos(Path::new("big.rs"), &text);
    eprintln!("without names: {:?}", t.elapsed());
    eprintln!(
        "dictionary loaded in {load:?}; {} lines of Rust: {} typos in {took:?}",
        text.lines().count(),
        found.len()
    );
}
