//! File ▸ Manage IDE Settings ▸ Import Settings… (D-903), IntelliJ's: the
//! settings of another editor on this machine, found and read by importers
//! the app contributes (the platform names no editor), applied as OxIDE's
//! own: appearance, the editor font, editor options and the keymap, each
//! chosen in the dialog.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;

use oxide_ui::kit::view::{Component, State, View, ViewCx, ViewExt, label, picker, toggle};
use oxide_ui::kit::widgets::Dialog;
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::vstack;

/// What part of the settings a value belongs to: each is ticked or not in
/// the dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Part {
    /// The theme, following the system, the IDE's zoom, compact mode.
    Appearance,
    /// The editor's font: family, size, line height, ligatures.
    Font,
    /// The editor's options: indents, line numbers, whitespace, rulers,
    /// pairs, trailing spaces, saving.
    Editor,
    /// A predefined keymap and the shortcuts changed in it.
    Keymap,
}

impl Part {
    pub const ALL: [Part; 4] = [Part::Appearance, Part::Font, Part::Editor, Part::Keymap];

    pub fn title(self) -> &'static str {
        match self {
            Part::Appearance => "Appearance (theme, zoom)",
            Part::Font => "Editor font",
            Part::Editor => "Editor options (indents, line numbers, whitespace, saving)",
            Part::Keymap => "Keymap and shortcuts",
        }
    }
}

/// What an importer read: OxIDE settings by key, the keymap, and what it
/// couldn't carry over.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Imported {
    pub settings: Vec<(Part, String, serde_json::Value)>,
    /// A predefined keymap's id (`keymap_page::PRESET_SETTING`).
    pub keymap_preset: Option<String>,
    /// Shortcuts changed, as keymap overrides (each action's whole list).
    pub keymap: BTreeMap<String, Vec<String>>,
    /// Things not carried over, said after importing.
    pub skipped: Vec<String>,
}

/// Another editor's settings found on this machine.
#[derive(Clone)]
pub struct Source {
    /// Shown in the dialog: "VS Code", "IntelliJ IDEA 2025.3".
    pub name: String,
    /// Where they are (shown under the choice).
    pub path: PathBuf,
    pub read: Rc<dyn Fn() -> Result<Imported, String>>,
}

/// Finds the sources on this machine (an importer, contributed by the app).
pub type Finder = fn() -> Vec<Source>;

thread_local! {
    static FINDERS: std::cell::RefCell<Vec<Finder>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The importers to ask (the app's).
pub fn set_finders(finders: Vec<Finder>) {
    FINDERS.with(|f| *f.borrow_mut() = finders);
}

/// Every source the importers find, in their order.
pub fn sources() -> Vec<Source> {
    FINDERS.with(|f| f.borrow().iter().flat_map(|find| find()).collect())
}

/// Apply what was read to `settings` (global), the parts in `parts` only:
/// the number of settings changed, and whether the keymap was.
pub fn apply(
    imported: &Imported,
    parts: &[Part],
    settings: &mut crate::settings::Settings,
) -> (usize, bool) {
    use crate::settings::Scope;
    let mut n = 0;
    for (part, key, value) in &imported.settings {
        if parts.contains(part) && settings.set(key, Some(value.clone()), Scope::Global) {
            n += 1;
        }
    }
    let mut keymap = false;
    if parts.contains(&Part::Keymap) {
        if let Some(id) = &imported.keymap_preset {
            settings.set(
                crate::keymap_page::PRESET_SETTING,
                Some(serde_json::Value::String(id.clone())),
                Scope::Global,
            );
            keymap = true;
        }
        if !imported.keymap.is_empty() {
            let mut overrides = settings.keymap();
            overrides.extend(imported.keymap.clone());
            settings.set_keymap(overrides);
            keymap = true;
        }
    }
    (n, keymap)
}

#[derive(Clone)]
struct Form {
    sources: Vec<(String, String)>,
    source: Rc<Cell<Option<State<String>>>>,
    parts: Rc<Cell<Option<[State<bool>; 4]>>>,
    paths: Vec<String>,
}

impl PartialEq for Form {
    fn eq(&self, o: &Self) -> bool {
        Rc::ptr_eq(&self.source, &o.source)
    }
}

impl Component for Form {
    fn body(&self, cx: &mut ViewCx) -> impl View {
        let first = self
            .sources
            .first()
            .map(|s| s.0.clone())
            .unwrap_or_default();
        let source = cx.state(move || first);
        let parts = [
            cx.state(|| true),
            cx.state(|| true),
            cx.state(|| true),
            cx.state(|| true),
        ];
        self.source.set(Some(source));
        self.parts.set(Some(parts));
        let at = self
            .sources
            .iter()
            .position(|s| s.0 == source.get())
            .unwrap_or(0);
        let path = self.paths.get(at).cloned().unwrap_or_default();
        vstack![
            label("Import from:").size(12.0),
            picker(self.sources.clone(), source),
            label(path).size(11.0).secondary().wrap(),
            label("What to import:").size(12.0),
            toggle(Part::Appearance.title(), parts[0]),
            toggle(Part::Font.title(), parts[1]),
            toggle(Part::Editor.title(), parts[2]),
            toggle(Part::Keymap.title(), parts[3]),
            label("They replace OxIDE's settings of the same kind, for every project.")
                .size(11.0)
                .secondary()
                .wrap(),
        ]
        .spacing(8.0)
        .padding(4.0)
        .frame(Some(480.0), None)
    }
}

/// The Import Settings dialog, open.
pub struct ImportSettingsDialog {
    pub overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    found: Vec<Source>,
    source: Rc<Cell<Option<State<String>>>>,
    parts: Rc<Cell<Option<[State<bool>; 4]>>>,
}

impl ImportSettingsDialog {
    /// Show it for the sources `found` (at least one).
    pub fn show(tree: &mut WidgetTree, found: Vec<Source>) -> Self {
        let source: Rc<Cell<Option<State<String>>>> = Rc::default();
        let parts: Rc<Cell<Option<[State<bool>; 4]>>> = Rc::default();
        let form = Form {
            sources: found
                .iter()
                .enumerate()
                .map(|(i, s)| (i.to_string(), s.name.clone()))
                .collect(),
            source: source.clone(),
            parts: parts.clone(),
            paths: found
                .iter()
                .map(|s| crate::trust::display(&s.path))
                .collect(),
        };
        let (overlay, choice) = Dialog::show_with(
            tree,
            "Import Settings",
            &[],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                oxide_ui::kit::view::hosting(tree, body, form);
            })),
            &["Import", "Cancel"],
            0,
            1,
        );
        Self {
            overlay,
            choice,
            found,
            source,
            parts,
        }
    }

    /// Each frame: once answered, the source chosen and the parts ticked
    /// (`None` inside: cancelled).
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Option<Option<(Source, Vec<Part>)>> {
        let c = self.choice.take()?;
        tree.close_overlay(self.overlay);
        if c != 0 {
            return Some(None);
        }
        Some(self.chosen())
    }

    /// The source chosen and the parts ticked, now.
    pub fn chosen(&self) -> Option<(Source, Vec<Part>)> {
        let at: usize = self
            .source
            .get()
            .and_then(|s| s.get().parse().ok())
            .unwrap_or(0);
        let parts = match self.parts.get() {
            Some(p) => Part::ALL
                .iter()
                .zip(p)
                .filter(|(_, s)| s.get())
                .map(|(part, _)| *part)
                .collect(),
            None => Part::ALL.to_vec(),
        };
        Some((self.found.get(at)?.clone(), parts))
    }

    /// Choose a button (tests).
    #[cfg(test)]
    pub fn choose_for_tests(&self, button: usize) {
        self.choice.set(Some(button));
    }
}

/// What importing did, for the notice.
pub fn summary(source: &str, n: usize, keymap: bool, skipped: &[String]) -> String {
    let mut s = format!(
        "Imported {n} setting{} from {source}",
        if n == 1 { "" } else { "s" }
    );
    if keymap {
        s += ", and its keymap";
    }
    if !skipped.is_empty() {
        s += &format!(". Not carried over: {}", skipped.join("; "));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only the parts ticked are applied; the keymap's preset and
    /// overrides go into the settings (overrides merged with the user's).
    #[test]
    fn importing_applies_the_parts_chosen() {
        let mut s = crate::settings::Settings::new(crate::settings::platform());
        let mut o = BTreeMap::new();
        o.insert("editor.gotoLine".to_string(), vec!["cmd+g".to_string()]);
        s.set_keymap(o);
        let imported = Imported {
            settings: vec![
                (Part::Font, "editor.font.size".into(), serde_json::json!(15)),
                (
                    Part::Appearance,
                    "appearance.theme".into(),
                    serde_json::json!("Light"),
                ),
            ],
            keymap_preset: Some("vscode".into()),
            keymap: [("editor.deleteLine".to_string(), vec!["cmd+y".to_string()])].into(),
            skipped: vec!["2 shortcuts".into()],
        };
        let (n, keymap) = apply(&imported, &[Part::Font, Part::Keymap], &mut s);
        assert_eq!((n, keymap), (1, true));
        assert_eq!(s.get("editor.font.size"), serde_json::json!(15));
        assert_ne!(s.text("appearance.theme"), "Light");
        assert_eq!(s.text(crate::keymap_page::PRESET_SETTING), "vscode");
        assert_eq!(s.keymap().len(), 2, "merged with the user's");
        assert_eq!(
            summary("VS Code", n, keymap, &imported.skipped),
            "Imported 1 setting from VS Code, and its keymap. Not carried over: 2 shortcuts"
        );
    }
}
