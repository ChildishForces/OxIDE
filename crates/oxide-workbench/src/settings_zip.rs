//! File ▸ Manage IDE Settings ▸ Export Settings… and Import Settings from
//! ZIP… (S21), IntelliJ's: OxIDE's own settings in a zip, to move them to
//! another computer or keep a copy. What goes in, each chosen:
//!
//! - **Settings:** `settings.toml` (appearance, the editor, every page's
//!   options, shortcuts changed, live templates);
//! - **Themes:** your themes (`themes/`);
//! - **Keymaps:** your own keymaps (`keymaps/`).
//!
//! Importing writes the parts chosen into the data folder, replacing the
//! settings file and adding (or replacing) themes and keymaps of the same
//! names; the window reads them again at once.

use std::cell::Cell;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use oxide_ui::kit::view::{Component, State, View, ViewCx, ViewExt, label, toggle};
use oxide_ui::kit::widgets::Dialog;
use oxide_ui::kit::{Action, WidgetId, WidgetTree};
use oxide_ui::vstack;

pub const EXPORT_SETTINGS: Action = Action::new("ide.exportSettings");
pub const IMPORT_SETTINGS_ZIP: Action = Action::new("ide.importSettingsZip");

/// A part of the zip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Settings,
    Themes,
    Keymaps,
}

impl Part {
    pub const ALL: [Part; 3] = [Part::Settings, Part::Themes, Part::Keymaps];

    pub fn title(self) -> &'static str {
        match self {
            Part::Settings => "Settings (every page's options, shortcuts changed, live templates)",
            Part::Themes => "Your themes",
            Part::Keymaps => "Your keymaps",
        }
    }

    /// Its place in the zip and in the data folder: a file, or a folder
    /// (ending `/`).
    fn path(self) -> &'static str {
        match self {
            Part::Settings => "settings.toml",
            Part::Themes => "themes/",
            Part::Keymaps => "keymaps/",
        }
    }

    fn of(name: &str) -> Option<Part> {
        Part::ALL.into_iter().find(|p| {
            let path = p.path();
            if path.ends_with('/') {
                name.starts_with(path) && name.len() > path.len()
            } else {
                name == path
            }
        })
    }
}

/// The zip of `parts` from the data folder `data`.
pub fn export(data: &Path, parts: &[Part]) -> Result<Vec<u8>, String> {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for p in parts {
            let path = p.path();
            let files: Vec<(String, PathBuf)> = if let Some(dir) = path.strip_suffix('/') {
                let mut v: Vec<(String, PathBuf)> = std::fs::read_dir(data.join(dir))
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|e| e.path())
                    .filter(|f| f.is_file())
                    .filter_map(|f| {
                        let n = f.file_name()?.to_string_lossy().into_owned();
                        Some((format!("{dir}/{n}"), f))
                    })
                    .collect();
                v.sort();
                v
            } else {
                vec![(path.to_string(), data.join(path))]
            };
            for (name, file) in files {
                let Ok(bytes) = std::fs::read(&file) else {
                    continue;
                };
                z.start_file(name, opts).map_err(|e| e.to_string())?;
                z.write_all(&bytes).map_err(|e| e.to_string())?;
            }
        }
        z.finish().map_err(|e| e.to_string())?;
    }
    Ok(buf.into_inner())
}

/// The parts a zip holds.
pub fn parts_in(zip_bytes: &[u8]) -> Result<Vec<Part>, String> {
    let z = zip::ZipArchive::new(std::io::Cursor::new(zip_bytes))
        .map_err(|e| format!("not a settings zip: {e}"))?;
    let mut found: Vec<Part> = Vec::new();
    for name in z.file_names().flatten() {
        if let Some(p) = Part::of(&name)
            && !found.contains(&p)
        {
            found.push(p);
        }
    }
    found.sort_by_key(|p| Part::ALL.iter().position(|q| q == p));
    if found.is_empty() {
        return Err("no OxIDE settings in it".into());
    }
    Ok(found)
}

/// Write `parts` of the zip into the data folder `data`: the files
/// written.
pub fn import(zip_bytes: &[u8], data: &Path, parts: &[Part]) -> Result<usize, String> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(zip_bytes))
        .map_err(|e| format!("not a settings zip: {e}"))?;
    let mut n = 0;
    for i in 0..z.len() {
        let mut f = z.by_index(i).map_err(|e| e.to_string())?;
        let name = f.name().map_err(|e| e.to_string())?.to_string();
        let Some(p) = Part::of(&name) else { continue };
        if !parts.contains(&p) {
            continue;
        }
        // Only a file's own name inside its folder: nothing elsewhere.
        let rel = Path::new(&name);
        if rel
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
            || rel.components().count() > 2
        {
            continue;
        }
        let mut bytes = Vec::new();
        f.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        let out = data.join(rel);
        if let Some(d) = out.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        std::fs::write(&out, bytes).map_err(|e| e.to_string())?;
        n += 1;
    }
    Ok(n)
}

#[derive(Clone)]
struct Form {
    title: String,
    offered: Vec<Part>,
    ticks: Rc<Cell<Option<[State<bool>; 3]>>>,
}

impl PartialEq for Form {
    fn eq(&self, o: &Self) -> bool {
        Rc::ptr_eq(&self.ticks, &o.ticks)
    }
}

impl Component for Form {
    fn body(&self, cx: &mut ViewCx) -> impl View {
        let ticks = [cx.state(|| true), cx.state(|| true), cx.state(|| true)];
        self.ticks.set(Some(ticks));
        let row = |p: Part| {
            let i = Part::ALL.iter().position(|q| *q == p).unwrap_or(0);
            self.offered
                .contains(&p)
                .then(|| toggle(p.title(), ticks[i]))
        };
        vstack![
            label(self.title.clone()).size(12.0).wrap(),
            row(Part::Settings),
            row(Part::Themes),
            row(Part::Keymaps),
        ]
        .spacing(8.0)
        .padding(4.0)
        .frame(Some(460.0), None)
    }
}

/// Export Settings' or Import Settings from ZIP's choice of parts.
pub struct PartsDialog {
    pub overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    offered: Vec<Part>,
    ticks: Rc<Cell<Option<[State<bool>; 3]>>>,
}

impl PartsDialog {
    pub fn show(tree: &mut WidgetTree, title: &str, ok: &str, offered: Vec<Part>) -> Self {
        let ticks: Rc<Cell<Option<[State<bool>; 3]>>> = Rc::default();
        let form = Form {
            title: if ok == "Export" {
                "What to export:".into()
            } else {
                "What to import (it replaces what OxIDE has of each):".into()
            },
            offered: offered.clone(),
            ticks: ticks.clone(),
        };
        let (overlay, choice) = Dialog::show_with(
            tree,
            title,
            &[],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                oxide_ui::kit::view::hosting(tree, body, form);
            })),
            &[ok, "Cancel"],
            0,
            1,
        );
        Self {
            overlay,
            choice,
            offered,
            ticks,
        }
    }

    /// Once answered: the parts ticked (`None` inside: cancelled).
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Option<Option<Vec<Part>>> {
        let c = self.choice.take()?;
        tree.close_overlay(self.overlay);
        if c != 0 {
            return Some(None);
        }
        let parts = match self.ticks.get() {
            Some(t) => Part::ALL
                .iter()
                .zip(t)
                .filter(|(p, s)| s.get() && self.offered.contains(p))
                .map(|(p, _)| *p)
                .collect(),
            None => self.offered.clone(),
        };
        Some(Some(parts))
    }

    #[cfg(test)]
    pub fn press_for_tests(&self, button: usize) {
        self.choice.set(Some(button));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_go_out_and_come_back() {
        let base = std::env::temp_dir().join(format!("oxide-settings-zip-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let from = base.join("from");
        std::fs::create_dir_all(from.join("themes")).unwrap();
        std::fs::create_dir_all(from.join("keymaps")).unwrap();
        std::fs::write(
            from.join("settings.toml"),
            "[editor]\nline_numbers = false\n",
        )
        .unwrap();
        std::fs::write(from.join("themes/mine.toml"), "name = \"Mine\"\n").unwrap();
        std::fs::write(from.join("keymaps/k.toml"), "id = \"user:k\"\n").unwrap();
        std::fs::write(from.join("recent.json"), "[]").unwrap();
        let all = export(&from, &Part::ALL).unwrap();
        assert_eq!(parts_in(&all).unwrap(), Part::ALL);
        let some = export(&from, &[Part::Themes]).unwrap();
        assert_eq!(parts_in(&some).unwrap(), [Part::Themes]);
        // Into another data folder, only what's chosen.
        let to = base.join("to");
        std::fs::create_dir_all(&to).unwrap();
        assert_eq!(
            import(&all, &to, &[Part::Settings, Part::Keymaps]).unwrap(),
            2
        );
        assert!(
            std::fs::read_to_string(to.join("settings.toml"))
                .unwrap()
                .contains("line_numbers")
        );
        assert!(to.join("keymaps/k.toml").exists() && !to.join("themes").exists());
        assert!(
            !to.join("recent.json").exists(),
            "the rest of the data folder isn't exported"
        );
        assert!(parts_in(b"not a zip").is_err());
        let _ = std::fs::remove_dir_all(&base);
    }
}
