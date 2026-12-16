//! The files agents open in the editor for the user to see
//! (`open_file_in_editor`), on phones (ADR 0026): each with its text as it
//! was then, so a phone names nothing and reads nothing from the disk.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use oxide_companion::FileText;
use oxide_companion::proto::msg::{MAX_FILE_TEXT, MAX_TITLE, OpenedFile, SessionRef};
use oxide_ui::kit::WidgetTree;

use crate::Workbench;
use crate::agent_tools::ToolCall;
use crate::agents::cut_for_phones as cut;
use crate::companion::{name_for_phones, project_id, publish_opened, running};

impl Workbench {
    /// Shows phones the file `call` opened, at `line` (from 1). Only the
    /// project's own: an agent's tool may also open one outside it that an
    /// editor already shows.
    pub(crate) fn show_phones_file(
        &self,
        tree: &mut WidgetTree,
        call: &ToolCall,
        path: &Path,
        line: Option<u32>,
    ) {
        let Some(key) = self.companion.key().filter(|_| running()) else {
            return;
        };
        let Some((file, open)) = self.phone_file(tree, call, path, line) else {
            return;
        };
        let path = path.to_path_buf();
        // Read on a worker (a slow disk doesn't hold the window; D-701).
        let _ = std::thread::Builder::new()
            .name("phone-file".into())
            .spawn(move || {
                let text = open.or_else(|| {
                    crate::ide_tools::readable_file(&path).ok()?;
                    Some(oxide_text::read_text(&path).ok()?.0)
                });
                let text = text
                    .filter(|t| !t.contains('\0'))
                    .map_or_else(FileText::default, |t| around(&t, line.unwrap_or(1)));
                publish_opened(key, file, text);
            });
    }

    /// What a phone is told of the file, and its editor's text if it has
    /// one open; `None` if it isn't the project's.
    fn phone_file(
        &self,
        tree: &mut WidgetTree,
        call: &ToolCall,
        path: &Path,
        line: Option<u32>,
    ) -> Option<(OpenedFile, Option<String>)> {
        let real = std::fs::canonicalize(path).ok()?;
        let root = std::fs::canonicalize(&self.root_dir).ok()?;
        let rel = real.strip_prefix(&root).ok()?;
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let file = OpenedFile {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            project: project_id(&self.root_dir),
            project_name: name_for_phones(&self.root_dir.file_name().map_or_else(
                || self.root_dir.display().to_string(),
                |n| n.to_string_lossy().to_string(),
            )),
            session: call.session.clone().and_then(|id| {
                Some(SessionRef {
                    project: project_id(&self.agents.remote_home(&id)?),
                    session: id,
                })
            }),
            path: cut(&rel.display().to_string(), MAX_TITLE),
            line,
        };
        let open = self
            .all_docs()
            .into_iter()
            .find(|(_, p)| p == path)
            .and_then(|(e, _)| {
                tree.get_mut_quiet::<oxide_editor::EditorView>(e)
                    .map(|v| v.buffer.text())
            });
        Some((file, open))
    }
}

/// `text`, or the part of it round `line` (from 1) that a phone is sent:
/// whole lines, up to half of the limit before it.
fn around(text: &str, line: u32) -> FileText {
    if text.len() <= MAX_FILE_TEXT {
        return FileText {
            first_line: 1,
            text: Some(text.into()),
            truncated: false,
        };
    }
    let starts: Vec<usize> = std::iter::once(0)
        .chain(text.match_indices('\n').map(|(i, _)| i + 1))
        .filter(|&i| i < text.len())
        .collect();
    let at = (line.max(1) as usize - 1).min(starts.len() - 1);
    let mut first = at;
    while first > 0 && starts[at] - starts[first - 1] <= MAX_FILE_TEXT / 2 {
        first -= 1;
    }
    let from = starts[first];
    // The last line that fits whole, or a part of a line that never does.
    let end = starts[first + 1..]
        .iter()
        .copied()
        .chain([text.len()])
        .take_while(|e| e - from <= MAX_FILE_TEXT)
        .last()
        .filter(|e| *e > starts[at]);
    let shown = match end {
        Some(end) => text[from..end].to_string(),
        None => cut(&text[starts[at]..], MAX_FILE_TEXT),
    };
    FileText {
        first_line: if end.is_some() { first } else { at } as u32 + 1,
        text: Some(shown.into()),
        truncated: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_file_is_cut_round_its_line() {
        let short = around("a\nb\n", 2);
        assert_eq!((short.first_line, short.truncated), (1, false));
        let long: String = (1..=40_000).map(|n| format!("line {n}\n")).collect();
        for line in [1, 2, 20_000, 39_999, 40_000, 90_000] {
            let t = around(&long, line);
            let text = t.text.unwrap();
            assert!(t.truncated && text.len() <= MAX_FILE_TEXT, "{line}");
            assert!(text.len() > MAX_FILE_TEXT / 3, "{line}: {}", text.len());
            assert!(text.starts_with(&format!("line {}\n", t.first_line)));
            let shown = line.min(40_000);
            assert!(text.contains(&format!("line {shown}\n")), "{line}");
            assert!(text.ends_with('\n'));
        }
        // A line that's too long by itself.
        let t = around(&format!("a\n{}\nb", "\u{e9}".repeat(MAX_FILE_TEXT)), 2);
        assert_eq!(t.first_line, 2);
        assert!(t.text.unwrap().len() <= MAX_FILE_TEXT);
    }

    /// The project's files only, by their path in it, with what the
    /// editor has.
    #[test]
    fn phones_see_only_the_projects_files() {
        let base = std::env::temp_dir().join(format!("oxide-phone-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let dir = base.join("project");
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/a.txt"), "one\n").unwrap();
        std::fs::write(base.join("secret.txt"), "no\n").unwrap();
        let mut tree = WidgetTree::new();
        let wb = Workbench::build(
            &mut tree,
            dir.clone(),
            Vec::new(),
            Box::new(|_| Box::new(|_| Vec::new())),
        );
        let call = ToolCall {
            from: crate::agent_tools::Caller::Remote(0),
            session: None,
            id: serde_json::json!(1),
            name: "open_file_in_editor".into(),
            arguments: serde_json::json!({}),
        };
        let mut see = |p: &Path| wb.phone_file(&mut tree, &call, p, Some(3));
        let (f, open) = see(&dir.join("src/a.txt")).unwrap();
        assert_eq!(f.path, Path::new("src").join("a.txt").display().to_string());
        assert_eq!((f.line, f.session, open), (Some(3), None, None));
        assert!(see(&base.join("secret.txt")).is_none());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(base.join("secret.txt"), dir.join("link.txt")).unwrap();
            assert!(see(&dir.join("link.txt")).is_none(), "a link out of it");
        }
        let _ = std::fs::remove_dir_all(&base);
    }
}
