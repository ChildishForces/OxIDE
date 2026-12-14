//! Applying a language server's `WorkspaceEdit` (D-095): a code action's
//! (later Rename's) edits across files, all or nothing.
//!
//! Every file is checked before any is touched:
//! - it must be inside the project;
//! - an open editor's text must be what the server computed the edit for;
//! - a file on disk must exist, unless the edit creates it.
//!
//! A scratch file, outside every project, may be edited too.
//!
//! Then, in this order, so what can fail goes first:
//! - files on disk, in the order given: new ones are made (their folders
//!   too), each only where the folder it goes in, as far as it exists, is
//!   a folder inside the project once links are followed; closed ones
//!   change, which the server's own file watcher picks up;
//! - open files change in their editor, one undo step each (autosave
//!   writes them).
//!
//! Each file's changes are applied in the order given. A new file is
//! written through the handle that made it; a changed one is replaced
//! whole (written beside it and renamed over it), kept first as a hard
//! link beside it.
//!
//! If making or writing a file fails, what was done is undone: files and
//! folders made are removed first (freeing their space), then files
//! changed are renamed back from their links (or get their bytes back
//! where a link couldn't be made). One that can't be put back is named
//! in the error, with where its old contents are.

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

/// Whether a new file at `path` would land inside `root`: the nearest
/// folder of it that exists is a folder (not a file) and, links followed,
/// inside `root`'s.
pub(crate) fn lands_inside(path: &Path, root: &Path) -> bool {
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let mut dir = path.parent();
    while let Some(d) = dir {
        if d.symlink_metadata().is_ok() {
            return d.is_dir() && d.canonicalize().is_ok_and(|c| c.starts_with(&root));
        }
        dir = d.parent();
    }
    false
}

type Edits = Vec<(oxide_lsp::Range, String)>;

/// What applying has done so far, to undo it.
#[derive(Default)]
struct Undo {
    files: Vec<PathBuf>,
    /// The real paths of `files`: what this change made isn't kept for
    /// putting back, it's removed.
    made: Vec<PathBuf>,
    dirs: Vec<PathBuf>,
    /// Files changed (their real paths) and how to put each back.
    kept: Vec<(PathBuf, Backup)>,
    /// The files the edit writes (real paths where their folders exist):
    /// a backup never takes one of their names.
    planned: Vec<PathBuf>,
}

enum Backup {
    /// A hard link to the file as it was, beside it: putting it back is a
    /// rename, which needs no space.
    Link(PathBuf),
    /// Its bytes, where a link can't be made.
    Bytes(Vec<u8>),
}

/// The most of a file's name a name beside it repeats: what's added
/// keeps it well under the 255 bytes file systems allow a name.
const BESIDE_STEM: usize = 32;

/// A hidden name beside `path` for this run's `what`, the `n`th tried:
/// the start of its name (for whoever finds one left behind), then
/// OxIDE's, so it fits whatever the file's name is.
fn beside(path: &Path, what: &str, n: u32) -> PathBuf {
    let full = path.file_name().unwrap_or_default().to_string_lossy();
    let mut end = full.len().min(BESIDE_STEM);
    while !full.is_char_boundary(end) {
        end -= 1;
    }
    path.with_file_name(format!(
        ".{}.oxide-{what}-{}-{n}",
        &full[..end],
        std::process::id()
    ))
}

/// Claim a hidden name beside `path` with `make`, which fails with
/// `AlreadyExists` when something is there: the next is tried, and
/// nothing there is ever removed or written over.
fn claim_beside(
    path: &Path,
    what: &str,
    mut make: impl FnMut(&Path) -> std::io::Result<()>,
) -> std::io::Result<PathBuf> {
    for n in 0..1000 {
        let p = beside(path, what, n);
        match make(&p) {
            Ok(()) => return Ok(p),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "no free name beside it",
    ))
}

/// Write `bytes` over the file at `path` whole or not at all: into a new
/// file beside it with its permissions, then renamed over it. A read-only
/// file is refused, as writing it would be.
fn replace(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let meta = std::fs::metadata(path)?;
    if meta.permissions().readonly() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "it's read-only",
        ));
    }
    let mut file = None;
    let tmp = claim_beside(path, "tmp", |p| {
        file = Some(
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(p)?,
        );
        Ok(())
    })?;
    let written = (|| -> std::io::Result<()> {
        let mut f = file.ok_or(std::io::ErrorKind::NotFound)?;
        f.set_permissions(meta.permissions())?;
        f.write_all(bytes)?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    // Only the file it made goes.
    written.inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

impl Undo {
    /// Keep how `target` (a real path) is now, the first time it changes.
    fn keep(&mut self, target: &Path) -> std::io::Result<()> {
        if self.kept.iter().any(|(p, _)| p == target) || self.made.iter().any(|p| p == target) {
            return Ok(());
        }
        let planned = &self.planned;
        let backup = match claim_beside(target, "undo", |p| {
            if planned.iter().any(|q| q == p) {
                return Err(std::io::ErrorKind::AlreadyExists.into());
            }
            std::fs::hard_link(target, p)
        }) {
            Ok(link) => Backup::Link(link),
            Err(_) => Backup::Bytes(std::fs::read(target)?),
        };
        self.kept.push((target.to_path_buf(), backup));
        Ok(())
    }

    /// Put everything back: what was made goes first (freeing its space),
    /// then changed files get their old contents. Says which couldn't be,
    /// and where its old contents are if anywhere.
    fn undo(self) -> Vec<String> {
        for f in self.files.into_iter().rev() {
            let _ = std::fs::remove_file(f);
        }
        // Deepest first; only if still empty.
        for d in self.dirs.into_iter().rev() {
            let _ = std::fs::remove_dir(d);
        }
        let mut failed = Vec::new();
        for (path, backup) in self.kept.into_iter().rev() {
            let shown = path.display();
            match backup {
                Backup::Link(link) => match std::fs::rename(&link, &path) {
                    // A file that never changed is still the link's: the
                    // rename does nothing then (POSIX), and the link goes.
                    Ok(()) => {
                        if link.symlink_metadata().is_ok() {
                            let _ = std::fs::remove_file(&link);
                        }
                    }
                    Err(e) => failed.push(format!(
                        "{shown} ({e}; its old contents are in {})",
                        link.display()
                    )),
                },
                Backup::Bytes(bytes) => {
                    if let Err(e) = replace(&path, &bytes) {
                        let copy = crate::agent_pages::backup_path(&path);
                        failed.push(match std::fs::write(&copy, &bytes) {
                            Ok(()) => {
                                format!("{shown} ({e}; its old contents are in {})", copy.display())
                            }
                            Err(_) => format!("{shown} ({e})"),
                        });
                    }
                }
            }
        }
        failed
    }

    /// Everything applied: the links kept for undoing go.
    fn done(self) {
        for (_, backup) in self.kept {
            if let Backup::Link(link) = backup {
                let _ = std::fs::remove_file(link);
            }
        }
    }
}

/// Make `path`'s missing folders, noting each in `undo`.
fn make_dirs(path: &Path, undo: &mut Undo) -> std::io::Result<()> {
    let mut missing = Vec::new();
    let mut dir = path.parent();
    while let Some(d) = dir {
        if d.symlink_metadata().is_ok() {
            break;
        }
        missing.push(d.to_path_buf());
        dir = d.parent();
    }
    for d in missing.into_iter().rev() {
        std::fs::create_dir(&d)?;
        undo.dirs.push(d);
    }
    Ok(())
}

enum Step {
    /// A new file (whether it may replace one there), then the edits made
    /// to it, in order.
    Create(PathBuf, bool, Vec<Edits>),
    Editor(WidgetId, Edits),
    /// A closed file's edits, in order.
    Disk(PathBuf, Vec<Edits>),
}

impl Step {
    /// The file on disk it changes.
    fn file(&self) -> Option<&Path> {
        match self {
            Step::Create(p, ..) | Step::Disk(p, _) => Some(p),
            Step::Editor(..) => None,
        }
    }
}

/// `path` with its folder's links resolved, when the folder exists: how
/// a name beside a file's real path is compared with it.
fn real_path(path: &Path) -> PathBuf {
    match (
        path.parent().and_then(|d| d.canonicalize().ok()),
        path.file_name(),
    ) {
        (Some(dir), Some(name)) => dir.join(name),
        _ => path.to_path_buf(),
    }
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
    let scratches = crate::state::scratches_dir();
    let mut steps: Vec<Step> = Vec::new();
    for change in &edit.changes {
        let uri = match change {
            FileChange::Edit { uri, .. } | FileChange::Create { uri, .. } => uri,
        };
        let path = uri_to_path(uri).ok_or_else(|| format!("Can't change {uri}"))?;
        // A scratch file is outside every project but the user's own, so
        // it may be edited (not made).
        let scratch = matches!(change, FileChange::Edit { .. })
            && scratches.as_ref().is_some_and(|d| path.starts_with(d));
        if !path.starts_with(root) && !scratch {
            return Err(format!(
                "Can't change {}: it's outside the project",
                path.display()
            ));
        }
        // The last step on this file, which its next edits join, so each
        // file's changes stay in the order given.
        let last = steps.iter().rposition(|s| s.file() == Some(&path));
        match change {
            FileChange::Create {
                overwrite,
                ignore_if_exists,
                ..
            } => {
                let made = last.is_some_and(|i| matches!(steps[i], Step::Create(..)));
                if (made || path.exists()) && !overwrite {
                    if *ignore_if_exists {
                        continue;
                    }
                    return Err(format!("{} already exists", name(&path)));
                }
                if !lands_inside(&path, root) {
                    return Err(format!(
                        "Can't create {}: its folder is outside the project or a file",
                        name(&path)
                    ));
                }
                steps.push(Step::Create(path, *overwrite, Vec::new()));
            }
            FileChange::Edit { version, edits, .. } => {
                let editor = match analysis.open_doc(tree, uri, *version) {
                    Some((_, false)) => {
                        return Err(format!("{} changed since; try again", name(&path)));
                    }
                    Some((editor, true)) => Some(editor),
                    None => open_editor(&path),
                };
                match (editor, last) {
                    (Some(editor), _) => {
                        let read_only = tree
                            .get_mut_quiet::<EditorView>(editor)
                            .is_none_or(|e| e.buffer.read_only());
                        if read_only {
                            return Err(format!("{} is read-only", name(&path)));
                        }
                        steps.push(Step::Editor(editor, edits.clone()));
                    }
                    (None, Some(i)) => match &mut steps[i] {
                        Step::Create(_, _, all) | Step::Disk(_, all) => all.push(edits.clone()),
                        Step::Editor(..) => unreachable!("only files' steps have a path"),
                    },
                    (None, None) if path.is_file() => {
                        steps.push(Step::Disk(path, vec![edits.clone()]));
                    }
                    (None, None) => return Err(format!("{} doesn't exist", name(&path))),
                }
            }
        }
    }
    let mut files = 0;
    let mut editors = Vec::new();
    // Files first, in the order given (each file's steps depend on the
    // ones before), editors last: only files can fail, and they can be
    // undone.
    steps.sort_by_key(|s| matches!(s, Step::Editor(..)));
    let mut undo = Undo {
        planned: steps.iter().filter_map(Step::file).map(real_path).collect(),
        ..Undo::default()
    };
    for step in steps {
        let done: Result<(), String> = match &step {
            Step::Create(path, overwrite, edits) => create(path, *overwrite, edits, &mut undo)
                .map_err(|e| format!("{}: {e}", name(path))),
            Step::Disk(path, edits) => {
                edit_on_disk(path, edits, &mut undo).map_err(|e| format!("{}: {e}", name(path)))
            }
            Step::Editor(..) => Ok(()),
        };
        if let Err(e) = done {
            let failed = undo.undo();
            if failed.is_empty() {
                return Err(e);
            }
            return Err(format!("{e}; couldn't put back {}", failed.join(", ")));
        }
        match step {
            Step::Create(..) | Step::Disk(..) => files += 1,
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
        }
    }
    undo.done();
    Ok((files, editors))
}

/// `text` with each of `edits`' sets applied in turn.
fn applied(text: String, edits: &[Edits]) -> String {
    edits.iter().fold(text, |t, e| apply_to_text(&t, e))
}

/// Make the file at `path` with `edits` applied to nothing. A new one is
/// made only if nothing is there by now, and written through the handle
/// that made it (never through whatever appears at its name since); one
/// replacing a file there is kept for undoing first.
fn create(path: &Path, overwrite: bool, edits: &[Edits], undo: &mut Undo) -> Result<(), String> {
    use std::io::Write;
    let bytes = oxide_text::encode(
        &applied(String::new(), edits),
        &oxide_text::FileFormat::default(),
    );
    if overwrite && path.symlink_metadata().is_ok() {
        let target = path.canonicalize().map_err(|e| e.to_string())?;
        undo.keep(&target).map_err(|e| e.to_string())?;
        return replace(&target, &bytes).map_err(|e| e.to_string());
    }
    make_dirs(path, undo).map_err(|e| e.to_string())?;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| e.to_string())?;
    undo.files.push(path.to_path_buf());
    if let Ok(real) = path.canonicalize() {
        undo.made.push(real);
    }
    f.write_all(&bytes).map_err(|e| e.to_string())
}

/// Apply `edits` to a file that isn't open, in its own line separator and
/// encoding (D-150), replacing it whole, kept for undoing first. A file
/// that isn't text is left alone (it used to be overwritten with the
/// edits alone). Written through links, as saving it would be.
fn edit_on_disk(path: &Path, edits: &[Edits], undo: &mut Undo) -> Result<(), String> {
    let target = path.canonicalize().map_err(|e| e.to_string())?;
    let (text, format) = oxide_text::read_text(&target).map_err(|e| e.to_string())?;
    let bytes = oxide_text::encode(&applied(text, edits), &format);
    undo.keep(&target).map_err(|e| e.to_string())?;
    replace(&target, &bytes).map_err(|e| e.to_string())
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
        let mut undo = Undo::default();
        edit_on_disk(&f, std::slice::from_ref(&rename), &mut undo).unwrap();
        undo.done();
        assert_eq!(std::fs::read(&f).unwrap(), b"let a = 1;\r\nlet c = 2;\r\n");
        let bin = dir.join("b.bin");
        std::fs::write(&bin, [0xc3, 0x28, 0x00]).unwrap();
        assert!(edit_on_disk(&bin, &[rename], &mut Undo::default()).is_err());
        assert_eq!(
            std::fs::read(&bin).unwrap(),
            [0xc3, 0x28, 0x00],
            "untouched"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// All or nothing: when a new file can't be made (a file is where
    /// its folder would be), a file already changed on disk gets its bytes
    /// back and the folders made for another new file go.
    #[test]
    fn a_failure_undoes_what_was_done() {
        let dir = std::env::temp_dir().join(format!("oxide-wsundo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.canonicalize().unwrap();
        std::fs::write(root.join("a.txt"), "old\n").unwrap();
        std::fs::write(root.join("blocker"), "").unwrap();
        let uri = |p: &str| oxide_lsp::path_to_uri(&root.join(p));
        let edit = WorkspaceEdit {
            changes: vec![
                FileChange::Edit {
                    uri: uri("a.txt"),
                    version: None,
                    edits: vec![(
                        Range {
                            start: at(0, 0),
                            end: at(0, 3),
                        },
                        "new".into(),
                    )],
                },
                FileChange::Create {
                    uri: uri("made/deep/b.txt"),
                    overwrite: false,
                    ignore_if_exists: false,
                },
                FileChange::Create {
                    uri: uri("blocker/c.txt"),
                    overwrite: false,
                    ignore_if_exists: false,
                },
            ],
            ..Default::default()
        };
        let mut tree = WidgetTree::new();
        let analysis = Analysis::new(Vec::new());
        // Refused before anything is touched: the folder is a file.
        let e = apply(&mut tree, &analysis, &root, &|_| None, &edit).unwrap_err();
        assert!(e.contains("blocker/c.txt"), "{e}");
        assert_eq!(
            std::fs::read_to_string(root.join("a.txt")).unwrap(),
            "old\n"
        );
        assert!(!root.join("made").exists());
        // A failure while applying (a file that can't be written) undoes
        // what came before it.
        let mut later = edit.clone();
        later.changes.pop();
        let ro = root.join("ro.txt");
        std::fs::write(&ro, "").unwrap();
        let mut perms = std::fs::metadata(&ro).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&ro, perms).unwrap();
        later.changes.push(FileChange::Edit {
            uri: uri("ro.txt"),
            version: None,
            edits: vec![(
                Range {
                    start: at(0, 0),
                    end: at(0, 0),
                },
                "x".into(),
            )],
        });
        // A read-only file passes the checks and fails when written.
        assert!(apply(&mut tree, &analysis, &root, &|_| None, &later).is_err());
        assert_eq!(
            std::fs::read_to_string(root.join("a.txt")).unwrap(),
            "old\n"
        );
        assert!(!root.join("made").exists(), "its folders went too");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Each file's changes apply in the order given: an overwrite after an
    /// edit replaces it, and edits after a creation fill the new file.
    /// Nothing is left beside the files afterwards, and after a failure
    /// the changed file is back as it was.
    #[test]
    fn each_file_s_changes_apply_in_order() {
        let dir = std::env::temp_dir().join(format!("oxide-wsorder-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.canonicalize().unwrap();
        std::fs::write(root.join("a.txt"), "old").unwrap();
        let uri = |p: &str| oxide_lsp::path_to_uri(&root.join(p));
        let insert = |p: &str, t: &str| FileChange::Edit {
            uri: uri(p),
            version: None,
            edits: vec![(
                Range {
                    start: at(0, 0),
                    end: at(0, 0),
                },
                t.into(),
            )],
        };
        let create = |p: &str, overwrite: bool| FileChange::Create {
            uri: uri(p),
            overwrite,
            ignore_if_exists: false,
        };
        let edit = WorkspaceEdit {
            changes: vec![
                insert("a.txt", "X"),
                create("new.txt", false),
                create("a.txt", true),
                insert("new.txt", "N"),
                insert("a.txt", "Y"),
                insert("new.txt", "M"),
            ],
            ..Default::default()
        };
        let mut tree = WidgetTree::new();
        let analysis = Analysis::new(Vec::new());
        assert_eq!(
            apply(&mut tree, &analysis, &root, &|_| None, &edit)
                .unwrap()
                .0,
            3
        );
        let read = |p: &str| std::fs::read_to_string(root.join(p)).unwrap();
        assert_eq!(read("a.txt"), "Y");
        assert_eq!(read("new.txt"), "MN");
        let names = || -> Vec<String> {
            let mut v: Vec<String> = std::fs::read_dir(&root)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            v.sort();
            v
        };
        assert_eq!(names(), ["a.txt", "new.txt"]);
        // Writing a read-only file fails after a.txt and b.txt changed:
        // both are put back, and the one made goes.
        let ro = root.join("ro.txt");
        std::fs::write(&ro, "").unwrap();
        let mut perms = std::fs::metadata(&ro).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&ro, perms).unwrap();
        let edit = WorkspaceEdit {
            changes: vec![
                insert("a.txt", "Z"),
                insert("new.txt", "O"),
                create("c.txt", false),
                insert("ro.txt", "R"),
            ],
            ..Default::default()
        };
        assert!(apply(&mut tree, &analysis, &root, &|_| None, &edit).is_err());
        assert_eq!(read("a.txt"), "Y");
        assert_eq!(read("new.txt"), "MN");
        assert_eq!(names(), ["a.txt", "new.txt", "ro.txt"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Names beside a file that are already taken are left alone: the
    /// edit uses others. A file this change made, then overwrote, goes
    /// when it's undone, with the folder made for it.
    #[test]
    fn what_is_there_stays_and_what_was_made_goes() {
        let dir = std::env::temp_dir().join(format!("oxide-wsnames-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.canonicalize().unwrap();
        std::fs::write(root.join("a.txt"), "old").unwrap();
        let pid = std::process::id();
        let taken = [
            root.join(format!(".a.txt.oxide-undo-{pid}-0")),
            root.join(format!(".a.txt.oxide-tmp-{pid}-0")),
        ];
        for t in &taken {
            std::fs::write(t, "mine").unwrap();
        }
        let uri = |p: &str| oxide_lsp::path_to_uri(&root.join(p));
        let insert = |p: &str, t: &str| FileChange::Edit {
            uri: uri(p),
            version: None,
            edits: vec![(
                Range {
                    start: at(0, 0),
                    end: at(0, 0),
                },
                t.into(),
            )],
        };
        let mut tree = WidgetTree::new();
        let analysis = Analysis::new(Vec::new());
        let edit = WorkspaceEdit {
            changes: vec![insert("a.txt", "X")],
            ..Default::default()
        };
        apply(&mut tree, &analysis, &root, &|_| None, &edit).unwrap();
        assert_eq!(std::fs::read_to_string(root.join("a.txt")).unwrap(), "Xold");
        for t in &taken {
            assert_eq!(
                std::fs::read_to_string(t).unwrap(),
                "mine",
                "{}",
                t.display()
            );
        }
        // Made, made again over itself, then a failure: it goes.
        let ro = root.join("ro.txt");
        std::fs::write(&ro, "").unwrap();
        let mut perms = std::fs::metadata(&ro).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&ro, perms).unwrap();
        let create = |p: &str, overwrite: bool| FileChange::Create {
            uri: uri(p),
            overwrite,
            ignore_if_exists: false,
        };
        let edit = WorkspaceEdit {
            changes: vec![
                create("new/n.txt", false),
                create("new/n.txt", true),
                insert("ro.txt", "R"),
            ],
            ..Default::default()
        };
        assert!(apply(&mut tree, &analysis, &root, &|_| None, &edit).is_err());
        assert!(
            !root.join("new").exists(),
            "the file made, and its folder, went"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A file whose name is near the longest allowed is still edited
    /// (the names beside it are bounded), and a backup never takes a name
    /// the edit creates: that file is there after it's applied.
    #[test]
    fn names_beside_fit_and_leave_the_edit_s_own_alone() {
        let dir = std::env::temp_dir().join(format!("oxide-wslong-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.canonicalize().unwrap();
        let long = format!("{}.txt", "n".repeat(246));
        std::fs::write(root.join(&long), "old").unwrap();
        std::fs::write(root.join("a.txt"), "old").unwrap();
        let pid = std::process::id();
        let backup_name = format!(".a.txt.oxide-undo-{pid}-0");
        let uri = |p: &str| oxide_lsp::path_to_uri(&root.join(p));
        let start = Range {
            start: at(0, 0),
            end: at(0, 0),
        };
        let mut tree = WidgetTree::new();
        let analysis = Analysis::new(Vec::new());
        let edit = WorkspaceEdit {
            changes: vec![
                FileChange::Edit {
                    uri: uri(&long),
                    version: None,
                    edits: vec![(start, "X".into())],
                },
                FileChange::Edit {
                    uri: uri("a.txt"),
                    version: None,
                    edits: vec![(start, "Y".into())],
                },
                FileChange::Create {
                    uri: uri(&backup_name),
                    overwrite: false,
                    ignore_if_exists: false,
                },
                FileChange::Edit {
                    uri: uri(&backup_name),
                    version: None,
                    edits: vec![(start, "made".into())],
                },
            ],
            ..Default::default()
        };
        apply(&mut tree, &analysis, &root, &|_| None, &edit).unwrap();
        let read = |p: &str| std::fs::read_to_string(root.join(p)).unwrap();
        assert_eq!(read(&long), "Xold");
        assert_eq!(read("a.txt"), "Yold");
        assert_eq!(read(&backup_name), "made");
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
