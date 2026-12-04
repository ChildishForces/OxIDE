//! Edit Code Fragment (S25, IntelliJ's Edit Fragment): code of another
//! language inside a file (a Markdown code block, as its language finds
//! them) opened in an editor tab of its own, as a file of its language,
//! so completion, problems, navigation and the rest work on it; typing
//! there rewrites the block, and editing the block rewrites the fragment.
//!
//! The fragment's file is in OxIDE's cache folder (`fragments/`), its
//! block's indentation taken off and put back.

use std::path::{Path, PathBuf};

use oxide_editor::EditorView;
use oxide_ui::kit::{Action, WidgetId, WidgetTree};

use crate::{Workbench, intentions, language};

pub const EDIT: Action = Action::new("editor.editFragment");

/// An open fragment: its file, the file it's in and which of that file's
/// fragments it is, and the versions last made the same.
#[derive(Clone, Debug)]
pub struct Link {
    pub file: PathBuf,
    pub host: PathBuf,
    pub nth: usize,
    pub indent: usize,
    pub host_version: u64,
    pub file_version: u64,
}

/// `body` without `indent` columns of leading spaces on each line.
pub fn dedent(body: &str, indent: usize) -> String {
    body.split_inclusive('\n')
        .map(|l| {
            let n = l.len() - l.trim_start_matches(' ').len();
            &l[n.min(indent)..]
        })
        .collect()
}

/// `text` with `indent` spaces before each line that isn't empty.
pub fn reindent(text: &str, indent: usize) -> String {
    let pad = " ".repeat(indent);
    text.split_inclusive('\n')
        .map(|l| {
            if l.trim().is_empty() {
                l.trim_start_matches(' ').to_string()
            } else {
                format!("{pad}{l}")
            }
        })
        .collect()
}

impl Workbench {
    /// The fragments of the file in `editor`, by its language.
    fn fragments_of(&self, path: &Path, text: &str) -> Vec<language::Fragment> {
        let ext = language::file_ext(path).unwrap_or_default();
        self.fragment_finders
            .iter()
            .filter(|f| f.extensions.contains(&ext.as_str()))
            .flat_map(|f| (f.find)(text))
            .collect()
    }

    /// The fragment the caret is in: which one, and it.
    fn fragment_at(
        &self,
        tree: &mut WidgetTree,
        editor: WidgetId,
    ) -> Option<(usize, language::Fragment)> {
        let path = self.path_of(editor)?;
        let e = tree.get_mut_quiet::<EditorView>(editor)?;
        let text = e.buffer.rope().to_string();
        let caret = e.buffer.rope().char_to_byte(e.buffer.caret());
        self.fragments_of(&path, &text)
            .into_iter()
            .enumerate()
            .find(|(_, f)| f.body.start <= caret && caret <= f.body.end)
    }

    /// ⌥⏎'s row for the fragment at the caret.
    pub(crate) fn fragment_commands(
        &mut self,
        tree: &mut WidgetTree,
        editor: WidgetId,
    ) -> Vec<intentions::Command> {
        let Some((_, f)) = self.fragment_at(tree, editor) else {
            return Vec::new();
        };
        let tag = self.ctx_commands.len();
        self.ctx_commands
            .push(crate::CtxCommand::EditFragment(editor));
        vec![intentions::Command {
            title: format!("Edit {} Fragment", f.language),
            icon: None,
            preview: "Opens the code in an editor of its own language, with its completion and problems; what you type there goes back into the block.".into(),
            tag,
        }]
    }

    /// Edit Code Fragment: the fragment at the caret, opened.
    pub(crate) fn edit_fragment(&mut self, tree: &mut WidgetTree, editor: WidgetId) {
        let Some(host) = self.path_of(editor) else {
            return;
        };
        let Some((nth, f)) = self.fragment_at(tree, editor) else {
            self.notice = Some("The caret isn't in a code fragment".into());
            return;
        };
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return;
        };
        let text = e.buffer.rope().to_string();
        let host_version = e.buffer.version();
        let body = dedent(&text[f.body.clone()], f.indent);
        let Some(dir) = crate::state::cache_dir() else {
            return;
        };
        let key = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            host.hash(&mut h);
            format!("{:016x}", h.finish())
        };
        let stem = host
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let file =
            dir.join("fragments")
                .join(key)
                .join(format!("{stem}-{}.{}", nth + 1, f.extension));
        // Already open: shown.
        if let Some(l) = self.fragment_links.iter().find(|l| l.file == file) {
            let file = l.file.clone();
            let _ = self.open(tree, &file);
            return;
        }
        if let Some(d) = file.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Err(e) = std::fs::write(&file, &body) {
            self.notice = Some(format!("Can't write {}: {e}", file.display()));
            return;
        }
        if let Err(e) = self.open(tree, &file) {
            self.notice = Some(format!("Can't open {}: {e}", file.display()));
            return;
        }
        let file_version = self
            .doc_editor(&file)
            .and_then(|f| tree.get_mut_quiet::<EditorView>(f))
            .map_or(0, |e| e.buffer.version());
        self.fragment_links.push(Link {
            file,
            host,
            nth,
            indent: f.indent,
            host_version,
            file_version,
        });
        self.focus_editor(tree);
    }

    fn doc_editor(&self, path: &Path) -> Option<WidgetId> {
        self.all_docs()
            .into_iter()
            .find(|(_, p)| p == path)
            .map(|(e, _)| e)
    }

    /// Each frame: an open fragment's edits into its block, and its
    /// block's into it (whichever changed); links whose fragment tab
    /// closed dropped.
    pub(crate) fn run_fragments(&mut self, tree: &mut WidgetTree) {
        if self.fragment_links.is_empty() {
            return;
        }
        let mut links = std::mem::take(&mut self.fragment_links);
        links.retain(|l| self.doc_editor(&l.file).is_some());
        for l in &mut links {
            let (Some(fe), Some(he)) = (self.doc_editor(&l.file), self.doc_editor(&l.host)) else {
                continue;
            };
            let fv = tree
                .get_mut_quiet::<EditorView>(fe)
                .map_or(0, |e| e.buffer.version());
            let hv = tree
                .get_mut_quiet::<EditorView>(he)
                .map_or(0, |e| e.buffer.version());
            if fv == l.file_version && hv == l.host_version {
                continue;
            }
            let Some(host_text) = tree
                .get_mut_quiet::<EditorView>(he)
                .map(|e| e.buffer.rope().to_string())
            else {
                continue;
            };
            let Some(frag) = self
                .fragments_of(&l.host, &host_text)
                .into_iter()
                .nth(l.nth)
            else {
                continue;
            };
            let block = &host_text[frag.body.clone()];
            if fv != l.file_version {
                // The fragment edited: into the block.
                let Some(new) = tree
                    .get_mut_quiet::<EditorView>(fe)
                    .map(|e| e.buffer.rope().to_string())
                else {
                    continue;
                };
                let body = reindent(&new, l.indent);
                if body != block
                    && let Some(e) = tree.get_mut::<EditorView>(he)
                {
                    let rope = e.buffer.rope().clone();
                    let r = rope.byte_to_char(frag.body.start)..rope.byte_to_char(frag.body.end);
                    let caret = e.buffer.caret();
                    e.buffer.apply_edits(vec![(r, body)], caret);
                    let f = tree.frame(he);
                    tree.invalidate(f);
                }
            } else {
                // The block edited: into the fragment.
                let body = dedent(block, l.indent);
                if let Some(e) = tree.get_mut::<EditorView>(fe)
                    && e.buffer.text() != body
                {
                    let n = e.buffer.rope().len_chars();
                    let caret = e.buffer.caret().min(body.chars().count());
                    e.buffer.apply_edits(vec![(0..n, body)], caret);
                    let f = tree.frame(fe);
                    tree.invalidate(f);
                }
            }
            l.file_version = tree
                .get_mut_quiet::<EditorView>(fe)
                .map_or(0, |e| e.buffer.version());
            l.host_version = tree
                .get_mut_quiet::<EditorView>(he)
                .map_or(0, |e| e.buffer.version());
        }
        self.fragment_links = links;
    }

    /// The fragment links (tests).
    #[cfg(test)]
    pub(crate) fn fragment_files(&self) -> Vec<PathBuf> {
        self.fragment_links.iter().map(|l| l.file.clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indents_off_and_on() {
        let block = "   let a = 1;\n\n     b();\n";
        assert_eq!(dedent(block, 3), "let a = 1;\n\n  b();\n");
        assert_eq!(reindent("let a = 1;\n\n  b();\n", 3), block);
    }
}
