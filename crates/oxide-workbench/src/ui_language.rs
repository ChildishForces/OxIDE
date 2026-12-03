//! Settings ▸ Appearance & Behavior ▸ System Settings ▸ Language and
//! Region (S21, L154), IntelliJ's:
//!
//! - **Language:** English, a language pack (a TOML catalogue in the
//!   `languages` folder beside `settings.toml`, or a plugin's), or the
//!   pseudo-language for testing. Chosen at start (`oxide_ui::i18n`); a
//!   change takes effect after a restart, as IntelliJ's does, and says so.
//! - **Region:** the dates' and times' formats where Date Formats leaves
//!   them empty; by default the system's.

use std::path::PathBuf;
use std::sync::Mutex;

use oxide_ui::i18n::{self, Catalog, Region};

use crate::settings::Settings;

pub const LANGUAGE: &str = "appearance.language";
pub const REGION: &str = "appearance.region";

/// Plugins' language packs (S21), read at start.
static PLUGINS: Mutex<Vec<Catalog>> = Mutex::new(Vec::new());
/// The language chosen at start (`""`: English).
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

/// Every pack: plugins', then the user's (one with a plugin's code
/// replaces it), by name.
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
    let mut out = vec![(String::new(), "English".to_string())];
    out.extend(packs().into_iter().map(|c| (c.code, c.name)));
    out.push((i18n::PSEUDO.into(), Catalog::pseudo().name));
    out
}

/// The pack for `code` (`None`: English, or no such pack).
pub fn find(code: &str) -> Option<Catalog> {
    match code {
        "" | "en" => None,
        i18n::PSEUDO => Some(Catalog::pseudo()),
        _ => packs().into_iter().find(|c| c.code == code),
    }
}

/// At start, before any window: the language the settings file names.
/// `OXIDE_I18N_MISSING=file` writes each text shown that the language has
/// no translation for there, a line each (for writing a pack).
pub fn start() {
    let code = crate::settings::global_text(LANGUAGE);
    let pack = find(&code);
    if pack.is_none() && !code.is_empty() {
        eprintln!("language {code}: no such language pack; English is used");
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
        assert_eq!(c[0], (String::new(), "English".into()));
        assert!(c.contains(&("de".into(), "Deutsch".into())));
        assert_eq!(c.last().unwrap().0, i18n::PSEUDO);
        assert_eq!(c.len(), 3, "the broken pack is left out");
        assert_eq!(find("de").unwrap().len(), 1);
        assert!(find("").is_none() && find("fr").is_none());
        TEST_DIR.with(|d| *d.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&dir);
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
