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

/// An open document.
pub struct Document {
    pub path: PathBuf,
    pub editor: WidgetId,
    /// What the tab shows when that isn't the editor alone: the editor
    /// and its preview (D-316). Shown, hidden and removed in its place.
    pub host: Option<WidgetId>,
    /// Its preview, if its language has one.
    pub preview: Option<Preview>,
    /// Its tab's icon, over the file's (an agent's chat, D-262).
    pub icon: Option<oxide_render::Icon>,
    /// Something runs for it: a spinner on its tab (an agent working).
    pub working: bool,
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

    fn title(self) -> &'static str {
        match self {
            PreviewMode::Editor => "Editor",
            PreviewMode::Both => "Editor and Preview",
            PreviewMode::Preview => "Preview",
        }
    }
}

/// A file's preview beside its editor (D-316): the split, the rendered
/// view, the mode asked for (the view menu) and shown, and the text's
/// version last rendered.
pub struct Preview {
    split: WidgetId,
    /// The view menu's holder, and how far from the right it sits (clear
    /// of the editor's minimap and scrollbar when the editor is alone).
    menu: WidgetId,
    menu_right: f32,
    view: WidgetId,
    asked: Rc<std::cell::Cell<Option<PreviewMode>>>,
    pub mode: PreviewMode,
    version: Option<u64>,
    /// Half the tab's width given to the preview, once it's laid out.
    sized: bool,
    to_markup: fn(&str) -> String,
}

/// Tab clicks, queued by the tab bar's callbacks for the workbench.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TabRequest {
    Select(usize),
    Close(usize),
    /// A right-click: the tab's context menu, there (window px; D-230).
    Menu(usize, (f32, f32)),
}

/// What an editor tab's context menu does (D-230, D-231), to a tab's file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabMenu {
    Close,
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
    SplitDown,
    SplitMoveDown,
    Reveal,
    LocalHistory,
    LocalHistoryRevert,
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
    empty: WidgetId,
    pub docs: Vec<Document>,
    pub selected: Option<usize>,
    pub requests: Rc<RefCell<Vec<TabRequest>>>,
    /// Profiles' file icons, for the tabs (before the generic ones).
    pub icons: Rc<Vec<crate::language::FileIcon>>,
    /// Languages' previews (D-316), by extension.
    pub previews: Rc<Vec<crate::language::PreviewContribution>>,
    /// Title colours by file (their Git status, D-152), shared by every
    /// group.
    pub colors: Rc<RefCell<std::collections::HashMap<PathBuf, oxide_render::Color>>>,
}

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

/// The editor `view` in a host with its preview (D-316): a split, the
/// editor at the left and the rendered text scrolling at the right, and
/// the view menu floating at the top right. Returns the editor, the host
/// and the preview.
fn previewed(
    tree: &mut WidgetTree,
    deck: WidgetId,
    view: EditorView,
    to_markup: fn(&str) -> String,
) -> (WidgetId, WidgetId, Preview) {
    use oxide_ui::kit::taffy::{LengthPercentage, Position, Rect};
    use oxide_ui::kit::widgets::{Axis, DocPopup, PopUpButton, Side, SplitOptions};
    let mut host_style = fill_column();
    host_style.position = Position::Relative;
    let host = tree.add_child(deck, Panel::new(host_style));
    let editor = tree.add(view);
    // The preview: rendered, padded, scrolling.
    let pane = tree.add(Panel::new(fill_column()).background(theme::BG));
    let pad = LengthPercentage::length(20.0);
    let (_, doc) = oxide_ui::kit::widgets::scroll_view(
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
    let rendered = tree.add_child(doc, DocPopup::embedded("", None).document());
    let split = oxide_ui::kit::widgets::split(
        tree,
        host,
        editor,
        pane,
        SplitOptions {
            min: 120.0,
            line: theme::BORDER,
            ..SplitOptions::new(Axis::Horizontal, Side::Trailing, 400.0)
        },
    );
    // The view menu, over the tab's top right.
    let asked: Rc<std::cell::Cell<Option<PreviewMode>>> = Rc::default();
    let a = asked.clone();
    let menu = tree.add_child(
        host,
        Panel::new(Style {
            position: Position::Absolute,
            inset: Rect {
                left: LengthPercentageAuto::auto(),
                right: LengthPercentageAuto::length(18.0),
                top: LengthPercentageAuto::length(6.0),
                bottom: LengthPercentageAuto::auto(),
            },
            ..Default::default()
        }),
    );
    tree.add_child(
        menu,
        PopUpButton::new(
            PreviewMode::ALL
                .iter()
                .map(|m| m.title().to_string())
                .collect(),
            1,
        )
        .chevron()
        .on_change(move |_, i| a.set(PreviewMode::ALL.get(i).copied())),
    );
    let preview = Preview {
        split,
        menu,
        menu_right: 18.0,
        view: rendered,
        asked,
        mode: PreviewMode::Both,
        version: None,
        sized: false,
        to_markup,
    };
    (editor, host, preview)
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

impl EditorArea {
    /// Build the area (not yet attached to a parent).
    pub fn new(tree: &mut WidgetTree) -> Self {
        let requests: Rc<RefCell<Vec<TabRequest>>> = Rc::default();
        // Shares its row or column with the other groups equally.
        let container = tree.add(
            Panel::new(Style {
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
        let (sel, close, menu) = (requests.clone(), requests.clone(), requests.clone());
        let tab_bar = tree.add_child(
            container,
            TabBar::new()
                .on_select(move |_, i| sel.borrow_mut().push(TabRequest::Select(i)))
                .on_close(move |_, i| close.borrow_mut().push(TabRequest::Close(i)))
                .on_menu(move |_, i, pos| menu.borrow_mut().push(TabRequest::Menu(i, pos))),
        );
        tree.set_hidden(tab_bar, true);
        let deck = tree.add_child(container, Panel::new(fill_column()));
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
            docs: Vec::new(),
            selected: None,
            requests,
            icons: Rc::default(),
            previews: Rc::default(),
            colors: Rc::default(),
        }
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
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        let to_markup = self
            .previews
            .iter()
            .find(|p| p.extensions.iter().any(|x| x.eq_ignore_ascii_case(ext)))
            .map(|p| p.to_markup);
        let (editor, host, preview) = match to_markup {
            Some(f) => {
                let (editor, host, preview) = previewed(tree, self.deck, view, f);
                (editor, Some(host), Some(preview))
            }
            None => (tree.add_child(self.deck, view), None, None),
        };
        self.docs.push(Document {
            path: path.to_path_buf(),
            editor,
            host,
            preview,
            icon: None,
            working: false,
        });
        let i = self.docs.len() - 1;
        self.refresh_tabs(tree);
        self.select(tree, i);
        i
    }

    /// Add `widget` (built elsewhere, e.g. a diff) as a tab titled by
    /// `path`'s file name, and select it. Returns its index.
    pub fn add_widget(&mut self, tree: &mut WidgetTree, path: &Path, widget: WidgetId) -> usize {
        let n = tree.children(self.deck).len();
        tree.insert_at(self.deck, n, widget);
        self.docs.push(Document {
            path: path.to_path_buf(),
            editor: widget,
            host: None,
            preview: None,
            icon: None,
            working: false,
        });
        let i = self.docs.len() - 1;
        self.refresh_tabs(tree);
        self.select(tree, i);
        i
    }

    /// Each frame: previews follow their view menus and their texts
    /// (D-316), rendered again only when the text changed while shown.
    pub fn sync_previews(&mut self, tree: &mut WidgetTree) {
        for d in &mut self.docs {
            let (Some(p), Some(host)) = (d.preview.as_mut(), d.host) else {
                continue;
            };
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
            // The menu clear of the editor's minimap and scrollbar when
            // the editor is at the right.
            let right = 18.0
                + if p.mode == PreviewMode::Editor {
                    tree.get_mut_quiet::<EditorView>(d.editor)
                        .map_or(0.0, |e| e.right_columns_w())
                } else {
                    0.0
                };
            if right != p.menu_right
                && let Some(m) = tree.get_mut_quiet::<Panel>(p.menu)
            {
                m.style.inset.right = LengthPercentageAuto::length(right);
                p.menu_right = right;
                tree.set_needs_layout();
            }
            if p.mode == PreviewMode::Editor || tree.is_hidden(host) {
                continue;
            }
            let Some(e) = tree.get_mut_quiet::<EditorView>(d.editor) else {
                continue;
            };
            let version = e.buffer.version();
            if p.version == Some(version) {
                continue;
            }
            p.version = Some(version);
            let markup = (p.to_markup)(&e.buffer.text());
            if let Some(v) = tree.get_mut::<oxide_ui::kit::widgets::DocPopup>(p.view) {
                v.set_markdown(&markup, None);
            }
            tree.set_needs_layout();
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

    /// Close document `i`, saving it first (IntelliJ autosaves; closing
    /// never loses edits). Selects a neighbour.
    pub fn close(&mut self, tree: &mut WidgetTree, i: usize) {
        if i >= self.docs.len() {
            return;
        }
        let doc = self.docs.remove(i);
        if let Some(e) = tree.get_mut_quiet::<EditorView>(doc.editor)
            && e.is_dirty()
        {
            e.save();
        }
        tree.remove(doc.host.unwrap_or(doc.editor));
        self.refresh_tabs(tree);
        if self.docs.is_empty() {
            self.selected = None;
            tree.set_hidden(self.empty, false);
        } else {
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
        let items = self.tab_items(tree);
        tree.set_hidden(self.tab_bar, items.is_empty());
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
                let name = d
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let icon = d.icon.clone().unwrap_or_else(|| {
                    crate::language::file_icon(&self.icons, &name)
                        .unwrap_or_else(|| oxide_ui::icons::for_file(&name).clone())
                });
                TabItem {
                    title,
                    modified,
                    icon: Some(icon),
                    working: d.working,
                    color: self.colors.borrow().get(&d.path).copied(),
                    tooltip: Some(shown_path(&d.path)),
                }
            })
            .collect()
    }

    /// Each frame: keep the tabs' modified dots current (repaints only a
    /// tab whose state changed).
    pub fn sync_modified(&mut self, tree: &mut WidgetTree) {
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
                e.save();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxide_ui::kit::widgets::{DocPopup, is_flex_visible, is_pane_visible};

    fn plain(tree: &mut WidgetTree, p: &Preview) -> String {
        tree.get_mut_quiet::<DocPopup>(p.view).unwrap().plain_text()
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
        area.sync_previews(&mut tree);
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
        area.sync_previews(&mut tree);
        let p = area.docs[i].preview.as_ref().unwrap();
        assert_eq!(plain(&mut tree, p), "Title\nBody More");
        // Preview alone: the editor's side hidden.
        p.asked.set(Some(PreviewMode::Preview));
        area.sync_previews(&mut tree);
        let split = area.docs[i].preview.as_ref().unwrap().split;
        assert!(!is_flex_visible(&mut tree, split) && is_pane_visible(&mut tree, split));
        // The editor alone: the preview hidden, and not rendered while so.
        let p = area.docs[i].preview.as_ref().unwrap();
        p.asked.set(Some(PreviewMode::Editor));
        area.sync_previews(&mut tree);
        assert!(is_flex_visible(&mut tree, split) && !is_pane_visible(&mut tree, split));
        let e = tree.get_mut::<EditorView>(editor).unwrap();
        e.buffer.apply_edits(vec![(0..0, "x".into())], 0);
        area.sync_previews(&mut tree);
        let p = area.docs[i].preview.as_ref().unwrap();
        assert_eq!(plain(&mut tree, p), "Title\nBody More");
        // Closed: the host goes with it.
        area.close(&mut tree, i);
        assert!(tree.get_mut_quiet::<Panel>(host).is_none() && area.docs.len() == 1);
    }
}
