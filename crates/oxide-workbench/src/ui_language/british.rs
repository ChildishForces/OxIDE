//! English (UK), built in: the UI's text is American English, and this
//! pack respells its words as British English (`-our`, `-ise`, `-re`,
//! `-ogue`, doubled `l`…). Its words come from the two SCOWL dictionaries
//! spelling bundles (`spell/en_US.dic`, `spell/en_GB.dic`, the same
//! release): each word only American English has, paired with the one
//! word only British English has that the rules below make of it. They're
//! written to `en-GB.toml` by
//! `cargo test -p oxide-workbench --lib write_british_words -- --ignored`;
//! a test fails when the file and the dictionaries disagree.

use std::collections::{BTreeMap, BTreeSet, HashSet};

/// The pack's code and name.
pub const CODE: &str = "en-GB";
pub const NAME: &str = "English (UK)";

/// The pack (generated).
pub const PACK: &str = include_str!("en-GB.toml");

/// Words left American: names of products and standards (rust-analyzer,
/// Roslyn's analyzers, HTTP's Authorization header and OAuth's grants,
/// Java's `Serializable`).
const KEEP: &[&str] = &[
    "analyzer",
    "analyzers",
    "authorization",
    "authorizations",
    "authorize",
    "authorized",
    "authorizes",
    "authorizing",
    "unauthorized",
    "serializable",
];

/// Pairs the dictionaries can't tell: the noun (`licence`) where the
/// American word is also the British verb.
const EXTRA: &[(&str, &str)] = &[("license", "licence"), ("licenses", "licences")];

/// One step's rewrites: (American, British) pieces swapped anywhere.
const SWAPS: &[(&str, &str)] = &[
    ("or", "our"),
    ("iz", "is"),
    ("yz", "ys"),
    ("ter", "tre"),
    ("ber", "bre"),
    ("ger", "gre"),
    ("ner", "nre"),
    ("ver", "vre"),
    ("tered", "tred"),
    ("tering", "tring"),
    ("og", "ogue"),
    ("loged", "logued"),
    ("loging", "loguing"),
    ("loger", "loguer"),
    ("ense", "ence"),
    ("ment", "ement"),
    ("practic", "practis"),
    ("gray", "grey"),
    ("plow", "plough"),
    ("e", "ae"),
    ("e", "oe"),
    ("ll", "l"),
    ("aging", "ageing"),
    ("ck", "que"),
];

/// Every word one step makes of `w`: a swap at one place, or an `l`
/// doubled.
fn step(w: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (a, b) in SWAPS {
        let mut from = 0;
        while let Some(i) = w[from..].find(a) {
            let at = from + i;
            out.push(format!("{}{b}{}", &w[..at], &w[at + a.len()..]));
            from = at + 1;
        }
    }
    for (i, c) in w.char_indices() {
        if c == 'l' {
            out.push(format!("{}l{}", &w[..i], &w[i..]));
        }
    }
    out
}

/// A dictionary's words (its `.dic` expanded by the bundled `.aff`).
fn words(dic: &str) -> HashSet<String> {
    let aff = crate::spell::hunspell::Aff::parse(include_str!("../spell/en_US.aff"));
    let mut out = HashSet::new();
    crate::spell::hunspell::expand(dic, &aff, |w, _| {
        out.insert(w);
    });
    out
}

/// The British word for each American one, from the dictionaries.
pub fn pairs(us: &HashSet<String>, gb: &HashSet<String>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for u in us.difference(gb) {
        let plain = !u.is_empty() && u.bytes().all(|c| c.is_ascii_lowercase());
        if !plain || KEEP.contains(&u.as_str()) {
            continue;
        }
        // The British-only word first, then any British word (`analyzes`
        // → `analyses`, a plural in both); one step, then two.
        let pick = |cands: &BTreeSet<String>| -> Option<String> {
            let only: Vec<&String> = cands
                .iter()
                .filter(|g| gb.contains(*g) && !us.contains(*g))
                .collect();
            let any: Vec<&String> = cands.iter().filter(|g| gb.contains(*g)).collect();
            match (only.as_slice(), any.as_slice()) {
                ([g], _) => Some((*g).clone()),
                ([], [g]) => Some((*g).clone()),
                _ => None,
            }
        };
        let one: BTreeSet<String> = step(u).into_iter().collect();
        let found = pick(&one).or_else(|| {
            let two: BTreeSet<String> = one.iter().flat_map(|w| step(w)).collect();
            pick(&two)
        });
        if let Some(g) = found {
            out.insert(u.clone(), g);
        }
    }
    for (u, g) in EXTRA {
        out.insert(u.to_string(), g.to_string());
    }
    out
}

/// The pack's text.
pub fn generate() -> String {
    let us = words(include_str!("../spell/en_US.dic"));
    let gb = words(include_str!("../spell/en_GB.dic"));
    let mut out = format!(
        "# English (UK): American English respelled as British. Generated from\n\
         # spell/en_US.dic and spell/en_GB.dic by ui_language/british.rs; don't edit\n\
         # (run the ignored test `write_british_words`).\n\
         language = \"{CODE}\"\nname = \"{NAME}\"\n\n[words]\n"
    );
    for (u, g) in pairs(&us, &gb) {
        out.push_str(&format!("{u} = \"{g}\"\n"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore]
    fn write_british_words() {
        // Tests run in the crate's folder.
        let path = "src/ui_language/en-GB.toml";
        std::fs::write(path, generate()).unwrap();
    }

    #[test]
    fn the_british_words_are_current() {
        assert!(
            generate() == PACK,
            "en-GB.toml is out of date: run the ignored test `write_british_words`"
        );
    }

    #[test]
    fn the_pack_respells_british() {
        // Parsed once, at start, before any window (D-1063's numbers).
        let t = std::time::Instant::now();
        let c = oxide_ui::i18n::Catalog::parse(PACK).unwrap();
        eprintln!("en-GB.toml parsed in {:?}", t.elapsed());
        let t = std::time::Instant::now();
        let long =
            "Settings ▸ Appearance & Behavior ▸ Color Scheme: the colors of the editor".repeat(4);
        for _ in 0..10_000 {
            std::hint::black_box(c.respell(std::hint::black_box(&long)));
        }
        eprintln!(
            "respelled a {}-byte text in {:?}",
            long.len(),
            t.elapsed() / 10_000
        );
        assert_eq!((c.code.as_str(), c.name.as_str()), (CODE, NAME));
        assert!(c.words() > 2000, "{}", c.words());
        for (us, gb) in [
            ("Color Scheme", "Colour Scheme"),
            ("Appearance & Behavior", "Appearance & Behaviour"),
            ("Optimize Imports", "Optimise Imports"),
            ("Center the caret", "Centre the caret"),
            ("Canceled", "Cancelled"),
            ("Labeled favorites", "Labelled favourites"),
            ("Analyze Code", "Analyse Code"),
            ("The License", "The Licence"),
            ("SchemaStore's catalog", "SchemaStore's catalogue"),
            ("Centered", "Centred"),
            ("Gray", "Grey"),
        ] {
            assert_eq!(c.respell(us).as_deref(), Some(gb), "{us}");
        }
        // Computing's words, names and standards stay.
        for same in [
            "Program",
            "Dialog",
            "Disk",
            "Roslyn analyzers",
            "Authorization header",
            "Serializable",
            "Dependents",
            "Artifacts",
            "Licensed under MIT",
        ] {
            assert_eq!(c.respell(same), None, "{same}");
        }
    }
}
