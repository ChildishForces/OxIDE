//! An editor group: a tab bar over one editor per open document. Only the
//! selected editor is shown (`set_hidden`), so switching tabs keeps each
//! editor's caret, scroll and undo history. Splits (D-107) put several
//! groups side by side; a file open in two of them is two views of one
//! document.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use oxide_editor::{EditorView, Highlighter};
use oxide_ui::kit::taffy::{Dimension, FlexDirection, LengthPercentageAuto, Style};
use oxide_ui::kit::widgets::{Panel, TabBar, TabItem};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::theme;

use crate::live_preview::LivePreviewContribution;

/// An open document.
pub struct Document {
    pub path: PathBuf,
    pub editor: WidgetId,
    /// What the tab shows when that isn't the editor alone: the editor
    /// and its preview (D-316). Shown, hidden and removed in its place.
    pub host: Option<WidgetId>,
    /// Its preview, if its language has one.
    pub preview: Option<Preview>,
    /// Its language's toolbar at the top of its frame (D-832), in `host`
    /// above the editor.
    pub toolbar: Option<WidgetId>,
    /// Its tab's icon, over the file's (an agent's chat, D-262).
    pub icon: Option<oxide_render::Icon>,
    /// Something runs for it: a spinner on its tab (an agent working).
    pub working: bool,
    /// It waits for you: a dot on its tab instead (an agent's question,
    /// D-474).
    pub needs_input: bool,
    /// Pinned (D-587): kept at the left, past Close Other Tabs.
    pub pinned: bool,
    /// A preview (D-587): replaced by the next file previewed, until it's
    /// edited, pinned or opened the ordinary way.
    pub previewing: bool,
}

/// How a previewed file's tab shows it (D-316), as IntelliJ's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewMode {
    Editor,
    Both,
    Preview,
}

impl PreviewMode {
    const ALL: [PreviewMode; 3] = [PreviewMode::Editor, PreviewMode::Both, PreviewMode::Preview];
}

/// A file's preview beside its editor (D-316): the split, what it shows,
/// and the mode asked for (its header's switcher, D-1112) and shown.
pub struct Preview {
    split: WidgetId,
    /// The header over the editor and the preview (D-1112).
    header: PreviewHeader,
    /// The preview's side (its background).
    pane: WidgetId,
    /// The switcher's names for the modes (a table's text is "Text",
    /// D-387), and whether the preview is below the editor (S25), which
    /// its Editor and Preview icon shows.
    titles: [String; 3],
    below: bool,
    asked: Rc<std::cell::Cell<Option<PreviewMode>>>,
    pub mode: PreviewMode,
    /// Half the tab's width given to the preview, once it's laid out.
    sized: bool,
    pub content: PreviewContent,
}

/// A previewed tab's header (D-1112), as a viewer's (D-544): an info line
/// about the file at the left, the Editor / Editor and Preview / Preview
/// switcher at the right (D-1095's buttons), a hairline under them. It
/// stays in every mode, so nothing floats over the editor.
struct PreviewHeader {
    info: WidgetId,
    switcher: WidgetId,
    clicked: Rc<std::cell::Cell<Option<usize>>>,
    /// The language's part of the info line, before the lines and size.
    describe: Option<fn(&Path, &str) -> String>,
    /// The mode and side the switcher shows, and the text's version (and
    /// a table's rows and columns, read after it) the info line was
    /// written for, as last applied.
    shown: Option<(PreviewMode, bool)>,
    version: Option<(u64, Option<(usize, usize)>)>,
}
pub enum PreviewContent {
    /// The text rendered as Markdown (D-316), and the text's version last
    /// rendered; the scroll view and document holding it, the images it
    /// loaded (D-672), and the editor's scroll it was last kept level
    /// with (D-673).
    Markup {
        view: WidgetId,
        version: Option<u64>,
        to_markup: fn(&str) -> String,
        scroll: WidgetId,
        page: WidgetId,
        images: Rc<PreviewImages>,
        contribution: Rc<crate::language::PreviewContribution>,
        synced: Option<(u32, u64, u32)>,
    },
    /// The text as an editable table (D-387): the table view, the text's
    /// version last read, the table's version last written, the table, how
    /// to read and write the text, and a filter asked for.
    Table {
        view: WidgetId,
        version: Option<u64>,
        written: u64,
        model: Rc<std::cell::RefCell<crate::table_file::FileTable>>,
        table: crate::language::TableContribution,
        extension: String,
        filter: Rc<std::cell::RefCell<Option<String>>>,
        /// The file's format options (S26: Configure Format), as last read.
        options: String,
        /// A large text being read on a worker (S26): for this version.
        pending: Option<(u64, std::sync::mpsc::Receiver<crate::language::TableText>)>,
    },
    /// A shader drawn live, its uniforms under it (D-555).
    Shader(Box<crate::shader_pane::ShaderPane>),
    /// The text as an outline of keys and values.
    Outline(Box<crate::outline_pane::OutlinePane>),
}

/// A link clicked in a preview (D-672): the document's editor and the
/// link's target as written.
pub type PreviewLinks = Rc<RefCell<Vec<(WidgetId, String)>>>;

/// What a link clicked in a preview asks for (D-672).
#[derive(Clone, Debug, PartialEq)]
pub enum PreviewLink {
    /// A web page (or another scheme's): opened by the system.
    Url(String),
    /// A file of the project, at a line (a heading the link's `#anchor`
    /// names) or not.
    File(PathBuf, Option<u32>),
}

/// The images a preview shows (D-672): files beside the document, read
/// and decoded on a worker thread, and images on the web, fetched through
/// [`web_images`](crate::web_images) and decoded on its workers (D-768);
/// kept once loaded. Until one comes, and if it can't, its alt text shows.
pub struct PreviewImages {
    dir: PathBuf,
    loaded:
        RefCell<std::collections::HashMap<String, Option<Rc<oxide_ui::kit::widgets::DocImage>>>>,
    /// Decoded on a worker, waiting for the UI thread: (src, pixels or an
    /// SVG's text).
    done: DecodedQueue,
    wake: RefCell<Option<crate::shader_pane::Wake>>,
}

/// Images decoded on workers for the UI thread: (src, what it decoded to).
type DecodedQueue = std::sync::Arc<std::sync::Mutex<Vec<(String, Option<Decoded>)>>>;

/// An image decoded off the UI thread.
pub(crate) enum Decoded {
    Pixels(oxide_render::Frame),
    Svg(String),
}

impl Decoded {
    /// The image to draw (an SVG parsed here, on the UI thread).
    pub(crate) fn into_image(self) -> Option<oxide_ui::kit::widgets::DocImage> {
        match self {
            Decoded::Pixels(f) => Some(oxide_ui::kit::widgets::DocImage::Pixels(f)),
            Decoded::Svg(text) => oxide_render::SvgImage::parse(&text)
                .ok()
                .map(|svg| oxide_ui::kit::widgets::DocImage::Svg(Box::new(svg))),
        }
    }
}

/// An image file decoded for a popup (off the UI thread).
pub(crate) fn decode_for_popup(path: &Path) -> Option<Decoded> {
    decode_image(path)
}

impl PreviewImages {
    fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            loaded: Default::default(),
            done: Default::default(),
            wake: RefCell::new(None),
        }
    }

    /// The image `src` names, if loaded; else starts loading it.
    fn get(&self, src: &str) -> Option<Rc<oxide_ui::kit::widgets::DocImage>> {
        if let Some(i) = self.loaded.borrow().get(src) {
            return i.clone();
        }
        self.loaded.borrow_mut().insert(src.to_string(), None);
        let done = self.done.clone();
        let wake = self.wake.borrow().clone();
        if let Some(url) = crate::web_images::web_url(src) {
            if !crate::web_images::enabled() {
                return None;
            }
            let src = src.to_string();
            crate::web_images::WebImages::shared().request(url, move |r| {
                let decoded = r.ok().and_then(|bytes| decode_bytes(&bytes, None));
                done.lock().unwrap().push((src, decoded));
                if let Some(w) = wake {
                    w();
                }
            });
            return None;
        }
        let path = local_target(&self.dir, src)?;
        let src = src.to_string();
        let _ = std::thread::Builder::new()
            .name("preview-image".into())
            .spawn(move || {
                let decoded = decode_image(&path);
                done.lock().unwrap().push((src, decoded));
                if let Some(w) = wake {
                    w();
                }
            });
        None
    }

    /// Take in what the worker decoded: whether anything new came.
    fn take_done(&self) -> bool {
        let done: Vec<_> = self.done.lock().unwrap().drain(..).collect();
        let any = !done.is_empty();
        for (src, d) in done {
            let image = d.and_then(Decoded::into_image);
            self.loaded.borrow_mut().insert(src, image.map(Rc::new));
        }
        any
    }
}

/// The file a link or image's target names from the folder `dir`: `None`
/// for a web address (anything with a scheme) or none at all.
fn local_target(dir: &Path, target: &str) -> Option<PathBuf> {
    let t = target.trim();
    let scheme = t.find(':').is_some_and(|i| {
        i > 1
            && t[..i]
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    });
    let path = t.split(['#', '?']).next().unwrap_or("");
    if scheme || t.starts_with("//") || path.is_empty() {
        return None;
    }
    let path = percent_decode(path);
    let joined = dir.join(path.trim_start_matches('/'));
    let mut out = PathBuf::new();
    for c in joined.components() {
        match c {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            c => out.push(c),
        }
    }
    Some(out)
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

/// An image file decoded: pixels, or an SVG's text (parsed on the UI
/// thread, where the renderer's fonts are).
fn decode_image(path: &Path) -> Option<Decoded> {
    let data = std::fs::read(path).ok()?;
    let svg = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("svg"));
    decode_bytes(&data, Some(svg))
}

/// An image's bytes decoded; whether they're an SVG as `svg` says, else
/// as they look (a web image's name and type can't be trusted).
pub(crate) fn decode_bytes(data: &[u8], svg: Option<bool>) -> Option<Decoded> {
    if svg.unwrap_or_else(|| crate::web_images::looks_svg(data)) {
        return String::from_utf8(data.to_vec()).ok().map(Decoded::Svg);
    }
    let (pixels, width, height) = match crate::viewers::icns::largest(data) {
        Some(icon) => icon,
        None => {
            let img = image::load_from_memory(data).ok()?.into_rgba8();
            let (width, height) = img.dimensions();
            (img.into_raw(), width, height)
        }
    };
    Some(Decoded::Pixels(oxide_render::Frame {
        width,
        height,
        pixels: pixels.into(),
        dirty: None,
    }))
}

/// What a preview pane is made of (a profile's live previews are in the
/// Preview tool window since D-352).
enum PaneKind {
    /// A document's preview, its folder, and where its clicked links go.
    Markup(
        Rc<crate::language::PreviewContribution>,
        PathBuf,
        PreviewLinks,
    ),
    Table(crate::language::TableContribution, String, TableMenus),
    Shader(crate::language::ShaderPreviewContribution),
    Outline(
        crate::language::OutlineContribution,
        crate::outline_pane::OutlineMenus,
    ),
}

/// Tables' right-clicks (D-387): the table, where, and on what; the
/// workbench shows the menu.
pub type TableMenus =
    Rc<std::cell::RefCell<Vec<(WidgetId, (f32, f32), oxide_ui::kit::widgets::TableSpot)>>>;

/// Tab clicks, queued by the tab bar's callbacks for the workbench.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TabRequest {
    Select(usize),
    Close(usize),
    /// A right-click: the tab's context menu, there (window px; D-230).
    Menu(usize, (f32, f32)),
    /// The split's close-all button (D-344).
    CloseAll,
    /// ⌥-click on a tab's close button: the others close (S23).
    CloseOthers(usize),
    /// A tab dragged within its bar: from, to (D-344).
    Reorder(usize, usize),
    /// An editor tab dragged (it may go to another group, D-344).
    Drag(oxide_ui::kit::widgets::TabDrag),
}

/// A table's context-menu command (D-387).
#[derive(Clone, Debug, PartialEq)]
pub enum TableAct {
    InsertRow {
        below: bool,
    },
    DeleteRows,
    InsertColumn {
        right: bool,
    },
    DeleteColumn,
    /// Rename… asks for the column's new title.
    RenameColumn(usize),
    /// Use (or stop using) the first row as the header.
    Header(bool),
    /// Export the table in a format, to a file (`true`) or the clipboard
    /// (S19).
    Export(crate::table_export::Extractor, bool),
    /// Configure Format… (S26); a preset of the language's format (its
    /// index; `None`: as the text shows, the file's options removed).
    ConfigureFormat,
    FormatPreset(Option<usize>),
}

/// The table, and the editor whose text it shows, of table view `view`.
pub fn table_of(
    areas: &[&EditorArea],
    view: WidgetId,
) -> Option<(
    Rc<std::cell::RefCell<crate::table_file::FileTable>>,
    WidgetId,
)> {
    areas
        .iter()
        .flat_map(|a| &a.docs)
        .find_map(|d| match &d.preview {
            Some(Preview {
                content: PreviewContent::Table { view: v, model, .. },
                ..
            }) if *v == view => Some((model.clone(), d.editor)),
            _ => None,
        })
}

/// The editor whose text the table or outline `view` shows.
pub fn text_of(areas: &[&EditorArea], view: WidgetId) -> Option<WidgetId> {
    areas.iter().flat_map(|a| &a.docs).find_map(|d| {
        let own = match &d.preview.as_ref()?.content {
            PreviewContent::Table { view, .. } => *view,
            PreviewContent::Outline(o) => o.view,
            _ => return None,
        };
        (own == view).then_some(d.editor)
    })
}

/// A table pane and its file's text in step (D-387): the table changed
/// (an edit, a row inserted): written back as one edit to the text, so
/// undo takes it back whole; the text changed (typing, undo, a file read
/// again): read into the table again. A filter asked for goes to the view.
/// Kept in step while hidden too, so the text is never stale.
/// The preview's scroll offset for the editor's (D-673, D-1093): the
/// editor's top as a continuous row position, placed between the two
/// blocks (`anchors`: source byte, content y; the last at `usize::MAX`,
/// the bottom) whose source rows hold it, in proportion. `base` is the
/// preview's y in its scrolled page. The first block sits at offset 0,
/// so the start doesn't jump by the padding; the others 8 px below the
/// preview's top.
fn preview_offset(e: &EditorView, anchors: &[(usize, f32)], base: f32) -> f32 {
    let rope = e.buffer.rope();
    let pos = (e.scroll_y / e.line_height().max(1.0)).max(0.0);
    let end_row = e.row_count() as f32;
    let row = |at: usize| -> f32 {
        if at >= rope.len_bytes() {
            return end_row;
        }
        e.row_of(rope.byte_to_line(at)) as f32
    };
    let offset = |k: usize| -> f32 {
        if k == 0 {
            0.0
        } else {
            (base + anchors[k].1 - 8.0).max(0.0)
        }
    };
    // The last block starting at or above the editor's top (by
    // bisection: a row costs a lookup, there may be thousands).
    let (mut lo, mut hi) = (0, anchors.len());
    while lo < hi {
        let mid = (lo + hi) / 2;
        if row(anchors[mid].0) <= pos {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    let Some(k) = lo.checked_sub(1) else {
        return 0.0;
    };
    let Some(next) = anchors.get(k + 1).map(|_| k + 1) else {
        return offset(k);
    };
    let (r0, r1) = (row(anchors[k].0), row(anchors[next].0));
    let frac = if r1 > r0 {
        ((pos - r0) / (r1 - r0)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (o0, o1) = (offset(k), offset(next));
    o0 + frac * (o1 - o0).max(0.0)
}

fn sync_table(
    tree: &mut WidgetTree,
    editor: WidgetId,
    content: &mut PreviewContent,
    file_options: &str,
    wake: Option<&crate::shader_pane::Wake>,
) {
    use oxide_ui::kit::widgets::{TableModel, TableView};
    let PreviewContent::Table {
        view,
        version,
        written,
        model,
        table,
        extension,
        filter,
        options,
        pending,
    } = content
    else {
        return;
    };
    let view = *view;
    if let Some(f) = filter.borrow_mut().take()
        && let Some(t) = tree.get_mut::<TableView>(view)
    {
        t.set_filter(&f);
    }
    // The format changed (Configure Format): read again with it.
    if options != file_options {
        *options = file_options.to_string();
        *version = None;
        *pending = None;
    }
    let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
        return;
    };
    let now = model.borrow().version();
    if version.is_some() && now != *written && pending.is_none() {
        // The table's change into the text: only the changed records,
        // written in place, when only cells changed (S26: a large file
        // isn't written whole for one cell); else the whole text, as one
        // edit (undo takes it back whole).
        let mut invalid = Vec::new();
        let dirty = model.borrow_mut().take_dirty();
        let in_place = match (dirty, table.write_row) {
            (Some(rows), Some(write_row)) => {
                let rope = e.buffer.rope().clone();
                let sample: String = rope
                    .slice(..rope.byte_to_char(rope.len_bytes().min(64 << 10)))
                    .to_string();
                let mut edits = Vec::new();
                let mut lens = Vec::new();
                let m = model.borrow();
                for k in &rows {
                    let (Some(rec), Some(span)) = (m.record(*k), m.text.spans.get(*k)) else {
                        continue;
                    };
                    if span.end > rope.len_bytes() {
                        continue;
                    }
                    let text = write_row(rec, &sample, extension, options);
                    let range = rope.byte_to_char(span.start)..rope.byte_to_char(span.end);
                    lens.push((*k, text.len()));
                    edits.push((range, text));
                }
                drop(m);
                if !edits.is_empty() {
                    let rects = e.apply_edits_keeping_caret(edits);
                    invalid.extend(rects);
                }
                let mut m = model.borrow_mut();
                for (k, len) in lens {
                    m.rewrote(k, len);
                }
                true
            }
            _ => false,
        };
        if !in_place {
            let old = e.buffer.text();
            let new = (table.write)(&model.borrow().text, &old, extension, options);
            if let Some((range, text)) = crate::table_file::diff(&old, &new) {
                let rects = e.apply_edits_keeping_caret(vec![(range, text)]);
                invalid.extend(rects);
            }
            // Where the records are now is read again with the text.
            model.borrow_mut().forget_spans();
        }
        for r in invalid {
            tree.invalidate(r);
        }
        *written = model.borrow().version();
        if let Some(e) = tree.get_mut_quiet::<EditorView>(editor) {
            *version = Some(e.buffer.version());
            if !in_place && e.buffer.rope().len_bytes() > BIG_TABLE {
                // The spans for the next cell's edit, from a worker.
                *version = None;
            }
        }
        return;
    }
    // A worker's reading arrived: the table, if the text is still as it
    // was (else read again).
    if let Some((v, rx)) = pending {
        match rx.try_recv() {
            Ok(t) => {
                let v = *v;
                *pending = None;
                if e.buffer.version() == v && model.borrow().version() == *written {
                    model.borrow_mut().replace(t);
                    *written = model.borrow().version();
                    *version = Some(v);
                    if let Some(t) = tree.get_mut::<TableView>(view) {
                        t.set_model(model.clone());
                    }
                } else {
                    *version = None;
                }
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(_) => *pending = None,
        }
        return;
    }
    let v = e.buffer.version();
    if *version == Some(v) {
        return;
    }
    // The text's change into the table: a large text read on a worker
    // (S26: no stall while typing in a 100 MB file).
    let text = e.buffer.text();
    if text.len() > BIG_TABLE {
        let (tx, rx) = std::sync::mpsc::channel();
        let (read, ext, opts) = (table.read, extension.clone(), options.clone());
        let wake = wake.cloned();
        std::thread::spawn(move || {
            let _ = tx.send(read(&text, &ext, &opts));
            if let Some(w) = wake {
                w();
            }
        });
        *pending = Some((v, rx));
        return;
    }
    model
        .borrow_mut()
        .replace((table.read)(&text, extension, options));
    *written = model.borrow().version();
    *version = Some(v);
    if let Some(t) = tree.get_mut::<TableView>(view) {
        t.set_model(model.clone());
    }
}

/// Table view `view`'s file, its language's table contribution and the
/// text it shows (S26: Configure Format).
pub fn table_file(
    areas: &[&EditorArea],
    tree: &mut WidgetTree,
    view: WidgetId,
) -> Option<(PathBuf, crate::language::TableContribution, String, String)> {
    areas
        .iter()
        .flat_map(|a| &a.docs)
        .find_map(|d| match &d.preview {
            Some(Preview {
                content:
                    PreviewContent::Table {
                        view: v,
                        table,
                        extension,
                        ..
                    },
                ..
            }) if *v == view => {
                let text = tree
                    .get_mut_quiet::<EditorView>(d.editor)
                    .map(|e| e.buffer.text())?;
                Some((d.path.clone(), table.clone(), extension.clone(), text))
            }
            _ => None,
        })
}

/// A text this large (bytes) is read into its table on a worker (S26).
pub const BIG_TABLE: usize = 4 << 20;

/// Move item `from` to `to` in a tab model, and the selection with the tab
/// it was on (D-344).
pub fn move_tab<T>(
    items: &mut Vec<T>,
    selected: Option<usize>,
    from: usize,
    to: usize,
) -> Option<usize> {
    if from >= items.len() || to >= items.len() || from == to {
        return selected;
    }
    let item = items.remove(from);
    items.insert(to, item);
    selected.map(|s| {
        if s == from {
            to
        } else if from < s && s <= to {
            s - 1
        } else if to <= s && s < from {
            s + 1
        } else {
            s
        }
    })
}

/// Tabs closed and their carets (line, UTF-16 column), newest last.
pub type ClosedTabs = Rc<RefCell<Vec<(PathBuf, (u32, u32))>>>;

/// How many closed tabs Reopen Closed Tab remembers.
const CLOSED_MAX: usize = 50;

/// What an editor tab's context menu does (D-230, D-231), to a tab's file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabMenu {
    Close,
    /// Pin or unpin it (D-587).
    Pin,
    CloseAllButPinned,
    CloseOthers,
    CloseAll,
    CloseUnmodified,
    CloseLeft,
    CloseRight,
    CopyAbsolutePath,
    CopyProjectPath,
    CopyFileName,
    SplitRight,
    SplitMoveRight,
    /// A window of its own (S23).
    OpenInNewWindow,
    MoveToNewWindow,
    SplitDown,
    SplitMoveDown,
    Reveal,
    /// Open In ▸ File Path (S19): the file (0) or the folder that many
    /// levels up, in the file manager.
    RevealAncestor(u8),
    LocalHistory,
    LocalHistoryRevert,
    /// Bookmark the tab's file, or take its bookmark away; bookmark every
    /// open tab's (S19).
    Bookmark,
    BookmarkOpenTabs,
}

#[cfg(target_os = "macos")]
pub const FILE_MANAGER: &str = "Finder";
#[cfg(target_os = "windows")]
pub const FILE_MANAGER: &str = "Explorer";
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub const FILE_MANAGER: &str = "File Manager";

/// A path for showing: the home folder as `~` (a tab's tooltip, D-230).
pub fn shown_path(path: &Path) -> String {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    match home.as_deref().and_then(|h| path.strip_prefix(h).ok()) {
        Some(rel) => format!("~/{}", rel.display()),
        None => path.display().to_string(),
    }
}

pub struct EditorArea {
    pub container: WidgetId,
    pub tab_bar: WidgetId,
    deck: WidgetId,
    /// Shown when no document is open.
    pub(crate) empty: WidgetId,
    /// The last tab's view, closed but still shown (with its tab) until
    /// the next frame: if its group goes, it slides out with it, then
    /// goes with the group; a group that stays shows its hint instead
    /// (`finish_leaving`, each frame; D-344).
    pub(crate) leaving: Option<WidgetId>,
    pub docs: Vec<Document>,
    pub selected: Option<usize>,
    pub requests: Rc<RefCell<Vec<TabRequest>>>,
    /// Profiles' file icons, for the tabs (before the generic ones).
    pub icons: Rc<Vec<crate::language::FileIcon>>,
    /// Languages' previews (D-316), by extension.
    pub previews: Rc<Vec<crate::language::PreviewContribution>>,
    /// Extensions whose editors have a language's toolbar (D-832), and
    /// where every group's toolbars' clicks go.
    pub toolbar_exts: Rc<Vec<&'static str>>,
    /// Previews' look and layout (S25), for those opened from now.
    preview_look: Option<(
        oxide_ui::kit::widgets::DocLook,
        oxide_ui::kit::widgets::Axis,
        Option<oxide_render::Color>,
    )>,
    pub toolbar_clicks: crate::editor_toolbar::ToolbarClicks,
    /// Links clicked in previews (D-672).
    preview_links: PreviewLinks,
    /// Shader previews (D-555), by extension.
    pub shaders: Rc<Vec<crate::language::ShaderPreviewContribution>>,
    /// Table languages (CSV, TSV; D-387), and their tables' right-clicks.
    pub tables: Rc<Vec<crate::language::TableContribution>>,
    pub table_menus: TableMenus,
    /// Outline languages (property lists), and their right-clicks.
    pub outlines: Rc<Vec<crate::language::OutlineContribution>>,
    pub outline_menus: crate::outline_pane::OutlineMenus,
    /// Profiles' live previews (D-333).
    pub live: Rc<Vec<LivePreviewContribution>>,
    /// Tabs closed, newest last (D-587), with where their caret was: for
    /// Reopen Closed Tab, shared by every group.
    pub closed: ClosedTabs,
    /// Title colours by file (their Git status, D-152), shared by every
    /// group.
    pub colors: Rc<RefCell<std::collections::HashMap<PathBuf, oxide_ui::theme::Paint>>>,
    /// Git's ignored files and folders (S15): a file in one, without a
    /// colour of its own, is titled in the ignored colour.
    pub ignored: Rc<RefCell<Vec<PathBuf>>>,
    /// Files' colours by scope (D-736): their tabs' backgrounds.
    pub tints: Rc<RefCell<std::collections::HashMap<PathBuf, oxide_ui::theme::Paint>>>,
    /// How tabs are laid out and ordered (S23), every group's the same.
    pub tab_options: TabOptions,
    /// The editor's breadcrumbs (S23, IntelliJ's): a strip above or
    /// below the editor (in the deck, first or last) with the code around
    /// the caret; its crumbs, and their clicks.
    pub crumb_bar: WidgetId,
    pub crumbs: WidgetId,
    pub crumb_clicks: Rc<RefCell<Vec<usize>>>,
    /// `Some(true)`: at the top; `Some(false)`: at the bottom; `None`: none.
    crumbs_place: Option<bool>,
}

/// IntelliJ's Editor Tabs settings (S23).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabOptions {
    /// `None`: no tab bar.
    pub placement: Option<oxide_ui::kit::widgets::TabPlacement>,
    pub overflow: oxide_ui::kit::widgets::TabOverflow,
    pub close_button: oxide_ui::kit::widgets::CloseButton,
    /// Tabs in their files' names' order.
    pub sort: bool,
    /// A new tab at the end, else after the current one.
    pub new_at_end: bool,
}

impl Default for TabOptions {
    fn default() -> Self {
        Self {
            placement: Some(oxide_ui::kit::widgets::TabPlacement::Top),
            overflow: Default::default(),
            close_button: Default::default(),
            sort: false,
            new_at_end: true,
        }
    }
}

/// Tabs' order when sorted (S23): by file name, ignoring case, then path.
fn sort_key(p: &Path) -> (String, PathBuf) {
    (
        p.file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().to_lowercase()),
        p.to_path_buf(),
    )
}

/// The editor breadcrumbs' strip's height (S23).
const CRUMB_BAR: f32 = 26.0;

fn fill_column() -> Style {
    Style {
        flex_direction: FlexDirection::Column,
        flex_grow: 1.0,
        min_size: oxide_ui::kit::taffy::Size {
            width: LengthPercentageAuto::length(0.0),
            height: LengthPercentageAuto::length(0.0),
        },
        size: oxide_ui::kit::taffy::Size {
            width: Dimension::percent(1.0),
            height: Dimension::auto(),
        },
        ..Default::default()
    }
}

/// The editor `view` in a host with its preview (D-316): a header (the
/// info line and the switcher, D-1112), then a split, the editor at the
/// left and the rendered text scrolling at the right. Returns the editor,
/// the host and the preview.
fn previewed(
    tree: &mut WidgetTree,
    deck: WidgetId,
    view: EditorView,
    kind: PaneKind,
) -> (WidgetId, WidgetId, Preview) {
    use oxide_ui::kit::taffy::{LengthPercentage, Rect};
    use oxide_ui::kit::widgets::{Axis, DocPopup, IconBar, Side, SplitOptions};
    let host = tree.add_child(deck, Panel::new(fill_column()));
    let (bar, info) = crate::viewers::header(tree, host, "");
    let clicked: Rc<std::cell::Cell<Option<usize>>> = Rc::default();
    let c = clicked.clone();
    let switcher = tree.add_child(
        bar,
        IconBar::new(vec![
            (oxide_ui::icons::editor_only().clone(), "Editor".into()),
            (
                oxide_ui::icons::editor_preview().clone(),
                "Editor and Preview".into(),
            ),
            (oxide_ui::icons::preview_only().clone(), "Preview".into()),
        ])
        .small_hover()
        .on_click(move |_, i| c.set(Some(i))),
    );
    let describe = match &kind {
        PaneKind::Markup(c, ..) => c.info,
        PaneKind::Shader(c) => c.info,
        PaneKind::Table(..) | PaneKind::Outline(..) => None,
    };
    let header = PreviewHeader {
        info,
        switcher,
        clicked,
        describe,
        shown: None,
        version: None,
    };
    let editor = tree.add(view);
    let pane = tree.add(Panel::new(fill_column()).background(theme::BG));
    // The modes' names: a table's text is "Text" (D-387).
    let titles: [String; 3] = match &kind {
        PaneKind::Markup(..) | PaneKind::Shader(_) => {
            ["Editor", "Editor and Preview", "Preview"].map(String::from)
        }
        PaneKind::Table(..) => ["Text", "Text and Table", "Table"].map(String::from),
        PaneKind::Outline(o, _) => [
            "Text".into(),
            format!("Text and {}", o.title),
            o.title.into(),
        ],
    };
    let content = match kind {
        PaneKind::Shader(c) => PreviewContent::Shader(Box::new(
            crate::shader_pane::ShaderPane::build(tree, pane, c),
        )),
        PaneKind::Outline(o, menus) => PreviewContent::Outline(Box::new(
            crate::outline_pane::OutlinePane::build(tree, pane, o, menus),
        )),
        // A filter over an editable table (D-387).
        PaneKind::Table(table, extension, menus) => {
            use oxide_ui::kit::widgets::{SearchField, TableView};
            let bar = tree.add_child(
                pane,
                Panel::new(Style {
                    flex_shrink: 0.0,
                    padding: Rect {
                        left: LengthPercentage::length(8.0),
                        right: LengthPercentage::length(8.0),
                        top: LengthPercentage::length(6.0),
                        bottom: LengthPercentage::length(6.0),
                    },
                    size: oxide_ui::kit::taffy::Size {
                        width: oxide_ui::kit::taffy::Dimension::length(260.0),
                        height: oxide_ui::kit::taffy::Dimension::auto(),
                    },
                    ..Default::default()
                }),
            );
            let filter: Rc<std::cell::RefCell<Option<String>>> = Rc::default();
            let f = filter.clone();
            tree.add_child(
                bar,
                SearchField::new("Filter rows")
                    .on_change(move |_, text| *f.borrow_mut() = Some(text.to_string())),
            );
            let model = Rc::new(std::cell::RefCell::new(
                crate::table_file::FileTable::default(),
            ));
            let shared: oxide_ui::kit::widgets::SharedModel = model.clone();
            let view = tree.add_child(pane, TableView::new(shared).labeled("Table"));
            if let Some(t) = tree.get_mut_quiet::<TableView>(view) {
                t.set_on_menu(move |_, at, spot| menus.borrow_mut().push((view, at, spot)));
            }
            PreviewContent::Table {
                view,
                version: None,
                written: 0,
                model,
                table,
                extension,
                filter,
                options: String::new(),
                pending: None,
            }
        }
        // The text rendered, padded, scrolling.
        PaneKind::Markup(contribution, dir, links) => {
            let pad = LengthPercentage::length(20.0);
            let (scroll, doc) = oxide_ui::kit::widgets::scroll_view(
                tree,
                pane,
                Style {
                    padding: Rect {
                        left: pad,
                        right: pad,
                        top: LengthPercentage::length(40.0),
                        bottom: pad,
                    },
                    ..Default::default()
                },
            );
            let view = tree.add_child(doc, DocPopup::embedded("", None).document());
            // Its images, from beside the document (D-672); its links,
            // followed (D-672).
            let images = Rc::new(PreviewImages::new(dir));
            let im = images.clone();
            let loader: oxide_ui::kit::widgets::ImageLoader = Rc::new(move |src| im.get(src));
            if let Some(d) = tree.get_mut_quiet::<DocPopup>(view) {
                d.set_images(Some(loader));
                d.set_on_link(move |url: &str| links.borrow_mut().push((view, url.to_string())));
            }
            PreviewContent::Markup {
                view,
                version: None,
                to_markup: contribution.to_markup,
                scroll,
                page: doc,
                images,
                contribution,
                synced: None,
            }
        }
    };
    let split = oxide_ui::kit::widgets::split(
        tree,
        host,
        editor,
        pane,
        SplitOptions {
            min: 120.0,
            line: theme::SHELL.into(),
            ..SplitOptions::new(Axis::Horizontal, Side::Trailing, 400.0)
        },
    );
    let preview = Preview {
        split,
        header,
        pane,
        titles,
        below: false,
        asked: Rc::default(),
        mode: PreviewMode::Both,
        sized: false,
        content,
    };
    (editor, host, preview)
}

/// A preview's look and layout (S25): its split turned, a document's
/// text drawn so, its background.
fn apply_look(
    tree: &mut WidgetTree,
    p: &mut Preview,
    look: Option<&(
        oxide_ui::kit::widgets::DocLook,
        oxide_ui::kit::widgets::Axis,
        Option<oxide_render::Color>,
    )>,
) {
    let Some((doc, axis, background)) = look else {
        return;
    };
    oxide_ui::kit::widgets::set_split_axis(tree, p.split, *axis);
    p.below = *axis == oxide_ui::kit::widgets::Axis::Vertical;
    if let PreviewContent::Markup { view, .. } = &p.content {
        if let Some(d) = tree.get_mut::<oxide_ui::kit::widgets::DocPopup>(*view) {
            d.set_look(doc.clone());
        }
        if let Some(panel) = tree.get_mut_quiet::<Panel>(p.pane) {
            panel.set_background(Some(match background {
                Some(c) => theme::Paint::Fixed(*c),
                None => theme::BG.into(),
            }));
        }
        let f = tree.frame(p.pane);
        tree.invalidate(f);
    }
}

/// Show `to` instead of `from`: the editor alone hides the preview; the
/// preview alone hides the editor (the preview fills the split).
fn apply_mode(tree: &mut WidgetTree, split: WidgetId, from: PreviewMode, to: PreviewMode) {
    use oxide_ui::kit::widgets::{set_flex_visible, set_pane_visible};
    if from == PreviewMode::Preview {
        set_flex_visible(tree, split, true, false);
    }
    match to {
        PreviewMode::Editor => set_pane_visible(tree, split, false, false),
        PreviewMode::Both => set_pane_visible(tree, split, true, false),
        PreviewMode::Preview => {
            set_pane_visible(tree, split, true, false);
            set_flex_visible(tree, split, false, false);
        }
    }
    tree.set_needs_layout();
}

/// A previewed tab's header, while it shows (D-1112): the switcher's
/// pressed mode and its Editor and Preview icon (beside or below), and
/// the info line, written again when the text changed.
fn sync_header(tree: &mut WidgetTree, editor: WidgetId, path: &Path, p: &mut Preview) {
    use oxide_ui::kit::widgets::{IconBar, Label, TableModel};
    let h = &mut p.header;
    if h.shown != Some((p.mode, p.below)) {
        h.shown = Some((p.mode, p.below));
        if let Some(bar) = tree.get_mut_quiet::<IconBar>(h.switcher) {
            let both = if p.below {
                oxide_ui::icons::editor_preview_vertical()
            } else {
                oxide_ui::icons::editor_preview()
            };
            let icons = [
                oxide_ui::icons::editor_only(),
                both,
                oxide_ui::icons::preview_only(),
            ];
            let mut dirty = Vec::new();
            for (i, (icon, title)) in icons.into_iter().zip(&p.titles).enumerate() {
                dirty.extend(bar.set_icon(
                    i,
                    icon.clone(),
                    &oxide_ui::i18n::tr_owned(title.to_string()),
                ));
                dirty.extend(bar.set_on(i, PreviewMode::ALL[i] == p.mode));
            }
            for r in dirty {
                tree.invalidate(r);
            }
        }
    }
    let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
        return;
    };
    // A table's shape, as its view reads it (after the text, so its own
    // part of the key).
    let shape = match &p.content {
        PreviewContent::Table { model, .. } => {
            let m = model.borrow();
            Some((m.rows(), m.columns()))
        }
        _ => None,
    };
    let key = (e.buffer.version(), shape);
    if h.version == Some(key) {
        return;
    }
    h.version = Some(key);
    let lines = e.buffer.line_count();
    let text = e.buffer.text();
    let mut parts = Vec::new();
    if let Some(describe) = h.describe {
        let own = describe(path, &text);
        if !own.is_empty() {
            parts.push(own);
        }
    }
    if let Some((rows, columns)) = shape.filter(|s| s.1 > 0) {
        parts.push(format!(
            "{} \u{d7} {}",
            crate::language::counted(rows, "row", "rows"),
            crate::language::counted(columns, "column", "columns")
        ));
    }
    parts.push(crate::language::counted(lines, "line", "lines"));
    parts.push(crate::viewers::bytes_text(text.len() as u64));
    let info = parts.join(" \u{b7} ");
    if let Some(l) = tree.get_mut::<Label>(h.info)
        && l.text() != info
    {
        l.set_text(info);
        let f = tree.frame(h.info);
        tree.invalidate(f);
    }
}

impl EditorArea {
    /// Build the area (not yet attached to a parent).
    pub fn new(tree: &mut WidgetTree) -> Self {
        let requests: Rc<RefCell<Vec<TabRequest>>> = Rc::default();
        // Shares its row or column with the other groups equally; the
        // switcher is placed against it (positioned).
        let container = tree.add(
            Panel::new(Style {
                position: oxide_ui::kit::taffy::Position::Relative,
                flex_direction: FlexDirection::Column,
                flex_grow: 1.0,
                flex_basis: Dimension::length(0.0),
                min_size: oxide_ui::kit::taffy::Size {
                    width: LengthPercentageAuto::length(0.0),
                    height: LengthPercentageAuto::length(0.0),
                },
                ..Default::default()
            })
            .background(theme::BG)
            .island(theme::metrics().island_radius, theme::SHELL),
        );
        let (sel, close, menu, all, drag) = (
            requests.clone(),
            requests.clone(),
            requests.clone(),
            requests.clone(),
            requests.clone(),
        );
        let tab_bar = tree.add_child(
            container,
            TabBar::new()
                .on_select(move |_, i| sel.borrow_mut().push(TabRequest::Select(i)))
                .on_close(move |_, i| close.borrow_mut().push(TabRequest::Close(i)))
                .on_menu(move |_, i, pos| menu.borrow_mut().push(TabRequest::Menu(i, pos)))
                .on_close_all(move |_| all.borrow_mut().push(TabRequest::CloseAll))
                .on_close_others({
                    let r = requests.clone();
                    move |_, i| r.borrow_mut().push(TabRequest::CloseOthers(i))
                })
                .on_drag(move |_, d| drag.borrow_mut().push(TabRequest::Drag(d))),
        );
        tree.set_hidden(tab_bar, true);
        let deck = tree.add_child(container, Panel::new(fill_column()));
        // The editor's breadcrumbs (S23), hidden until asked for.
        let crumb_clicks: Rc<RefCell<Vec<usize>>> = Rc::default();
        let crumb_bar = tree.add_child(
            deck,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                flex_shrink: 0.0,
                size: oxide_ui::kit::taffy::Size {
                    width: Dimension::percent(1.0),
                    height: Dimension::length(CRUMB_BAR),
                },
                padding: oxide_ui::kit::taffy::Rect {
                    left: oxide_ui::kit::taffy::LengthPercentage::length(6.0),
                    right: oxide_ui::kit::taffy::LengthPercentage::length(6.0),
                    top: oxide_ui::kit::taffy::LengthPercentage::length(2.0),
                    bottom: oxide_ui::kit::taffy::LengthPercentage::length(2.0),
                },
                ..Default::default()
            })
            .background(theme::BG)
            .labeled("Breadcrumbs"),
        );
        let crumbs = tree.add_child(
            crumb_bar,
            crate::breadcrumbs::Breadcrumbs::new(crumb_clicks.clone()),
        );
        tree.set_hidden(crumb_bar, true);
        let empty = tree.add_child(
            deck,
            oxide_ui::kit::widgets::Label::new("Open a file from the Project tool window (⌘1)")
                .color(theme::TEXT_MUTED)
                .with_style(Style {
                    margin: oxide_ui::kit::taffy::Rect {
                        left: LengthPercentageAuto::auto(),
                        right: LengthPercentageAuto::auto(),
                        top: LengthPercentageAuto::auto(),
                        bottom: LengthPercentageAuto::auto(),
                    },
                    ..Default::default()
                }),
        );
        Self {
            container,
            tab_bar,
            deck,
            empty,
            leaving: None,
            docs: Vec::new(),
            selected: None,
            requests,
            icons: Rc::default(),
            previews: Rc::default(),
            toolbar_exts: Rc::default(),
            preview_look: None,
            toolbar_clicks: Rc::default(),
            preview_links: Rc::default(),
            tables: Rc::default(),
            shaders: Rc::default(),
            table_menus: Rc::default(),
            outlines: Rc::default(),
            outline_menus: Rc::default(),
            live: Rc::default(),
            colors: Rc::default(),
            ignored: Rc::default(),
            tints: Rc::default(),
            closed: Rc::default(),
            tab_options: TabOptions::default(),
            crumb_bar,
            crumbs,
            crumb_clicks,
            crumbs_place: None,
        }
    }

    /// Whether the editor's breadcrumbs are above it.
    pub fn crumbs_at_top(&self) -> bool {
        self.crumbs_place == Some(true)
    }

    /// The editor's breadcrumbs above it, below it, or none (S23).
    pub fn set_crumbs_place(&mut self, tree: &mut WidgetTree, place: Option<bool>) {
        if place == self.crumbs_place {
            return;
        }
        self.crumbs_place = place;
        self.place_crumbs(tree);
        tree.set_needs_layout();
        let f = tree.frame(self.container);
        tree.invalidate(f);
    }

    /// Keep the breadcrumbs first or last in the deck (tabs added after
    /// them go in after), shown while there's a tab.
    fn place_crumbs(&mut self, tree: &mut WidgetTree) {
        let Some(top) = self.crumbs_place else {
            if !tree.is_hidden(self.crumb_bar) {
                tree.set_hidden(self.crumb_bar, true);
            }
            return;
        };
        let children = tree.children(self.deck);
        let n = children.len();
        let at = children.iter().position(|c| *c == self.crumb_bar);
        let want = if top { 0 } else { n.saturating_sub(1) };
        if at != Some(want) {
            tree.detach(self.crumb_bar);
            let n = tree.children(self.deck).len();
            tree.insert_at(self.deck, if top { 0 } else { n }, self.crumb_bar);
            tree.set_needs_layout();
        }
        let hide = self.docs.is_empty();
        if tree.is_hidden(self.crumb_bar) != hide {
            tree.set_hidden(self.crumb_bar, hide);
            tree.set_needs_layout();
        }
    }

    /// Apply the Editor Tabs settings (S23): the bar's side and layout,
    /// its close buttons, and the order of tabs if sorted.
    pub fn set_tab_options(&mut self, tree: &mut WidgetTree, o: TabOptions) {
        use oxide_ui::kit::widgets::TabPlacement as P;
        if o == self.tab_options {
            return;
        }
        let sort = o.sort && !self.tab_options.sort;
        self.tab_options = o;
        let placement = o.placement.unwrap_or(P::Top);
        if let Some(b) = tree.get_mut_quiet::<TabBar>(self.tab_bar) {
            b.set_arrangement(placement, o.overflow, o.close_button);
        }
        let _ = tree.get_mut::<TabBar>(self.tab_bar);
        // The bar before the tabs' content (top, left) or after.
        let row = matches!(placement, P::Left | P::Right);
        if let Some(p) = tree.get_mut::<Panel>(self.container) {
            p.style.flex_direction = if row {
                FlexDirection::Row
            } else {
                FlexDirection::Column
            };
        }
        tree.detach(self.tab_bar);
        let at = if matches!(placement, P::Top | P::Left) {
            0
        } else {
            tree.children(self.container).len()
        };
        tree.insert_at(self.container, at, self.tab_bar);
        if sort {
            self.sort_tabs(tree);
        }
        self.refresh_tabs(tree);
        tree.set_needs_layout();
        let f = tree.frame(self.container);
        tree.invalidate(f);
    }

    /// Where a new tab goes (S23): in its name's place when sorted, at the
    /// end, or after the current tab.
    fn new_tab_index(&self, path: &Path) -> usize {
        if self.tab_options.sort {
            let key = sort_key(path);
            return self
                .docs
                .iter()
                .position(|d| sort_key(&d.path) > key)
                .unwrap_or(self.docs.len());
        }
        match self.selected {
            Some(s) if !self.tab_options.new_at_end => (s + 1).min(self.docs.len()),
            _ => self.docs.len(),
        }
    }

    /// The tabs in their names' order, the current one kept current.
    pub fn sort_tabs(&mut self, tree: &mut WidgetTree) {
        let current = self
            .selected
            .and_then(|i| self.docs.get(i))
            .map(|d| d.editor);
        self.docs.sort_by_key(|d| sort_key(&d.path));
        self.selected = current.and_then(|e| self.docs.iter().position(|d| d.editor == e));
        self.refresh_tabs(tree);
    }

    pub fn active(&self) -> Option<&Document> {
        self.selected.and_then(|i| self.docs.get(i))
    }

    pub fn position(&self, path: &Path) -> Option<usize> {
        self.docs.iter().position(|d| d.path == path)
    }

    /// Open `path` (or select it if already open). Returns its index.
    pub fn open(
        &mut self,
        tree: &mut WidgetTree,
        path: &Path,
        highlighter: Highlighter,
    ) -> std::io::Result<usize> {
        if let Some(i) = self.position(path) {
            // Opened the ordinary way: a preview is kept (D-587).
            if std::mem::take(&mut self.docs[i].previewing) {
                self.refresh_tabs(tree);
            }
            self.select(tree, i);
            return Ok(i);
        }
        // `\n` line ends in memory; the file's own on saving (D-146).
        let (text, format) = oxide_text::read_text(path)?;
        let mut view = EditorView::new(&text, Some(path.to_path_buf()), highlighter);
        view.buffer.set_format(format);
        // Language servers and the syntax layer read its edits (D-076/77).
        view.buffer.track_changes();
        // What's on disk, for telling our own saves from other apps' (the
        // file watcher, D-117).
        view.buffer.mark_saved();
        Ok(self.add_view(tree, path, view))
    }

    /// Add `view` (e.g. another view of a document open in another group)
    /// as a tab and select it. Returns its index.
    pub fn add_view(&mut self, tree: &mut WidgetTree, path: &Path, view: EditorView) -> usize {
        self.finish_leaving(tree);
        let ext = crate::language::file_ext(path);
        let ext = ext.as_deref().unwrap_or("");
        // Live previews (a profile's) aren't in the tab: they go to the
        // Preview tool window from the gutter (D-352).
        let saved_as = view.buffer.format().encoding.extensions();
        let kind = self
            .shaders
            .iter()
            .find(|s| s.extensions.iter().any(|x| x.eq_ignore_ascii_case(ext)))
            .map(|s| PaneKind::Shader(s.clone()))
            .or_else(|| {
                self.tables
                    .iter()
                    .find(|t| t.extensions.iter().any(|x| x.eq_ignore_ascii_case(ext)))
                    .map(|t| PaneKind::Table(t.clone(), ext.to_string(), self.table_menus.clone()))
            })
            // Its files by extension, and any file in a binary format of
            // theirs.
            .or_else(|| {
                self.outlines
                    .iter()
                    .find(|o| {
                        let own = |x: &&str| x.eq_ignore_ascii_case(ext) || saved_as.contains(x);
                        o.extensions.iter().any(own)
                    })
                    .map(|o| PaneKind::Outline(o.clone(), self.outline_menus.clone()))
            })
            .or_else(|| {
                self.previews
                    .iter()
                    .find(|p| p.extensions.iter().any(|x| x.eq_ignore_ascii_case(ext)))
                    .map(|p| {
                        PaneKind::Markup(
                            Rc::new(p.clone()),
                            path.parent().map(Path::to_path_buf).unwrap_or_default(),
                            self.preview_links.clone(),
                        )
                    })
            });
        let toolbar_file = self
            .toolbar_exts
            .iter()
            .any(|x| x.eq_ignore_ascii_case(ext));
        let (editor, host, preview, toolbar) = match kind {
            Some(kind) => {
                let (editor, host, mut preview) = previewed(tree, self.deck, view, kind);
                apply_look(tree, &mut preview, self.preview_look.as_ref());
                (editor, Some(host), Some(preview), None)
            }
            // The language's toolbar at the top of the editor's frame
            // (D-832): a column of the toolbar, then the editor, which
            // scrolls under it, never it.
            None if toolbar_file => {
                let editor = tree.add(view);
                let toolbar = tree.add(crate::editor_toolbar::EditorToolbar::new(
                    editor,
                    self.toolbar_clicks.clone(),
                ));
                let host = tree.add_child(self.deck, Panel::new(fill_column()));
                tree.append(host, toolbar);
                tree.append(host, editor);
                (editor, Some(host), None, Some(toolbar))
            }
            None => (tree.add_child(self.deck, view), None, None, None),
        };
        let i = self.new_tab_index(path);
        self.selected = self.selected.map(|s| if s >= i { s + 1 } else { s });
        self.docs.insert(
            i,
            Document {
                path: path.to_path_buf(),
                editor,
                host,
                preview,
                toolbar,
                icon: None,
                working: false,
                needs_input: false,
                pinned: false,
                previewing: false,
            },
        );
        self.refresh_tabs(tree);
        self.select(tree, i);
        i
    }

    /// Add `widget` (built elsewhere, e.g. a diff) as a tab titled by
    /// `path`'s file name, and select it. Returns its index.
    pub fn add_widget(&mut self, tree: &mut WidgetTree, path: &Path, widget: WidgetId) -> usize {
        self.finish_leaving(tree);
        let n = tree.children(self.deck).len();
        tree.insert_at(self.deck, n, widget);
        let i = self.new_tab_index(path);
        self.selected = self.selected.map(|s| if s >= i { s + 1 } else { s });
        self.docs.insert(
            i,
            Document {
                path: path.to_path_buf(),
                editor: widget,
                host: None,
                preview: None,
                toolbar: None,
                icon: None,
                working: false,
                needs_input: false,
                pinned: false,
                previewing: false,
            },
        );
        self.refresh_tabs(tree);
        self.select(tree, i);
        i
    }

    /// Add `widget` as a tab titled by `path`'s file name behind the one
    /// shown: the selection and the focus stay where they are (with no
    /// tab shown, it's shown, the focus still left). Returns its index.
    pub fn add_widget_behind(
        &mut self,
        tree: &mut WidgetTree,
        path: &Path,
        widget: WidgetId,
    ) -> usize {
        self.finish_leaving(tree);
        if self.selected.is_none() {
            let focus = tree.focused();
            let i = self.add_widget(tree, path, widget);
            tree.set_focus(focus);
            return i;
        }
        let n = tree.children(self.deck).len();
        tree.insert_at(self.deck, n, widget);
        tree.set_hidden(widget, true);
        let i = self.new_tab_index(path);
        self.selected = self.selected.map(|s| if s >= i { s + 1 } else { s });
        self.docs.insert(
            i,
            Document {
                path: path.to_path_buf(),
                editor: widget,
                host: None,
                preview: None,
                toolbar: None,
                icon: None,
                working: false,
                needs_input: false,
                pinned: false,
                previewing: false,
            },
        );
        self.refresh_tabs(tree);
        i
    }

    /// Take tab `i` out (not closed: its widget kept, detached) to put in
    /// another group (D-340). Selects a neighbour.
    pub fn take(&mut self, tree: &mut WidgetTree, i: usize) -> Option<Document> {
        if i >= self.docs.len() {
            return None;
        }
        let doc = self.docs.remove(i);
        let shown = doc.host.unwrap_or(doc.editor);
        tree.detach(shown);
        tree.set_hidden(shown, false);
        self.refresh_tabs(tree);
        let next = match self.selected {
            Some(s) if s > i => Some(s - 1),
            Some(s) if s == i => (!self.docs.is_empty()).then(|| i.min(self.docs.len() - 1)),
            other => other.or((!self.docs.is_empty()).then_some(0)),
        };
        self.selected = None;
        match next {
            Some(n) => self.select(tree, n),
            None => tree.set_hidden(self.empty, false),
        }
        Some(doc)
    }

    /// Put a tab taken from another group (`take`) here, and select it.
    pub fn put(&mut self, tree: &mut WidgetTree, doc: Document) -> usize {
        let end = self.docs.len();
        self.put_at(tree, doc, end)
    }

    /// Put a tab taken from another group at `at` among the tabs (a tab
    /// dropped there, D-344), and select it.
    pub fn put_at(&mut self, tree: &mut WidgetTree, doc: Document, at: usize) -> usize {
        self.finish_leaving(tree);
        let n = tree.children(self.deck).len();
        tree.insert_at(self.deck, n, doc.host.unwrap_or(doc.editor));
        let i = at.min(self.docs.len());
        self.docs.insert(i, doc);
        self.selected = self.selected.map(|s| if s >= i { s + 1 } else { s });
        self.refresh_tabs(tree);
        self.select(tree, i);
        i
    }

    /// Move tab `from` to `to` (dragged within the bar, D-344).
    pub fn move_doc(&mut self, tree: &mut WidgetTree, from: usize, to: usize) {
        if from >= self.docs.len() || to >= self.docs.len() || from == to {
            return;
        }
        let selected = move_tab(&mut self.docs, Some(from), from, to);
        self.refresh_tabs(tree);
        self.selected = None;
        if let Some(s) = selected {
            self.select(tree, s);
        }
    }

    /// Where a tab dropped would go (D-344), as the bar shows it.
    pub fn set_drop_slot(&self, tree: &mut WidgetTree, slot: Option<(usize, f32)>) {
        if let Some(b) = tree.get_mut_quiet::<TabBar>(self.tab_bar) {
            let r = b.set_drop_slot(slot);
            tree.invalidate(r);
        }
    }

    /// The close-all button at the tab bar's right: shown while there are
    /// several groups (D-344).
    pub fn show_close_all(&self, tree: &mut WidgetTree, shown: bool) {
        if let Some(b) = tree.get_mut_quiet::<TabBar>(self.tab_bar)
            && b.shows_close_all() != shown
        {
            let r = b.set_close_all(shown);
            tree.invalidate(r);
        }
    }

    /// Hide the empty group's hint (the group sliding out, D-340).
    pub fn hide_placeholder(&self, tree: &mut WidgetTree) {
        tree.set_hidden(self.empty, true);
    }

    /// The last tab closed and the group stays: its view and tab go, the
    /// hint shows (D-344). A group that went keeps them while it slides.
    pub fn finish_leaving(&mut self, tree: &mut WidgetTree) {
        let Some(w) = self.leaving.take() else {
            return;
        };
        tree.remove(w);
        self.selected = None;
        self.refresh_tabs(tree);
        if self.docs.is_empty() {
            tree.set_hidden(self.empty, false);
        }
        tree.set_needs_layout();
    }

    /// Each frame: previews follow their view menus and their texts
    /// (D-316), rendered again only when the text changed while shown.
    /// Shader previews' errors that changed come back, by editor (D-555).
    #[allow(clippy::too_many_arguments)]
    pub fn sync_previews(
        &mut self,
        tree: &mut WidgetTree,
        styler: &oxide_ui::kit::widgets::CodeStyler,
        diagrams: Option<&oxide_ui::kit::widgets::DiagramRenderer>,
        wake: Option<&crate::shader_pane::Wake>,
        scale: f32,
        setting: &dyn Fn(&str) -> bool,
        table_options: &dyn Fn(&Path) -> String,
    ) -> Vec<(WidgetId, Vec<oxide_render::shader_preview::CompileError>)> {
        let mut errors = Vec::new();
        for d in &mut self.docs {
            let (Some(p), Some(host)) = (d.preview.as_mut(), d.host) else {
                continue;
            };
            // Its header's switcher clicked: shown so (D-1112).
            if let Some(i) = p.header.clicked.take() {
                p.asked.set(PreviewMode::ALL.get(i).copied());
            }
            let width = tree.frame(host).w;
            if !p.sized && width > 0.0 {
                p.sized = true;
                oxide_ui::kit::widgets::set_pane_size(tree, p.split, (width / 2.0).round());
            }
            if let Some(mode) = p.asked.take()
                && mode != p.mode
            {
                apply_mode(tree, p.split, p.mode, mode);
                p.mode = mode;
                if mode == PreviewMode::Editor {
                    tree.set_focus(Some(d.editor));
                }
            }
            let visible = !tree.is_hidden(host);
            if visible {
                sync_header(tree, d.editor, &d.path, p);
            }
            let shown = p.mode != PreviewMode::Editor && visible;
            if let PreviewContent::Table { .. } = &p.content {
                let opts = table_options(&d.path);
                sync_table(tree, d.editor, &mut p.content, &opts, wake);
                continue;
            }
            if let PreviewContent::Outline(o) = &mut p.content {
                o.sync(tree, d.editor, shown, wake);
                continue;
            }
            if let PreviewContent::Shader(s) = &mut p.content {
                // Its toolbar's right margin (D-1080; nothing floats over
                // it since D-1112).
                s.reserve_right(tree, 10.0);
                if let Some(e) = s.sync(tree, d.editor, &d.path, shown, wake, scale) {
                    errors.push((d.editor, e));
                }
                continue;
            }
            let PreviewContent::Markup {
                view,
                version: version_seen,
                to_markup,
                scroll,
                page,
                images,
                contribution,
                synced,
            } = &mut p.content
            else {
                continue;
            };
            let (view, to_markup) = (*view, *to_markup);
            if images.wake.borrow().is_none()
                && let Some(w) = wake
            {
                *images.wake.borrow_mut() = Some(w.clone());
            }
            // Images loaded since: taken in without parsing the text
            // again; only their own rects painted when they fit their
            // placeholders, else laid out again (D-768).
            if images.take_done() {
                let arrived = tree
                    .get_mut_quiet::<oxide_ui::kit::widgets::DocPopup>(view)
                    .map(|d| d.images_arrived());
                match arrived {
                    Some(oxide_ui::kit::widgets::ImagesArrived::Repaint(rects)) => {
                        let (f, clip) = (tree.frame(view), tree.frame(*scroll));
                        for r in rects {
                            let r = oxide_render::Rect::new(f.x + r.x, f.y + r.y, r.w, r.h)
                                .intersect(&clip);
                            if r.w > 0.0 && r.h > 0.0 {
                                tree.invalidate(r);
                            }
                        }
                    }
                    Some(oxide_ui::kit::widgets::ImagesArrived::Relayout) => {
                        let _ = tree.get_mut::<oxide_ui::kit::widgets::DocPopup>(view);
                    }
                    _ => {}
                }
            }
            if !shown {
                continue;
            }
            // Level with the editor (D-673): the source at the editor's
            // top at the preview's top, once laid out. Both sides are
            // measured continuously (D-1093): the editor in rows (a
            // wrapped line's, a fold's, hints' included), the preview
            // between its blocks' tops, so the preview moves at a steady
            // speed across each block rather than sawing back and forth
            // through a wrapped paragraph or leaping on a long line.
            let sync = p.mode == PreviewMode::Both && contribution.sync_scroll.is_some_and(setting);
            let anchors = if sync {
                tree.get_mut_quiet::<oxide_ui::kit::widgets::DocPopup>(view)
                    .map(|v| v.source_anchors())
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            let base = tree.frame(view).y - tree.frame(*page).y;
            let wanted = (!anchors.is_empty())
                .then(|| tree.get_mut_quiet::<EditorView>(d.editor))
                .flatten()
                .map(|e| {
                    let key = (
                        e.scroll_y.to_bits(),
                        e.buffer.version(),
                        anchors.last().map_or(0, |a| a.1.to_bits()),
                    );
                    (key, preview_offset(e, &anchors, base))
                });
            if let Some((key, offset)) = wanted
                && *synced != Some(key)
                && *version_seen == Some(key.1)
            {
                // Scrolled as a gesture would scroll it: what's drawn
                // moved, only what comes into view painted (D-688).
                if tree
                    .get_mut_quiet::<oxide_ui::kit::widgets::ScrollView>(*scroll)
                    .is_some_and(|sv| (sv.offset().1 - offset).abs() >= 0.5)
                {
                    oxide_ui::kit::widgets::ScrollView::scroll_to_y(
                        tree,
                        *scroll,
                        (offset * scale).round() / scale,
                    );
                }
                *synced = Some(key);
            }
            let Some(e) = tree.get_mut_quiet::<EditorView>(d.editor) else {
                continue;
            };
            let version = e.buffer.version();
            if *version_seen == Some(version) {
                continue;
            }
            *version_seen = Some(version);
            let markup = to_markup(&e.buffer.text());
            if let Some(v) = tree.get_mut::<oxide_ui::kit::widgets::DocPopup>(view) {
                // Code blocks coloured by their language, diagrams drawn
                // (D-384).
                v.set_diagrams(diagrams.cloned());
                v.set_markdown(&markup, Some(styler));
            }
            tree.set_needs_layout();
        }
        errors
    }

    /// Show `path`'s preview alone, if it has one (S21: a diagram's page).
    pub fn show_preview_only(&mut self, path: &Path) {
        if let Some(p) = self
            .docs
            .iter()
            .find(|d| d.path == path)
            .and_then(|d| d.preview.as_ref())
        {
            p.asked.set(Some(PreviewMode::Preview));
        }
    }

    /// The links clicked in previews since the last call (D-672): a
    /// document's own `#section` scrolls its preview there; the others
    /// are what the workbench opens.
    pub fn take_preview_links(&mut self, tree: &mut WidgetTree) -> Vec<PreviewLink> {
        let clicked: Vec<(WidgetId, String)> = self.preview_links.borrow_mut().drain(..).collect();
        let mut out = Vec::new();
        for (view, url) in clicked {
            let Some(d) = self.docs.iter().find(|d| {
                matches!(&d.preview, Some(Preview { content: PreviewContent::Markup { view: v, .. }, .. }) if *v == view)
            }) else {
                continue;
            };
            let Some(Preview {
                content:
                    PreviewContent::Markup {
                        scroll,
                        page,
                        contribution,
                        ..
                    },
                ..
            }) = &d.preview
            else {
                continue;
            };
            let dir = d.path.parent().map(Path::to_path_buf).unwrap_or_default();
            let anchor = url.split_once('#').map(|(_, a)| percent_decode(a));
            match local_target(&dir, &url) {
                None if url.starts_with('#') => {
                    let a = anchor.unwrap_or_default();
                    let top = tree
                        .get_mut_quiet::<oxide_ui::kit::widgets::DocPopup>(view)
                        .and_then(|v| v.heading_top(&a));
                    if let Some(top) = top {
                        let y = tree.frame(view).y - tree.frame(*page).y + top - 16.0;
                        if let Some(sv) =
                            tree.get_mut::<oxide_ui::kit::widgets::ScrollView>(*scroll)
                        {
                            sv.set_offset_y(y.max(0.0));
                        }
                        let f = tree.frame(*scroll);
                        tree.invalidate(f);
                    }
                }
                None => out.push(PreviewLink::Url(url)),
                Some(path) => {
                    // A heading in it: its line, as its language finds it.
                    let line = anchor.filter(|a| !a.is_empty()).and_then(|a| {
                        let find = contribution.anchor_line?;
                        let text = std::fs::read_to_string(&path).ok()?;
                        find(&text, &a).map(|l| l as u32)
                    });
                    out.push(PreviewLink::File(path, line));
                }
            }
        }
        out
    }

    /// Woken: shader previews with news ask for a frame (D-558).
    pub fn wake_previews(&self, tree: &mut WidgetTree) {
        for d in &self.docs {
            if let Some(Preview {
                content: PreviewContent::Shader(s),
                ..
            }) = &d.preview
            {
                s.woken(tree);
            }
        }
    }

    /// Render every preview again on its next sync (the theme changed:
    /// diagrams carry its colours, D-384).
    pub fn refresh_previews(&mut self) {
        for d in &mut self.docs {
            if let Some(p) = d.preview.as_mut()
                && let PreviewContent::Markup { version, .. } = &mut p.content
            {
                *version = None;
            }
        }
    }

    /// Every preview's look and layout (S25), and those opened later.
    pub fn set_preview_look(
        &mut self,
        tree: &mut WidgetTree,
        look: &oxide_ui::kit::widgets::DocLook,
        axis: oxide_ui::kit::widgets::Axis,
        background: Option<oxide_render::Color>,
    ) {
        self.preview_look = Some((look.clone(), axis, background));
        for d in &mut self.docs {
            if let Some(p) = &mut d.preview {
                apply_look(tree, p, self.preview_look.as_ref());
            }
        }
    }

    pub fn contains(&self, editor: WidgetId) -> bool {
        self.docs.iter().any(|d| d.editor == editor)
    }

    /// Show document `i`, hide the others, and focus its editor.
    pub fn select(&mut self, tree: &mut WidgetTree, i: usize) {
        if i >= self.docs.len() {
            return;
        }
        for (j, d) in self.docs.iter().enumerate() {
            tree.set_hidden(d.host.unwrap_or(d.editor), j != i);
        }
        tree.set_hidden(self.empty, true);
        self.selected = Some(i);
        if let Some(bar) = tree.get_mut_quiet::<TabBar>(self.tab_bar) {
            let rects = bar.set_selected(Some(i));
            for r in rects {
                tree.invalidate(r);
            }
        }
        tree.set_focus(Some(self.docs[i].editor));
    }

    /// Open `path` as the preview (D-587): in the preview tab, replacing
    /// the file previewed before; a file already open is selected.
    pub fn open_preview(
        &mut self,
        tree: &mut WidgetTree,
        path: &Path,
        highlighter: Highlighter,
    ) -> std::io::Result<usize> {
        if let Some(i) = self.position(path) {
            self.select(tree, i);
            return Ok(i);
        }
        let old = self.docs.iter().position(|d| d.previewing);
        if let Some(o) = old {
            self.close_doc(tree, o, false);
        }
        let i = self.open(tree, path, highlighter)?;
        self.docs[i].previewing = true;
        let i = match old {
            Some(o) if o < i => {
                self.move_doc(tree, i, o);
                o
            }
            _ => i,
        };
        self.refresh_tabs(tree);
        Ok(i)
    }

    /// Pin or unpin tab `i` (D-587): pinned tabs stay together at the left
    /// (it goes after the others pinned, or first after them unpinned),
    /// and a preview pinned is kept. Returns where it is now.
    pub fn set_pinned(&mut self, tree: &mut WidgetTree, i: usize, pinned: bool) -> usize {
        let Some(d) = self.docs.get_mut(i) else {
            return i;
        };
        d.pinned = pinned;
        d.previewing = false;
        let others = self
            .docs
            .iter()
            .enumerate()
            .filter(|(j, d)| *j != i && d.pinned)
            .count();
        let to = others.min(self.docs.len() - 1);
        if to != i {
            self.move_doc(tree, i, to);
        }
        self.refresh_tabs(tree);
        to
    }

    /// Close document `i`, saving it first (IntelliJ autosaves; closing
    /// never loses edits). Selects a neighbour. Reopen Closed Tab can
    /// bring it back.
    pub fn close(&mut self, tree: &mut WidgetTree, i: usize) {
        self.close_doc(tree, i, true);
    }

    fn close_doc(&mut self, tree: &mut WidgetTree, i: usize, remember: bool) {
        if i >= self.docs.len() {
            return;
        }
        let doc = self.docs.remove(i);
        if remember && let Some(e) = tree.get_mut_quiet::<EditorView>(doc.editor) {
            let at = e.buffer.utf16_position(e.buffer.caret());
            let mut closed = self.closed.borrow_mut();
            closed.retain(|(p, _)| *p != doc.path);
            closed.push((doc.path.clone(), at));
            if closed.len() > CLOSED_MAX {
                closed.remove(0);
            }
        }
        if let Some(e) = tree.get_mut_quiet::<EditorView>(doc.editor)
            && e.is_dirty()
        {
            e.save();
        }
        let shown = doc.host.unwrap_or(doc.editor);
        if self.docs.is_empty() {
            // Kept, with its tab, until the next frame (D-344).
            self.finish_leaving(tree);
            self.leaving = Some(shown);
            self.selected = None;
            return;
        }
        tree.remove(shown);
        self.refresh_tabs(tree);
        {
            let next = match self.selected {
                Some(s) if s > i => s - 1,
                Some(s) if s == i => i.min(self.docs.len() - 1),
                Some(s) => s,
                None => 0,
            };
            self.selected = None;
            self.select(tree, next);
        }
    }

    /// Select the next (or previous) tab, wrapping around.
    pub fn cycle(&mut self, tree: &mut WidgetTree, forward: bool) {
        let n = self.docs.len();
        if n == 0 {
            return;
        }
        let s = self.selected.unwrap_or(0);
        let next = if forward {
            (s + 1) % n
        } else {
            (s + n - 1) % n
        };
        self.select(tree, next);
    }

    /// Rebuild the tab list (after open/close).
    pub fn refresh_tabs(&mut self, tree: &mut WidgetTree) {
        self.place_crumbs(tree);
        let items = self.tab_items(tree);
        // No tab bar (S23), or none while there are no tabs.
        tree.set_hidden(
            self.tab_bar,
            items.is_empty() || self.tab_options.placement.is_none(),
        );
        if let Some(bar) = tree.get_mut_quiet::<TabBar>(self.tab_bar) {
            let r = bar.set_tabs(items, self.selected);
            tree.invalidate(r);
        }
    }

    pub(crate) fn tab_items(&self, tree: &mut WidgetTree) -> Vec<TabItem> {
        // Same-named files get their parent folder appended, like IntelliJ.
        let name = |p: &Path| {
            p.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        self.docs
            .iter()
            .map(|d| {
                let mut title = name(&d.path);
                if self.docs.iter().filter(|o| name(&o.path) == title).count() > 1
                    && let Some(parent) = d.path.parent().and_then(|p| p.file_name())
                {
                    title = format!("{title} — {}", parent.to_string_lossy());
                }
                let modified = tree
                    .get_mut_quiet::<EditorView>(d.editor)
                    .is_some_and(|e| e.is_dirty());
                let icon = d
                    .icon
                    .clone()
                    .unwrap_or_else(|| crate::language::icon_for_path(&self.icons, &d.path));
                TabItem {
                    title,
                    modified,
                    icon: Some(icon),
                    working: d.working,
                    needs_input: d.needs_input,
                    color: self.colors.borrow().get(&d.path).copied().or_else(|| {
                        self.ignored
                            .borrow()
                            .iter()
                            .any(|i| d.path.starts_with(i))
                            .then_some(oxide_ui::theme::VCS_IGNORED.into())
                    }),
                    tooltip: Some(shown_path(&d.path)),
                    fixed: false,
                    pinned: d.pinned,
                    preview: d.previewing,
                    tint: self.tints.borrow().get(&d.path).copied(),
                    badge: None,
                }
            })
            .collect()
    }

    /// Each frame: keep the tabs' modified dots current (repaints only a
    /// tab whose state changed).
    pub fn sync_modified(&mut self, tree: &mut WidgetTree) {
        // A preview edited is kept (D-587).
        for d in self.docs.iter_mut().filter(|d| d.previewing) {
            if tree
                .get_mut_quiet::<EditorView>(d.editor)
                .is_some_and(|e| e.buffer.can_undo())
            {
                d.previewing = false;
            }
        }
        let items = self.tab_items(tree);
        let mut damage = Vec::new();
        if let Some(bar) = tree.get_mut_quiet::<TabBar>(self.tab_bar) {
            for (i, item) in items.into_iter().enumerate() {
                let r = bar.set_tab(i, item);
                if r.w > 0.0 {
                    damage.push(r);
                }
            }
        }
        for r in damage {
            tree.invalidate(r);
        }
    }

    /// Files moved (D-248): each tab whose file `moved` gives a new path
    /// for shows it from there, its editor saving there; the tabs' titles
    /// follow. Its text, caret and undo stay.
    pub fn retarget(&mut self, tree: &mut WidgetTree, moved: &dyn Fn(&Path) -> Option<PathBuf>) {
        let mut changed = false;
        for d in &mut self.docs {
            if let Some(to) = moved(&d.path) {
                if let Some(e) = tree.get_mut_quiet::<EditorView>(d.editor) {
                    e.path = Some(to.clone());
                }
                d.path = to;
                changed = true;
            }
        }
        if changed {
            self.refresh_tabs(tree);
        }
    }

    /// Save the modified documents at or under `path`.
    pub fn save_under(&mut self, tree: &mut WidgetTree, path: &Path) {
        for d in self.docs.iter().filter(|d| d.path.starts_with(path)) {
            if let Some(e) = tree.get_mut_quiet::<EditorView>(d.editor)
                && e.is_dirty()
            {
                e.save();
            }
        }
    }

    /// Save every modified document (⌘S, Save All).
    pub fn save_all(&mut self, tree: &mut WidgetTree) {
        for d in &self.docs {
            if let Some(e) = tree.get_mut_quiet::<EditorView>(d.editor)
                && e.is_dirty()
            {
                let version = e.buffer.version();
                e.save();
                // Trailing spaces stripped (D-593): shown.
                if e.buffer.version() != version {
                    let f = tree.frame(d.editor);
                    tree.invalidate(f);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    fn no_styler() -> oxide_ui::kit::widgets::CodeStyler {
        std::rc::Rc::new(|_, _| Vec::new())
    }

    use super::*;
    use oxide_ui::kit::widgets::{DocPopup, is_flex_visible, is_pane_visible};

    fn plain(tree: &mut WidgetTree, p: &Preview) -> String {
        let PreviewContent::Markup { view, .. } = &p.content else {
            unreachable!("a Markdown preview")
        };
        tree.get_mut_quiet::<DocPopup>(*view).unwrap().plain_text()
    }

    /// The preview follows a soft-wrapped paragraph at a steady pace
    /// (D-1093): each of its rows moves it further, the same distance,
    /// where the row's fraction taken as the line's sawed it back and
    /// forth through the paragraph once a row.
    #[test]
    fn the_preview_scrolls_steadily_through_a_wrapped_paragraph() {
        let para = "word ".repeat(80); // 400 columns: rows at 80
        let text = format!("{para}\n\nnext\n");
        let mut e = EditorView::new(&text, None, Box::new(|_| Vec::new()));
        e.set_soft_wrap(true);
        let rows = e.row_of(2);
        assert!(rows >= 5, "the paragraph wraps: next on row {rows}");
        let next = text.find("next").unwrap();
        let anchors = [(0, 10.0), (next, 410.0), (usize::MAX, 430.0)];
        let line_h = e.line_height();
        let mut last = -1.0f32;
        let mut steps = Vec::new();
        for r in 0..=rows {
            e.scroll_y = r as f32 * line_h;
            let o = preview_offset(&e, &anchors, 0.0);
            assert!(o > last, "row {r}: {o} after {last}");
            if last >= 0.0 {
                steps.push(o - last);
            }
            last = o;
        }
        // Level with `next` on its row; equal steps on the way.
        assert!((last - 402.0).abs() < 0.01, "{last}");
        assert!(
            steps.iter().all(|s| (s - steps[0]).abs() < 0.01),
            "{steps:?}"
        );
        // Half a row is half a step, and the top is the top.
        e.scroll_y = 0.5 * line_h;
        let half = preview_offset(&e, &anchors, 0.0);
        assert!((half - steps[0] / 2.0).abs() < 0.01, "{half}");
        e.scroll_y = 0.0;
        assert_eq!(preview_offset(&e, &anchors, 0.0), 0.0);
    }

    /// A tab added behind (a session a phone started) leaves the tab
    /// shown and the focus where they were; with no tab shown, it's shown.
    #[test]
    fn a_tab_added_behind_leaves_the_one_shown() {
        use oxide_ui::kit::widgets::Label;
        let mut tree = WidgetTree::new();
        let mut area = EditorArea::new(&mut tree);
        let first = tree.add(Label::new("first"));
        let a = area.add_widget(&mut tree, Path::new("/p/First"), first);
        let focus = tree.focused();
        let second = tree.add(Label::new("second"));
        let b = area.add_widget_behind(&mut tree, Path::new("/p/Second"), second);
        assert_ne!(a, b);
        let shown = area.selected.map(|i| area.docs[i].editor);
        assert_eq!(shown, Some(first));
        assert!(tree.is_hidden(second));
        assert!(!tree.is_hidden(first));
        assert_eq!(tree.focused(), focus);

        let mut tree = WidgetTree::new();
        let mut area = EditorArea::new(&mut tree);
        let only = tree.add(Label::new("only"));
        area.add_widget_behind(&mut tree, Path::new("/p/Only"), only);
        assert_eq!(area.selected.map(|i| area.docs[i].editor), Some(only));
        assert_eq!(tree.focused(), None);
    }

    /// A table file (D-387): opens as text and a table; an edit in the
    /// table is one edit to the text, and typing in the text reads the
    /// table again.
    #[test]
    fn a_table_file_and_its_text_stay_in_step() {
        use crate::language::{TableContribution, TableText};
        use oxide_ui::kit::widgets::{TableModel, TableView};
        fn read(text: &str, _: &str, _: &str) -> TableText {
            let mut rows: Vec<Vec<String>> = text
                .lines()
                .map(|l| l.split(',').map(str::to_string).collect())
                .collect();
            let header = Some(rows.remove(0));
            TableText {
                header,
                rows,
                ..Default::default()
            }
        }
        fn write(t: &TableText, _: &str, _: &str, _: &str) -> String {
            t.header
                .iter()
                .chain(&t.rows)
                .map(|r| r.join(",") + "\n")
                .collect()
        }
        let mut tree = WidgetTree::new();
        let mut area = EditorArea::new(&mut tree);
        area.tables = Rc::new(vec![TableContribution {
            extensions: vec!["csv"],
            read,
            write,
            write_row: None,
            format: None,
        }]);
        let text = "name,age\nAda,36\nGrace,85\n";
        let path = Path::new("/p/a.csv");
        let e = EditorView::new(text, Some(path.into()), Box::new(|_| Vec::new()));
        let i = area.add_view(&mut tree, path, e);
        area.sync_previews(&mut tree, &no_styler(), None, None, 1.0, &|_| true, &|_| {
            String::new()
        });
        let editor = area.docs[i].editor;
        let Some(Preview {
            content: PreviewContent::Table { view, model, .. },
            mode,
            ..
        }) = &area.docs[i].preview
        else {
            panic!("a table pane");
        };
        let (view, model) = (*view, model.clone());
        assert_eq!(*mode, PreviewMode::Both);
        assert_eq!(model.borrow().header(1), "age");
        assert_eq!(model.borrow().cell(1, 0), "Grace");
        // The table edited: one edit to the text, undone whole.
        model.borrow_mut().set_cell(0, 1, "37");
        area.sync_previews(&mut tree, &no_styler(), None, None, 1.0, &|_| true, &|_| {
            String::new()
        });
        let e = tree.get_mut::<EditorView>(editor).unwrap();
        assert_eq!(e.buffer.text(), "name,age\nAda,37\nGrace,85\n");
        e.buffer.undo();
        assert_eq!(e.buffer.text(), text);
        area.sync_previews(&mut tree, &no_styler(), None, None, 1.0, &|_| true, &|_| {
            String::new()
        });
        assert_eq!(model.borrow().cell(0, 1), "36", "undo reaches the table");
        // Typing in the text: the table read again.
        let e = tree.get_mut::<EditorView>(editor).unwrap();
        let end = e.buffer.len_chars();
        e.buffer
            .apply_edits(vec![(end..end, "Alan,41\n".into())], end);
        area.sync_previews(&mut tree, &no_styler(), None, None, 1.0, &|_| true, &|_| {
            String::new()
        });
        assert_eq!(model.borrow().rows(), 3);
        // Through the view: a row inserted is written too.
        let t = tree.get_mut::<TableView>(view).unwrap();
        t.insert_row(true);
        area.sync_previews(&mut tree, &no_styler(), None, None, 1.0, &|_| true, &|_| {
            String::new()
        });
        let e = tree.get_mut::<EditorView>(editor).unwrap();
        assert_eq!(e.buffer.text().lines().count(), 5);
    }

    /// An outline file: its rows' changes are edits of the text, each its
    /// own step to undo; text it can't read leaves the rows, to look at.
    #[test]
    fn an_outline_and_its_text_stay_in_step() {
        use crate::language::{
            OutlineCell, OutlineCellEditor, OutlineChange, OutlineContribution, OutlineRow,
        };
        use oxide_ui::kit::widgets::{OutlineAct, OutlineTable};
        // `name=value` lines in a row of their own; an empty line is wrong.
        fn read(text: &str) -> Result<Vec<OutlineRow>, String> {
            let cell = |t: &str, editor| OutlineCell {
                text: t.into(),
                editor,
            };
            let row = |depth, name: &str, value: &str, editor| OutlineRow {
                depth,
                expandable: depth == 0,
                key: name.into(),
                cells: vec![cell(name, editor), cell(value, editor)],
            };
            let mut out = vec![row(0, "Root", "", OutlineCellEditor::Fixed)];
            for l in text.lines() {
                let (n, v) = l.split_once('=').ok_or("A line has no =")?;
                out.push(row(1, n, v, OutlineCellEditor::Text));
            }
            Ok(out)
        }
        fn act(text: &str, act: &OutlineAct) -> Result<OutlineChange, String> {
            let start = |row: usize| text.split_inclusive('\n').take(row - 1).map(str::len).sum();
            Ok(match act {
                OutlineAct::Set { row, text: new, .. } => {
                    let line: usize = start(*row);
                    let from = line + text[line..].find('=').unwrap() + 1;
                    let to = from + text[from..].find('\n').unwrap();
                    OutlineChange {
                        edits: vec![(from..to, new.clone())],
                        select: *row,
                    }
                }
                OutlineAct::Remove { row } => OutlineChange {
                    edits: vec![(start(*row)..start(row + 1), String::new())],
                    select: row - 1,
                },
                _ => return Err("No".into()),
            })
        }
        let mut tree = WidgetTree::new();
        let mut area = EditorArea::new(&mut tree);
        area.outlines = Rc::new(vec![OutlineContribution {
            extensions: vec!["pairs"],
            title: "Pairs",
            columns: vec!["Name", "Value"],
            read,
            text: |t, row, column| Ok(read(t)?[row].cells[column].text.clone()),
            act,
            copy: |_, _| None,
        }]);
        let text = "\u{e9}=1\nb=2\nc=3\n";
        let path = Path::new("/p/a.pairs");
        let e = EditorView::new(text, Some(path.into()), Box::new(|_| Vec::new()));
        let i = area.add_view(&mut tree, path, e);
        let sync = |area: &mut EditorArea, tree: &mut WidgetTree| {
            area.sync_previews(tree, &no_styler(), None, None, 1.0, &|_| true, &|_| {
                String::new()
            });
        };
        sync(&mut area, &mut tree);
        let editor = area.docs[i].editor;
        let p = area.docs[i].preview.as_ref().unwrap();
        assert_eq!(p.titles, ["Text", "Text and Pairs", "Pairs"]);
        let PreviewContent::Outline(o) = &p.content else {
            panic!("an outline");
        };
        let view = o.view;
        assert_eq!(text_of(&[&area], view), Some(editor));
        let now = |tree: &mut WidgetTree| {
            let e = tree.get_mut::<EditorView>(editor).unwrap();
            e.buffer.text()
        };
        // Two changes in one frame, the second to what the first left.
        let t = tree.get_mut::<OutlineTable>(view).unwrap();
        t.act(OutlineAct::Set {
            row: 2,
            column: 1,
            text: "twenty".into(),
        })
        .unwrap();
        t.act(OutlineAct::Remove { row: 1 }).unwrap();
        sync(&mut area, &mut tree);
        assert_eq!(now(&mut tree), "b=twenty\nc=3\n");
        let undo = |tree: &mut WidgetTree| {
            tree.get_mut::<EditorView>(editor).unwrap().buffer.undo();
        };
        undo(&mut tree);
        assert_eq!(now(&mut tree), "\u{e9}=1\nb=twenty\nc=3\n");
        undo(&mut tree);
        assert_eq!(now(&mut tree), text);
        sync(&mut area, &mut tree);
        // Text it can't read: the rows stay, and can't be changed.
        let typed = |tree: &mut WidgetTree, t: &str| {
            let e = tree.get_mut::<EditorView>(editor).unwrap();
            let n = e.buffer.len_chars();
            e.buffer.apply_edits(vec![(0..n, t.into())], 0);
        };
        typed(&mut tree, "oops\n");
        sync(&mut area, &mut tree);
        let t = tree.get_mut::<OutlineTable>(view).unwrap();
        assert_eq!(t.can_change(Some(3)), (false, false));
        let why = t.act(OutlineAct::Remove { row: 3 }).unwrap_err();
        assert_eq!(why, "A line has no =");
        typed(&mut tree, "d=4\n");
        sync(&mut area, &mut tree);
        let t = tree.get_mut::<OutlineTable>(view).unwrap();
        assert_eq!(t.can_change(Some(1)), (true, true));
        // Read-only: neither.
        let e = tree.get_mut::<EditorView>(editor).unwrap();
        e.buffer.set_read_only(true);
        sync(&mut area, &mut tree);
        let t = tree.get_mut::<OutlineTable>(view).unwrap();
        assert_eq!(t.can_change(Some(1)), (false, false));
    }

    /// What a cell's edit costs in a 100 MB table (S26): `cargo test
    /// --release -p oxide-workbench --lib -- --ignored edit_cost
    /// --nocapture`.
    #[test]
    #[ignore]
    fn edit_cost_in_a_large_table() {
        use crate::language::{TableContribution, TableText};
        use oxide_ui::kit::widgets::TableModel;
        fn read(text: &str, _: &str, _: &str) -> TableText {
            let mut t = TableText::default();
            let mut at = 0;
            for line in text.split_inclusive('\n') {
                let l = line.trim_end_matches('\n');
                t.rows.push(l.split(',').map(str::to_string).collect());
                t.spans.push(at..at + l.len());
                at += line.len();
            }
            t.header = Some(t.rows.remove(0));
            t
        }
        fn write(t: &TableText, _: &str, _: &str, _: &str) -> String {
            t.header
                .iter()
                .chain(&t.rows)
                .map(|r| r.join(",") + "\n")
                .collect()
        }
        fn write_row(r: &[String], _: &str, _: &str, _: &str) -> String {
            r.join(",")
        }
        let mut tree = WidgetTree::new();
        let mut area = EditorArea::new(&mut tree);
        area.tables = Rc::new(vec![TableContribution {
            extensions: vec!["csv"],
            read,
            write,
            write_row: Some(write_row),
            format: None,
        }]);
        let mut text = String::from("id,name,city,amount\n");
        let mut i = 0u64;
        while text.len() < 100 << 20 {
            text.push_str(&format!("{i},Name {i},City {},{}\n", i % 97, i * 7 % 10000));
            i += 1;
        }
        let path = Path::new("/p/big.csv");
        let t0 = std::time::Instant::now();
        let e = EditorView::new(&text, Some(path.into()), Box::new(|_| Vec::new()));
        let k = area.add_view(&mut tree, path, e);
        let opened = t0.elapsed();
        let none = |_: &Path| String::new();
        let Some(Preview {
            content: PreviewContent::Table { model, .. },
            ..
        }) = &area.docs[k].preview
        else {
            panic!();
        };
        let model = model.clone();
        let t0 = std::time::Instant::now();
        let mut first_frame = None;
        while model.borrow().rows() == 0 {
            let f = std::time::Instant::now();
            area.sync_previews(&mut tree, &no_styler(), None, None, 1.0, &|_| true, &none);
            first_frame.get_or_insert(f.elapsed());
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let read = t0.elapsed();
        let mut worst = std::time::Duration::ZERO;
        for n in 0..20 {
            model.borrow_mut().set_cell(n * 1000, 1, "edited");
            let f = std::time::Instant::now();
            area.sync_previews(&mut tree, &no_styler(), None, None, 1.0, &|_| true, &none);
            worst = worst.max(f.elapsed());
        }
        eprintln!(
            "{} MB, {} rows: editor opened {opened:?}; first frame {first_frame:?}; read on the worker {read:?}; a cell's edit, worst of 20: {worst:?}",
            text.len() >> 20,
            model.borrow().rows()
        );
    }

    /// Large files (S26): a cell's edit is written in place (the whole
    /// text isn't written again); a format chosen reads the table again
    /// with it; a large text is read on a worker.
    #[test]
    fn tables_write_cells_in_place_and_read_large_texts_aside() {
        use crate::language::{TableContribution, TableText};
        use oxide_ui::kit::widgets::TableModel;
        fn read(text: &str, _: &str, options: &str) -> TableText {
            let mut t = TableText::default();
            let mut at = 0;
            for line in text.split_inclusive('\n') {
                let l = line.trim_end_matches('\n');
                t.rows.push(l.split(',').map(str::to_string).collect());
                t.spans.push(at..at + l.len());
                at += line.len();
            }
            if options != "no header" && !t.rows.is_empty() {
                t.header = Some(t.rows.remove(0));
            }
            t
        }
        // A whole write marks itself, so an in-place one can be told.
        fn write(t: &TableText, _: &str, _: &str, _: &str) -> String {
            let mut out: String = t
                .header
                .iter()
                .chain(&t.rows)
                .map(|r| r.join(",") + "\n")
                .collect();
            out.push_str("whole\n");
            out
        }
        fn write_row(r: &[String], _: &str, _: &str, _: &str) -> String {
            r.join(",")
        }
        let mut tree = WidgetTree::new();
        let mut area = EditorArea::new(&mut tree);
        area.tables = Rc::new(vec![TableContribution {
            extensions: vec!["csv"],
            read,
            write,
            write_row: Some(write_row),
            format: None,
        }]);
        let text = "name,age\nAda,36\nGrace,85\n";
        let path = Path::new("/p/a.csv");
        let e = EditorView::new(text, Some(path.into()), Box::new(|_| Vec::new()));
        let i = area.add_view(&mut tree, path, e);
        let none = |_: &Path| String::new();
        area.sync_previews(&mut tree, &no_styler(), None, None, 1.0, &|_| true, &none);
        let editor = area.docs[i].editor;
        let Some(Preview {
            content: PreviewContent::Table { model, .. },
            ..
        }) = &area.docs[i].preview
        else {
            panic!("a table pane");
        };
        let model = model.clone();
        model.borrow_mut().set_cell(0, 1, "137");
        model.borrow_mut().set_cell(1, 0, "Grace H");
        area.sync_previews(&mut tree, &no_styler(), None, None, 1.0, &|_| true, &none);
        let e = tree.get_mut::<EditorView>(editor).unwrap();
        assert_eq!(
            e.buffer.text(),
            "name,age\nAda,137\nGrace H,85\n",
            "in place"
        );
        // The spans moved with it: another edit lands right.
        model.borrow_mut().set_cell(1, 1, "86");
        area.sync_previews(&mut tree, &no_styler(), None, None, 1.0, &|_| true, &none);
        let e = tree.get_mut::<EditorView>(editor).unwrap();
        assert_eq!(e.buffer.text(), "name,age\nAda,137\nGrace H,86\n");
        // A row inserted: the whole text.
        model.borrow_mut().insert_rows(0, 1);
        area.sync_previews(&mut tree, &no_styler(), None, None, 1.0, &|_| true, &none);
        let e = tree.get_mut::<EditorView>(editor).unwrap();
        assert!(e.buffer.text().ends_with("whole\n"));
        // A format: read again with it.
        let no_header = |_: &Path| "no header".to_string();
        area.sync_previews(
            &mut tree,
            &no_styler(),
            None,
            None,
            1.0,
            &|_| true,
            &no_header,
        );
        assert!(!model.borrow().has_header());
        // A large text: read on a worker, the table filled when it's done.
        let big: String = (0..300_000).map(|i| format!("{i},row {i}\n")).collect();
        assert!(big.len() > BIG_TABLE);
        let e = tree.get_mut::<EditorView>(editor).unwrap();
        let end = e.buffer.len_chars();
        e.buffer.apply_edits(vec![(0..end, big)], 0);
        let start = std::time::Instant::now();
        loop {
            area.sync_previews(
                &mut tree,
                &no_styler(),
                None,
                None,
                1.0,
                &|_| true,
                &no_header,
            );
            if model.borrow().rows() == 300_000
                || start.elapsed() > std::time::Duration::from_secs(20)
            {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(model.borrow().rows(), 300_000);
    }

    /// A previewed tab's header (D-1112): the info line at the left, the
    /// switcher at the right with the tab's mode pressed, the editor and
    /// preview below it; a click shows that mode, and in every mode the
    /// header stays, above the editor (nothing floats over it); the info
    /// line follows edits; a tab without a preview has no header.
    #[test]
    fn a_previewed_tab_has_a_header_with_its_info_and_switcher() {
        use oxide_ui::kit::widgets::{IconBar, Label};
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style {
            flex_direction: FlexDirection::Column,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::percent(1.0),
            },
            ..Default::default()
        }));
        tree.set_root(root);
        let mut area = EditorArea::new(&mut tree);
        tree.append(root, area.container);
        area.previews = Rc::new(vec![crate::language::PreviewContribution {
            extensions: vec!["md"],
            to_markup: str::to_string,
            sync_scroll: None,
            anchor_line: None,
            info: Some(|_, text| format!("Doc \u{b7} {} chars", text.len())),
        }]);
        let view = |text: &str, path: &str| {
            EditorView::new(text, Some(PathBuf::from(path)), Box::new(|_| Vec::new()))
        };
        let md = area.add_view(&mut tree, Path::new("/p/a.md"), view("# A\n", "/p/a.md"));
        let rs = area.add_view(
            &mut tree,
            Path::new("/p/b.rs"),
            view("fn b() {}\n", "/p/b.rs"),
        );
        let mut text = oxide_render::TextSystem::new();
        let frame =
            |tree: &mut WidgetTree, area: &mut EditorArea, text: &mut oxide_render::TextSystem| {
                area.sync_previews(tree, &no_styler(), None, None, 1.0, &|_| true, &|_| {
                    String::new()
                });
                tree.layout((900.0, 500.0), 1.0, text);
                let mut scene = oxide_render::Scene::new(1.0);
                let f = tree.frame(root);
                tree.invalidate(f);
                tree.paint(&mut scene, text);
            };
        area.select(&mut tree, md);
        frame(&mut tree, &mut area, &mut text);
        frame(&mut tree, &mut area, &mut text);
        let p = area.docs[md].preview.as_ref().unwrap();
        let (info, bar, editor) = (p.header.info, p.header.switcher, area.docs[md].editor);
        let (host, i, sw, e) = (
            tree.frame(area.docs[md].host.unwrap()),
            tree.frame(info),
            tree.frame(bar),
            tree.frame(editor),
        );
        assert_eq!(
            tree.get_mut_quiet::<Label>(info).unwrap().text(),
            "Doc \u{b7} 4 chars \u{b7} 2 lines \u{b7} 4 B"
        );
        assert!(i.x < sw.x, "the info at the left, the switcher after it");
        assert!(sw.x + sw.w <= host.x + host.w && sw.x + sw.w >= host.x + host.w - 12.0);
        assert!(e.y >= sw.y + sw.h, "the editor below the header");
        let b = tree.get_mut_quiet::<IconBar>(bar).unwrap();
        assert_eq!(b.tooltip_of(1), "Editor and Preview");
        assert!(b.is_on(1) && !b.is_on(0) && !b.is_on(2));
        // Editor alone, clicked: the header stays, the editor below it.
        let r = tree.get_mut_quiet::<IconBar>(bar).unwrap().button_rect(0);
        tree.mouse_down((r.x + 5.0, r.y + 5.0), winit::event::MouseButton::Left, 1);
        tree.mouse_up((r.x + 5.0, r.y + 5.0), winit::event::MouseButton::Left);
        frame(&mut tree, &mut area, &mut text);
        assert_eq!(
            area.docs[md].preview.as_ref().unwrap().mode,
            PreviewMode::Editor
        );
        assert!(tree.get_mut_quiet::<IconBar>(bar).unwrap().is_on(0));
        assert!(!tree.is_hidden(bar));
        assert!(tree.frame(editor).y >= sw.y + sw.h, "still below it");
        // An edit: the info line follows.
        tree.get_mut::<EditorView>(editor)
            .unwrap()
            .buffer
            .insert("Hello\n");
        frame(&mut tree, &mut area, &mut text);
        assert_eq!(
            tree.get_mut_quiet::<Label>(info).unwrap().text(),
            "Doc \u{b7} 10 chars \u{b7} 3 lines \u{b7} 10 B"
        );
        // A tab without a preview: no header.
        area.select(&mut tree, rs);
        frame(&mut tree, &mut area, &mut text);
        assert!(area.docs[rs].preview.is_none());
        assert!(tree.frame(area.docs[rs].editor).y <= tree.frame(area.deck).y + 0.5);
    }

    /// A file whose language previews it opens with the preview beside it
    /// (D-316): rendered at once, again after an edit; the view menu shows
    /// the editor alone (no re-render while hidden) or the preview alone.
    /// Other files open as before.
    #[test]
    fn a_previewed_file_opens_beside_its_preview() {
        let mut tree = WidgetTree::new();
        let mut area = EditorArea::new(&mut tree);
        area.previews = Rc::new(vec![crate::language::PreviewContribution {
            extensions: vec!["md"],
            to_markup: str::to_string,
            sync_scroll: None,
            anchor_line: None,
            info: None,
        }]);
        let view = |text: &str, path: &str| {
            EditorView::new(text, Some(PathBuf::from(path)), Box::new(|_| Vec::new()))
        };
        let i = area.add_view(
            &mut tree,
            Path::new("/p/a.md"),
            view("# Title\n\nBody\n", "/p/a.md"),
        );
        let rs = area.add_view(
            &mut tree,
            Path::new("/p/b.rs"),
            view("fn b() {}\n", "/p/b.rs"),
        );
        assert!(area.docs[rs].host.is_none() && area.docs[rs].preview.is_none());
        area.select(&mut tree, i);
        area.sync_previews(&mut tree, &no_styler(), None, None, 1.0, &|_| true, &|_| {
            String::new()
        });
        let d = &area.docs[i];
        let (host, editor) = (d.host.unwrap(), d.editor);
        assert!(
            tree.get_mut_quiet::<EditorView>(editor).is_some(),
            "the editor stays the doc's"
        );
        assert!(!tree.is_hidden(host) && tree.is_hidden(area.docs[rs].editor));
        let p = area.docs[i].preview.as_ref().unwrap();
        assert_eq!(p.mode, PreviewMode::Both);
        assert_eq!(plain(&mut tree, p), "Title\nBody");
        // Typing: rendered again.
        let e = tree.get_mut::<EditorView>(editor).unwrap();
        let end = e.buffer.len_chars();
        e.buffer.apply_edits(vec![(end..end, "More\n".into())], end);
        area.sync_previews(&mut tree, &no_styler(), None, None, 1.0, &|_| true, &|_| {
            String::new()
        });
        let p = area.docs[i].preview.as_ref().unwrap();
        assert_eq!(plain(&mut tree, p), "Title\nBody More");
        // Preview alone: the editor's side hidden.
        p.asked.set(Some(PreviewMode::Preview));
        area.sync_previews(&mut tree, &no_styler(), None, None, 1.0, &|_| true, &|_| {
            String::new()
        });
        let split = area.docs[i].preview.as_ref().unwrap().split;
        assert!(!is_flex_visible(&mut tree, split) && is_pane_visible(&mut tree, split));
        // The editor alone: the preview hidden, and not rendered while so.
        let p = area.docs[i].preview.as_ref().unwrap();
        p.asked.set(Some(PreviewMode::Editor));
        area.sync_previews(&mut tree, &no_styler(), None, None, 1.0, &|_| true, &|_| {
            String::new()
        });
        assert!(is_flex_visible(&mut tree, split) && !is_pane_visible(&mut tree, split));
        let e = tree.get_mut::<EditorView>(editor).unwrap();
        e.buffer.apply_edits(vec![(0..0, "x".into())], 0);
        area.sync_previews(&mut tree, &no_styler(), None, None, 1.0, &|_| true, &|_| {
            String::new()
        });
        let p = area.docs[i].preview.as_ref().unwrap();
        assert_eq!(plain(&mut tree, p), "Title\nBody More");
        // Closed: the host goes with it.
        area.close(&mut tree, i);
        assert!(tree.get_mut_quiet::<Panel>(host).is_none() && area.docs.len() == 1);
    }
}
