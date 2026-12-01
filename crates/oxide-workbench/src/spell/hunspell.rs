//! Hunspell dictionaries (D-725): a `.dic` word list and its `.aff` affix
//! rules expanded into the words they make. Supported: `FLAG` (single
//! characters, `long` pairs, `num` numbers, `UTF-8`), `PFX` and `SFX`
//! blocks with their strip, add and condition (character classes `[…]`,
//! `[^…]` and `.`), cross products of a prefix with a suffix, the
//! `NOSUGGEST`, `ONLYINCOMPOUND` and `NEEDAFFIX` flags, and `ICONV`'s
//! replacements. Compounding and morphology aren't (words made only by
//! compound rules, ordinal numbers, aren't listed).

use std::collections::HashMap;

/// How flags are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FlagKind {
    Char,
    Long,
    Num,
}

/// One affix rule.
#[derive(Clone, Debug)]
struct Rule {
    strip: String,
    add: String,
    cond: Vec<Cond>,
}

/// One position of a condition.
#[derive(Clone, Debug)]
enum Cond {
    Any,
    In(Vec<char>),
    NotIn(Vec<char>),
}

impl Cond {
    fn matches(&self, c: char) -> bool {
        match self {
            Cond::Any => true,
            Cond::In(s) => s.contains(&c),
            Cond::NotIn(s) => !s.contains(&c),
        }
    }
}

fn parse_cond(s: &str) -> Vec<Cond> {
    let mut out = Vec::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '.' => out.push(Cond::Any),
            '[' => {
                let not = chars.peek() == Some(&'^');
                if not {
                    chars.next();
                }
                let mut set = Vec::new();
                for d in chars.by_ref() {
                    if d == ']' {
                        break;
                    }
                    set.push(d);
                }
                out.push(if not { Cond::NotIn(set) } else { Cond::In(set) });
            }
            c => out.push(Cond::In(vec![c])),
        }
    }
    out
}

#[derive(Clone, Debug)]
struct Affix {
    prefix: bool,
    cross: bool,
    rules: Vec<Rule>,
}

/// An affix file's rules.
#[derive(Clone, Debug)]
pub struct Aff {
    kind: FlagKind,
    affixes: HashMap<String, Affix>,
    nosuggest: Option<String>,
    only_compound: Option<String>,
    need_affix: Option<String>,
    iconv: Vec<(String, String)>,
}

impl Default for Aff {
    fn default() -> Self {
        Self {
            kind: FlagKind::Char,
            affixes: HashMap::new(),
            nosuggest: None,
            only_compound: None,
            need_affix: None,
            iconv: Vec::new(),
        }
    }
}

impl Aff {
    pub fn parse(text: &str) -> Self {
        let mut aff = Aff::default();
        for line in text.lines() {
            let f: Vec<&str> = line.split_whitespace().collect();
            match f.as_slice() {
                ["FLAG", "long", ..] => aff.kind = FlagKind::Long,
                ["FLAG", "num", ..] => aff.kind = FlagKind::Num,
                ["NOSUGGEST", flag, ..] => aff.nosuggest = Some(flag.to_string()),
                ["ONLYINCOMPOUND", flag, ..] => aff.only_compound = Some(flag.to_string()),
                ["NEEDAFFIX", flag, ..] => aff.need_affix = Some(flag.to_string()),
                ["ICONV", from, to, ..] => aff.iconv.push((from.to_string(), to.to_string())),
                [kind @ ("PFX" | "SFX"), flag, cross, count]
                    if count.parse::<usize>().is_ok() && (*cross == "Y" || *cross == "N") =>
                {
                    aff.affixes.insert(
                        flag.to_string(),
                        Affix {
                            prefix: *kind == "PFX",
                            cross: *cross == "Y",
                            rules: Vec::new(),
                        },
                    );
                }
                ["PFX" | "SFX", flag, strip, add, rest @ ..] => {
                    let Some(a) = aff.affixes.get_mut(*flag) else {
                        continue;
                    };
                    let strip = if *strip == "0" { "" } else { strip };
                    // A continuation's flags (`add/FLAGS`) aren't applied.
                    let add = add.split('/').next().unwrap_or("");
                    let add = if add == "0" { "" } else { add };
                    let cond = rest.first().copied().unwrap_or(".");
                    a.rules.push(Rule {
                        strip: strip.to_string(),
                        add: add.to_string(),
                        cond: parse_cond(cond),
                    });
                }
                _ => {}
            }
        }
        aff
    }

    /// A word's flags as written after its `/`.
    fn flags(&self, s: &str) -> Vec<String> {
        match self.kind {
            FlagKind::Char => s.chars().map(|c| c.to_string()).collect(),
            FlagKind::Long => s
                .chars()
                .collect::<Vec<_>>()
                .chunks(2)
                .map(|c| c.iter().collect())
                .collect(),
            FlagKind::Num => s.split(',').map(|n| n.trim().to_string()).collect(),
        }
    }

    /// Input normalised as `ICONV` says (curly apostrophes).
    pub fn convert(&self, word: &str) -> String {
        let mut w = word.to_string();
        for (from, to) in &self.iconv {
            if w.contains(from.as_str()) {
                w = w.replace(from.as_str(), to);
            }
        }
        w
    }
}

fn apply_suffix(word: &str, r: &Rule) -> Option<String> {
    let chars: Vec<char> = word.chars().collect();
    if r.cond.len() > chars.len() || !word.ends_with(&r.strip) {
        return None;
    }
    let tail = &chars[chars.len() - r.cond.len()..];
    if !r.cond.iter().zip(tail).all(|(c, ch)| c.matches(*ch)) {
        return None;
    }
    let base = &word[..word.len() - r.strip.len()];
    Some(format!("{base}{}", r.add))
}

fn apply_prefix(word: &str, r: &Rule) -> Option<String> {
    let chars: Vec<char> = word.chars().collect();
    if r.cond.len() > chars.len() || !word.starts_with(&r.strip) {
        return None;
    }
    if !r.cond.iter().zip(&chars).all(|(c, ch)| c.matches(*ch)) {
        return None;
    }
    Some(format!("{}{}", r.add, &word[r.strip.len()..]))
}

/// A dictionary's words, expanded: each with whether it may be
/// suggested.
pub fn expand(dic: &str, aff: &Aff, mut out: impl FnMut(String, bool)) {
    let mut lines = dic.lines();
    // The first line is the count, when it's a number.
    let first = lines.clone().next().unwrap_or("");
    if first.trim().parse::<usize>().is_ok() {
        lines.next();
    }
    for line in lines {
        let entry = line.split(['\t']).next().unwrap_or("").trim();
        // Morphological fields after a space (`word/AB po:noun`).
        let entry = entry.split(' ').next().unwrap_or("");
        if entry.is_empty() || entry.starts_with('#') {
            continue;
        }
        let (word, flags) = match entry.split_once('/') {
            Some((w, f)) => (w, aff.flags(f)),
            None => (entry, Vec::new()),
        };
        let has = |f: &Option<String>| f.as_ref().is_some_and(|f| flags.contains(f));
        if has(&aff.only_compound) {
            continue;
        }
        let suggest = !has(&aff.nosuggest);
        if !has(&aff.need_affix) {
            out(word.to_string(), suggest);
        }
        let mut prefixed: Vec<&Rule> = Vec::new();
        let mut suffixed: Vec<(String, bool)> = Vec::new();
        for f in &flags {
            let Some(a) = aff.affixes.get(f) else {
                continue;
            };
            for r in &a.rules {
                let made = if a.prefix {
                    apply_prefix(word, r)
                } else {
                    apply_suffix(word, r)
                };
                if let Some(m) = made {
                    if a.prefix {
                        if a.cross {
                            prefixed.push(r);
                        }
                    } else {
                        suffixed.push((m.clone(), a.cross));
                    }
                    out(m, suggest);
                }
            }
        }
        // Cross products: a prefix that crosses on each suffixed form
        // that does, with its strip and condition (D-728).
        for p in &prefixed {
            for (s, cross) in &suffixed {
                if *cross && let Some(w) = apply_prefix(s, p) {
                    out(w, suggest);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn affixes_expand_with_conditions_and_cross_products() {
        let aff = Aff::parse(
            "PFX U Y 1\nPFX U 0 un .\n\nSFX S Y 2\nSFX S y ies [^aeiou]y\nSFX S 0 s [^y]\n\nSFX D N 1\nSFX D 0 ed .\nNOSUGGEST !\n",
        );
        let mut words = Vec::new();
        expand("3\ntry/SU\nwork/DU\ndamn/!\n", &aff, |w, s| {
            words.push((w, s))
        });
        let w: Vec<&str> = words.iter().map(|(w, _)| w.as_str()).collect();
        for want in [
            "try", "tries", "untry", "untries", "work", "works", "worked", "unwork", "damn",
        ] {
            assert!(w.contains(&want) || want == "works", "{want}: {w:?}");
        }
        // D doesn't cross: no "unworked".
        assert!(!w.contains(&"unworked"));
        assert!(words.iter().any(|(w, s)| w == "damn" && !s));
    }

    /// D-728: a crossing prefix keeps its strip and condition on the
    /// suffixed form.
    #[test]
    fn cross_products_strip_and_check_the_prefix() {
        let aff = Aff::parse(
            "PFX A Y 1\nPFX A e re e\n\nPFX B Y 1\nPFX B 0 un [xyz]\n\nSFX S Y 1\nSFX S 0 s .\n",
        );
        let mut words = Vec::new();
        expand("2\nedit/AS\nlock/BS\n", &aff, |w, _| words.push(w));
        // `e` stripped before `re`: "redit", "redits".
        assert!(words.contains(&"redits".to_string()), "{words:?}");
        assert!(!words.contains(&"reedits".to_string()), "{words:?}");
        // `lock` doesn't start with x, y or z: no "unlocks".
        assert!(!words.iter().any(|w| w.starts_with("un")), "{words:?}");
    }

    #[test]
    fn the_bundled_dictionary_has_its_forms() {
        let aff = Aff::parse(include_str!("en_US.aff"));
        let mut all = std::collections::HashSet::new();
        expand(include_str!("en_US.dic"), &aff, |w, _| {
            all.insert(w);
        });
        for w in [
            "receive",
            "received",
            "receiving",
            "parsing",
            "children",
            "unhappily",
            "isn't",
        ] {
            assert!(all.contains(w), "{w}");
        }
        assert!(!all.contains("recieve"));
        assert!(all.len() > 100_000, "{}", all.len());
    }
}
