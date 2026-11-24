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
    /// Its tab's icon, over the file's (an agent's chat, D-262).
    pub icon: Option<oxide_render::Icon>,
    /// Something runs for it: a spinner on its tab (an agent working).
    pub working: bool,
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
        let editor = tree.add_child(self.deck, view);
        self.docs.push(Document {
            path: path.to_path_buf(),
            editor,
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
            icon: None,
            working: false,
        });
        let i = self.docs.len() - 1;
        self.refresh_tabs(tree);
        self.select(tree, i);
        i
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
            tree.set_hidden(d.editor, j != i);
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
        tree.remove(doc.editor);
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
