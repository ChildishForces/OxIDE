//! Localisation (S21, L154): the UI's language and region.
//!
//! **Language.** Text is written in English in the code; a language pack
//! (a TOML catalogue) maps each English text, whole, to its translation,
//! as gettext's message ids do. The shared widgets translate what they're
//! given (labels, buttons, check boxes, links, dialogs' titles, messages
//! and buttons, menus' titles, actions' titles), so most of the UI needs
//! nothing more; other code calls [`tr`], [`tr_args`] or [`tr_plural`].
//! With no pack chosen (English) each is a single atomic load.
//!
//! ```toml
//! language = "de"            # its code: picks the plural rules
//! name = "Deutsch"           # as the Language setting lists it
//!
//! [messages]
//! "Find in Files" = "In Dateien suchen"
//! "Delete {name}?" = "{name} löschen?"
//! "{n} file" = { one = "{n} Datei", other = "{n} Dateien" }
//! ```
//!
//! A pack for another English (`en-GB`) needn't list whole texts: its
//! `[words]` table respells words wherever they appear (`color =
//! "colour"`), keeping their case, in any text its `[messages]` don't
//! have. Words in code are left alone: in backticks or `{placeholders}`,
//! touching `_ . / \ $ # @ =` or a digit, or lower case beside a hyphen
//! (`rust-analyzer`, `background-color`).
//!
//! ```toml
//! [words]
//! color = "colour"
//! organize = "organise"
//! ```
//!
//! Text the pack doesn't have stays English. The pseudo-language
//! ([`PSEUDO`]) translates everything to accented, longer, bracketed
//! English, to show what isn't translated and what doesn't fit.
//!
//! **Region.** Where you are, for formats: the dates' and times' patterns
//! ([`Region`]); by default the system's.
//!
//! The language is chosen once, before the UI is built (a change takes
//! effect after a restart, as IntelliJ's does).

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

/// The built-in pseudo-language's code.
pub const PSEUDO: &str = "qps";

/// A plural form's category (CLDR's).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Plural {
    Zero,
    One,
    Two,
    Few,
    Many,
    Other,
}

impl Plural {
    fn key(self) -> &'static str {
        match self {
            Plural::Zero => "zero",
            Plural::One => "one",
            Plural::Two => "two",
            Plural::Few => "few",
            Plural::Many => "many",
            Plural::Other => "other",
        }
    }

    /// The category of `n` in the language `code` (CLDR's cardinal rules
    /// for integers, by language family; unknown languages as English).
    pub fn of(code: &str, n: u64) -> Plural {
        let lang = code.split(['-', '_']).next().unwrap_or("");
        let (m10, m100) = (n % 10, n % 100);
        match lang {
            // No plural forms.
            "ja" | "zh" | "ko" | "vi" | "th" | "id" | "ms" | "lo" | "my" => Plural::Other,
            // 0 and 1 are singular.
            "fr" | "pt" | "hi" | "bn" | "fa" | "am" | "zu" | "hy" | "kab" => {
                if n <= 1 {
                    Plural::One
                } else {
                    Plural::Other
                }
            }
            "ru" | "uk" | "be" | "sr" | "hr" | "bs" => {
                if m10 == 1 && m100 != 11 {
                    Plural::One
                } else if (2..=4).contains(&m10) && !(12..=14).contains(&m100) {
                    Plural::Few
                } else {
                    Plural::Many
                }
            }
            "pl" => {
                if n == 1 {
                    Plural::One
                } else if (2..=4).contains(&m10) && !(12..=14).contains(&m100) {
                    Plural::Few
                } else {
                    Plural::Many
                }
            }
            "cs" | "sk" => match n {
                1 => Plural::One,
                2..=4 => Plural::Few,
                _ => Plural::Other,
            },
            "ar" => match (n, m100) {
                (0, _) => Plural::Zero,
                (1, _) => Plural::One,
                (2, _) => Plural::Two,
                (_, 3..=10) => Plural::Few,
                (_, 11..=99) => Plural::Many,
                _ => Plural::Other,
            },
            _ => {
                if n == 1 {
                    Plural::One
                } else {
                    Plural::Other
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Message {
    Text(String),
    Plural(HashMap<Plural, String>),
}

/// A language pack.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Catalog {
    /// Its language's code (`de`, `pt-BR`; [`PSEUDO`]).
    pub code: String,
    /// Its name in its own language, as the Language setting lists it.
    pub name: String,
    messages: HashMap<String, Message>,
    /// Words respelled wherever they appear (lower case → lower case),
    /// and back.
    words: HashMap<String, String>,
    unwords: HashMap<String, String>,
}

impl Catalog {
    /// A pack from its TOML (above).
    pub fn parse(text: &str) -> Result<Catalog, String> {
        let v: toml::Table = text.parse().map_err(|e| format!("{e}"))?;
        let code = v
            .get("language")
            .and_then(|c| c.as_str())
            .filter(|c| !c.trim().is_empty())
            .ok_or("no `language` code")?
            .trim()
            .to_string();
        let name = v
            .get("name")
            .and_then(|c| c.as_str())
            .unwrap_or(&code)
            .to_string();
        let mut messages = HashMap::new();
        if let Some(m) = v.get("messages").and_then(|m| m.as_table()) {
            for (id, t) in m {
                let msg = match t {
                    toml::Value::String(s) => Message::Text(s.clone()),
                    toml::Value::Table(forms) => {
                        let mut p = HashMap::new();
                        for cat in [
                            Plural::Zero,
                            Plural::One,
                            Plural::Two,
                            Plural::Few,
                            Plural::Many,
                            Plural::Other,
                        ] {
                            if let Some(s) = forms.get(cat.key()).and_then(|s| s.as_str()) {
                                p.insert(cat, s.to_string());
                            }
                        }
                        if !p.contains_key(&Plural::Other) {
                            return Err(format!("\"{id}\": a plural needs its `other` form"));
                        }
                        Message::Plural(p)
                    }
                    _ => return Err(format!("\"{id}\": a translation is text or a table")),
                };
                messages.insert(id.clone(), msg);
            }
        }
        let mut words = HashMap::new();
        if let Some(w) = v.get("words").and_then(|w| w.as_table()) {
            for (from, to) in w {
                let to = to
                    .as_str()
                    .ok_or_else(|| format!("words: \"{from}\" is respelled as text"))?;
                words.insert(from.to_lowercase(), to.to_lowercase());
            }
        }
        let unwords = words.iter().map(|(a, b)| (b.clone(), a.clone())).collect();
        Ok(Catalog {
            code,
            name,
            messages,
            words,
            unwords,
        })
    }

    /// The pseudo-language.
    pub fn pseudo() -> Catalog {
        Catalog {
            code: PSEUDO.into(),
            name: "Pseudo-localized (for testing)".into(),
            messages: HashMap::new(),
            words: HashMap::new(),
            unwords: HashMap::new(),
        }
    }

    /// How many messages it has.
    pub fn len(&self) -> usize {
        self.messages.len()
    }

    pub fn is_empty(&self) -> bool {
        self.messages.is_empty() && self.words.is_empty()
    }

    /// How many words it respells.
    pub fn words(&self) -> usize {
        self.words.len()
    }

    /// `text` with the words the pack respells respelled (`None`: none
    /// were).
    pub fn respell(&self, text: &str) -> Option<String> {
        if self.words.is_empty() {
            return None;
        }
        respell(text, |w| self.words.get(w).map(String::as_str))
    }

    /// `text` with the pack's spellings put back as written (`colour` →
    /// `color`): what to search the English text for (`None`: none were).
    pub fn unrespell(&self, text: &str) -> Option<String> {
        if self.unwords.is_empty() {
            return None;
        }
        respell(text, |w| self.unwords.get(w).map(String::as_str))
    }

    /// The translation of `id`: its message, else its words respelled.
    fn lookup(&self, id: &str, n: Option<u64>) -> Option<Cow<'_, str>> {
        if self.code == PSEUDO {
            return Some(Cow::Owned(pseudo(id)));
        }
        self.message(id, n)
            .or_else(|| self.respell(id).map(Cow::Owned))
    }

    /// `id`'s own message.
    fn message(&self, id: &str, n: Option<u64>) -> Option<Cow<'_, str>> {
        match self.messages.get(id)? {
            Message::Text(s) => Some(Cow::Borrowed(s)),
            Message::Plural(p) => {
                let cat = Plural::of(&self.code, n.unwrap_or(1));
                p.get(&cat)
                    .or_else(|| p.get(&Plural::Other))
                    .map(|s| Cow::Borrowed(s.as_str()))
            }
        }
    }
}

static ACTIVE: AtomicBool = AtomicBool::new(false);
static CATALOG: RwLock<Option<Arc<Catalog>>> = RwLock::new(None);

// Unit tests run in parallel: each thread has its own language there.
#[cfg(test)]
thread_local! {
    static TEST_CATALOG: std::cell::RefCell<Option<Arc<Catalog>>> =
        const { std::cell::RefCell::new(None) };
}

/// Use `catalog` for the UI's text from now on (`None`: English).
pub fn set_language(catalog: Option<Catalog>) {
    #[cfg(test)]
    {
        TEST_CATALOG.with(|c| *c.borrow_mut() = catalog.map(Arc::new));
    }
    #[cfg(not(test))]
    {
        let on = catalog.is_some();
        if let Ok(mut c) = CATALOG.write() {
            *c = catalog.map(Arc::new);
        }
        ACTIVE.store(on, Ordering::Release);
    }
}

/// The language in use's code (`en` when none is chosen).
pub fn language() -> String {
    current().map_or_else(|| "en".into(), |c| c.code.clone())
}

fn current() -> Option<Arc<Catalog>> {
    #[cfg(test)]
    if let Some(c) = TEST_CATALOG.with(|c| c.borrow().clone()) {
        return Some(c);
    }
    if !ACTIVE.load(Ordering::Acquire) {
        return None;
    }
    CATALOG.read().ok()?.clone()
}

/// `text` in the UI's language.
pub fn tr(text: &str) -> Cow<'_, str> {
    if let Some(c) = current()
        && let Some(t) = c.lookup(text, None)
    {
        return Cow::Owned(t.into_owned());
    }
    missed(text);
    Cow::Borrowed(text)
}

/// [`tr`] for text already owned (the widgets' `impl Into<String>`).
pub fn tr_owned(text: String) -> String {
    if let Some(c) = current()
        && let Some(t) = c.lookup(&text, None)
    {
        return t.into_owned();
    }
    missed(&text);
    text
}

/// [`tr`] for text that lives forever (settings' titles and help): the
/// translation kept for good, once per text.
pub fn tr_static(text: &'static str) -> &'static str {
    let Some(c) = current() else {
        missed(text);
        return text;
    };
    let Some(t) = c.lookup(text, None) else {
        missed(text);
        return text;
    };
    static KEPT: std::sync::Mutex<Option<HashMap<String, &'static str>>> =
        std::sync::Mutex::new(None);
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    let map = kept.get_or_insert_with(HashMap::new);
    if let Some(k) = map.get(t.as_ref()) {
        return k;
    }
    let k: &'static str = Box::leak(t.clone().into_owned().into_boxed_str());
    map.insert(t.into_owned(), k);
    k
}

static RECORDING: AtomicBool = AtomicBool::new(false);
#[cfg(test)]
thread_local! {
    static RECORDING_THREAD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
type Recorder = (std::path::PathBuf, std::collections::HashSet<String>);
static RECORDER: std::sync::Mutex<Option<Recorder>> = std::sync::Mutex::new(None);

/// Write each text asked for that the language has no translation for to
/// `file`, a line each, once (`None`: stop). For writing a pack: what was
/// shown and still needs translating.
pub fn record_missing(file: Option<std::path::PathBuf>) {
    let on = file.is_some();
    #[cfg(test)]
    RECORDING_THREAD.with(|t| t.set(on));
    if let Ok(mut r) = RECORDER.lock() {
        *r = file.map(|f| (f, Default::default()));
    }
    RECORDING.store(on, Ordering::Release);
}

fn missed(text: &str) {
    if !RECORDING.load(Ordering::Acquire) || text.trim().is_empty() {
        return;
    }
    // Tests run in parallel: only the thread recording records.
    #[cfg(test)]
    if !RECORDING_THREAD.with(|t| t.get()) {
        return;
    }
    let Ok(mut r) = RECORDER.lock() else { return };
    let Some((file, seen)) = r.as_mut() else {
        return;
    };
    if seen.insert(text.to_string()) {
        use std::io::Write;
        let line = text.replace('\\', "\\\\").replace('\n', "\\n");
        let _ = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(file)
            .and_then(|mut f| writeln!(f, "{line}"));
    }
}

/// Long text the UI shows but doesn't translate (documentation pages,
/// Markdown included) in the UI's English: its words respelled when the
/// language respells them, else as it is.
pub fn respelled(text: &str) -> Cow<'_, str> {
    match current().and_then(|c| c.respell(text)) {
        Some(t) => Cow::Owned(t),
        None => Cow::Borrowed(text),
    }
}

/// What someone typed in the UI's English, as the text is written (a
/// search for `colour` finds `color`).
pub fn as_written(text: &str) -> Cow<'_, str> {
    match current().and_then(|c| c.unrespell(text)) {
        Some(t) => Cow::Owned(t),
        None => Cow::Borrowed(text),
    }
}

/// `text` translated, then each `{name}` in it replaced by its value.
pub fn tr_args(text: &str, args: &[(&str, &dyn std::fmt::Display)]) -> String {
    fill(&tr(text), args)
}

/// `one` or `other` (English's forms, `{n}` the count) by `n`, or the
/// language's form for `n`, keyed by `one`.
pub fn tr_plural(one: &str, other: &str, n: u64) -> String {
    let english = if n == 1 { one } else { other };
    let t = match current() {
        Some(c) if c.code == PSEUDO => pseudo(english),
        Some(c) => c.message(one, Some(n)).map_or_else(
            || {
                missed(one);
                c.respell(english).unwrap_or_else(|| english.to_string())
            },
            Cow::into_owned,
        ),
        None => {
            missed(one);
            english.to_string()
        }
    };
    fill(&t, &[("n", &n)])
}

fn fill(text: &str, args: &[(&str, &dyn std::fmt::Display)]) -> String {
    let mut out = text.to_string();
    for (k, v) in args {
        let key = format!("{{{k}}}");
        if out.contains(&key) {
            out = out.replace(&key, &v.to_string());
        }
    }
    out
}

/// `text` with each word `respelled` knows replaced, its case kept
/// (`Color` → `Colour`, `COLOR` → `COLOUR`), or `None` when nothing was.
/// Code is left alone (the module's documentation says what counts).
pub fn respell<'a>(text: &str, respelled: impl Fn(&str) -> Option<&'a str>) -> Option<String> {
    let mut out = String::new();
    let mut done = 0;
    let mut changed = false;
    let b = text.as_bytes();
    let mut i = 0;
    let (mut in_code, mut in_arg) = (false, false);
    let code_char = |c: u8| {
        c.is_ascii_digit() || matches!(c, b'_' | b'.' | b'/' | b'\\' | b'$' | b'#' | b'@' | b'=')
    };
    while i < b.len() {
        let c = b[i];
        if c == b'`' {
            in_code = !in_code;
        } else if c == b'{' && !in_code {
            in_arg = true;
        } else if c == b'}' {
            in_arg = false;
        }
        if !c.is_ascii_alphabetic() || in_code || in_arg {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && b[i].is_ascii_alphabetic() {
            i += 1;
        }
        // A word of letters beside other letters (`naïve`) is one word.
        let before = text[..start].chars().next_back();
        let after = text[i..].chars().next();
        if before.is_some_and(char::is_alphabetic) || after.is_some_and(char::is_alphabetic) {
            continue;
        }
        let word = &text[start..i];
        let lower = word.bytes().all(|c| c.is_ascii_lowercase());
        let touches = |c: Option<char>| {
            c.is_some_and(|c| c.is_ascii() && (code_char(c as u8) || (lower && c == '-')))
        };
        // `.` ending a sentence isn't code: only one with a letter after it.
        let dot_after = after == Some('.')
            && text[i + 1..]
                .chars()
                .next()
                .is_some_and(char::is_alphanumeric);
        let after_code = if after == Some('.') {
            dot_after
        } else {
            touches(after)
        };
        // A scheme's or a prefix's word (`doc:colors`).
        let prefixed = before == Some(':')
            && text[..start - 1]
                .chars()
                .next_back()
                .is_some_and(char::is_alphanumeric);
        if touches(before) || after_code || prefixed {
            continue;
        }
        let upper = word.len() > 1 && word.bytes().all(|c| c.is_ascii_uppercase());
        let title = word.as_bytes()[0].is_ascii_uppercase()
            && word.bytes().skip(1).all(|c| c.is_ascii_lowercase());
        if !(lower || upper || title) {
            continue;
        }
        let Some(to) = respelled(&word.to_ascii_lowercase()) else {
            continue;
        };
        out.push_str(&text[done..start]);
        if upper {
            out.push_str(&to.to_uppercase());
        } else if title {
            let mut cs = to.chars();
            if let Some(f) = cs.next() {
                out.extend(f.to_uppercase());
                out.push_str(cs.as_str());
            }
        } else {
            out.push_str(to);
        }
        done = i;
        changed = true;
    }
    if !changed {
        return None;
    }
    out.push_str(&text[done..]);
    Some(out)
}

/// English made to look translated: accented, a third longer, in
/// brackets, `{placeholders}` left as they are.
pub fn pseudo(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    // Already pseudo (a label made from a translated title).
    if text.contains("·]") || text.contains("~]") {
        return text.to_string();
    }
    let mut out = String::from("[");
    let mut in_arg = false;
    let mut letters = 0usize;
    for c in text.chars() {
        match c {
            '{' => in_arg = true,
            '}' => in_arg = false,
            _ => {}
        }
        if in_arg || c == '}' {
            out.push(c);
            continue;
        }
        let a = match c {
            'a' => 'á',
            'c' => 'ç',
            'e' => 'é',
            'i' => 'î',
            'n' => 'ñ',
            'o' => 'ö',
            's' => 'š',
            'u' => 'ü',
            'y' => 'ý',
            'A' => 'Å',
            'C' => 'Ç',
            'E' => 'É',
            'I' => 'Î',
            'N' => 'Ñ',
            'O' => 'Ö',
            'S' => 'Š',
            'U' => 'Ü',
            _ => c,
        };
        if c.is_alphabetic() {
            letters += 1;
        }
        out.push(a);
    }
    // About a third longer, as German and Finnish often are.
    for i in 0..letters.div_ceil(3) {
        out.push(if i % 2 == 0 { '·' } else { '~' });
    }
    out.push(']');
    out
}

/// The system's preferred language (`en-GB`, `de`), when it can be told.
pub fn system_language() -> Option<String> {
    crate::platform::system_language()
}

/// A region: the formats it writes dates and times in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    /// The setting's value.
    pub id: &'static str,
    pub name: &'static str,
    /// A date's and a time's patterns (`dd/MM/yyyy`, `HH:mm`).
    pub date: &'static str,
    pub time: &'static str,
}

/// The regions offered, after "the system's" (an empty id).
pub const REGIONS: &[Region] = &[
    Region {
        id: "us",
        name: "United States",
        date: "MM/dd/yyyy",
        time: "h:mm a",
    },
    Region {
        id: "gb",
        name: "United Kingdom and Ireland",
        date: "dd/MM/yyyy",
        time: "HH:mm",
    },
    Region {
        id: "eu",
        name: "Europe (central and northern)",
        date: "dd.MM.yyyy",
        time: "HH:mm",
    },
    Region {
        id: "eu-west",
        name: "Europe (France, Spain, Italy, Portugal)",
        date: "dd/MM/yyyy",
        time: "HH:mm",
    },
    Region {
        id: "ca",
        name: "Canada",
        date: "yyyy-MM-dd",
        time: "h:mm a",
    },
    Region {
        id: "au",
        name: "Australia and New Zealand",
        date: "d/MM/yyyy",
        time: "h:mm a",
    },
    Region {
        id: "in",
        name: "India",
        date: "dd/MM/yyyy",
        time: "h:mm a",
    },
    Region {
        id: "br",
        name: "Latin America",
        date: "dd/MM/yyyy",
        time: "HH:mm",
    },
    Region {
        id: "cn",
        name: "China mainland",
        date: "yyyy/MM/dd",
        time: "HH:mm",
    },
    Region {
        id: "jp",
        name: "Japan",
        date: "yyyy/MM/dd",
        time: "H:mm",
    },
    Region {
        id: "kr",
        name: "Korea",
        date: "yyyy. MM. dd.",
        time: "HH:mm",
    },
    Region {
        id: "iso",
        name: "ISO 8601",
        date: "yyyy-MM-dd",
        time: "HH:mm",
    },
];

impl Region {
    /// The region named by `id`; an unknown or empty id is the system's.
    pub fn find(id: &str) -> Region {
        REGIONS
            .iter()
            .find(|r| r.id == id)
            .copied()
            .unwrap_or_else(Region::system)
    }

    /// The system's region, from its country (United Kingdom's formats
    /// when it can't be told).
    pub fn system() -> Region {
        crate::platform::system_country().map_or(REGIONS[1], |c| Region::of_country(&c))
    }

    /// The region a country (ISO 3166 code) writes its dates as.
    pub fn of_country(country: &str) -> Region {
        let id = match country.to_ascii_uppercase().as_str() {
            "US" | "PH" | "PR" => "us",
            "GB" | "IE" | "MT" | "CY" | "HK" | "SG" | "MY" => "gb",
            "FR" | "ES" | "IT" | "PT" | "BE" | "GR" | "LU" => "eu-west",
            "DE" | "AT" | "CH" | "NL" | "DK" | "NO" | "SE" | "FI" | "IS" | "PL" | "CZ" | "SK"
            | "HU" | "RO" | "BG" | "HR" | "SI" | "RS" | "EE" | "LV" | "LT" | "UA" | "RU" | "BY"
            | "TR" => "eu",
            "CA" => "ca",
            "AU" | "NZ" => "au",
            "IN" | "PK" | "BD" | "LK" => "in",
            "BR" | "AR" | "MX" | "CL" | "CO" | "PE" | "UY" | "VE" | "EC" | "BO" | "PY" => "br",
            "CN" => "cn",
            "TW" | "JP" => "jp",
            "KR" => "kr",
            _ => "iso",
        };
        REGIONS
            .iter()
            .find(|r| r.id == id)
            .copied()
            .unwrap_or(REGIONS[0])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DE: &str = r#"
language = "de"
name = "Deutsch"
[messages]
"Find in Files" = "In Dateien suchen"
"Delete {name}?" = "{name} löschen?"
"{n} file" = { one = "{n} Datei", other = "{n} Dateien" }
"#;

    #[test]
    fn a_pack_translates_what_it_has() {
        assert_eq!(tr("Find in Files"), "Find in Files");
        assert_eq!(tr_plural("{n} file", "{n} files", 2), "2 files");
        let de = Catalog::parse(DE).unwrap();
        assert_eq!((de.code.as_str(), de.len()), ("de", 3));
        set_language(Some(de));
        assert_eq!(language(), "de");
        assert_eq!(tr("Find in Files"), "In Dateien suchen");
        assert_eq!(tr("Replace in Files"), "Replace in Files", "English kept");
        assert_eq!(
            tr_args("Delete {name}?", &[("name", &"a.rs")]),
            "a.rs löschen?"
        );
        assert_eq!(tr_plural("{n} file", "{n} files", 1), "1 Datei");
        assert_eq!(tr_plural("{n} file", "{n} files", 7), "7 Dateien");
        assert_eq!(tr_plural("{n} tab", "{n} tabs", 7), "7 tabs");
        let kept = tr_static("Find in Files");
        assert_eq!(kept, "In Dateien suchen");
        assert!(std::ptr::eq(kept, tr_static("Find in Files")), "kept once");
        set_language(None);
        assert_eq!(language(), "en");
        assert_eq!(tr("Find in Files"), "Find in Files");
    }

    #[test]
    fn packs_are_checked() {
        assert!(Catalog::parse("name = \"x\"").is_err(), "no code");
        assert!(Catalog::parse("language = \"de\"\n[messages]\nx = 3").is_err());
        assert!(
            Catalog::parse("language = \"de\"\n[messages]\nx = { one = \"a\" }").is_err(),
            "a plural without `other`"
        );
        assert!(Catalog::parse("language = \"de\"").unwrap().is_empty());
    }

    #[test]
    fn plural_rules_by_language() {
        assert_eq!(Plural::of("en", 1), Plural::One);
        assert_eq!(Plural::of("en", 0), Plural::Other);
        assert_eq!(Plural::of("fr", 0), Plural::One);
        assert_eq!(Plural::of("ja", 1), Plural::Other);
        assert_eq!(Plural::of("ru", 21), Plural::One);
        assert_eq!(Plural::of("ru", 22), Plural::Few);
        assert_eq!(Plural::of("ru", 12), Plural::Many);
        assert_eq!(Plural::of("pl", 5), Plural::Many);
        assert_eq!(Plural::of("pt-BR", 1), Plural::One);
        assert_eq!(Plural::of("ar", 2), Plural::Two);
    }

    #[test]
    fn pseudo_marks_everything() {
        let p = pseudo("Delete {name}?");
        assert!(p.starts_with("[Délété"), "{p}");
        assert!(p.contains("{name}") && p.ends_with(']'));
        assert!(p.chars().count() > "Delete {name}?".len());
        assert_eq!(
            pseudo(&format!("{p}:")),
            format!("{p}:"),
            "a pseudo title with a colon"
        );
        set_language(Some(Catalog::pseudo()));
        assert!(tr("Open").starts_with("[Öpéñ"));
        assert!(tr_plural("{n} file", "{n} files", 3).starts_with("[3 "));
        set_language(None);
    }

    #[test]
    fn what_has_no_translation_is_recorded() {
        let f = std::env::temp_dir().join(format!("oxide-i18n-missing-{}", std::process::id()));
        let _ = std::fs::remove_file(&f);
        set_language(Some(Catalog::parse(DE).unwrap()));
        record_missing(Some(f.clone()));
        let _ = tr("Find in Files");
        let _ = tr("Replace in Files");
        let _ = tr_owned("Replace in Files".into());
        let _ = tr_plural("{n} tab", "{n} tabs", 2);
        record_missing(None);
        let _ = tr("Not recorded");
        set_language(None);
        let got = std::fs::read_to_string(&f).unwrap_or_default();
        // Other tests' misses may land in it meanwhile: only these matter.
        assert!(got.lines().any(|l| l == "Replace in Files"));
        assert_eq!(got.lines().filter(|l| *l == "Replace in Files").count(), 1);
        assert!(got.lines().any(|l| l == "{n} tab"));
        assert!(!got.contains("Find in Files") && !got.contains("Not recorded"));
        let _ = std::fs::remove_file(&f);
    }

    const GB: &str = r#"
language = "en-GB"
name = "English (UK)"
[messages]
"Color Picker" = "Colour Picker"
"Analyzer" = "Analyzer"
"{n} color" = { one = "{n} colour", other = "{n} colours" }
[words]
color = "colour"
colors = "colours"
center = "centre"
analyzer = "analyser"
"#;

    #[test]
    fn another_english_respells_words() {
        let gb = Catalog::parse(GB).unwrap();
        assert_eq!((gb.len(), gb.words()), (3, 4));
        let r = |t: &str| gb.respell(t);
        assert_eq!(r("Color").as_deref(), Some("Colour"));
        assert_eq!(
            r("Text colors: center them").as_deref(),
            Some("Text colours: centre them")
        );
        assert_eq!(r("COLOR, color.").as_deref(), Some("COLOUR, colour."));
        assert_eq!(r("Nothing to change"), None);
        // Code is left alone.
        for code in [
            "`color` is a key",
            "{color} chosen",
            "background-color",
            "editor.color",
            "color.scheme",
            "theme/color",
            "color_scheme",
            "color2",
            "--color=auto",
            "lint-analyzer",
            "colorScheme",
            "#color",
        ] {
            assert_eq!(r(code), None, "{code}");
        }
        // A capitalised word beside a hyphen is prose.
        assert_eq!(r("Auto-Center").as_deref(), Some("Auto-Centre"));
        // Markdown: code blocks, links' targets and anchors stay.
        let md = "Pick a color ([colors](doc:colors#color)).\n\n```toml\ncolor = 1\n```\nMore colors: here.";
        assert_eq!(
            r(md).as_deref(),
            Some(
                "Pick a colour ([colours](doc:colors#color)).\n\n```toml\ncolor = 1\n```\nMore colours: here."
            )
        );
        assert_eq!(
            gb.unrespell("Colour schemes").as_deref(),
            Some("Color schemes")
        );
        set_language(Some(gb));
        assert_eq!(language(), "en-GB");
        assert_eq!(tr("Pick a color"), "Pick a colour");
        assert_eq!(tr("Color Picker"), "Colour Picker", "a message");
        assert_eq!(tr("Analyzer"), "Analyzer", "a message keeps a word");
        assert_eq!(tr("Find in Files"), "Find in Files");
        assert_eq!(tr_static("Editor color"), "Editor colour");
        assert_eq!(tr_plural("{n} color", "{n} colors", 2), "2 colours");
        assert_eq!(tr_plural("{n} center", "{n} centers", 1), "1 centre");
        assert_eq!(
            tr_args("Delete {color}?", &[("color", &"color")]),
            "Delete color?"
        );
        assert_eq!(respelled("The colors"), "The colours");
        assert_eq!(as_written("colour"), "color");
        set_language(None);
        assert_eq!(respelled("The colors"), "The colors");
        assert!(
            Catalog::parse("language = \"x\"\n[words]\na = 1").is_err(),
            "a word respelled as text"
        );
    }

    #[test]
    fn regions_and_countries() {
        assert_eq!(Region::find("us").date, "MM/dd/yyyy");
        assert_eq!(Region::of_country("de").id, "eu");
        assert_eq!(Region::of_country("GB").time, "HH:mm");
        assert_eq!(Region::of_country("ZZ").id, "iso");
        // Empty: the system's, whatever it is.
        assert!(REGIONS.contains(&Region::find("")));
    }
}
