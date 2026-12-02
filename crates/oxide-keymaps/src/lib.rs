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

/// The docs page about them.
pub fn docs() -> Vec<oxide_workbench::docs::DocPage> {
    vec![oxide_workbench::docs::page(
        "keymaps",
        include_str!("../docs/keymaps.md"),
    )]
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
        let xcode = find("xcode");
        assert!(xcode.keys["build.buildProject"].contains(&"cmd+b".to_string()));
    }
}
