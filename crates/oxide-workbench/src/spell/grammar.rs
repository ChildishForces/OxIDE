//! Grammar and style checks (S23, the maintainer's choice: Harper, pure Rust,
//! in-process, English), as IntelliJ's Grazie: the **Grammar** inspection
//! ("Proofreading ▸ Grammar") over the same places spelling reads as
//! prose: comments and prose files (not code, names or string literals).
//! Comment markers are blanked first, and the text is read as Markdown, so
//! code spans and links in doc comments aren't checked. Harper's own
//! spellchecker is off (the Typo inspection checks spelling). Each
//! problem's fixes are Harper's suggestions; the dialect (American,
//! British, Canadian, Australian, Indian) is a setting.

use std::ops::Range;
use std::sync::{Arc, Mutex};

use harper_core::linting::{LintGroup, LintKind, Linter, Suggestion};
use harper_core::spell::FstDictionary;
use harper_core::{Dialect, Document};

use super::{Region, Spelling};
use crate::inspections::{
    Fix, FixAction, Found, InspectionContribution, InspectionDef, Level, LocalRequest,
};
use crate::settings::SettingDef;

/// The Grammar inspection's id (IntelliJ's Grazie).
pub const GRAMMAR: &str = "GrazieInspection";
/// Its problems' source.
pub const SOURCE: &str = "Grammar";
/// The dialect, on Settings ▸ Editor ▸ Natural Languages ▸ Grammar.
pub const PAGE: &str = "Editor/Natural Languages/Grammar";
pub const DIALECT_KEY: &str = "grammar.dialect";

/// The dialects Harper knows, after the spelling's English (`""`).
const DIALECTS: [(&str, &str); 6] = [
    ("", "As spelling's English"),
    ("american", "American English"),
    ("british", "British English"),
    ("canadian", "Canadian English"),
    ("australian", "Australian English"),
    ("indian", "Indian English"),
];

/// Harper's rules left off: spelling is the Typo inspection's; comments
/// often start lower case; title case in headings is a house style; runs
/// of spaces are how comments align text (and what blanking markers
/// leaves).
const OFF: &[&str] = &[
    "SpellCheck",
    "SentenceCapitalization",
    "UseTitleCase",
    "NoFrenchSpaces",
];

pub fn settings() -> Vec<SettingDef> {
    vec![
        SettingDef::choice(DIALECT_KEY, "English dialect", PAGE, &DIALECTS, "")
            .help("The English the Grammar inspection expects: its spellings and usage (color or colour, practice or practise). By default the English spelling checks, chosen on Natural Languages."),
    ]
}

fn dialect_of(key: &str) -> Dialect {
    match key {
        "british" => Dialect::British,
        "canadian" => Dialect::Canadian,
        "australian" => Dialect::Australian,
        "indian" => Dialect::Indian,
        _ => Dialect::American,
    }
}

/// The linter, made once per dialect (its rules and dictionary take a
/// moment), shared by the workers.
static LINTER: Mutex<Option<(String, LintGroup)>> = Mutex::new(None);
/// The dialect chosen.
static DIALECT: Mutex<String> = Mutex::new(String::new());

/// The dialect from the settings (`""`: as `spelling`, the English
/// spelling checks).
pub fn set_dialect(key: &str, spelling: super::English) {
    let key = match (key, spelling) {
        ("", super::English::British) => "british",
        ("", super::English::American) => "american",
        (k, _) => k,
    };
    if let Ok(mut d) = DIALECT.lock() {
        *d = key.to_string();
    }
}

fn linter_for(key: &str) -> LintGroup {
    let mut g = LintGroup::new_curated(FstDictionary::curated(), dialect_of(key));
    for r in OFF {
        g.config.set_rule_enabled(*r, false);
    }
    g
}

/// A problem in a piece of text: where (bytes), what, and its
/// replacements (bytes, text, the fix's title).
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub range: Range<usize>,
    pub message: String,
    pub fixes: Vec<(Range<usize>, String, String)>,
}

/// `text` with comment markers blanked (same bytes, spaces): a line's
/// leading `///`, `//!`, `//`, `/*`, `*`, `#`, `--`, `;`, and a closing
/// `*/` or `-->`, so they aren't read as prose.
pub fn blank_markers(text: &str) -> String {
    const LEADS: [&str; 12] = [
        "///", "//!", "//", "/**", "/*", "<!--", "*", "#", "--", ";;", ";", "\"\"\"",
    ];
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let indent = line.len() - line.trim_start().len();
        let rest = &line[indent..];
        let lead = LEADS
            .iter()
            .find(|l| rest.starts_with(**l))
            .map_or(0, |l| l.len());
        let mut l = format!("{}{}", " ".repeat(indent + lead), &rest[lead..]);
        for close in ["*/", "-->", "\"\"\""] {
            if let Some(i) = l.rfind(close)
                && l[i + close.len()..].trim().is_empty()
            {
                l.replace_range(i..i + close.len(), &" ".repeat(close.len()));
            }
        }
        out.push_str(&l);
    }
    out
}

/// What Harper finds in `text` (Markdown), in the dialect chosen,
/// leaving OxIDE's programming words as written.
pub fn check(text: &str) -> Vec<Problem> {
    check_as(text, true, &|w| {
        super::programming().contains(&w.to_lowercase())
    })
}

/// `text` without suppression comments (`noinspection …`): same bytes,
/// those lines blank.
fn without_suppressions(text: &str) -> String {
    text.split_inclusive('\n')
        .map(|l| {
            if l.contains("noinspection") {
                let end = l.trim_end_matches(['\n', '\r']).len();
                format!("{}{}", " ".repeat(end), &l[end..])
            } else {
                l.to_string()
            }
        })
        .collect()
}

/// What Harper finds in `text`, read as Markdown or as plain English.
/// A lint on a single word `technical` knows (a programming word: `sql`,
/// `glsl`, `ctor`) is dropped: Harper's own dictionary would capitalize
/// it, split it or expand it (D-1127). A repeated word is still one.
pub fn check_as(text: &str, markdown: bool, technical: &dyn Fn(&str) -> bool) -> Vec<Problem> {
    let owned = without_suppressions(text);
    let text = owned.as_str();
    if text.trim().is_empty() {
        return Vec::new();
    }
    let key = DIALECT.lock().map(|d| d.clone()).unwrap_or_default();
    // A panic in a rule (below) is caught while the lock is held; a
    // poisoned lock is taken all the same, so one can't end grammar
    // checking for the session.
    let mut slot = LINTER.lock().unwrap_or_else(|e| e.into_inner());
    if slot.as_ref().is_none_or(|(k, _)| *k != key) {
        *slot = Some((key.clone(), linter_for(&key)));
    }
    let Some((_, linter)) = slot.as_mut() else {
        return Vec::new();
    };
    let doc = if markdown {
        Document::new_markdown_default_curated(text)
    } else {
        Document::new_plain_english_curated(text)
    };
    // Chars to bytes.
    let mut bytes: Vec<usize> = text.char_indices().map(|(b, _)| b).collect();
    bytes.push(text.len());
    let at = |c: usize| bytes.get(c).copied().unwrap_or(text.len());
    // Harper's rules can panic on text they don't expect (harper-core
    // 3.2's `MultipleFrequencyAdverbs` asserts on "always Never"): that
    // text gets no grammar problems, and the linter, which may be left
    // half-way through a lint, is made again next time (D-1094).
    // It's logged, not counted as an IDE error (D-1798401399).
    let Some(lints) = crate::logs::contained(|| linter.lint(&doc)) else {
        *slot = None;
        return Vec::new();
    };
    let mut out: Vec<Problem> = lints
        .into_iter()
        .filter(|lint| {
            let word = &text[at(lint.span.start)..at(lint.span.end)];
            lint.lint_kind == LintKind::Repetition
                || word.is_empty()
                || word.contains(|c: char| c.is_whitespace())
                || !technical(word)
        })
        .map(|lint| {
            let range = at(lint.span.start)..at(lint.span.end);
            let fixes = lint
                .suggestions
                .iter()
                .take(5)
                .map(|s| match s {
                    Suggestion::ReplaceWith(chars) => {
                        let t: String = chars.iter().collect();
                        (range.clone(), t.clone(), format!("Replace with '{t}'"))
                    }
                    Suggestion::InsertAfter(chars) => {
                        let t: String = chars.iter().collect();
                        (range.end..range.end, t.clone(), format!("Insert '{t}'"))
                    }
                    Suggestion::Remove => (
                        range.clone(),
                        String::new(),
                        format!("Remove '{}'", &text[range.clone()]),
                    ),
                })
                .collect();
            Problem {
                range,
                message: lint.message,
                fixes,
            }
        })
        .collect();
    out.sort_by_key(|p| p.range.start);
    out
}

fn catalogue() -> Vec<InspectionDef> {
    vec![InspectionDef {
        description: "Finds grammar and style problems in comments and prose (Harper's English rules: articles, agreement, repeated words, wrong word forms, punctuation), in the English chosen on Settings ▸ Editor ▸ Natural Languages ▸ Grammar.".into(),
        level: Level::GrammarError,
        batch: false,
        ..InspectionDef::new(GRAMMAR, "Grammar", &["Proofreading"])
    }]
}

/// The Grammar inspection: its catalogue entry and its pass, over what
/// `spelling` reads as comments and prose.
pub fn contribution(spelling: &Spelling) -> InspectionContribution {
    let me = spelling.clone();
    InspectionContribution {
        catalogue: Some(catalogue),
        local: Some((
            SOURCE,
            Arc::new(move |req: &LocalRequest| {
                if (req.enabled)(GRAMMAR) {
                    inspect(&me, req)
                } else {
                    Vec::new()
                }
            }),
        )),
        ..Default::default()
    }
}

/// A file's grammar problems with their fixes.
pub fn inspect(spelling: &Spelling, req: &LocalRequest) -> Vec<Found> {
    let mut out = Vec::new();
    for (range, region) in spelling.regions(req.path, req.text) {
        if !matches!(region, Region::Comment | Region::Prose) {
            continue;
        }
        let Some(part) = req.text.get(range.clone()) else {
            continue;
        };
        // Comments (doc comments are Markdown) and documents with a
        // grammar as Markdown; a plain text file as plain English.
        let plain = region == Region::Prose
            && req
                .path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("txt"));
        let part = if region == Region::Comment {
            blank_markers(part)
        } else {
            part.to_string()
        };
        for p in check_as(&part, !plain, &|w| spelling.technical(w)) {
            let shift = |r: &Range<usize>| range.start + r.start..range.start + r.end;
            out.push(Found {
                range: shift(&p.range),
                id: GRAMMAR.into(),
                message: p.message,
                fixes: p
                    .fixes
                    .iter()
                    .map(|(r, t, title)| Fix {
                        title: title.clone(),
                        action: FixAction::Edits(vec![(shift(r), t.clone())]),
                    })
                    .collect(),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn harper_finds_grammar_and_offers_fixes() {
        set_dialect("american", crate::spell::English::American);
        let found = check("This is an test of the the checker.");
        let messages: Vec<&str> = found.iter().map(|p| p.message.as_str()).collect();
        assert!(found.len() >= 2, "{messages:?}");
        // "an test": an article fix; "the the": a repeated word.
        let an = found
            .iter()
            .find(|p| &"This is an test of the the checker."[p.range.clone()] == "an")
            .expect("the article");
        assert!(an.fixes.iter().any(|f| f.1 == "a"), "{:?}", an.fixes);
        // "the the": one "the" for both.
        let twice = found
            .iter()
            .find(|p| p.message.contains("repeat"))
            .expect("the repeated word");
        assert_eq!(twice.fixes[0].1, "the");
        // Spelling is the Typo inspection's.
        assert!(check("A sentense with a typo in it.").is_empty());
        // Code spans aren't prose, nor suppression comments.
        assert!(check("Call `an test the the` here.").is_empty());
        let left = check_as("# noinspection shout\nalpha and beta\n", false, &|_| false);
        assert!(left.is_empty(), "{left:?}");
    }

    /// A rule of Harper's that panics ("Never" capitalized after another
    /// adverb of frequency trips a `debug_assert!` in harper-core 3.2's
    /// `MultipleFrequencyAdverbs`) costs that text its grammar results,
    /// not the inspection thread or the checks after it (D-1094).
    #[test]
    fn a_panicking_rule_leaves_the_checker_working() {
        set_dialect("american", crate::spell::English::American);
        let _ = check("They always Never do.");
        let found = check("This is an test.");
        assert!(
            found.iter().any(|p| p.fixes.iter().any(|f| f.1 == "a")),
            "{found:?}"
        );
    }

    /// Programming words are left as written (D-1127): Harper's own
    /// dictionary would make `sql` "SQL", `numpy` "NumPy", `ctor` "ct or"
    /// and `config` "configuration". A word only the user's list knows
    /// counts too; grammar around them, and a repeated one, still count.
    #[test]
    fn programming_words_are_left_as_written() {
        set_dialect("american", crate::spell::English::American);
        let text = "We keep the rows in a sql db, read the json config and the toml.";
        let found = check(text);
        assert!(found.is_empty(), "{found:?}");
        let text = "The impl block holds the ctor of the vtable.";
        assert!(check(text).is_empty(), "{:?}", check(text));
        // Unknown to the platform's list: Harper's capitalization stands
        // until a list (a language's, the user's) knows it.
        let text = "The arrays come from numpy here.";
        assert!(!check_as(text, true, &|_| false).is_empty());
        assert!(check_as(text, true, &|w| w == "numpy").is_empty());
        // Grammar is still checked, and a repeated word is still one.
        let found = check("This is an test of the sql sql query.");
        assert!(
            found.iter().any(|p| p.fixes.iter().any(|f| f.1 == "a")),
            "{found:?}"
        );
        assert!(
            found.iter().any(|p| p.message.contains("repeat")),
            "{found:?}"
        );
    }

    #[test]
    fn comment_markers_are_blanked() {
        let c = "/// The docs.\n    // A line\n/* block */\n# hash\n";
        let b = blank_markers(c);
        assert_eq!(b.len(), c.len());
        assert_eq!(b, "    The docs.\n       A line\n   block   \n  hash\n");
    }
}
