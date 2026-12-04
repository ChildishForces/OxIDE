//! Abbreviations (S23, IntelliJ's Emmet): a language's abbreviation before
//! the caret expanded with Tab, after live templates have had their
//! chance, as a snippet (Tab then moves through its empty places); and
//! **Surround with Emmet…** (`emmet.surround`), the selection (or the
//! caret's line) wrapped in an abbreviation asked for.

use oxide_editor::EditorView;
use oxide_ui::kit::{Action, WidgetTree};

use crate::Workbench;
use crate::language::{self, AbbreviationContribution};

/// Code ▸ Surround with Emmet….
pub const SURROUND: Action = Action::new("emmet.surround");

fn for_path<'a>(
    list: &'a [AbbreviationContribution],
    path: &std::path::Path,
) -> Option<&'a AbbreviationContribution> {
    let ext = language::file_ext(path)?;
    list.iter().find(|c| c.extensions.contains(&ext.as_str()))
}

impl Workbench {
    /// Tab after an abbreviation: expanded. Whether it was.
    pub(crate) fn expand_abbreviation(&mut self, tree: &mut WidgetTree) -> bool {
        let Some(d) = self.editors.active() else {
            return false;
        };
        let (editor, path) = (d.editor, d.path.clone());
        let Some(c) = for_path(&self.abbreviations, &path).cloned() else {
            return false;
        };
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return false;
        };
        if !e.buffer.sel.is_empty() || e.buffer.read_only() {
            return false;
        }
        let caret = e.buffer.caret();
        let (line, col) = e.buffer.char_to_line_col(caret);
        let before: String = e.buffer.line(line).chars().take(col).collect();
        let unit = e.buffer.format().indent.unit();
        let Some((start, snippet)) = (c.expand)(&before, &unit) else {
            return false;
        };
        let from = caret - before[start..].chars().count();
        let rects = e.apply_completion(from..caret, &snippet, true, Vec::new());
        for r in rects {
            tree.invalidate(r);
        }
        true
    }

    /// Surround with Emmet…: the abbreviation asked for.
    pub(crate) fn ask_surround_with_emmet(&mut self, tree: &mut WidgetTree) {
        let Some(d) = self.editors.active() else {
            return;
        };
        if for_path(&self.abbreviations, &d.path).is_none() {
            self.notice = Some("No Emmet for this file".into());
            return;
        }
        let editor = d.editor;
        let dialog = crate::history_dialogs::TextDialog::show(
            tree,
            "Surround with Emmet",
            "Enter abbreviation:",
            "",
            None,
            "OK",
        );
        self.emmet_dialog = Some((dialog, editor));
    }

    /// Each frame: Surround with Emmet's answer.
    pub(crate) fn run_surround_with_emmet(&mut self, tree: &mut WidgetTree) {
        let Some((d, editor)) = self.emmet_dialog.as_mut() else {
            return;
        };
        let Some(answer) = d.sync(tree) else {
            return;
        };
        let editor = *editor;
        self.emmet_dialog = None;
        tree.set_focus(Some(editor));
        if let Some((abbr, _)) = answer {
            self.surround_with_abbreviation(tree, editor, &abbr);
        }
    }

    /// Wrap `editor`'s selection (or its caret's line) in `abbr`.
    pub(crate) fn surround_with_abbreviation(
        &mut self,
        tree: &mut WidgetTree,
        editor: oxide_ui::kit::WidgetId,
        abbr: &str,
    ) {
        let Some(path) = self.path_of(editor) else {
            return;
        };
        let Some(wrap) = for_path(&self.abbreviations, &path).and_then(|c| c.wrap) else {
            return;
        };
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return;
        };
        let range = if e.buffer.sel.is_empty() {
            let (line, _) = e.buffer.char_to_line_col(e.buffer.caret());
            let start = e.buffer.line_col_to_char(line, 0);
            let text = e.buffer.line(line);
            let indent = text.chars().take_while(|c| c.is_whitespace()).count();
            start + indent..start + text.trim_end_matches(['\n', '\r']).chars().count()
        } else {
            e.buffer.sel.range()
        };
        let text = e.buffer.rope().slice(range.clone()).to_string();
        // The text's own lines, without their common indent (the
        // snippet indents them as the first line).
        let lines: Vec<&str> = text.lines().collect();
        let common = lines
            .iter()
            .skip(1)
            .filter(|l| !l.trim().is_empty())
            .map(|l| l.len() - l.trim_start().len())
            .min()
            .unwrap_or(0);
        let plain: Vec<String> = lines
            .iter()
            .enumerate()
            .map(|(i, l)| {
                if i == 0 {
                    l.to_string()
                } else {
                    l.get(common..).unwrap_or(l.trim_start()).to_string()
                }
            })
            .collect();
        let unit = e.buffer.format().indent.unit();
        let Some(snippet) = wrap(abbr, &plain.join("\n"), &unit) else {
            self.notice = Some(format!("'{abbr}' isn't an abbreviation"));
            return;
        };
        let rects = e.apply_completion(range, &snippet, true, Vec::new());
        for r in rects {
            tree.invalidate(r);
        }
    }
}
