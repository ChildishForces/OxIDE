//! Applying a language server's `WorkspaceEdit` (D-095): a code action's
//! (later Rename's) edits across files, all or nothing.
//!
//! Every file is checked before any is touched:
//! - it must be inside the project;
//! - an open editor's text must be what the server computed the edit for;
//! - a file on disk must exist, unless the edit creates it.
//!
//! Then:
//! - open files change in their editor, one undo step each (autosave
//!   writes them);
//! - other files change on disk, which the server's own file watcher
//!   picks up.

use std::path::{Path, PathBuf};

use oxide_editor::EditorView;
use oxide_lsp::{FileChange, WorkspaceEdit, uri_to_path};
use oxide_render::Rect;
use oxide_text::Buffer;
use oxide_ui::kit::{WidgetId, WidgetTree};

use crate::analysis::Analysis;

/// LSP edits (UTF-16 positions) as char ranges in `buffer`.
pub(crate) fn char_edits(
    buffer: &Buffer,
    edits: &[(oxide_lsp::Range, String)],
) -> Vec<(std::ops::Range<usize>, String)> {
    edits
        .iter()
        .map(|(r, t)| {
            let a = buffer.char_at_utf16(r.start.line, r.start.character);
            let b = buffer.char_at_utf16(r.end.line, r.end.character);
            (a.min(b)..b.max(a), t.clone())
        })
        .collect()
}

/// `text` with LSP edits applied.
pub fn apply_to_text(text: &str, edits: &[(oxide_lsp::Range, String)]) -> String {
    let mut b = Buffer::new(text);
    let e = char_edits(&b, edits);
    b.apply_edits(e, 0);
    b.text()
}

/// If `edit` changes text in just one existing file, and it isn't
/// `active`: that file and where its first change starts. It's opened
/// first, so the change can be undone and seen there (IntelliJ goes to a
/// generated function).
pub fn elsewhere(
    edit: &WorkspaceEdit,
    active: Option<&Path>,
) -> Option<(PathBuf, oxide_lsp::Position)> {
    let mut found: Option<(PathBuf, oxide_lsp::Position)> = None;
    for change in &edit.changes {
        let FileChange::Edit { uri, edits, .. } = change else {
            return None;
        };
        let path = uri_to_path(uri)?;
        let start = edits
            .iter()
            .map(|(r, _)| r.start)
            .min_by_key(|p| (p.line, p.character))?;
        match &mut found {
            Some((p, at)) if *p == path => {
                if (start.line, start.character) < (at.line, at.character) {
                    *at = start;
                }
            }
            Some(_) => return None,
            None => found = Some((path, start)),
        }
    }
    found.filter(|(p, _)| Some(p.as_path()) != active && p.is_file())
}

enum Step {
    Create(PathBuf),
    Editor(WidgetId, Vec<(oxide_lsp::Range, String)>),
    Disk(PathBuf, Vec<(oxide_lsp::Range, String)>),
}

/// Apply `edit`. `open_editor` finds an open editor showing a path (for
/// files no server tracks). Returns how many files changed and the
/// editors among them, or why nothing was.
pub fn apply(
    tree: &mut WidgetTree,
    analysis: &Analysis,
    root: &Path,
    open_editor: &dyn Fn(&Path) -> Option<WidgetId>,
    edit: &WorkspaceEdit,
) -> Result<(usize, Vec<WidgetId>), String> {
    if edit.unsupported {
        return Err("This change also renames or deletes files, which OxIDE can't do yet".into());
    }
    let name = |p: &Path| p.strip_prefix(root).unwrap_or(p).display().to_string();
    let mut steps = Vec::new();
    let mut created: Vec<PathBuf> = Vec::new();
    for change in &edit.changes {
        let uri = match change {
            FileChange::Edit { uri, .. } | FileChange::Create { uri, .. } => uri,
        };
        let path = uri_to_path(uri).ok_or_else(|| format!("Can't change {uri}"))?;
        if !path.starts_with(root) {
            return Err(format!(
                "Can't change {}: it's outside the project",
                path.display()
            ));
        }
        match change {
            FileChange::Create {
                overwrite,
                ignore_if_exists,
                ..
            } => {
                if path.exists() && !overwrite {
                    if *ignore_if_exists {
                        continue;
                    }
                    return Err(format!("{} already exists", name(&path)));
                }
                created.push(path.clone());
                steps.push(Step::Create(path));
            }
            FileChange::Edit { version, edits, .. } => {
                let editor = match analysis.open_doc(tree, uri, *version) {
                    Some((_, false)) => {
                        return Err(format!("{} changed since; try again", name(&path)));
                    }
                    Some((editor, true)) => Some(editor),
                    None => open_editor(&path),
                };
                match editor {
                    Some(editor) => {
                        let read_only = tree
                            .get_mut_quiet::<EditorView>(editor)
                            .is_none_or(|e| e.buffer.read_only());
                        if read_only {
                            return Err(format!("{} is read-only", name(&path)));
                        }
                        steps.push(Step::Editor(editor, edits.clone()));
                    }
                    None if path.is_file() || created.contains(&path) => {
                        steps.push(Step::Disk(path, edits.clone()));
                    }
                    None => return Err(format!("{} doesn't exist", name(&path))),
                }
            }
        }
    }
    let mut files = 0;
    let mut editors = Vec::new();
    for step in steps {
        match step {
            Step::Create(path) => {
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
                }
                std::fs::write(&path, "").map_err(|e| format!("{}: {e}", name(&path)))?;
                files += 1;
            }
            Step::Editor(editor, edits) => {
                let rects: Vec<Rect> = match tree.get_mut_quiet::<EditorView>(editor) {
                    Some(e) => {
                        let edits = char_edits(&e.buffer, &edits);
                        e.apply_edits_keeping_caret(edits)
                    }
                    None => Vec::new(),
                };
                for r in rects {
                    tree.invalidate(r);
                }
                editors.push(editor);
                files += 1;
            }
            Step::Disk(path, edits) => {
                edit_on_disk(&path, &edits).map_err(|e| format!("{}: {e}", name(&path)))?;
                files += 1;
            }
        }
    }
    Ok((files, editors))
}

/// Apply `edits` to a file that isn't open, in its own line separator and
/// encoding (D-150). A file that exists but isn't text is left alone (it
/// used to be overwritten with the edits alone); a missing one is created.
fn edit_on_disk(path: &Path, edits: &[(oxide_lsp::Range, String)]) -> Result<(), String> {
    let (text, format) = match oxide_text::read_text(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            (String::new(), oxide_text::FileFormat::default())
        }
        Err(e) => return Err(e.to_string()),
    };
    let bytes = oxide_text::encode(&apply_to_text(&text, edits), &format);
    std::fs::write(path, bytes).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxide_lsp::{Position, Range};

    fn at(l: u32, c: u32) -> Position {
        Position {
            line: l,
            character: c,
        }
    }

    /// A closed file keeps its CRLF line ends; one that isn't text is
    /// left alone.
    #[test]
    fn edits_on_disk_keep_the_files_format() {
        let dir = std::env::temp_dir().join(format!("oxide-wsedit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("a.rs");
        std::fs::write(&f, "let a = 1;\r\nlet b = 2;\r\n").unwrap();
        let rename = vec![(
            Range {
                start: at(1, 4),
                end: at(1, 5),
            },
            "c".to_string(),
        )];
        edit_on_disk(&f, &rename).unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b"let a = 1;\r\nlet c = 2;\r\n");
        let bin = dir.join("b.bin");
        std::fs::write(&bin, [0xc3, 0x28, 0x00]).unwrap();
        assert!(edit_on_disk(&bin, &rename).is_err());
        assert_eq!(
            std::fs::read(&bin).unwrap(),
            [0xc3, 0x28, 0x00],
            "untouched"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn edits_apply_in_utf16_positions_back_to_front() {
        let text = "fn a() {}\nlet é = 1; let x = 2;\n";
        let edits = vec![
            (
                Range {
                    start: at(0, 0),
                    end: at(0, 0),
                },
                "use std::fmt;\n".to_string(),
            ),
            // `x` after `é` (two bytes, one UTF-16 unit): column 15.
            (
                Range {
                    start: at(1, 15),
                    end: at(1, 16),
                },
                "y".to_string(),
            ),
        ];
        assert_eq!(
            apply_to_text(text, &edits),
            "use std::fmt;\nfn a() {}\nlet é = 1; let y = 2;\n"
        );
    }
}
