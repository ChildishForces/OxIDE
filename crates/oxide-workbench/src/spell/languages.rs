//! More natural languages for spelling (S23, Chris's choice: downloaded on
//! request): LibreOffice's Hunspell dictionaries (its `dictionaries`
//! repository), listed here with their files and licences. Nothing is
//! bundled: a language added on Settings ▸ Editor ▸ Natural Languages has
//! its licence shown first, then its `.dic` and `.aff` downloaded through
//! OxIDE's HTTP client, decoded to UTF-8 and kept in the data folder
//! (`dictionaries/<id>/`) with its licence. Installed languages' words
//! join the spellchecker's.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::settings::Settings;

/// The installed languages (their ids), for every project.
pub const LANGUAGES_KEY: &str = "spelling.languages";

/// The repository's raw files.
const BASE: &str = "https://raw.githubusercontent.com/LibreOffice/dictionaries/master";

/// A language LibreOffice has a dictionary for: its id, name, the
/// dictionary's path in the repository (without `.dic` / `.aff`), and its
/// licence and readme files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lang {
    pub id: &'static str,
    pub name: &'static str,
    pub path: &'static str,
    pub licences: &'static [&'static str],
}

const fn lang(
    id: &'static str,
    name: &'static str,
    path: &'static str,
    licences: &'static [&'static str],
) -> Lang {
    Lang {
        id,
        name,
        path,
        licences,
    }
}

/// The languages offered (checked against the repository, S23).
pub const CATALOGUE: &[Lang] = &[
    lang("bg_BG", "Bulgarian", "bg_BG/bg_BG", &["bg_BG/COPYING"]),
    lang(
        "ca",
        "Catalan",
        "ca/dictionaries/ca",
        &["ca/LICENSES-en.txt", "ca/README_ca.txt"],
    ),
    lang(
        "hr_HR",
        "Croatian",
        "hr_HR/hr_HR",
        &["hr_HR/README_hr_HR.txt"],
    ),
    lang("cs_CZ", "Czech", "cs_CZ/cs_CZ", &["cs_CZ/README_en.txt"]),
    lang(
        "da_DK",
        "Danish",
        "da_DK/da_DK",
        &["da_DK/README_da_DK.txt"],
    ),
    lang(
        "nl_NL",
        "Dutch",
        "nl_NL/nl_NL",
        &["nl_NL/LICENSE.txt", "nl_NL/README.md"],
    ),
    lang(
        "en_AU",
        "English (Australia)",
        "en/en_AU",
        &["en/README_en_AU.txt"],
    ),
    lang(
        "en_CA",
        "English (Canada)",
        "en/en_CA",
        &["en/README_en_CA.txt"],
    ),
    lang(
        "en_ZA",
        "English (South Africa)",
        "en/en_ZA",
        &["en/README_en_ZA.txt"],
    ),
    lang(
        "en_GB",
        "English (United Kingdom)",
        "en/en_GB",
        &["en/README_en_GB.txt"],
    ),
    lang(
        "et_EE",
        "Estonian",
        "et_EE/et_EE",
        &["et_EE/README_et_EE.txt"],
    ),
    lang(
        "fr_FR",
        "French",
        "fr_FR/dictionaries/fr",
        &["fr_FR/dictionaries/README_dict_fr.txt"],
    ),
    lang(
        "de_AT",
        "German (Austria)",
        "de/de_AT_frami",
        &["de/README_de_DE_frami.txt"],
    ),
    lang(
        "de_DE",
        "German (Germany)",
        "de/de_DE_frami",
        &["de/README_de_DE_frami.txt"],
    ),
    lang(
        "de_CH",
        "German (Switzerland)",
        "de/de_CH_frami",
        &["de/README_de_DE_frami.txt"],
    ),
    lang("el_GR", "Greek", "el_GR/el_GR", &["el_GR/README_el_GR.txt"]),
    lang(
        "hu_HU",
        "Hungarian",
        "hu_HU/hu_HU",
        &["hu_HU/README_hu_HU.txt"],
    ),
    lang("id_ID", "Indonesian", "id/id_ID", &["id/LICENSE-dict"]),
    lang(
        "it_IT",
        "Italian",
        "it_IT/it_IT",
        &["it_IT/README_it_IT.txt"],
    ),
    lang(
        "lv_LV",
        "Latvian",
        "lv_LV/lv_LV",
        &["lv_LV/license.txt", "lv_LV/README_lv_LV.txt"],
    ),
    lang(
        "lt_LT",
        "Lithuanian",
        "lt_LT/lt",
        &["lt_LT/COPYING", "lt_LT/README"],
    ),
    lang(
        "nb_NO",
        "Norwegian (Bokmål)",
        "no/nb_NO",
        &["no/COPYING", "no/README_NO.txt"],
    ),
    lang(
        "nn_NO",
        "Norwegian (Nynorsk)",
        "no/nn_NO",
        &["no/COPYING", "no/README_NO.txt"],
    ),
    lang("pl_PL", "Polish", "pl_PL/pl_PL", &["pl_PL/README_en.txt"]),
    lang(
        "pt_BR",
        "Portuguese (Brazil)",
        "pt_BR/pt_BR",
        &["pt_BR/README_en.txt"],
    ),
    lang(
        "pt_PT",
        "Portuguese (Portugal)",
        "pt_PT/pt_PT",
        &["pt_PT/LICENSES.txt"],
    ),
    lang("ro_RO", "Romanian", "ro/ro_RO", &["ro/README_EN.txt"]),
    lang(
        "ru_RU",
        "Russian",
        "ru_RU/ru_RU",
        &["ru_RU/README_ru_RU.txt"],
    ),
    lang(
        "sk_SK",
        "Slovak",
        "sk_SK/sk_SK",
        &["sk_SK/LICENSE.txt", "sk_SK/README_en.txt"],
    ),
    lang(
        "sl_SI",
        "Slovenian",
        "sl_SI/sl_SI",
        &["sl_SI/README_sl_SI.txt"],
    ),
    lang(
        "es_MX",
        "Spanish (Mexico)",
        "es/es_MX",
        &["es/LICENSE.md", "es/README_hunspell_es.txt"],
    ),
    lang(
        "es_ES",
        "Spanish (Spain)",
        "es/es_ES",
        &["es/LICENSE.md", "es/README_hunspell_es.txt"],
    ),
    lang(
        "sv_SE",
        "Swedish",
        "sv_SE/dictionaries/sv_SE",
        &["sv_SE/LICENSE_en_US.txt"],
    ),
    lang(
        "uk_UA",
        "Ukrainian",
        "uk_UA/uk_UA",
        &["uk_UA/README_uk_UA.txt"],
    ),
    lang("vi_VN", "Vietnamese", "vi/vi_VN", &["vi/LICENSES-en.txt"]),
];

/// The language `id`, if it's offered.
pub fn by_id(id: &str) -> Option<&'static Lang> {
    CATALOGUE.iter().find(|l| l.id == id)
}

/// The installed languages' ids.
pub fn installed(s: &Settings) -> Vec<String> {
    s.global_value(LANGUAGES_KEY)
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Write the installed languages.
pub fn set_installed(s: &mut Settings, ids: &[String]) {
    s.set_global_value(
        LANGUAGES_KEY,
        (!ids.is_empty()).then(|| Value::Array(ids.iter().cloned().map(Value::from).collect())),
    );
}

/// Where a language's files are kept: `dictionaries/<id>` in `data`.
pub fn folder(data: &Path, id: &str) -> PathBuf {
    data.join("dictionaries").join(id)
}

/// Its `.dic` file there (its `.aff` beside it).
pub fn dic_path(data: &Path, id: &str) -> PathBuf {
    folder(data, id).join(format!("{id}.dic"))
}

fn fetch(url: &str) -> Result<Vec<u8>, String> {
    let r = oxide_net::Request::get(url)
        .https_only(true)
        .send()
        .map_err(|e| format!("{e}"))?;
    if !r.ok() {
        return Err(format!("{url}: HTTP {}", r.status));
    }
    Ok(r.body)
}

/// A language's licence and readme, as LibreOffice ships them (on a
/// worker).
pub fn licence(l: &Lang) -> Result<String, String> {
    let mut out = Vec::new();
    for f in l.licences {
        let bytes = fetch(&format!("{BASE}/{f}"))?;
        out.push(decode(&bytes, None));
    }
    Ok(out.join("\n\n"))
}

/// `bytes` as text: in the encoding the `.aff`'s `SET` names (`ISO8859-1`,
/// `-2`, `-7`, `-15`, `KOI8-R`…), else UTF-8 (a BOM dropped), else
/// Latin-1.
pub fn decode(bytes: &[u8], set: Option<&str>) -> String {
    if let Some(label) = set
        && !label.eq_ignore_ascii_case("utf-8")
        && let Some(enc) = encoding_rs::Encoding::for_label(label.as_bytes())
    {
        return enc.decode(bytes).0.into_owned();
    }
    match std::str::from_utf8(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes)) {
        Ok(s) => s.to_string(),
        Err(_) => encoding_rs::WINDOWS_1252.decode(bytes).0.into_owned(),
    }
}

/// The encoding an `.aff` names (`SET …`), read from its bytes.
fn set_of(aff: &[u8]) -> Option<String> {
    String::from_utf8_lossy(aff)
        .lines()
        .find_map(|l| l.trim().strip_prefix("SET ").map(|s| s.trim().to_string()))
}

/// Download `l` into `data`'s folder for it: its `.dic` and `.aff` in
/// UTF-8 (`SET UTF-8` written in the `.aff`) and its licence (on a
/// worker). A failure leaves nothing half done.
pub fn download(l: &Lang, data: &Path) -> Result<(), String> {
    let aff = fetch(&format!("{BASE}/{}.aff", l.path))?;
    let dic = fetch(&format!("{BASE}/{}.dic", l.path))?;
    let licence = licence(l).unwrap_or_default();
    let set = set_of(&aff);
    let aff_text: String = decode(&aff, set.as_deref())
        .lines()
        .map(|line| {
            if line.trim_start().starts_with("SET ") {
                "SET UTF-8"
            } else {
                line
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let dic_text = decode(&dic, set.as_deref());
    let dir = folder(data, l.id);
    let tmp = dir.with_extension("partial");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let write =
        |name: String, text: &str| std::fs::write(tmp.join(name), text).map_err(|e| e.to_string());
    write(format!("{}.dic", l.id), &dic_text)?;
    write(format!("{}.aff", l.id), &aff_text)?;
    write("LICENSE.txt".into(), &licence)?;
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::rename(&tmp, &dir).map_err(|e| e.to_string())
}

/// Remove `id`'s files from `data`.
pub fn remove(data: &Path, id: &str) {
    let _ = std::fs::remove_dir_all(folder(data, id));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dictionaries_are_decoded_by_their_set() {
        // "Straße" in Latin-1; "żółw" in Latin-2; Greek in ISO 8859-7.
        assert_eq!(decode(b"Stra\xdfe", Some("ISO8859-1")), "Straße");
        assert_eq!(decode(b"\xbf\xf3\xb3w", Some("ISO8859-2")), "żółw");
        assert_eq!(decode(b"\xe1\xe2", Some("ISO8859-7")), "αβ");
        assert_eq!(decode("été".as_bytes(), Some("UTF-8")), "été");
        assert_eq!(decode(b"\xEF\xBB\xBFword", None), "word");
        assert_eq!(
            set_of(b"# c\nSET ISO8859-15\nTRY x\n").as_deref(),
            Some("ISO8859-15")
        );
        // The catalogue: ids unique, each with a licence file.
        let mut ids: Vec<&str> = CATALOGUE.iter().map(|l| l.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), CATALOGUE.len());
        assert!(CATALOGUE.iter().all(|l| !l.licences.is_empty()));
        assert_eq!(by_id("fr_FR").map(|l| l.name), Some("French"));
        let data = Path::new("/d");
        assert_eq!(
            dic_path(data, "fr_FR"),
            Path::new("/d/dictionaries/fr_FR/fr_FR.dic")
        );
    }

    /// A real download from LibreOffice's repository (the network: run by
    /// hand, `--ignored`).
    #[test]
    #[ignore]
    fn downloads_and_loads_real_dictionaries() {
        let data = std::env::temp_dir().join(format!("oxide-dl-{}", std::process::id()));
        for (id, word) in [("vi_VN", "người"), ("id_ID", "rumah"), ("de_DE", "Straße")] {
            let l = by_id(id).unwrap();
            download(l, &data).unwrap();
            let dic = std::fs::read_to_string(dic_path(&data, id)).unwrap();
            let aff = std::fs::read_to_string(dic_path(&data, id).with_extension("aff")).unwrap();
            assert!(aff.contains("SET UTF-8"), "{id}");
            let lic = std::fs::read_to_string(folder(&data, id).join("LICENSE.txt")).unwrap();
            assert!(!lic.trim().is_empty(), "{id}: a licence");
            let mut d = crate::spell::Dictionary::default();
            d.load(&dic, Some(&aff));
            eprintln!("{id}: {} words", d.len());
            assert!(d.contains(&word.to_lowercase()), "{id}: {word}");
        }
        let _ = std::fs::remove_dir_all(&data);
    }
}
