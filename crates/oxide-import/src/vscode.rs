//! VS Code and the editors built from it: `User/settings.json` and
//! `User/keybindings.json` (JSON with comments and trailing commas).

use std::collections::BTreeMap;
use std::path::Path;
use std::rc::Rc;

use oxide_workbench::settings_import::{Imported, Part, Source};
use serde_json::{Value, json};

use crate::{Collect, config_dir, exists, theme_for, zoom_choice};

/// (name shown, its folder under the config folder)
const PRODUCTS: &[(&str, &str)] = &[
    ("VS Code", "Code"),
    ("VS Code Insiders", "Code - Insiders"),
    ("VSCodium", "VSCodium"),
    ("Cursor", "Cursor"),
    ("Windsurf", "Windsurf"),
];

pub fn find() -> Vec<Source> {
    let Some(base) = config_dir() else {
        return Vec::new();
    };
    find_in(&base)
}

pub(crate) fn find_in(base: &Path) -> Vec<Source> {
    PRODUCTS
        .iter()
        .filter_map(|(name, dir)| {
            let user = base.join(dir).join("User");
            let found =
                exists(&user.join("settings.json")) || exists(&user.join("keybindings.json"));
            found.then(|| {
                let at = user.clone();
                Source {
                    name: name.to_string(),
                    path: user,
                    read: Rc::new(move || read(&at)),
                }
            })
        })
        .collect()
}

/// JSON with comments (`//`, `/* */`) and trailing commas, as VS Code
/// writes it, made plain JSON.
pub(crate) fn jsonc(text: &str) -> Result<Value, String> {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut in_string = false;
    while let Some(c) = chars.next() {
        if in_string {
            out.push(c);
            if c == '\\' {
                if let Some(n) = chars.next() {
                    out.push(n);
                }
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        match c {
            '"' => {
                in_string = true;
                out.push(c);
            }
            '/' if chars.peek() == Some(&'/') => {
                for n in chars.by_ref() {
                    if n == '\n' {
                        out.push('\n');
                        break;
                    }
                }
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut last = ' ';
                for n in chars.by_ref() {
                    if last == '*' && n == '/' {
                        break;
                    }
                    last = n;
                }
            }
            _ => out.push(c),
        }
    }
    // Trailing commas: a comma whose next non-space is a closer.
    let mut clean = String::with_capacity(out.len());
    let bytes: Vec<char> = out.chars().collect();
    let mut in_string = false;
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if in_string {
            clean.push(c);
            if c == '\\' && i + 1 < bytes.len() {
                clean.push(bytes[i + 1]);
                i += 1;
            } else if c == '"' {
                in_string = false;
            }
        } else if c == '"' {
            in_string = true;
            clean.push(c);
        } else if c == ',' {
            let next = bytes[i + 1..].iter().find(|c| !c.is_whitespace());
            if !matches!(next, Some('}') | Some(']')) {
                clean.push(c);
            }
        } else {
            clean.push(c);
        }
        i += 1;
    }
    if clean.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&clean).map_err(|e| e.to_string())
}

fn read(user: &Path) -> Result<Imported, String> {
    let mut c = Collect::default();
    let settings = match std::fs::read_to_string(user.join("settings.json")) {
        Ok(t) => jsonc(&t)?,
        Err(_) => Value::Null,
    };
    settings_from(&settings, &mut c);
    // VS Code's keymap, and the user's own bindings over it.
    c.0.keymap_preset = Some("vscode".into());
    if let Ok(t) = std::fs::read_to_string(user.join("keybindings.json")) {
        let bindings = jsonc(&t)?;
        keybindings(&bindings, &mut c);
    }
    Ok(c.0)
}

/// `settings.json`'s values OxIDE has.
pub(crate) fn settings_from(s: &Value, c: &mut Collect) {
    let get = |k: &str| s.get(k);
    // Appearance.
    if let Some(t) = get("workbench.colorTheme").and_then(Value::as_str) {
        c.set(Part::Appearance, "appearance.theme", json!(theme_for(t)));
    }
    if let Some(b) = get("window.autoDetectColorScheme").and_then(Value::as_bool) {
        c.set(Part::Appearance, "appearance.sync_os", json!(b));
    }
    if let Some(z) = get("window.zoomLevel").and_then(Value::as_f64) {
        // Each level is 20% bigger.
        c.set(
            Part::Appearance,
            "appearance.zoom",
            json!(zoom_choice(1.2f64.powf(z))),
        );
    }
    // The editor's font.
    let size = get("editor.fontSize").and_then(Value::as_f64);
    if let Some(f) = get("editor.fontFamily").and_then(Value::as_str) {
        let mut families = f
            .split(',')
            .map(|x| x.trim().trim_matches(|c| c == '\'' || c == '"').to_string())
            .filter(|x| !x.is_empty() && x != "monospace");
        if let Some(first) = families.next() {
            c.set(Part::Font, "editor.font.family", json!(first));
        }
        if let Some(second) = families.next() {
            c.set(Part::Font, "editor.font.fallback", json!(second));
        }
    }
    if let Some(sz) = size {
        c.set(Part::Font, "editor.font.size", json!(sz.round() as i64));
    }
    match get("editor.fontLigatures") {
        Some(Value::Bool(b)) => c.set(Part::Font, "editor.font.ligatures", json!(b)),
        // A string of font features: ligatures on, the features themselves
        // not carried over.
        Some(Value::String(_)) => {
            c.set(Part::Font, "editor.font.ligatures", json!(true));
            c.skip("font feature settings");
        }
        _ => {}
    }
    if let Some(h) = get("editor.lineHeight").and_then(Value::as_f64)
        && h > 0.0
    {
        // Below 8 it's a multiple of the font size (VS Code's rule).
        let px = if h < 8.0 { h * size.unwrap_or(12.0) } else { h };
        c.set(
            Part::Font,
            "editor.font.line_height",
            json!(px.round() as i64),
        );
    }
    // The editor's options.
    if let Some(n) = get("editor.tabSize").and_then(Value::as_i64) {
        c.set(Part::Editor, "editor.indent.size", json!(n));
    }
    if let Some(b) = get("editor.insertSpaces").and_then(Value::as_bool) {
        c.set(
            Part::Editor,
            "editor.indent.kind",
            json!(if b { "spaces" } else { "tabs" }),
        );
    }
    if let Some(b) = get("editor.detectIndentation").and_then(Value::as_bool) {
        c.set(Part::Editor, "editor.indent.detect", json!(b));
    }
    if let Some(v) = get("editor.lineNumbers").and_then(Value::as_str) {
        c.set(Part::Editor, "editor.line_numbers", json!(v != "off"));
    }
    if let Some(v) = get("editor.renderWhitespace").and_then(Value::as_str) {
        c.set(Part::Editor, "editor.whitespace", json!(v == "all"));
    }
    if let Some(b) = get("editor.minimap.enabled").and_then(Value::as_bool) {
        c.set(Part::Editor, "editor.minimap", json!(b));
    }
    if let Some(b) = get("editor.stickyScroll.enabled").and_then(Value::as_bool) {
        c.set(Part::Editor, "editor.sticky_lines", json!(b));
    }
    if let Some(v) = get("editor.cursorBlinking").and_then(Value::as_str) {
        c.set(Part::Editor, "editor.caret_blink", json!(v != "solid"));
    }
    if let Some(rulers) = get("editor.rulers").and_then(Value::as_array) {
        let first = rulers.iter().find_map(|r| {
            r.as_i64()
                .or_else(|| r.get("column").and_then(Value::as_i64))
        });
        c.set(
            Part::Editor,
            "editor.right_margin.show",
            json!(first.is_some()),
        );
        if let Some(n) = first {
            c.set(Part::Editor, "editor.right_margin", json!(n));
        }
    }
    for (key, ours) in [
        (
            "editor.autoClosingBrackets",
            "editor.smart_keys.pair_brackets",
        ),
        ("editor.autoClosingQuotes", "editor.smart_keys.pair_quotes"),
    ] {
        if let Some(v) = get(key).and_then(Value::as_str) {
            c.set(Part::Editor, ours, json!(v != "never"));
        }
    }
    if let Some(b) = get("files.trimTrailingWhitespace").and_then(Value::as_bool) {
        c.set(
            Part::Editor,
            "editor.strip_trailing",
            json!(if b { "all" } else { "none" }),
        );
    }
    if let Some(b) = get("editor.formatOnSave").and_then(Value::as_bool) {
        c.set(Part::Editor, "save.reformat", json!(b));
    }
    if let Some(actions) = get("editor.codeActionsOnSave") {
        let organize = match actions {
            Value::Object(m) => m.get("source.organizeImports").is_some_and(|v| {
                v.as_bool() == Some(true) || matches!(v.as_str(), Some("explicit" | "always"))
            }),
            Value::Array(a) => a
                .iter()
                .any(|v| v.as_str() == Some("source.organizeImports")),
            _ => false,
        };
        c.set(Part::Editor, "save.optimize_imports", json!(organize));
    }
    if let Some(v) = get("editor.inlayHints.enabled").and_then(Value::as_str) {
        c.set(Part::Editor, "editor.inlay_hints", json!(v != "off"));
    }
    if let Some(v) = get("editor.quickSuggestions") {
        let off = v.as_bool() == Some(false)
            || v.as_object().is_some_and(|m| {
                m.values()
                    .all(|x| x.as_bool() == Some(false) || x.as_str() == Some("off"))
            });
        c.set(Part::Editor, "editor.completion.auto_popup", json!(!off));
    }
}

/// VS Code's commands OxIDE has, by command id.
const COMMANDS: &[(&str, &str)] = &[
    ("editor.action.copyLinesDownAction", "editor.duplicateLine"),
    ("editor.action.deleteLines", "editor.deleteLine"),
    ("editor.action.commentLine", "editor.commentWithLineComment"),
    (
        "editor.action.blockComment",
        "editor.commentWithBlockComment",
    ),
    ("editor.action.moveLinesUpAction", "editor.moveLineUp"),
    ("editor.action.moveLinesDownAction", "editor.moveLineDown"),
    ("editor.action.formatDocument", "editor.reformatCode"),
    ("editor.action.organizeImports", "editor.optimizeImports"),
    ("editor.action.rename", "refactoring.rename"),
    ("editor.action.revealDefinition", "editor.gotoDeclaration"),
    (
        "editor.action.goToImplementation",
        "editor.gotoImplementation",
    ),
    (
        "editor.action.goToTypeDefinition",
        "editor.gotoTypeDeclaration",
    ),
    ("editor.action.goToReferences", "editor.findUsages"),
    ("references-view.findReferences", "editor.findUsages"),
    ("editor.action.quickFix", "editor.showIntentionActions"),
    ("editor.action.showHover", "editor.quickDocumentation"),
    ("editor.action.triggerSuggest", "editor.completeCode"),
    (
        "editor.action.triggerParameterHints",
        "editor.parameterInfo",
    ),
    (
        "editor.action.addSelectionToNextFindMatch",
        "editor.selectNextOccurrence",
    ),
    (
        "editor.action.selectHighlights",
        "editor.selectAllOccurrences",
    ),
    ("editor.action.insertCursorAbove", "editor.cloneCaretAbove"),
    ("editor.action.insertCursorBelow", "editor.cloneCaretBelow"),
    ("editor.action.smartSelect.expand", "editor.extendSelection"),
    ("editor.action.smartSelect.shrink", "editor.shrinkSelection"),
    ("editor.action.jumpToBracket", "editor.matchBrace"),
    ("editor.action.marker.nextInFiles", "editor.gotoNextError"),
    (
        "editor.action.marker.prevInFiles",
        "editor.gotoPreviousError",
    ),
    ("editor.action.insertLineAfter", "editor.startNewLine"),
    (
        "editor.action.insertLineBefore",
        "editor.startNewLineBefore",
    ),
    ("editor.fold", "editor.collapseRegion"),
    ("editor.unfold", "editor.expandRegion"),
    ("editor.foldAll", "editor.collapseAllRegions"),
    ("editor.unfoldAll", "editor.expandAllRegions"),
    ("actions.find", "editor.find"),
    ("editor.action.startFindReplaceAction", "editor.replace"),
    ("editor.action.nextMatchFindAction", "editor.findNext"),
    (
        "editor.action.previousMatchFindAction",
        "editor.findPrevious",
    ),
    ("workbench.action.findInFiles", "ide.findInPath"),
    ("workbench.action.replaceInFiles", "ide.replaceInPath"),
    ("workbench.action.quickOpen", "ide.gotoFile"),
    ("workbench.action.showAllSymbols", "ide.gotoSymbol"),
    ("workbench.action.gotoSymbol", "ide.fileStructure"),
    ("workbench.action.showCommands", "ide.findAction"),
    ("workbench.action.gotoLine", "editor.gotoLine"),
    ("workbench.action.navigateBack", "ide.back"),
    ("workbench.action.navigateForward", "ide.forward"),
    ("workbench.action.files.saveAll", "file.saveAll"),
    ("workbench.action.closeActiveEditor", "editor.closeTab"),
    ("workbench.action.reopenClosedEditor", "ide.reopenClosedTab"),
    ("workbench.action.nextEditor", "editor.nextTab"),
    ("workbench.action.previousEditor", "editor.previousTab"),
    ("workbench.action.openSettings", "ide.settings"),
    (
        "workbench.action.terminal.toggleTerminal",
        "toolwindow.terminal",
    ),
    ("workbench.view.explorer", "toolwindow.project"),
    ("workbench.view.scm", "toolwindow.commit"),
    ("workbench.actions.view.problems", "toolwindow.problems"),
    ("workbench.action.debug.start", "debug.debug"),
    ("workbench.action.debug.run", "run.run"),
    ("workbench.action.debug.stop", "run.stop"),
    ("workbench.action.debug.stepOver", "debug.stepOver"),
    ("workbench.action.debug.stepInto", "debug.stepInto"),
    ("workbench.action.debug.stepOut", "debug.stepOut"),
    ("workbench.action.debug.continue", "debug.resume"),
    (
        "editor.debug.action.toggleBreakpoint",
        "debug.toggleBreakpoint",
    ),
    ("workbench.action.splitEditor", "editor.splitRight"),
    ("workbench.action.splitEditorDown", "editor.splitDown"),
    ("editor.action.toggleWordWrap", "editor.toggleSoftWrap"),
    ("workbench.action.zoomIn", "ide.zoomIn"),
    ("workbench.action.zoomOut", "ide.zoomOut"),
    ("workbench.action.zoomReset", "ide.zoomReset"),
    ("editor.action.fontZoomIn", "editor.increaseFontSize"),
    ("editor.action.fontZoomOut", "editor.decreaseFontSize"),
    ("editor.action.fontZoomReset", "editor.resetFontSize"),
    ("workbench.action.tasks.build", "build.buildProject"),
];

/// A VS Code key (`"cmd+k cmd+c"`, `"shift+alt+down"`) as OxIDE writes a
/// shortcut, or `None` for one of more than two strokes or a key OxIDE
/// has no name for.
pub(crate) fn shortcut(key: &str) -> Option<String> {
    let strokes: Vec<String> = key
        .split_whitespace()
        .map(|s| {
            let parts: Vec<&str> = s.split('+').collect();
            let (k, mods) = parts.split_last()?;
            let k = match *k {
                "pageup" | "pagedown" | "backspace" | "delete" | "enter" | "escape" | "tab"
                | "space" | "up" | "down" | "left" | "right" | "home" | "end" => k.to_string(),
                "-" => "minus".into(),
                k if k.chars().count() == 1 => k.to_lowercase(),
                k if k
                    .strip_prefix('f')
                    .and_then(|n| n.parse::<u8>().ok())
                    .is_some_and(|n| (1..=12).contains(&n)) =>
                {
                    k.into()
                }
                _ => return None,
            };
            let mut out = String::new();
            for (m, name) in [
                ("ctrl", "ctrl+"),
                ("alt", "alt+"),
                ("shift", "shift+"),
                ("cmd", "cmd+"),
            ] {
                if mods
                    .iter()
                    .any(|x| *x == m || (m == "cmd" && (*x == "meta" || *x == "win")))
                {
                    out.push_str(name);
                }
            }
            Some(out + &k)
        })
        .collect::<Option<_>>()?;
    match strokes.as_slice() {
        [one] => Some(one.clone()),
        [a, b] => Some(format!("{a}, {b}")),
        _ => None,
    }
}

/// `keybindings.json`: each binding of a command OxIDE has, added to the
/// action's keys in VS Code's keymap (or taken away, for `-command`).
pub(crate) fn keybindings(bindings: &Value, c: &mut Collect) {
    let Some(list) = bindings.as_array() else {
        return;
    };
    let vscode = oxide_keymaps::keymaps()
        .into_iter()
        .find(|k| k.id == "vscode")
        .map(|k| k.keys)
        .unwrap_or_default();
    let mut defaults = oxide_ui::kit::Keymap::default_macos();
    let mut registry = oxide_ui::kit::ActionRegistry::standard();
    oxide_workbench::install_builtin(&mut defaults, &mut registry);
    // An action's keys now: VS Code's keymap's, else the built-in ones.
    let keys_of = |action: &str| -> Vec<String> {
        vscode.get(action).cloned().unwrap_or_else(|| {
            defaults
                .shortcuts_for(&oxide_ui::kit::Action(action.to_string().into()))
                .iter()
                .map(|k| k.to_string())
                .collect()
        })
    };
    let mut changed: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let (mut unknown, mut odd) = (0, 0);
    for b in list {
        let (Some(command), Some(key)) = (
            b.get("command").and_then(Value::as_str),
            b.get("key").and_then(Value::as_str),
        ) else {
            continue;
        };
        let (remove, command) = match command.strip_prefix('-') {
            Some(c) => (true, c),
            None => (false, command),
        };
        let Some((_, action)) = COMMANDS.iter().find(|(c, _)| *c == command) else {
            unknown += 1;
            continue;
        };
        let Some(k) = shortcut(key) else {
            odd += 1;
            continue;
        };
        let list = changed
            .entry(action.to_string())
            .or_insert_with(|| keys_of(action));
        if remove {
            list.retain(|x| *x != k);
        } else if !list.contains(&k) {
            list.push(k);
        }
    }
    if unknown > 0 {
        c.skip(format!(
            "{unknown} shortcut{} for commands OxIDE doesn't have",
            if unknown == 1 { "" } else { "s" }
        ));
    }
    if odd > 0 {
        c.skip(format!(
            "{odd} shortcut{} with keys OxIDE can't bind",
            if odd == 1 { "" } else { "s" }
        ));
    }
    c.0.keymap = changed;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Comments and trailing commas go; strings keep theirs.
    #[test]
    fn json_with_comments_reads() {
        let v = jsonc(
            "// mine\n{ \"a\": \"x // not a comment\", /* b */ \"b\": [1, 2,], \"c\": \"q\\\"\",\n}",
        )
        .unwrap();
        assert_eq!(
            v,
            json!({"a": "x // not a comment", "b": [1, 2], "c": "q\""})
        );
        assert_eq!(jsonc("").unwrap(), Value::Null);
    }

    /// VS Code's settings as OxIDE's, and its key bindings on top of its
    /// keymap.
    #[test]
    fn settings_and_keybindings_read_as_oxides() {
        let dir = std::env::temp_dir().join(format!("oxide-import-vscode-{}", std::process::id()));
        let user = dir.join("Code/User");
        std::fs::create_dir_all(&user).unwrap();
        std::fs::write(
            user.join("settings.json"),
            r#"{
                // a comment
                "workbench.colorTheme": "Default Light Modern",
                "window.zoomLevel": 1,
                "editor.fontFamily": "'Fira Code', Menlo, monospace",
                "editor.fontSize": 14,
                "editor.fontLigatures": true,
                "editor.lineHeight": 1.5,
                "editor.tabSize": 2,
                "editor.insertSpaces": false,
                "editor.rulers": [100],
                "editor.minimap.enabled": false,
                "editor.renderWhitespace": "all",
                "files.trimTrailingWhitespace": true,
                "editor.formatOnSave": true,
                "editor.codeActionsOnSave": { "source.organizeImports": "explicit" },
            }"#,
        )
        .unwrap();
        std::fs::write(
            user.join("keybindings.json"),
            r#"[
                { "key": "cmd+y", "command": "editor.action.deleteLines" },
                { "key": "shift+cmd+k", "command": "-editor.action.deleteLines" },
                { "key": "cmd+k cmd+t", "command": "workbench.action.quickOpen" },
                { "key": "cmd+f1", "command": "someExtension.doThing" },
            ]"#,
        )
        .unwrap();
        let found = find_in(&dir);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "VS Code");
        let i = (found[0].read)().unwrap();
        let get = |k: &str| {
            i.settings
                .iter()
                .find(|(_, key, _)| key == k)
                .map(|(_, _, v)| v.clone())
        };
        assert_eq!(get("appearance.theme"), Some(json!("Light")));
        assert_eq!(get("appearance.zoom"), Some(json!("125")));
        assert_eq!(get("editor.font.family"), Some(json!("Fira Code")));
        assert_eq!(get("editor.font.fallback"), Some(json!("Menlo")));
        assert_eq!(get("editor.font.size"), Some(json!(14)));
        assert_eq!(get("editor.font.line_height"), Some(json!(21)));
        assert_eq!(get("editor.indent.size"), Some(json!(2)));
        assert_eq!(get("editor.indent.kind"), Some(json!("tabs")));
        assert_eq!(get("editor.right_margin"), Some(json!(100)));
        assert_eq!(get("editor.minimap"), Some(json!(false)));
        assert_eq!(get("editor.whitespace"), Some(json!(true)));
        assert_eq!(get("editor.strip_trailing"), Some(json!("all")));
        assert_eq!(get("save.reformat"), Some(json!(true)));
        assert_eq!(get("save.optimize_imports"), Some(json!(true)));
        assert_eq!(i.keymap_preset.as_deref(), Some("vscode"));
        assert_eq!(
            i.keymap["editor.deleteLine"],
            ["cmd+y"],
            "added, VS Code's own taken away"
        );
        assert!(i.keymap["ide.gotoFile"].contains(&"cmd+k, cmd+t".to_string()));
        assert_eq!(i.skipped, ["1 shortcut for commands OxIDE doesn't have"]);
        // Every setting it names is OxIDE's, with a value it takes.
        let mut s = oxide_workbench::settings::Settings::new(oxide_workbench::settings::platform());
        for (_, k, v) in &i.settings {
            s.set(k, Some(v.clone()), oxide_workbench::settings::Scope::Global);
            assert_eq!(&s.get(k), v, "{k} takes {v}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
