//! Other editors' keymaps (D-902), offered in Settings ▸ Keymap: ported
//! from IntelliJ Community's (Apache-2.0; `intellij/LICENSE.txt` and
//! `NOTICE.txt`) by `generate.py`, which renames IntelliJ's actions as
//! OxIDE's (`intellij-ids.tsv`) and keeps only where each differs from
//! IntelliJ's macOS keymap, the one OxIDE's own follows.

use oxide_workbench::keymap_page::KeymapPreset;

/// The keymaps, as the workbench takes them.
pub fn keymaps() -> Vec<KeymapPreset> {
    [
        include_str!("../keymaps/eclipse.toml"),
        include_str!("../keymaps/intellij-classic.toml"),
        include_str!("../keymaps/macos-system.toml"),
        include_str!("../keymaps/qt-creator.toml"),
        include_str!("../keymaps/resharper.toml"),
        include_str!("../keymaps/sublime.toml"),
        include_str!("../keymaps/visual-studio-mac.toml"),
        include_str!("../keymaps/visual-studio.toml"),
        include_str!("../keymaps/vscode.toml"),
        include_str!("../keymaps/xcode.toml"),
    ]
    .iter()
    .map(|t| KeymapPreset::parse(t).expect("a generated keymap"))
    .collect()
}

/// Our keymap for IntelliJ's keymap `name` (importing a JetBrains IDE's
/// settings, D-903): `Some("")` for its macOS keymap (OxIDE's built-in
/// one), `None` for one OxIDE doesn't have.
pub fn for_intellij_keymap(name: &str) -> Option<&'static str> {
    Some(match name {
        "Mac OS X 10.5+" | "macOS" | "$default" => "",
        "Mac OS X" | "IntelliJ IDEA Classic" => "intellij-classic",
        "macOS System Shortcuts" => "macos-system",
        "VSCode OSX" | "VSCode (macOS)" => "vscode",
        "Sublime Text (Mac OS X)" | "Sublime Text (macOS)" => "sublime",
        "Eclipse (Mac OS X)" | "Eclipse (macOS)" => "eclipse",
        "Xcode" => "xcode",
        "Visual Studio for Mac" => "visual-studio-mac",
        "Visual Studio OSX" | "Visual Studio (macOS)" => "visual-studio",
        "ReSharper OSX" | "ReSharper (macOS)" => "resharper",
        "QtCreator (Mac OS X)" | "QtCreator (macOS)" => "qt-creator",
        _ => return None,
    })
}

/// OxIDE's action for IntelliJ's action `id`, where the table has one.
pub fn oxide_action(id: &str) -> Option<&'static str> {
    include_str!("../intellij-ids.tsv")
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split_once('\t'))
        .find(|(_, ij)| *ij == id)
        .map(|(ox, _)| ox)
}

/// An IntelliJ keystroke (`"meta shift Z"`) as OxIDE writes it
/// (`"shift+cmd+z"`), or `None` for a key OxIDE has no name for (the
/// numpad's). As `generate.py`'s.
pub fn intellij_stroke(keystroke: &str) -> Option<String> {
    let parts: Vec<&str> = keystroke.split_whitespace().collect();
    let (key, mods) = parts.split_last()?;
    let up = key.to_uppercase();
    let named = [
        ("SLASH", "/"),
        ("OPEN_BRACKET", "["),
        ("CLOSE_BRACKET", "]"),
        ("BACK_SPACE", "backspace"),
        ("LEFT", "left"),
        ("RIGHT", "right"),
        ("UP", "up"),
        ("DOWN", "down"),
        ("ENTER", "enter"),
        ("ESCAPE", "escape"),
        ("TAB", "tab"),
        ("DELETE", "delete"),
        ("HOME", "home"),
        ("END", "end"),
        ("PAGE_UP", "pageup"),
        ("PAGE_DOWN", "pagedown"),
        ("SPACE", "space"),
        ("MINUS", "minus"),
        ("EQUALS", "="),
        ("COMMA", ","),
        ("PERIOD", "."),
        ("SEMICOLON", ";"),
        ("QUOTE", "'"),
        ("BACK_QUOTE", "`"),
        ("BACK_SLASH", "\\"),
    ];
    let k = if let Some((_, k)) = named.iter().find(|(n, _)| *n == up) {
        k.to_string()
    } else if key.len() == 1 && key.chars().all(|c| c.is_ascii_alphanumeric()) {
        key.to_lowercase()
    } else if up
        .strip_prefix('F')
        .and_then(|n| n.parse::<u8>().ok())
        .is_some_and(|n| (1..=12).contains(&n))
    {
        up.to_lowercase()
    } else {
        return None;
    };
    let mut out = String::new();
    for (m, name) in [
        ("ctrl", "ctrl+"),
        ("alt", "alt+"),
        ("shift", "shift+"),
        ("meta", "cmd+"),
    ] {
        if mods
            .iter()
            .any(|x| *x == m || (m == "ctrl" && *x == "control"))
        {
            out.push_str(name);
        }
    }
    Some(out + &k)
}

/// The documentation's screenshots of this crate's pages (D-1045).
#[path = "../docs/shots.rs"]
pub mod doc_shots;

/// The docs page about them.
pub fn docs() -> Vec<oxide_workbench::docs::DocPage> {
    vec![
        oxide_workbench::docs::page("keymaps", include_str!("../docs/keymaps.md"))
            .with_screenshots(doc_shots::SCREENSHOTS),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every keymap reads, and has the keys IntelliJ's has for a few
    /// actions everyone knows.
    #[test]
    fn the_keymaps_read_and_have_their_editors_keys() {
        let all = keymaps();
        assert_eq!(all.len(), 10);
        let find = |id: &str| all.iter().find(|k| k.id == id).unwrap().clone();
        let vscode = find("vscode");
        assert_eq!(vscode.name, "VS Code (macOS)");
        assert_eq!(vscode.keys["debug.stepOver"], ["f10"]);
        assert_eq!(vscode.keys["editor.deleteLine"], ["shift+cmd+k"]);
        assert!(vscode.keys["editor.commentWithLineComment"].contains(&"cmd+k, cmd+c".to_string()));
        let eclipse = find("eclipse");
        assert_eq!(eclipse.keys["editor.deleteLine"], ["cmd+d"]);
        assert_eq!(for_intellij_keymap("VSCode OSX"), Some("vscode"));
        assert_eq!(for_intellij_keymap("Emacs"), None);
        assert_eq!(
            oxide_action("EditorDuplicate"),
            Some("editor.duplicateLine")
        );
        assert_eq!(
            intellij_stroke("meta shift Z").as_deref(),
            Some("shift+cmd+z")
        );
        assert_eq!(
            intellij_stroke("control alt OPEN_BRACKET").as_deref(),
            Some("ctrl+alt+[")
        );
        assert_eq!(intellij_stroke("meta NUMPAD1"), None);
        let xcode = find("xcode");
        assert!(xcode.keys["build.buildProject"].contains(&"cmd+b".to_string()));
    }
}
