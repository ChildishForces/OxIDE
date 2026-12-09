//! Spellchecking (D-725 to D-727), IntelliJ's spellchecker:
//!
//! - **The dictionary:** SCOWL's American English (size 60), as the
//!   Hunspell `en_US` dictionary LibreOffice ships (`en_US.dic`, `.aff`;
//!   its copyright and permission in `NOTICE-en_US.txt`), or SCOWL's
//!   British English with `-ise` (`en_GB.dic`, the same release, whose
//!   `.aff` is the same; `NOTICE-en_GB.txt`): the one Settings ▸ Editor ▸
//!   Natural Languages chooses, by default the UI's English (the system's
//!   when the UI isn't English). Expanded on a worker when first needed;
//!   plus OxIDE's list of programming words (`programming.dic`,
//!   naming no language or tool), the languages' own words (their
//!   `LanguageContributions::dictionary`: a language's keywords and
//!   tools, D-723), the user's words (application and project) and their
//!   own dictionaries (plain word lists, or Hunspell `.dic` with its
//!   `.aff`). The languages' words and the user's dictionaries are read
//!   and merged on a worker when they change (their files looked at again
//!   at most every few seconds, on a worker), never on the UI thread, which
//!   only reads what's merged (D-723).
//! - **What's checked:** comments and string literals, by the file's
//!   grammar's highlight captures (injected languages' too, so every
//!   language with a grammar is checked without naming it); declared names
//!   (the grammar's symbols, and parameters); prose files (a grammar whose
//!   captures are `text.*` or `markup.*`, or a `.txt` file), leaving out
//!   code, links and other languages in them. Identifiers are split at
//!   case changes, underscores and digits; words of two letters or fewer,
//!   all-capital words, words with letters outside ASCII, and chunks that
//!   are URLs, e-mail addresses or paths are left alone.
//! - **The Typo inspection** ("Proofreading ▸ Typo"): a local pass
//!   (D-710) with IntelliJ's fixes: **Typo: Change to '…'** for each of
//!   the closest words (Damerau-Levenshtein distance up to 2), **Typo:
//!   Rename to '…'** for a declared name (the language server's rename),
//!   and **Save '…' to dictionary** / **to project-level dictionary**.

pub mod grammar;
pub mod hunspell;
pub mod languages;

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use crate::inspections::{
    Fix, FixAction, Found, InspectionContribution, InspectionDef, Level, LocalRequest,
};

/// The Typo inspection's id (IntelliJ's).
pub const TYPO: &str = "SpellCheckingInspection";
/// Its problems' source.
pub const SOURCE: &str = "Spelling";
/// Settings: the options (the Typo inspection's), the user's words and
/// dictionaries, the project's words (mirrored to `PROJECT_FILE`).
pub const PAGE: &str = "Editor/Natural Languages/Spelling";
pub const CODE_KEY: &str = "spelling.code";
pub const LITERALS_KEY: &str = "spelling.literals";
pub const COMMENTS_KEY: &str = "spelling.comments";
pub const WORDS_KEY: &str = "spelling.words";
pub const DICTIONARIES_KEY: &str = "spelling.dictionaries";
pub const PROJECT_KEY: &str = "spelling.project_words";
pub const PROJECT_FILE: &str = ".oxide/dictionary.txt";

/// How many words a fix list suggests.
const SUGGESTIONS: usize = 5;

/// A word list: every word (lower case) to look up, and those that may be
/// suggested by length.
#[derive(Default)]
pub struct Dictionary {
    words: HashSet<Box<str>>,
    by_len: Vec<Vec<Box<str>>>,
}

impl Dictionary {
    fn add(&mut self, word: &str, suggest: bool) {
        let w: Box<str> = word.to_lowercase().into();
        let len = w.chars().count();
        if self.words.insert(w.clone())
            && suggest
            && w.chars().all(|c| c.is_alphabetic() || c == '\'')
        {
            if self.by_len.len() <= len {
                self.by_len.resize_with(len + 1, Vec::new);
            }
            self.by_len[len].push(w);
        }
    }

    pub fn contains(&self, lower: &str) -> bool {
        self.words.contains(lower)
    }

    pub fn len(&self) -> usize {
        self.words.len()
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// A Hunspell `.dic` with its `.aff` (the affix rules), or a plain
    /// list of words when there's no `.aff`.
    pub fn load(&mut self, dic: &str, aff: Option<&str>) {
        let aff = aff.map(hunspell::Aff::parse).unwrap_or_default();
        hunspell::expand(dic, &aff, |w, suggest| self.add(&w, suggest));
    }
}

/// Settings ▸ Editor ▸ Natural Languages: the English spelling checks
/// (`""`: the UI's, [`crate::ui_language::english`]; `en_US`, `en_GB`).
pub const ENGLISH_KEY: &str = "spelling.english";

/// The bundled Englishes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum English {
    American,
    British,
}

impl English {
    /// The setting's value (`""` the UI's English).
    pub fn from_setting(v: &str) -> English {
        let v = if v.is_empty() {
            crate::ui_language::english()
        } else {
            v
        };
        if v == "en_GB" {
            English::British
        } else {
            English::American
        }
    }

    /// Its name, as Natural Languages lists it.
    pub fn name(self) -> &'static str {
        match self {
            English::American => "English (United States)",
            English::British => "English (United Kingdom)",
        }
    }
}

static AMERICAN: OnceLock<Dictionary> = OnceLock::new();
static BRITISH: OnceLock<Dictionary> = OnceLock::new();
/// The English in use: 0 not chosen yet (the UI's), 1 American, 2 British.
static ENGLISH: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// The English spelling checks.
pub fn english() -> English {
    use std::sync::atomic::Ordering;
    match ENGLISH.load(Ordering::Acquire) {
        1 => English::American,
        2 => English::British,
        _ => {
            let e = English::from_setting("");
            let _ = ENGLISH.compare_exchange(0, code(e), Ordering::AcqRel, Ordering::Acquire);
            english()
        }
    }
}

fn code(e: English) -> u8 {
    match e {
        English::American => 1,
        English::British => 2,
    }
}

/// Check `e` from now on (its dictionary loaded on a worker): whether it
/// changed.
pub fn set_english(e: English) -> bool {
    let was = ENGLISH.swap(code(e), std::sync::atomic::Ordering::AcqRel);
    warm();
    was != code(e)
}

/// One English's dictionary with OxIDE's programming words (loaded on
/// first use).
pub fn dictionary(e: English) -> &'static Dictionary {
    let (cell, dic) = match e {
        English::American => (&AMERICAN, include_str!("en_US.dic")),
        English::British => (&BRITISH, include_str!("en_GB.dic")),
    };
    cell.get_or_init(|| {
        let mut d = Dictionary::default();
        // SCOWL's two Englishes share their affix rules.
        d.load(dic, Some(include_str!("en_US.aff")));
        d.load(include_str!("programming.dic"), None);
        d
    })
}

/// OxIDE's programming words alone (`programming.dic`), apart from
/// English's: the Grammar inspection leaves them as written (D-1127).
pub fn programming() -> &'static Dictionary {
    static WORDS: OnceLock<Dictionary> = OnceLock::new();
    WORDS.get_or_init(|| {
        let mut d = Dictionary::default();
        d.load(include_str!("programming.dic"), None);
        d
    })
}

/// The bundled dictionary in use (loaded on first use; [`warm`] loads it
/// early).
pub fn bundled() -> &'static Dictionary {
    dictionary(english())
}

/// Whether the bundled dictionary in use has loaded (the UI thread checks
/// only then).
pub fn ready() -> bool {
    match english() {
        English::American => AMERICAN.get().is_some(),
        English::British => BRITISH.get().is_some(),
    }
}

/// Load the bundled dictionary in use on a worker, so the first check
/// doesn't wait for it.
pub fn warm() {
    if !ready() {
        let _ = std::thread::Builder::new()
            .name("dictionary".into())
            .spawn(|| {
                bundled();
            });
    }
}

/// The Damerau-Levenshtein distance (optimal string alignment) between
/// `a` and `b`, or `None` past `max`.
pub fn distance(a: &[char], b: &[char], max: usize) -> Option<usize> {
    if a.len().abs_diff(b.len()) > max {
        return None;
    }
    let (n, m) = (a.len(), b.len());
    let mut prev2 = vec![0usize; m + 1];
    let mut prev: Vec<usize> = (0..=m).collect();
    let mut cur = vec![0usize; m + 1];
    for i in 1..=n {
        cur[0] = i;
        let mut row_min = cur[0];
        for j in 1..=m {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut v = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                v = v.min(prev2[j - 2] + 1);
            }
            cur[j] = v;
            row_min = row_min.min(v);
        }
        if row_min > max {
            return None;
        }
        std::mem::swap(&mut prev2, &mut prev);
        std::mem::swap(&mut prev, &mut cur);
    }
    (prev[m] <= max).then_some(prev[m])
}

/// The closest words to `word` (lower case), best first, in its case.
pub fn suggest(dict: &Dictionary, extra: &Dictionary, word: &str) -> Vec<String> {
    static CACHE: OnceLock<Mutex<HashMap<String, Vec<String>>>> = OnceLock::new();
    let lower = word.to_lowercase();
    let cache = CACHE.get_or_init(Default::default);
    let found = cache.lock().ok().and_then(|c| c.get(&lower).cloned());
    let found = found.unwrap_or_else(|| {
        let w: Vec<char> = lower.chars().collect();
        let mut sorted_w = w.clone();
        sorted_w.sort_unstable();
        // Closest first; then the same letters moved (a transposition),
        // the same first letter, the same length.
        let mut best: Vec<(usize, bool, bool, usize, &str)> = Vec::new();
        for d in [dict, extra] {
            let lo = w.len().saturating_sub(2);
            let hi = (w.len() + 2).min(d.by_len.len().saturating_sub(1));
            for len in lo..=hi {
                for cand in d.by_len.get(len).into_iter().flatten() {
                    let c: Vec<char> = cand.chars().collect();
                    if let Some(dist) = distance(&w, &c, 2) {
                        let first = c.first() != w.first();
                        let mut sorted = c.clone();
                        sorted.sort_unstable();
                        let moved = sorted != sorted_w;
                        best.push((dist, moved, first, len.abs_diff(w.len()), cand));
                    }
                }
            }
        }
        best.sort();
        let mut out: Vec<String> = Vec::new();
        for (.., c) in best {
            if !out.iter().any(|o| o == c) {
                out.push(c.to_string());
            }
            if out.len() == SUGGESTIONS {
                break;
            }
        }
        if let Ok(mut c) = cache.lock() {
            if c.len() > 4096 {
                c.clear();
            }
            c.insert(lower, out.clone());
        }
        out
    });
    found.into_iter().map(|s| same_case(word, &s)).collect()
}

/// `s` in `like`'s case: all capitals, a capital first, or as it is.
fn same_case(like: &str, s: &str) -> String {
    let upper = like
        .chars()
        .filter(|c| c.is_alphabetic())
        .all(|c| c.is_uppercase());
    if upper && like.chars().count() > 1 {
        return s.to_uppercase();
    }
    if like.chars().next().is_some_and(char::is_uppercase) {
        let mut c = s.chars();
        return c
            .next()
            .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
            .unwrap_or_default();
    }
    s.to_string()
}

/// The words of `text` to check (bytes), split as identifiers are: at
/// case changes, underscores, digits and anything not a letter; chunks
/// that are URLs, e-mail addresses or paths left out.
pub fn words(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    let chunk = |a: usize, b: usize, out: &mut Vec<Range<usize>>| {
        let p = &text[a..b];
        let skip = p.contains("://")
            || p.starts_with("www.")
            || (p.contains('@') && p.contains('.'))
            || p.contains('/')
            || p.contains('\\')
            || is_dotted(p);
        if !skip {
            split_word(p, a, out);
        }
    };
    for (i, c) in text.char_indices() {
        if c.is_whitespace() {
            if let Some(a) = start.take() {
                chunk(a, i, &mut out);
            }
        } else if start.is_none() {
            start = Some(i);
        }
    }
    if let Some(a) = start {
        chunk(a, text.len(), &mut out);
    }
    out
}

/// `a.b` with letters on both sides of a dot (a file name, a path in
/// code: `std.io`), not a sentence's full stop.
fn is_dotted(p: &str) -> bool {
    let c: Vec<char> = p.chars().collect();
    c.windows(3)
        .any(|w| w[0].is_alphanumeric() && w[1] == '.' && w[2].is_alphanumeric())
}

/// The words of one chunk (no white space), at `base`.
fn split_word(p: &str, base: usize, out: &mut Vec<Range<usize>>) {
    let chars: Vec<(usize, char)> = p.char_indices().collect();
    // Runs of letters and digits that are numbers, not words (D-728):
    // `0x…` (hexadecimal and the like), and hexadecimal digits with a
    // digit among them (a hash, a UUID's parts).
    let mut number = vec![false; chars.len()];
    let mut k = 0;
    while k < chars.len() {
        if !chars[k].1.is_ascii_alphanumeric() {
            k += 1;
            continue;
        }
        let start = k;
        while k < chars.len() && chars[k].1.is_ascii_alphanumeric() {
            k += 1;
        }
        let run: Vec<char> = chars[start..k].iter().map(|c| c.1).collect();
        let prefixed = run.len() > 2 && run[0] == '0' && run[1].is_ascii_alphabetic();
        let hex = run.iter().all(char::is_ascii_hexdigit)
            && run.iter().any(char::is_ascii_digit)
            && run.iter().any(char::is_ascii_alphabetic);
        if prefixed || hex {
            number[start..k].fill(true);
        }
    }
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].1.is_alphabetic() || number[i] {
            i += 1;
            continue;
        }
        // A run of letters (with apostrophes between letters).
        let start = i;
        let mut end = i;
        while end < chars.len()
            && (chars[end].1.is_alphabetic()
                || (chars[end].1 == '\'' || chars[end].1 == '’')
                    && end + 1 < chars.len()
                    && chars[end + 1].1.is_alphabetic()
                    && end > start)
        {
            end += 1;
        }
        // Split at case changes: `parseHTTPResponse`.
        let mut s = start;
        for k in start + 1..end {
            let (prev, c) = (chars[k - 1].1, chars[k].1);
            let next = chars.get(k + 1).map(|x| x.1);
            let boundary = (prev.is_lowercase() && c.is_uppercase())
                || (prev.is_uppercase()
                    && c.is_uppercase()
                    && next.is_some_and(char::is_lowercase));
            if boundary {
                out.push(base + chars[s].0..base + chars[k].0);
                s = k;
            }
        }
        let end_byte = chars.get(end).map_or(p.len(), |x| x.0);
        out.push(base + chars[s].0..base + end_byte);
        i = end;
    }
}

/// Whether a word needs looking up at all.
fn checkable(w: &str, non_ascii: bool) -> bool {
    let letters = w.chars().filter(|c| c.is_alphabetic()).count();
    letters > 2
        && (non_ascii || w.is_ascii())
        && !w
            .chars()
            .filter(|c| c.is_alphabetic())
            .all(|c| c.is_uppercase())
}

/// The options and the user's words, shared with the passes.
#[derive(Default)]
pub struct State {
    pub code: bool,
    pub literals: bool,
    pub comments: bool,
    /// The application's and the project's words (lower case).
    pub words: HashSet<String>,
    /// The user's dictionaries' files, then the languages added (S23).
    pub dictionaries: Vec<PathBuf>,
    /// Languages besides English are installed: words with letters
    /// outside ASCII are checked too (S23).
    pub non_ascii: bool,
    /// Words saved from a fix, to persist: (word, to the project's).
    pub saves: Vec<(String, bool)>,
    /// The file's grammar (by path) and the languages it injects.
    pub grammar_for: Option<GrammarFor>,
    pub languages: Option<oxide_syntax::Languages>,
    /// The languages' words (D-723), and the user's dictionaries and
    /// languages' words merged, as last read (on a worker).
    pub language_words: Vec<&'static str>,
    extra: Arc<Dictionary>,
    /// What `extra` was read from: the files and their times, and how
    /// many language word lists; when the files were last looked at.
    extra_from: Option<(Vec<PathBuf>, Vec<Option<std::time::SystemTime>>, usize)>,
    extra_checked: Option<std::time::Instant>,
    /// Called when `extra` is read again (the files inspected again).
    pub on_reload: Option<Arc<dyn Fn() + Send + Sync>>,
}

/// How often a worker looks at the user's dictionaries' files for changes.
const RECHECK: std::time::Duration = std::time::Duration::from_secs(5);

/// Finds a file's grammar.
pub type GrammarFor = Arc<dyn Fn(&Path) -> Option<Arc<oxide_syntax::Grammar>> + Send + Sync>;

/// Spellchecking's state, shared by the workbench and the passes.
#[derive(Clone, Default)]
pub struct Spelling(pub Arc<RwLock<State>>);

/// What a word is in: a comment, a string, a declared name, prose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    Comment,
    String,
    Name,
    Prose,
}

impl Spelling {
    pub fn new() -> Self {
        Self(Arc::new(RwLock::new(State {
            code: true,
            literals: true,
            comments: true,
            ..Default::default()
        })))
    }

    /// The settings: options, words and dictionaries. Whether anything
    /// changed (the files are inspected again then).
    pub fn apply(&self, s: &crate::settings::Settings) -> bool {
        let mut words: HashSet<String> = s
            .global_value(WORDS_KEY)
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(|w| w.trim().to_lowercase()))
                    .collect()
            })
            .unwrap_or_default();
        words.extend(project_words(&s.text(PROJECT_KEY)));
        let mut dictionaries: Vec<PathBuf> = s
            .global_value(DICTIONARIES_KEY)
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(PathBuf::from))
                    .collect()
            })
            .unwrap_or_default();
        // The languages added (S23), from the data folder.
        let added = languages::installed(s);
        if let Some(data) = crate::state::data_dir() {
            dictionaries.extend(
                added
                    .iter()
                    .map(|id| languages::dic_path(&data, id))
                    .filter(|p| p.exists()),
            );
        }
        let non_ascii = !added.is_empty();
        // The English (its dictionary loaded on a worker).
        let english_changed = set_english(English::from_setting(&s.text(ENGLISH_KEY)));
        let Ok(mut st) = self.0.write() else {
            return english_changed;
        };
        let (code, literals, comments) =
            (s.bool(CODE_KEY), s.bool(LITERALS_KEY), s.bool(COMMENTS_KEY));
        let changed = english_changed
            || st.code != code
            || st.literals != literals
            || st.comments != comments
            || st.words != words
            || st.dictionaries != dictionaries
            || st.non_ascii != non_ascii;
        let reload = st.dictionaries != dictionaries;
        st.code = code;
        st.literals = literals;
        st.comments = comments;
        st.words = words;
        st.dictionaries = dictionaries;
        st.non_ascii = non_ascii;
        drop(st);
        if reload {
            self.reload_in_background();
        }
        changed
    }

    /// What to call when the dictionaries are read again (the files
    /// inspected again).
    pub fn set_on_reload(&self, f: Arc<dyn Fn() + Send + Sync>) {
        if let Ok(mut st) = self.0.write() {
            st.on_reload = Some(f);
        }
    }

    /// The languages' word lists (D-723), merged on a worker.
    pub fn set_language_words(&self, lists: Vec<&'static str>) {
        if let Ok(mut st) = self.0.write() {
            st.language_words = lists;
        }
        self.reload_in_background();
    }

    /// Read the user's dictionaries and the languages' words again on a
    /// worker, then call `on_reload`.
    fn reload_in_background(&self) {
        let me = self.clone();
        let _ = std::thread::Builder::new()
            .name("dictionaries".into())
            .spawn(move || me.reload_if_changed(true));
    }

    /// On a worker: read the user's dictionaries and the languages' words
    /// again if they changed (or `force`), and swap them in; the UI never
    /// waits for this (it reads `extra` under a read lock).
    fn reload_if_changed(&self, force: bool) {
        let (paths, lists, from) = match self.0.read() {
            Ok(st) => (
                st.dictionaries.clone(),
                st.language_words.clone(),
                st.extra_from.clone(),
            ),
            Err(_) => return,
        };
        let stamps: Vec<Option<std::time::SystemTime>> = paths
            .iter()
            .map(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok())
            .collect();
        let key = (paths.clone(), stamps, lists.len());
        if !force && from.as_ref() == Some(&key) {
            if let Ok(mut st) = self.0.write() {
                st.extra_checked = Some(std::time::Instant::now());
            }
            return;
        }
        let mut merged = Dictionary::default();
        for list in &lists {
            merged.load(list, None);
        }
        for p in &paths {
            let Ok(dic) = std::fs::read_to_string(p) else {
                continue;
            };
            let aff = std::fs::read_to_string(p.with_extension("aff")).ok();
            merged.load(&dic, aff.as_deref());
        }
        let on_reload = match self.0.write() {
            Ok(mut st) => {
                st.extra = Arc::new(merged);
                st.extra_from = Some(key);
                st.extra_checked = Some(std::time::Instant::now());
                st.on_reload.clone()
            }
            Err(_) => None,
        };
        if let Some(f) = on_reload {
            f();
        }
    }

    /// Grammars, for finding comments and strings.
    pub fn set_grammars(&self, grammar_for: GrammarFor, languages: oxide_syntax::Languages) {
        if let Ok(mut st) = self.0.write() {
            st.grammar_for = Some(grammar_for);
            st.languages = Some(languages);
        }
    }

    /// The closest words to a misspelled one.
    pub fn suggestions(&self, word: &str) -> Vec<String> {
        suggest(bundled(), &self.extra(), word)
    }

    /// Save a word (to the project's dictionary or the application's):
    /// known at once, persisted by the workbench.
    pub fn save(&self, word: &str, project: bool) {
        if let Ok(mut s) = self.0.write() {
            s.words.insert(word.to_lowercase());
            s.saves.push((word.to_lowercase(), project));
        }
    }

    /// Words saved from fixes since last asked.
    pub fn take_saves(&self) -> Vec<(String, bool)> {
        self.0
            .write()
            .map(|mut s| std::mem::take(&mut s.saves))
            .unwrap_or_default()
    }

    /// Whether a word (as written) is spelt right: in a dictionary, or
    /// the user's.
    pub fn known(&self, word: &str, extra: &Dictionary) -> bool {
        let lower = word.replace('’', "'").to_lowercase();
        let words = self
            .0
            .read()
            .map(|s| s.words.contains(&lower))
            .unwrap_or(false);
        if words || bundled().contains(&lower) || extra.contains(&lower) {
            return true;
        }
        // A possessive or a plural of an acronym-like word.
        let stem = lower
            .strip_suffix("'s")
            .or_else(|| lower.strip_suffix('\''));
        stem.is_some_and(|s| bundled().contains(s) || extra.contains(s))
    }

    /// Whether a word is a programming word rather than English's: in
    /// OxIDE's list, a language's, the user's dictionaries or the user's
    /// words. The Grammar inspection leaves such words as written (Harper
    /// would capitalize `sql` or split `ctor`; D-1127).
    pub fn technical(&self, word: &str) -> bool {
        let lower = word.replace('’', "'").to_lowercase();
        let lower = lower
            .strip_suffix("'s")
            .or_else(|| lower.strip_suffix('\''))
            .unwrap_or(&lower);
        programming().contains(lower)
            || self.extra().contains(lower)
            || self.0.read().is_ok_and(|s| s.words.contains(lower))
    }

    /// The user's dictionaries and the languages' words, merged as last
    /// read: no disk, no waiting (D-723).
    fn extra(&self) -> Arc<Dictionary> {
        self.0.read().map(|s| s.extra.clone()).unwrap_or_default()
    }

    /// Whether the user's dictionaries and the languages' words have been
    /// read since they last changed (tests).
    #[cfg(test)]
    pub fn extra_loaded(&self) -> bool {
        self.0.read().is_ok_and(|s| {
            s.extra_from
                .as_ref()
                .is_some_and(|(p, _, n)| *p == s.dictionaries && *n == s.language_words.len())
        })
    }

    /// The misspelled words in `text` (bytes), each with what it's in.
    pub fn typos(&self, path: &Path, text: &str) -> Vec<(Range<usize>, Region)> {
        let extra = self.extra();
        let non_ascii = self.0.read().is_ok_and(|s| s.non_ascii);
        let regions = self.regions(path, text);
        let mut out = Vec::new();
        for (range, region) in regions {
            let Some(part) = text.get(range.clone()) else {
                continue;
            };
            for w in words(part) {
                let word = &part[w.clone()];
                if checkable(word, non_ascii) && !self.known(word, &extra) {
                    out.push((range.start + w.start..range.start + w.end, region));
                }
            }
        }
        out.sort_by_key(|(r, _)| r.start);
        out.dedup_by_key(|(r, _)| r.start);
        out
    }

    /// What's checked in `text`: comments, strings, declared names, prose
    /// (bytes), as the options say.
    pub fn regions(&self, path: &Path, text: &str) -> Vec<(Range<usize>, Region)> {
        let (grammar_for, languages, code, literals, comments) = match self.0.read() {
            Ok(s) => (
                s.grammar_for.clone(),
                s.languages.clone(),
                s.code,
                s.literals,
                s.comments,
            ),
            Err(_) => return Vec::new(),
        };
        let grammar = grammar_for.as_ref().and_then(|f| f(path));
        let Some(grammar) = grammar else {
            // A plain text file is all prose; others without a grammar
            // aren't checked.
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            return if ext.eq_ignore_ascii_case("txt") {
                vec![(0..text.len(), Region::Prose)]
            } else {
                Vec::new()
            };
        };
        let languages = languages.unwrap_or_else(oxide_syntax::Languages::none);
        let rope = oxide_syntax::Rope::from_str(text);
        let doc = oxide_syntax::SyntaxDoc::new(grammar.clone(), &languages, &rope);
        let n = rope.len_lines();
        let mut out: Vec<(Range<usize>, Region)> = Vec::new();
        let prose = is_prose(&grammar);
        // Ranges prose leaves out: code, links, other languages.
        let mut skip: Vec<Range<usize>> = Vec::new();
        for i in doc.injections() {
            if !is_prose(&i.grammar) {
                skip.push(i.span());
            }
        }
        if prose {
            // Its code blocks and markup blocks, whatever their language.
            if let Some(tree) = doc.tree() {
                let mut cursor = tree.walk();
                'blocks: loop {
                    let node = cursor.node();
                    let kind = node.kind();
                    let block = kind.contains("code_block")
                        || kind.contains("code_fence")
                        || kind.contains("html_block");
                    if block {
                        skip.push(node.start_byte()..node.end_byte());
                    }
                    if !block && cursor.goto_first_child() {
                        continue;
                    }
                    loop {
                        if cursor.goto_next_sibling() {
                            continue 'blocks;
                        }
                        if !cursor.goto_parent() {
                            break 'blocks;
                        }
                    }
                }
            }
            // A document's highlights: what's left out of its prose.
            for layer in doc.highlight_layers(&rope, 0..n) {
                let names = layer.grammar.capture_names();
                for (line, spans) in layer.rows.into_iter().enumerate() {
                    let at = rope.line_to_byte(line);
                    for s in spans {
                        if skipped_in_prose(names[s.capture as usize]) {
                            skip.push(at + s.bytes.start..at + s.bytes.end);
                        }
                    }
                }
            }
        } else if let Some(tree) = doc.tree() {
            // Code: its tree's comments, strings and parameters, by
            // tree-sitter's naming conventions (a walk, not highlighting
            // the whole file: D-727's numbers).
            let mut cursor = tree.walk();
            'walk: loop {
                let node = cursor.node();
                let kind = node.kind();
                let r = node.start_byte()..node.end_byte();
                let mut descend = true;
                if node.is_named() {
                    if kind.contains("comment") {
                        if comments {
                            out.push((r, Region::Comment));
                        }
                        descend = false;
                    } else if is_string_kind(kind) {
                        if literals {
                            out.push((r, Region::String));
                        }
                        descend = false;
                    } else if code && kind.ends_with("parameter") {
                        let name = node
                            .child_by_field_name("pattern")
                            .or_else(|| node.child_by_field_name("name"))
                            .filter(|n| n.kind().contains("identifier"));
                        if let Some(n) = name {
                            out.push((n.start_byte()..n.end_byte(), Region::Name));
                        }
                    }
                }
                if descend && cursor.goto_first_child() {
                    continue;
                }
                loop {
                    if cursor.goto_next_sibling() {
                        continue 'walk;
                    }
                    if !cursor.goto_parent() {
                        break 'walk;
                    }
                }
            }
        }
        if prose {
            skip.sort_by_key(|r| r.start);
            let mut at = 0;
            for r in skip {
                if r.start > at {
                    out.push((at..r.start, Region::Prose));
                }
                at = at.max(r.end);
            }
            if at < text.len() {
                out.push((at..text.len(), Region::Prose));
            }
        }
        // Declared names: the grammar's symbols.
        if code && !prose {
            let mut stack: Vec<Option<usize>> = vec![None];
            let mut seen = 0;
            while let Some(parent) = stack.pop() {
                for s in doc.symbol_children(&rope, parent) {
                    seen += 1;
                    if seen > 20_000 {
                        break;
                    }
                    if let Some(start) = s.name_start {
                        let end = text[start..]
                            .char_indices()
                            .find(|(_, c)| !(c.is_alphanumeric() || *c == '_'))
                            .map_or(text.len(), |(i, _)| start + i);
                        if end > start {
                            out.push((start..end, Region::Name));
                        }
                    }
                    stack.push(Some(s.start));
                }
            }
        }
        // A word in two regions (a name inside a string) once.
        out.sort_by_key(|(r, _)| (r.start, r.end));
        out.dedup_by(|b, a| b.0.start < a.0.end && b.0.start >= a.0.start);
        out
    }

    /// The Typo inspection: its catalogue entry and its pass.
    pub fn contribution(&self) -> InspectionContribution {
        let me = self.clone();
        InspectionContribution {
            catalogue: Some(catalogue),
            local: Some((
                SOURCE,
                Arc::new(move |req: &LocalRequest| {
                    if (req.enabled)(TYPO) {
                        me.inspect(req)
                    } else {
                        Vec::new()
                    }
                }),
            )),
            ..Default::default()
        }
    }

    /// A file's typos with their fixes (on a worker: the user's
    /// dictionaries' files are looked at for changes here, now and then).
    pub fn inspect(&self, req: &LocalRequest) -> Vec<Found> {
        let due = self
            .0
            .read()
            .is_ok_and(|s| s.extra_checked.is_none_or(|t| t.elapsed() >= RECHECK));
        if due {
            self.reload_if_changed(false);
        }
        let extra = self.extra();
        self.typos(req.path, req.text)
            .into_iter()
            .map(|(range, region)| {
                let word = req.text[range.clone()].to_string();
                self.found(req.text, range, region, &word, &extra)
            })
            .collect()
    }

    fn found(
        &self,
        text: &str,
        range: Range<usize>,
        region: Region,
        word: &str,
        extra: &Dictionary,
    ) -> Found {
        let mut fixes = Vec::new();
        let suggestions = suggest(bundled(), extra, word);
        if region == Region::Name {
            // The whole identifier, with the word replaced.
            let (start, end) = identifier_around(text, range.clone());
            for s in suggestions.iter().take(3) {
                let new = format!("{}{s}{}", &text[start..range.start], &text[range.end..end]);
                fixes.push(Fix {
                    title: format!("Typo: Rename to '{new}'"),
                    action: FixAction::Rename(start..end, new),
                });
            }
        } else {
            for s in &suggestions {
                fixes.push(Fix {
                    title: format!("Typo: Change to '{s}'"),
                    action: FixAction::Edits(vec![(range.clone(), s.clone())]),
                });
            }
        }
        for project in [false, true] {
            let me = self.clone();
            let w = word.to_lowercase();
            fixes.push(Fix {
                title: if project {
                    format!("Save '{w}' to project-level dictionary")
                } else {
                    format!("Save '{w}' to dictionary")
                },
                action: FixAction::Run(Arc::new(move || me.save(&w, project))),
            });
        }
        Found {
            range,
            id: TYPO.into(),
            message: format!("Typo: In word '{word}'"),
            fixes,
        }
    }
}

/// The identifier around a word in it (letters, digits, underscores).
fn identifier_around(text: &str, r: Range<usize>) -> (usize, usize) {
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    let start = text[..r.start]
        .char_indices()
        .rev()
        .take_while(|(_, c)| ident(*c))
        .last()
        .map_or(r.start, |(i, _)| i);
    let end = text[r.end..]
        .char_indices()
        .find(|(_, c)| !ident(*c))
        .map_or(text.len(), |(i, _)| r.end + i);
    (start, end)
}

/// A tree-sitter node kind that's a string or character literal
/// (`string_literal`, `raw_string_literal`, `string`, `char_literal`,
/// `template_string`…), not its parts (`string_content`, `escape…`).
fn is_string_kind(kind: &str) -> bool {
    (kind.contains("string") || kind.contains("char_literal") || kind == "character")
        && !kind.contains("content")
        && !kind.contains("fragment")
        && !kind.contains("escape")
        && !kind.contains("interpolation")
        && !kind.ends_with("_start")
        && !kind.ends_with("_end")
}

/// A grammar for prose: it captures `text.*` or `markup.*` (a document's
/// headings, emphasis, links), not code's.
fn is_prose(g: &oxide_syntax::Grammar) -> bool {
    g.capture_names()
        .iter()
        .any(|n| n.starts_with("text.") || n.starts_with("markup."))
}

/// What prose leaves out: code, links' targets, escapes.
fn skipped_in_prose(name: &str) -> bool {
    name.starts_with("text.literal")
        || name.starts_with("markup.raw")
        || name.starts_with("text.uri")
        || name.starts_with("markup.link.url")
        || name.starts_with("string.escape")
        || name.starts_with("punctuation")
        || name.starts_with("tag")
}

/// The project's words (one a line; `#` lines are comments).
pub fn project_words(text: &str) -> impl Iterator<Item = String> + '_ {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(str::to_lowercase)
}

fn catalogue() -> Vec<InspectionDef> {
    vec![InspectionDef {
        description: "Finds misspelled words in comments, string literals, declared names and prose, against the bundled English dictionary, your own words and your dictionaries (Settings ▸ Editor ▸ Natural Languages ▸ Spelling).".into(),
        level: Level::Typo,
        // As IntelliJ's: its fixes ask which word (no Fix all; D-717).
        batch: false,
        ..InspectionDef::new(TYPO, "Typo", &["Proofreading"])
    }]
}

#[cfg(test)]
mod tests;
