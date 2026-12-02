//! JetBrains' IDEs: the newest settings folder of each
//! (`JetBrains/RustRover2025.3`), its `options/*.xml` (IntelliJ writes only
//! what differs from its defaults) and its keymap, a custom one included
//! (`keymaps/*.xml`, over a predefined parent).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use oxide_workbench::settings_import::{Imported, Part, Source};
use serde_json::json;

use crate::{Collect, config_dir, theme_for};

/// (folder's name before the version, name shown)
const PRODUCTS: &[(&str, &str)] = &[
    ("IntelliJIdea", "IntelliJ IDEA Ultimate"),
    ("IdeaIC", "IntelliJ IDEA Community"),
    ("RustRover", "RustRover"),
    ("PyCharmCE", "PyCharm Community"),
    ("PyCharm", "PyCharm"),
    ("WebStorm", "WebStorm"),
    ("GoLand", "GoLand"),
    ("CLion", "CLion"),
    ("PhpStorm", "PhpStorm"),
    ("Rider", "Rider"),
    ("RubyMine", "RubyMine"),
    ("DataGrip", "DataGrip"),
    ("DataSpell", "DataSpell"),
    ("Aqua", "Aqua"),
];

pub fn find() -> Vec<Source> {
    let Some(base) = config_dir() else {
        return Vec::new();
    };
    find_in(&base.join("JetBrains"))
}

/// A version's numbers, for comparing (`2025.3` → `[2025, 3]`).
fn version(v: &str) -> Vec<u32> {
    v.split('.').filter_map(|p| p.parse().ok()).collect()
}

pub(crate) fn find_in(jetbrains: &Path) -> Vec<Source> {
    let Ok(entries) = std::fs::read_dir(jetbrains) else {
        return Vec::new();
    };
    // The newest folder of each product with options in it.
    let mut newest: BTreeMap<&str, (Vec<u32>, String, PathBuf)> = BTreeMap::new();
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let dir = e.path();
        if !dir.join("options").is_dir() {
            continue;
        }
        // The longest prefix that fits: PyCharmCE before PyCharm.
        let Some((prefix, shown)) = PRODUCTS
            .iter()
            .filter(|(p, _)| {
                name.strip_prefix(p)
                    .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
            })
            .max_by_key(|(p, _)| p.len())
        else {
            continue;
        };
        let v = &name[prefix.len()..];
        let shown = format!("{shown} {v}");
        let entry = newest
            .entry(prefix)
            .or_insert((Vec::new(), String::new(), PathBuf::new()));
        if version(v) > entry.0 {
            *entry = (version(v), shown, dir);
        }
    }
    newest
        .into_values()
        .map(|(_, name, dir)| {
            let at = dir.clone();
            Source {
                name,
                path: dir,
                read: Rc::new(move || read(&at)),
            }
        })
        .collect()
}

/// An options file's `<option name= value=>`s, by name (of every
/// component in it).
fn options(dir: &Path, file: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Ok(text) = std::fs::read_to_string(dir.join("options").join(file)) else {
        return out;
    };
    let Ok(doc) = roxmltree::Document::parse(&text) else {
        return out;
    };
    for n in doc.descendants().filter(|n| n.has_tag_name("option")) {
        if let (Some(k), Some(v)) = (n.attribute("name"), n.attribute("value")) {
            out.insert(k.to_string(), v.to_string());
        }
    }
    out
}

fn read(dir: &Path) -> Result<Imported, String> {
    let mut c = Collect::default();
    appearance(dir, &mut c);
    font(dir, &mut c);
    editor(dir, &mut c);
    keymap(dir, &mut c)?;
    Ok(c.0)
}

fn appearance(dir: &Path, c: &mut Collect) {
    let Ok(text) = std::fs::read_to_string(dir.join("options/laf.xml")) else {
        return;
    };
    let Ok(doc) = roxmltree::Document::parse(&text) else {
        return;
    };
    if let Some(m) = doc
        .descendants()
        .find(|n| n.attribute("name") == Some("LafManager"))
    {
        if m.attribute("autodetect") == Some("true") {
            c.set(Part::Appearance, "appearance.sync_os", json!(true));
        }
        if let Some(laf) = m.children().find(|n| n.has_tag_name("laf"))
            && let Some(id) = laf.attribute("themeId").or(laf.attribute("class-name"))
        {
            c.set(Part::Appearance, "appearance.theme", json!(theme_for(id)));
        }
    }
    let ui = options(dir, "ui.lnf.xml");
    if let Some(d) = ui.get("UI_DENSITY") {
        c.set(
            Part::Appearance,
            "appearance.compact",
            json!(d == "COMPACT"),
        );
    }
}

fn font(dir: &Path, c: &mut Collect) {
    let f = options(dir, "editor-font.xml");
    if let Some(family) = f.get("FONT_FAMILY") {
        c.set(Part::Font, "editor.font.family", json!(family));
    }
    let size = f
        .get("FONT_SIZE_2D")
        .or(f.get("FONT_SIZE"))
        .and_then(|s| s.parse::<f64>().ok());
    if let Some(s) = size {
        c.set(Part::Font, "editor.font.size", json!(s.round() as i64));
    }
    if let Some(l) = f.get("USE_LIGATURES") {
        c.set(Part::Font, "editor.font.ligatures", json!(l == "true"));
    }
    if let Some(spacing) = f.get("LINE_SPACING").and_then(|s| s.parse::<f64>().ok()) {
        // IntelliJ's spacing multiplies the font's own line height, about
        // 1.28 of its size (13 px at its 1.2 is OxIDE's 20 px).
        let px = size.unwrap_or(13.0) * spacing * 1.28;
        c.set(
            Part::Font,
            "editor.font.line_height",
            json!(px.round() as i64),
        );
    }
}

fn editor(dir: &Path, c: &mut Collect) {
    let e = options(dir, "editor.xml");
    let flag = |k: &str| e.get(k).map(|v| v == "true");
    if let Some(b) = flag("IS_WHITESPACES_SHOWN") {
        c.set(Part::Editor, "editor.whitespace", json!(b));
    }
    if let Some(b) = flag("ARE_LINE_NUMBERS_SHOWN") {
        c.set(Part::Editor, "editor.line_numbers", json!(b));
    }
    if let Some(b) = flag("IS_CARET_BLINKING") {
        c.set(Part::Editor, "editor.caret_blink", json!(b));
    }
    if let Some(b) = flag("SHOW_STICKY_LINES") {
        c.set(Part::Editor, "editor.sticky_lines", json!(b));
    }
    if let Some(b) = flag("IS_RIGHT_MARGIN_SHOWN") {
        c.set(Part::Editor, "editor.right_margin.show", json!(b));
    }
    if let Some(s) = e.get("STRIP_TRAILING_SPACES") {
        let v = match s.as_str() {
            "Whole" => "all",
            "None" => "none",
            _ => "modified",
        };
        c.set(Part::Editor, "editor.strip_trailing", json!(v));
    }
    let ci = options(dir, "editor.codeinsight.xml");
    for (k, ours) in [
        ("AUTOINSERT_PAIR_BRACKET", "editor.smart_keys.pair_brackets"),
        ("AUTOINSERT_PAIR_QUOTE", "editor.smart_keys.pair_quotes"),
        (
            "AUTO_POPUP_COMPLETION_LOOKUP",
            "editor.completion.auto_popup",
        ),
    ] {
        if let Some(v) = ci.get(k) {
            c.set(Part::Editor, ours, json!(v == "true"));
        }
    }
}

/// The active keymap: a predefined one becomes OxIDE's of the same name;
/// a custom one, its parent's, with its own shortcuts as changes.
fn keymap(dir: &Path, c: &mut Collect) -> Result<(), String> {
    // Since 2020 the keymap chosen is per system: `options/mac/keymap.xml`.
    let os = if cfg!(target_os = "macos") {
        "mac"
    } else if cfg!(windows) {
        "windows"
    } else {
        "linux"
    };
    let file = [
        dir.join("options").join(os).join("keymap.xml"),
        dir.join("options/keymap.xml"),
    ]
    .into_iter()
    .find(|p| p.is_file());
    let Some(file) = file else {
        // Never changed: IntelliJ's macOS keymap, OxIDE's own.
        c.0.keymap_preset = Some(String::new());
        return Ok(());
    };
    let text = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
    let doc = roxmltree::Document::parse(&text).map_err(|e| e.to_string())?;
    let Some(name) = doc
        .descendants()
        .find(|n| n.has_tag_name("active_keymap"))
        .and_then(|n| n.attribute("name"))
    else {
        c.0.keymap_preset = Some(String::new());
        return Ok(());
    };
    let mut name = name.to_string();
    let mut overrides: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut unknown = 0;
    // Custom keymaps, each over its parent (themselves possibly custom).
    for _ in 0..8 {
        if let Some(id) = oxide_keymaps::for_intellij_keymap(&name) {
            c.0.keymap_preset = Some(id.to_string());
            break;
        }
        let Some((parent, own)) = custom_keymap(dir, &name) else {
            c.skip(format!("the keymap \"{name}\", which OxIDE doesn't have"));
            break;
        };
        for (ij, keys) in own {
            match oxide_keymaps::oxide_action(&ij) {
                // A nearer keymap's keys for the action win.
                Some(ox) => {
                    overrides.entry(ox.to_string()).or_insert(keys);
                }
                None => unknown += 1,
            }
        }
        match parent {
            Some(p) => name = p,
            None => break,
        }
    }
    if unknown > 0 {
        c.skip(format!(
            "{unknown} shortcut{} for actions OxIDE doesn't have",
            if unknown == 1 { "" } else { "s" }
        ));
    }
    c.0.keymap = overrides;
    Ok(())
}

/// A custom keymap's parent and its own actions' shortcuts (IntelliJ's
/// ids), from `keymaps/*.xml`.
type Own = Vec<(String, Vec<String>)>;

fn custom_keymap(dir: &Path, name: &str) -> Option<(Option<String>, Own)> {
    for e in std::fs::read_dir(dir.join("keymaps")).ok()?.flatten() {
        let Ok(text) = std::fs::read_to_string(e.path()) else {
            continue;
        };
        let Ok(doc) = roxmltree::Document::parse(&text) else {
            continue;
        };
        let root = doc.root_element();
        if root.attribute("name") != Some(name) {
            continue;
        }
        let own = root
            .children()
            .filter(|n| n.has_tag_name("action"))
            .filter_map(|a| {
                let keys = a
                    .children()
                    .filter(|k| k.has_tag_name("keyboard-shortcut"))
                    .filter_map(|k| {
                        let first =
                            oxide_keymaps::intellij_stroke(k.attribute("first-keystroke")?)?;
                        Some(match k.attribute("second-keystroke") {
                            Some(s) => format!("{first}, {}", oxide_keymaps::intellij_stroke(s)?),
                            None => first,
                        })
                    })
                    .collect();
                Some((a.attribute("id")?.to_string(), keys))
            })
            .collect();
        return Some((root.attribute("parent").map(str::to_string), own));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The newest folder of each IDE; its options as OxIDE's settings; a
    /// custom keymap as its parent's plus its own shortcuts.
    #[test]
    fn a_jetbrains_ides_settings_read_as_oxides() {
        let root =
            std::env::temp_dir().join(format!("oxide-import-jetbrains-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let old = root.join("RustRover2024.3/options");
        let new = root.join("RustRover2025.3");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(new.join("options/mac")).unwrap();
        std::fs::create_dir_all(new.join("options/linux")).unwrap();
        std::fs::create_dir_all(new.join("options/windows")).unwrap();
        std::fs::create_dir_all(new.join("keymaps")).unwrap();
        std::fs::create_dir_all(root.join("PyCharmCE2025.1/options")).unwrap();
        let w = |p: &str, t: &str| std::fs::write(new.join(p), t).unwrap();
        w(
            "options/laf.xml",
            r#"<application><component name="LafManager" autodetect="true"><laf themeId="Islands Light" /></component></application>"#,
        );
        w(
            "options/editor-font.xml",
            r#"<application><component name="DefaultFont"><option name="FONT_SIZE" value="15" /><option name="FONT_SIZE_2D" value="15.0" /><option name="FONT_FAMILY" value="Fira Code" /><option name="USE_LIGATURES" value="true" /><option name="LINE_SPACING" value="1.0" /></component></application>"#,
        );
        w(
            "options/editor.xml",
            r#"<application><component name="EditorSettings"><option name="IS_WHITESPACES_SHOWN" value="true" /><option name="STRIP_TRAILING_SPACES" value="Whole" /></component></application>"#,
        );
        w(
            "options/editor.codeinsight.xml",
            r#"<application><component name="CodeInsightSettings"><option name="AUTOINSERT_PAIR_QUOTE" value="false" /></component></application>"#,
        );
        for os in ["mac", "linux", "windows"] {
            w(
                &format!("options/{os}/keymap.xml"),
                r#"<application><component name="KeymapManager"><active_keymap name="Mine" /></component></application>"#,
            );
        }
        w(
            "keymaps/Mine.xml",
            r#"<keymap version="1" name="Mine" parent="VSCode OSX"><action id="EditorDuplicate"><keyboard-shortcut first-keystroke="meta shift D" /><keyboard-shortcut first-keystroke="meta K" second-keystroke="meta D" /></action><action id="SomePluginAction"><keyboard-shortcut first-keystroke="meta J" /></action></keymap>"#,
        );
        let found = find_in(&root);
        let names: Vec<&str> = found.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["PyCharm Community 2025.1", "RustRover 2025.3"]);
        let i = (found[1].read)().unwrap();
        let get = |k: &str| {
            i.settings
                .iter()
                .find(|(_, key, _)| key == k)
                .map(|(_, _, v)| v.clone())
        };
        assert_eq!(get("appearance.theme"), Some(json!("Light")));
        assert_eq!(get("appearance.sync_os"), Some(json!(true)));
        assert_eq!(get("editor.font.family"), Some(json!("Fira Code")));
        assert_eq!(get("editor.font.size"), Some(json!(15)));
        assert_eq!(get("editor.font.line_height"), Some(json!(19)));
        assert_eq!(get("editor.whitespace"), Some(json!(true)));
        assert_eq!(get("editor.strip_trailing"), Some(json!("all")));
        assert_eq!(get("editor.smart_keys.pair_quotes"), Some(json!(false)));
        assert_eq!(i.keymap_preset.as_deref(), Some("vscode"));
        assert_eq!(
            i.keymap["editor.duplicateLine"],
            ["shift+cmd+d", "cmd+k, cmd+d"]
        );
        assert_eq!(i.skipped, ["1 shortcut for actions OxIDE doesn't have"]);
        // Every setting it names takes the value it gives.
        let mut s = oxide_workbench::settings::Settings::new(oxide_workbench::settings::platform());
        for (_, k, v) in &i.settings {
            s.set(k, Some(v.clone()), oxide_workbench::settings::Scope::Global);
            assert_eq!(&s.get(k), v, "{k} takes {v}");
        }
        // Never changed: the macOS keymap, OxIDE's own.
        let plain = (found[0].read)().unwrap();
        assert_eq!(plain.keymap_preset.as_deref(), Some(""));
        std::fs::remove_dir_all(root).unwrap();
    }
}
