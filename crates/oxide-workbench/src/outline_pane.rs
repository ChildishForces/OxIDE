//! A file's outline beside its text: keys and values as rows, over a
//! language's [`OutlineContribution`]. The text is what's edited: a change
//! to a row is the edits its language gives for it, made to our copy of
//! the text at once (so the next change is asked of the text it left), and
//! to the editor's in [`OutlinePane::sync`], each its own step to undo.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;

use oxide_editor::EditorView;
use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, LengthPercentage, Rect, Size, Style,
};
use oxide_ui::kit::widgets::{
    CellEditor, IconBar, Label, OutlineAct, OutlineModel, OutlineTable, Panel, SearchField,
};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::theme;

use crate::language::{OutlineCellEditor, OutlineContribution, OutlineRow};

/// A text this large (bytes) is read on a worker.
const BIG: usize = 256 << 10;

/// Outlines' right-clicks: the outline, where, and the row; the workbench
/// shows the menu.
pub type OutlineMenus = Rc<RefCell<Vec<(WidgetId, (f32, f32), Option<usize>)>>>;

/// A change's edits, by bytes of the text before it.
type Edits = Vec<(Range<usize>, String)>;
type Read = Result<Vec<OutlineRow>, String>;

/// The toolbar's buttons.
const ADD: usize = 0;
const REMOVE: usize = 1;
const UP: usize = 2;
const DOWN: usize = 3;
const OPEN: usize = 4;
const CLOSE: usize = 5;

/// The outline of one text.
struct FileOutline {
    contribution: OutlineContribution,
    text: String,
    rows: Vec<OutlineRow>,
    /// Why the text can't be read: the rows are those it had before.
    broken: Option<String>,
    read_only: bool,
    version: u64,
    /// Changes the editor's text doesn't have yet.
    edits: Vec<Edits>,
}

impl FileOutline {
    fn set(&mut self, text: Option<String>, read: Read) {
        if let Some(text) = text {
            self.text = text;
        }
        match read {
            Ok(rows) => {
                if self.broken.take().is_some() || self.rows != rows {
                    self.rows = rows;
                    self.version += 1;
                }
            }
            Err(why) => {
                // Its cells can't be edited now, and look so.
                self.version += u64::from(self.broken.is_none());
                self.broken = Some(why);
            }
        }
    }
}

impl OutlineModel for FileOutline {
    fn columns(&self) -> usize {
        self.contribution.columns.len()
    }
    fn header(&self, column: usize) -> String {
        oxide_ui::i18n::tr_owned(self.contribution.columns[column].to_string())
    }
    fn rows(&self) -> usize {
        self.rows.len()
    }
    fn depth(&self, row: usize) -> usize {
        self.rows[row].depth
    }
    fn expandable(&self, row: usize) -> bool {
        self.rows[row].expandable
    }
    fn key(&self, row: usize) -> String {
        self.rows[row].key.clone()
    }
    fn cell(&self, row: usize, column: usize) -> String {
        self.rows[row].cells[column].text.clone()
    }
    fn text(&self, row: usize, column: usize) -> String {
        (self.contribution.text)(&self.text, row, column).unwrap_or_default()
    }
    fn editor(&self, row: usize, column: usize) -> CellEditor {
        match self.rows[row].cells[column].editor {
            _ if !self.editable() => CellEditor::Fixed,
            OutlineCellEditor::Fixed => CellEditor::Fixed,
            OutlineCellEditor::Text => CellEditor::Text,
            OutlineCellEditor::Choice(c) => {
                CellEditor::Choice(c.iter().map(|s| s.to_string()).collect())
            }
        }
    }
    fn editable(&self) -> bool {
        !self.read_only && self.broken.is_none()
    }
    fn act(&mut self, act: &OutlineAct) -> Result<Option<usize>, String> {
        if self.read_only {
            return Err("The file is read-only".into());
        }
        if let Some(why) = &self.broken {
            return Err(why.clone());
        }
        let mut change = (self.contribution.act)(&self.text, act)?;
        // Back to front, so those before stay where they are.
        change
            .edits
            .sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
        let mut text = self.text.clone();
        for (range, new) in &change.edits {
            text.replace_range(range.clone(), new);
        }
        self.rows = (self.contribution.read)(&text)?;
        self.text = text;
        self.version += 1;
        self.edits.push(change.edits);
        Ok(Some(change.select).filter(|r| *r < self.rows.len()))
    }
    fn copy(&self, row: usize) -> Option<String> {
        (self.contribution.copy)(&self.text, row)
    }
    fn version(&self) -> u64 {
        self.version
    }
}

pub struct OutlinePane {
    pub view: WidgetId,
    model: Rc<RefCell<FileOutline>>,
    /// The editor's text as last read.
    version: Option<u64>,
    /// A large text being read on a worker: for this version.
    pending: Option<(u64, std::sync::mpsc::Receiver<(String, Read)>)>,
    filter: Rc<RefCell<Option<String>>>,
    buttons: WidgetId,
    clicked: Rc<Cell<Option<usize>>>,
    /// Why the text can't be read, over the rows.
    note: WidgetId,
    note_text: WidgetId,
}

impl OutlinePane {
    pub fn build(
        tree: &mut WidgetTree,
        pane: WidgetId,
        contribution: OutlineContribution,
        menus: OutlineMenus,
    ) -> Self {
        let pad = |x: f32, y: f32| Rect {
            left: LengthPercentage::length(x),
            right: LengthPercentage::length(x),
            top: LengthPercentage::length(y),
            bottom: LengthPercentage::length(y),
        };
        let bar = tree.add_child(
            pane,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::CENTER,
                flex_shrink: 0.0,
                gap: Size::length(8.0),
                padding: pad(8.0, 6.0),
                ..Default::default()
            }),
        );
        let field = tree.add_child(
            bar,
            Panel::new(Style {
                flex_shrink: 1.0,
                size: Size {
                    width: Dimension::length(244.0),
                    height: Dimension::auto(),
                },
                ..Default::default()
            }),
        );
        let filter: Rc<RefCell<Option<String>>> = Rc::default();
        let f = filter.clone();
        tree.add_child(
            field,
            SearchField::new("Filter rows")
                .on_change(move |_, text| *f.borrow_mut() = Some(text.to_string())),
        );
        let clicked: Rc<Cell<Option<usize>>> = Rc::default();
        let c = clicked.clone();
        let buttons = tree.add_child(
            bar,
            IconBar::new(vec![
                (oxide_ui::icons::general_add().clone(), "Add Row".into()),
                (
                    oxide_ui::icons::general_remove().clone(),
                    "Remove Row".into(),
                ),
                (oxide_ui::icons::general_move_up().clone(), "Move Up".into()),
                (
                    oxide_ui::icons::general_move_down().clone(),
                    "Move Down".into(),
                ),
                (
                    oxide_ui::icons::general_expand_all().clone(),
                    "Expand All".into(),
                ),
                (
                    oxide_ui::icons::general_collapse_all().clone(),
                    "Collapse All".into(),
                ),
            ])
            .groups(&[2, 2, 2])
            .small_hover()
            .on_click(move |_, i| c.set(Some(i))),
        );
        let note = tree.add_child(
            pane,
            Panel::new(Style {
                flex_shrink: 0.0,
                padding: pad(12.0, 4.0),
                ..Default::default()
            }),
        );
        let note_text = tree.add_child(note, Label::new("").color(theme::ERROR_TEXT).elide());
        tree.set_hidden(note, true);
        let title = contribution.title;
        let model = Rc::new(RefCell::new(FileOutline {
            contribution,
            text: String::new(),
            rows: Vec::new(),
            broken: None,
            read_only: false,
            version: 0,
            edits: Vec::new(),
        }));
        let view = tree.add_child(pane, OutlineTable::new(model.clone()).labeled(title));
        if let Some(t) = tree.get_mut_quiet::<OutlineTable>(view) {
            t.set_on_menu(move |_, at, row| menus.borrow_mut().push((view, at, row)));
        }
        Self {
            view,
            model,
            version: None,
            pending: None,
            filter,
            buttons,
            clicked,
            note,
            note_text,
        }
    }

    /// Each frame: the outline's changes into the editor's text, and the
    /// text's into the outline (while it's `shown`).
    pub fn sync(
        &mut self,
        tree: &mut WidgetTree,
        editor: WidgetId,
        shown: bool,
        wake: Option<&crate::shader_pane::Wake>,
    ) {
        if let Some(f) = self.filter.borrow_mut().take()
            && let Some(t) = tree.get_mut::<OutlineTable>(self.view)
        {
            t.set_filter(&f);
        }
        if let Some(i) = self.clicked.take()
            && let Some(t) = tree.get_mut::<OutlineTable>(self.view)
        {
            // What can't be done (moved past the end) isn't.
            let _ = match i {
                ADD => t.add_row(),
                REMOVE => t.remove_row(),
                UP => t.move_row(false),
                DOWN => t.move_row(true),
                _ => {
                    t.set_all_open(i == OPEN);
                    Ok(())
                }
            };
            tree.set_focus(Some(self.view));
        }
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return;
        };
        let read_only = e.is_read_only() || e.buffer.read_only();
        let edits = {
            let mut m = self.model.borrow_mut();
            if m.read_only != read_only {
                m.read_only = read_only;
                m.version += 1;
            }
            std::mem::take(&mut m.edits)
        };
        // Made to the text as it was read; to another they're nothing.
        if !edits.is_empty() && self.version == Some(e.buffer.version()) {
            let mut dirty = Vec::new();
            for change in edits {
                let rope = e.buffer.rope().clone();
                let change = change
                    .into_iter()
                    .map(|(r, t)| (rope.byte_to_char(r.start)..rope.byte_to_char(r.end), t))
                    .collect();
                dirty.extend(e.apply_edits_keeping_caret(change));
            }
            self.version = Some(e.buffer.version());
            for r in dirty {
                tree.invalidate(r);
            }
        }
        if shown {
            self.read(tree, editor, wake);
            self.sync_controls(tree);
        }
    }

    fn read(
        &mut self,
        tree: &mut WidgetTree,
        editor: WidgetId,
        wake: Option<&crate::shader_pane::Wake>,
    ) {
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return;
        };
        let now = e.buffer.version();
        if let Some((v, rx)) = &self.pending {
            let v = *v;
            match rx.try_recv() {
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Ok((text, read)) if v == now => {
                    self.model.borrow_mut().set(Some(text), read);
                    self.version = Some(v);
                    self.arrived(tree);
                }
                _ => {}
            }
            self.pending = None;
        }
        if self.version == Some(now) {
            return;
        }
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return;
        };
        let text = e.buffer.text();
        let read = self.model.borrow().contribution.read;
        if text.len() > BIG {
            let (tx, rx) = std::sync::mpsc::channel();
            let wake = wake.cloned();
            std::thread::spawn(move || {
                let rows = read(&text);
                let _ = tx.send((text, rows));
                if let Some(w) = wake {
                    w();
                }
            });
            self.pending = Some((now, rx));
            return;
        }
        let rows = read(&text);
        self.model.borrow_mut().set(Some(text), rows);
        self.version = Some(now);
        self.arrived(tree);
    }

    /// The text was read: the rows drawn again, and what's wrong with it.
    fn arrived(&mut self, tree: &mut WidgetTree) {
        let broken = self.model.borrow().broken.clone();
        tree.get_mut::<OutlineTable>(self.view);
        if let Some(why) = &broken
            && let Some(l) = tree.get_mut::<Label>(self.note_text)
        {
            l.set_text(why.clone());
        }
        if tree.is_hidden(self.note) == broken.is_some() {
            tree.set_hidden(self.note, broken.is_none());
            tree.set_needs_layout();
        }
    }

    /// The buttons that do something for the selected row.
    fn sync_controls(&self, tree: &mut WidgetTree) {
        let Some(t) = tree.get_mut_quiet::<OutlineTable>(self.view) else {
            return;
        };
        let row = t.selected();
        let (adds, item) = t.can_change(row);
        let states = [
            (ADD, adds),
            (REMOVE, item),
            (UP, item),
            (DOWN, item),
            (OPEN, row.is_some()),
            (CLOSE, row.is_some()),
        ];
        if let Some(bar) = tree.get_mut_quiet::<IconBar>(self.buttons) {
            let dirty: Vec<_> = states
                .into_iter()
                .filter_map(|(i, on)| bar.set_enabled(i, on))
                .collect();
            for r in dirty {
                tree.invalidate(r);
            }
        }
    }
}
