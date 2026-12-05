//! Settings ▸ Appearance & Behavior ▸ System Settings ▸ Language and
//! Region (S21, L154), IntelliJ's:
//!
//! - **Language:** the system's (the default), English (US) (the text as
//!   written), English (UK) (built in, [`british`]), a language pack (a
//!   TOML catalogue in the `languages` folder beside `settings.toml`, or a
//!   plugin's), or the pseudo-language for testing. The system's is its
//!   language when there's a pack for it, English (UK) for the Englishes
//!   spelt as British, else English (US). Chosen at start
//!   (`oxide_ui::i18n`); a change takes effect after a restart, as
//!   IntelliJ's does, and says so.
//! - **Region:** the dates' and times' formats where Date Formats leaves
//!   them empty; by default the system's.

use std::path::PathBuf;
use std::sync::Mutex;

use oxide_ui::i18n::{self, Catalog, Region};

use crate::settings::Settings;

pub mod british;

pub const LANGUAGE: &str = "appearance.language";
pub const REGION: &str = "appearance.region";

/// Plugins' language packs (S21), read at start.
static PLUGINS: Mutex<Vec<Catalog>> = Mutex::new(Vec::new());
/// The setting's values for the two Englishes (`""`: the system's).
pub const ENGLISH_US: &str = "en-US";
pub const ENGLISH_UK: &str = british::CODE;

/// The countries whose English is spelt as British (the rest: American).
const BRITISH_SPELLING: &[&str] = &[
    "GB", "IE", "AU", "NZ", "ZA", "IN", "SG", "HK", "MT", "CY", "PK", "NG", "KE", "JM",
];

/// The language chosen at start, as the setting named it (`""`: the
/// system's).
static STARTED: Mutex<String> = Mutex::new(String::new());

/// Plugins' language packs: each file's path and text; one that can't be
/// read is reported and left out.
pub fn set_plugin_packs(files: Vec<(PathBuf, String)>) {
    let mut out = Vec::new();
    for (path, text) in files {
        match Catalog::parse(&text) {
            Ok(c) => out.push(c),
            Err(e) => eprintln!("language pack {}: {e}", path.display()),
        }
    }
    *PLUGINS.lock().unwrap_or_else(|e| e.into_inner()) = out;
}

/// Where the user's packs are: `languages` beside `settings.toml`.
pub fn dir() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(d) = TEST_DIR.with(|d| d.borrow().clone()) {
        return Some(d);
    }
    crate::state::data_dir().map(|d| d.join("languages"))
}

#[cfg(test)]
thread_local! {
    /// A test's own packs folder (never the user's), for this thread.
    static TEST_DIR: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// English (UK), built in.
fn british_pack() -> Catalog {
    Catalog::parse(british::PACK).expect("en-GB.toml is a pack")
}

/// Every pack: plugins', then the user's (one with a plugin's code
/// replaces it), by name. English (UK) isn't one of them unless one
/// replaces the built-in pack.
pub fn packs() -> Vec<Catalog> {
    let mut all: Vec<Catalog> = PLUGINS.lock().map(|p| p.clone()).unwrap_or_default();
    if let Some(d) = dir() {
        let mut files: Vec<PathBuf> = std::fs::read_dir(&d)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "toml"))
            .collect();
        files.sort();
        for f in files {
            let Ok(text) = std::fs::read_to_string(&f) else {
                continue;
            };
            match Catalog::parse(&text) {
                Ok(c) => {
                    all.retain(|o| o.code != c.code);
                    all.push(c);
                }
                Err(e) => eprintln!("language pack {}: {e}", f.display()),
            }
        }
    }
    all.sort_by_key(|c| c.name.to_lowercase());
    all
}

/// The Language setting's choices: (code, name).
pub fn choices(_project: Option<&std::path::Path>) -> Vec<(String, String)> {
    let packs = packs();
    let name_of = |code: &str| match code {
        ENGLISH_US => "English (US)".to_string(),
        ENGLISH_UK => packs
            .iter()
            .find(|c| c.code == ENGLISH_UK)
            .map_or_else(|| british::NAME.to_string(), |c| c.name.clone()),
        _ => packs
            .iter()
            .find(|c| c.code == code)
            .map_or_else(|| code.to_string(), |c| c.name.clone()),
    };
    let system = resolve_with("", i18n::system_language().as_deref(), &codes(&packs));
    let mut out = vec![
        (
            String::new(),
            format!("{} ({})", i18n::tr("The system's"), name_of(&system)),
        ),
        (ENGLISH_US.into(), name_of(ENGLISH_US)),
        (ENGLISH_UK.into(), name_of(ENGLISH_UK)),
    ];
    out.extend(
        packs
            .iter()
            .filter(|c| c.code != ENGLISH_UK)
            .map(|c| (c.code.clone(), c.name.clone())),
    );
    out.push((i18n::PSEUDO.into(), Catalog::pseudo().name));
    out
}

fn codes(packs: &[Catalog]) -> Vec<String> {
    packs.iter().map(|c| c.code.clone()).collect()
}

/// `a` and `b` name the same language tag (`en_GB`, `en-gb`).
fn same_tag(a: &str, b: &str) -> bool {
    a.replace('_', "-")
        .eq_ignore_ascii_case(&b.replace('_', "-"))
}

/// The language the setting `code` means: itself, or for `""` the
/// system's (`system`): a pack for it (`de-AT`, then `de`), English (UK)
/// for an English spelt as British, else English (US).
fn resolve_with(code: &str, system: Option<&str>, packs: &[String]) -> String {
    if code == "en" || same_tag(code, ENGLISH_US) {
        return ENGLISH_US.into();
    }
    if !code.is_empty() {
        return code.into();
    }
    let Some(sys) = system else {
        return ENGLISH_US.into();
    };
    let lang = sys.split(['-', '_']).next().unwrap_or("");
    if lang.eq_ignore_ascii_case("en") {
        let british = sys
            .split(['-', '_'])
            .skip(1)
            .any(|p| BRITISH_SPELLING.iter().any(|c| p.eq_ignore_ascii_case(c)));
        return if british { ENGLISH_UK } else { ENGLISH_US }.into();
    }
    packs
        .iter()
        .find(|p| same_tag(p, sys))
        .or_else(|| packs.iter().find(|p| same_tag(p, lang)))
        .cloned()
        .unwrap_or_else(|| ENGLISH_US.into())
}

/// The language the setting `code` means (`""`: the system's).
pub fn resolve(code: &str) -> String {
    resolve_with(code, i18n::system_language().as_deref(), &codes(&packs()))
}

/// The pack for `code` (`None`: English (US), or no such pack).
pub fn find(code: &str) -> Option<Catalog> {
    let code = resolve(code);
    match code.as_str() {
        ENGLISH_US => None,
        i18n::PSEUDO => Some(Catalog::pseudo()),
        _ => packs()
            .into_iter()
            .find(|c| same_tag(&c.code, &code))
            .or_else(|| same_tag(&code, ENGLISH_UK).then(british_pack)),
    }
}

/// The English spelling uses when the UI's isn't English: the system's
/// (`en_GB` for an English spelt as British), else American (`en_US`).
/// For an English UI, its own.
pub fn english() -> &'static str {
    let lang = i18n::language();
    if same_tag(&lang, ENGLISH_UK) {
        return "en_GB";
    }
    if lang == "en" {
        return "en_US";
    }
    let system = resolve_with("", i18n::system_language().as_deref(), &[]);
    if system == ENGLISH_UK {
        "en_GB"
    } else {
        "en_US"
    }
}

/// At start, before any window: the language the settings file names.
/// `OXIDE_I18N_MISSING=file` writes each text shown that the language has
/// no translation for there, a line each (for writing a pack).
pub fn start() {
    let code = crate::settings::global_text(LANGUAGE);
    let pack = find(&code);
    if pack.is_none() && resolve(&code) != ENGLISH_US {
        eprintln!("language {code}: no such language pack; English (US) is used");
    }
    // What was asked for, found or not: no restart would change it.
    *STARTED.lock().unwrap_or_else(|e| e.into_inner()) = code;
    i18n::set_language(pack);
    if let Some(f) = std::env::var_os("OXIDE_I18N_MISSING") {
        i18n::record_missing(Some(PathBuf::from(f)));
    }
}

/// A notice when the language chosen isn't the one in use (`None` once
/// it's been said for that choice, or nothing changed).
pub fn restart_notice(s: &Settings, said: &mut Option<String>) -> Option<String> {
    let want = s.text(LANGUAGE);
    let started = STARTED.lock().map(|s| s.clone()).unwrap_or_default();
    if want == started || said.as_deref() == Some(want.as_str()) {
        return None;
    }
    // The system's English chosen by name, or `en` as `en-US`: the same.
    if resolve(&want) == resolve(&started) {
        return None;
    }
    *said = Some(want.clone());
    let name = choices(None)
        .into_iter()
        .find(|(c, _)| *c == want)
        .map_or(want, |(_, n)| n);
    Some(i18n::tr_args(
        "Language: {name}\nOxIDE shows it from the next time it starts.",
        &[("name", &name)],
    ))
}

/// The region the settings name (the system's when none).
pub fn region(s: &Settings) -> Region {
    Region::find(&s.text(REGION))
}

/// The Region setting's choices: (id, name).
pub fn region_choices(_project: Option<&std::path::Path>) -> Vec<(String, String)> {
    let system = Region::system();
    let mut out = vec![(
        String::new(),
        format!("{} ({})", i18n::tr("The system's"), i18n::tr(system.name)),
    )];
    out.extend(
        i18n::REGIONS
            .iter()
            .map(|r| (r.id.to_string(), r.name.to_string())),
    );
    out
}

/// Date Formats' patterns, or the region's where they're empty.
pub fn date_patterns(s: &Settings) -> (String, String) {
    let r = region(s);
    let pick = |key: &str, fallback: &str| {
        let v = s.text(key);
        if v.trim().is_empty() {
            fallback.to_string()
        } else {
            v
        }
    };
    (
        pick(crate::settings::DATE_PATTERN, r.date),
        pick(crate::settings::TIME_PATTERN, r.time),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_from_the_folder_and_plugins() {
        let dir = std::env::temp_dir().join(format!("oxide-ui-language-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TEST_DIR.with(|d| *d.borrow_mut() = Some(dir.clone()));
        std::fs::write(
            dir.join("de.toml"),
            "language = \"de\"\nname = \"Deutsch\"\n[messages]\n\"Open\" = \"Öffnen\"\n",
        )
        .unwrap();
        std::fs::write(dir.join("broken.toml"), "name = 3").unwrap();
        let c = choices(None);
        assert_eq!(c[0].0, "");
        assert!(c[0].1.starts_with("The system's ("), "{:?}", c[0]);
        assert_eq!(c[1], (ENGLISH_US.into(), "English (US)".into()));
        assert_eq!(c[2], (ENGLISH_UK.into(), "English (UK)".into()));
        assert!(c.contains(&("de".into(), "Deutsch".into())));
        assert_eq!(c.last().unwrap().0, i18n::PSEUDO);
        assert_eq!(c.len(), 5, "the broken pack is left out");
        assert_eq!(find("de").unwrap().len(), 1);
        assert!(find(ENGLISH_US).is_none() && find("en").is_none() && find("fr").is_none());
        let uk = find(ENGLISH_UK).expect("built in");
        assert_eq!(uk.respell("color").as_deref(), Some("colour"));
        TEST_DIR.with(|d| *d.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_system_s_language_or_american_english() {
        let packs = vec!["de".to_string(), "pt-BR".to_string()];
        let r = |code: &str, sys: Option<&str>| resolve_with(code, sys, &packs);
        assert_eq!(r("", Some("en-GB")), ENGLISH_UK);
        assert_eq!(r("", Some("en-AU")), ENGLISH_UK);
        assert_eq!(r("", Some("en-US")), ENGLISH_US);
        assert_eq!(r("", Some("en-CA")), ENGLISH_US);
        assert_eq!(r("", Some("en")), ENGLISH_US);
        assert_eq!(r("", Some("de-AT")), "de", "the language's pack");
        assert_eq!(r("", Some("pt_BR")), "pt-BR");
        assert_eq!(r("", Some("fr-FR")), ENGLISH_US, "no pack");
        assert_eq!(r("", None), ENGLISH_US, "can't tell");
        assert_eq!(r("en", Some("en-GB")), ENGLISH_US, "the old English");
        assert_eq!(r(ENGLISH_UK, Some("en-US")), ENGLISH_UK, "chosen");
    }

    #[test]
    fn the_regions_formats_fill_what_date_formats_leaves() {
        let mut s = Settings::new(crate::settings::platform());
        let set = |s: &mut Settings, k: &str, v: &str| {
            s.set(k, Some(v.into()), crate::settings::Scope::Global);
        };
        set(&mut s, REGION, "us");
        assert_eq!(
            date_patterns(&s),
            ("MM/dd/yyyy".to_string(), "h:mm a".to_string())
        );
        set(&mut s, crate::settings::DATE_PATTERN, "yyyy-MM-dd");
        assert_eq!(date_patterns(&s).0, "yyyy-MM-dd");
        assert_eq!(region_choices(None).len(), i18n::REGIONS.len() + 1);
    }

    #[test]
    fn a_change_of_language_is_said_once() {
        let mut s = Settings::new(crate::settings::platform());
        let mut said = None;
        assert!(
            restart_notice(&s, &mut said).is_none(),
            "English as started"
        );
        s.set(
            LANGUAGE,
            Some(i18n::PSEUDO.into()),
            crate::settings::Scope::Global,
        );
        let n = restart_notice(&s, &mut said).unwrap();
        assert!(n.contains("Pseudo") && n.contains("next time"));
        assert!(restart_notice(&s, &mut said).is_none(), "once");
    }
}
