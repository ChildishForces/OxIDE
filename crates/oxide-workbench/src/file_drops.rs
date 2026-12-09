//! Files dropped into the editor, and images a file names (S25, as
//! IntelliJ's):
//!
//! - **A file dropped on an editor** (from the Project view or another
//!   app): what its language makes of it inserted where it's let go (an
//!   `<img>` tag in HTML, a link in Markdown), else the file opened.
//! - **An image a file names** (`src="logo.png"`, `url(bg.svg)`,
//!   `![](shot.png)`): Quick Definition (⌥Space) shows it in a popup.
//! - **Jump to External Editor** (⌥⌘F4): the image shown or selected,
//!   opened in the editor Settings ▸ Editor ▸ Images names (else the
//!   system's).

use std::path::{Path, PathBuf};
use std::rc::Rc;

use oxide_editor::EditorView;
use oxide_ui::kit::{Action, WidgetId, WidgetTree};

use crate::{Workbench, git, language, viewers};

pub const EXTERNAL: Action = Action::new("images.editExternally");

/// The image editor to open images in (a program or an app); empty: the
/// system's.
pub const EXTERNAL_EDITOR: &str = "images.external_editor";

/// The setting.
pub fn settings() -> Vec<crate::settings::SettingDef> {
    vec![
        crate::settings::SettingDef::text(
            EXTERNAL_EDITOR,
            "External editor",
            "Editor/Images",
            "",
        )
        .help("The program (or app) Jump to External Editor opens images in. Empty: the system's default for the file."),
    ]
}

/// The image path under byte `at` of `text`: a quoted string's, a
/// `url(…)`'s or a link's target, resolved from `doc`'s folder (then the
/// project's, for `/…`), if it's an image file that's there.
pub fn image_at(text: &str, at: usize, doc: &Path, root: &Path) -> Option<PathBuf> {
    let at = at.min(text.len());
    let stop = |c: char| c.is_whitespace() || "\"'()<>[]`,;".contains(c);
    let start = text[..at]
        .char_indices()
        .rev()
        .find(|(_, c)| stop(*c))
        .map_or(0, |(i, c)| i + c.len_utf8());
    let end = text[at..].find(stop).map_or(text.len(), |i| at + i);
    let token = text.get(start..end)?.trim();
    if token.is_empty() || token.contains("://") || token.starts_with("data:") {
        return None;
    }
    let path = token.split(['#', '?']).next()?;
    let dir = doc.parent().unwrap_or(root);
    let decoded = percent_decode(path);
    let candidates = if let Some(abs) = decoded.strip_prefix('/') {
        vec![root.join(abs), PathBuf::from(&decoded)]
    } else {
        vec![dir.join(&decoded)]
    };
    candidates
        .into_iter()
        .map(|p| normalize(&p))
        .find(|p| p.is_file() && viewers::kind_by_name(p) == Some(viewers::Kind::Image))
}

fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            c => out.push(c),
        }
    }
    out
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Some(v) = std::str::from_utf8(&b[i + 1..i + 3])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

impl Workbench {
    /// A file dropped at `at` (window px): into the editor under it, as its
    /// language says, else opened (`open`: from another app, anywhere in
    /// the window). Whether it was taken.
    pub(crate) fn drop_into_editor(
        &mut self,
        tree: &mut WidgetTree,
        file: &Path,
        at: Option<(f32, f32)>,
        open: bool,
    ) -> bool {
        let hit = at.and_then(|p| tree.hit_test(p));
        let target = hit.and_then(|h| {
            self.all_docs()
                .into_iter()
                .find(|(e, _)| tree.is_descendant_or_self(h, *e))
        });
        if let (Some((editor, doc)), Some(pos)) = (target.clone(), at)
            && self.insert_drop(tree, editor, &doc, file, pos)
        {
            return true;
        }
        if (open || target.is_some()) && file.is_file() {
            if let Err(e) = self.open(tree, file) {
                self.notice = Some(format!("Can't open {}: {e}", file.display()));
            }
            self.focus_editor(tree);
            return true;
        }
        false
    }

    /// What `doc`'s language makes of `file` let go at `pos`, inserted
    /// there and selected: whether it made anything.
    fn insert_drop(
        &mut self,
        tree: &mut WidgetTree,
        editor: WidgetId,
        doc: &Path,
        file: &Path,
        pos: (f32, f32),
    ) -> bool {
        let ext = language::file_ext(doc).unwrap_or_default();
        let makers: Vec<_> = self
            .drops
            .iter()
            .filter(|d| d.extensions.contains(&ext.as_str()))
            .map(|d| d.insert)
            .collect();
        if makers.is_empty() {
            return false;
        }
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return false;
        };
        let Some(ch) = e.drop_point(pos) else {
            return false;
        };
        let text = e.buffer.rope().to_string();
        let byte = text.char_indices().nth(ch).map_or(text.len(), |(i, _)| i);
        // Real paths, so links between them are short (`/tmp` is
        // `/private/tmp`).
        let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let (doc, root, file) = (real(doc), real(&self.root_dir), real(file));
        let file = file.as_path();
        let req = language::DropRequest {
            doc: &doc,
            root: &root,
            file,
            text: &text,
            at: byte,
        };
        let Some(made) = makers.iter().find_map(|f| f(&req)) else {
            return false;
        };
        if let Some(to) = &made.copy_to
            && to != file
        {
            if let Some(dir) = to.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Err(err) = std::fs::copy(file, to) {
                self.notice = Some(format!("Can't copy {}: {err}", file.display()));
                return true;
            }
        }
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return false;
        };
        if !e.drop_text(pos, &made.text) {
            self.notice = Some("The file can't be edited".into());
            return true;
        }
        let f = tree.frame(editor);
        tree.invalidate(f);
        tree.set_focus(Some(editor));
        true
    }

    /// Quick Definition on an image a file names: the image in a popup
    /// under the caret (decoded off the UI thread). Whether there was one.
    pub(crate) fn image_quick_definition(&mut self, tree: &mut WidgetTree) -> bool {
        let Some(d) = self.editors.active() else {
            return false;
        };
        let (editor, doc) = (d.editor, d.path.clone());
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return false;
        };
        let text = e.buffer.rope().to_string();
        let caret = e.buffer.caret();
        let byte = text
            .char_indices()
            .nth(caret)
            .map_or(text.len(), |(i, _)| i);
        let Some(image) = image_at(&text, byte, &doc, &self.root_dir) else {
            return false;
        };
        let version = e.buffer.version();
        self.git.spawn_free(move || {
            let decoded = crate::editors::decode_for_popup(&image);
            git::Done::ImagePopup {
                editor,
                version,
                caret,
                path: image,
                decoded,
            }
        });
        true
    }

    /// The image decoded: shown, if the caret hasn't moved meanwhile.
    pub(crate) fn show_image_popup(
        &mut self,
        tree: &mut WidgetTree,
        editor: WidgetId,
        (version, caret): (u64, usize),
        path: PathBuf,
        decoded: Option<crate::editors::Decoded>,
    ) {
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return;
        };
        if e.buffer.version() != version || e.buffer.caret() != caret {
            return;
        }
        let Some(image) = decoded.and_then(crate::editors::Decoded::into_image) else {
            self.notice = Some(format!("Can't read {}", path.display()));
            return;
        };
        let (w, h) = image.size();
        let bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_uppercase())
            .unwrap_or_default();
        let shown = path
            .strip_prefix(&self.root_dir)
            .unwrap_or(&path)
            .display()
            .to_string();
        let md = format!(
            "![{shown}](image)\n\n{w:.0}×{h:.0} {ext} ({}) · `{shown}`",
            viewers::bytes_text(bytes)
        );
        let image = Rc::new(image);
        let loader: oxide_ui::kit::widgets::ImageLoader =
            Rc::new(move |src| (src == "image").then(|| image.clone()));
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return;
        };
        let anchor = e.char_rect(caret);
        if let Some((old, ..)) = self.request_popup.take() {
            tree.close_overlay(old);
        }
        let mut doc = oxide_ui::kit::widgets::doc_popup::DocPopup::new("", None);
        doc.set_images(Some(loader));
        doc.set_markdown(&md, None);
        let popup = oxide_ui::kit::widgets::doc_popup::show_with(
            tree,
            doc,
            None,
            anchor,
            oxide_ui::kit::Placement::Below,
        );
        self.request_popup = Some((popup, editor, version, caret));
    }

    /// The image Jump to External Editor opens: the image tab's, else the
    /// Project view's selected file.
    fn external_target(&self, tree: &mut WidgetTree) -> Option<PathBuf> {
        let is_image = |p: &Path| viewers::kind_by_name(p) == Some(viewers::Kind::Image);
        self.project_selected_file(tree)
            .filter(|p| is_image(p))
            .or_else(|| {
                self.editors
                    .active()
                    .map(|d| d.path.clone())
                    .filter(|p| is_image(p))
            })
    }

    /// Jump to External Editor (⌥⌘F4).
    pub(crate) fn edit_image_externally(&mut self, tree: &mut WidgetTree) {
        let Some(path) = self.external_target(tree) else {
            self.notice = Some("Select an image first".into());
            return;
        };
        let editor = self.settings.text(EXTERNAL_EDITOR);
        if let Err(e) = open_with(editor.trim(), &path) {
            self.notice = Some(e);
        }
    }
}

/// `file` opened with `program` (an app bundle on macOS), else the
/// system's default for it.
pub fn open_with(program: &str, file: &Path) -> Result<(), String> {
    if program.is_empty() {
        // `open_url` takes only web pages (D-605): a file goes to its app.
        return if oxide_ui::open_file(file) {
            Ok(())
        } else {
            Err(format!("Can't open {}", file.display()))
        };
    }
    let mut cmd = if cfg!(target_os = "macos") && program.ends_with(".app") {
        let mut c = std::process::Command::new("open");
        c.arg("-a").arg(program);
        c
    } else {
        std::process::Command::new(program)
    };
    cmd.arg(file)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Can't start {program}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_named_and_free_names() {
        let dir = std::env::temp_dir().join(format!("oxide-drops-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("img")).unwrap();
        std::fs::write(dir.join("img/a b.png"), b"x").unwrap();
        std::fs::write(dir.join("notes.txt"), b"x").unwrap();
        let doc = dir.join("index.html");
        let t = r#"<img src="img/a%20b.png"> <a href="notes.txt">"#;
        let at = t.find("a%20").unwrap() + 2;
        assert_eq!(image_at(t, at, &doc, &dir), Some(dir.join("img/a b.png")));
        assert_eq!(image_at(t, t.find("notes").unwrap(), &doc, &dir), None);
        let css = "a { background: url(/img/a%20b.png) }";
        assert_eq!(
            image_at(
                css,
                css.find("/img").unwrap() + 3,
                &dir.join("css/x.css"),
                &dir
            ),
            Some(dir.join("img/a b.png"))
        );
        assert_eq!(
            language::free_name(&dir.join("img"), Path::new("/x/a b.png")),
            dir.join("img/a b-1.png")
        );
        assert_eq!(
            language::relative_link(&dir.join("docs/readme.md"), &dir.join("img/a b.png")),
            "../img/a b.png"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
