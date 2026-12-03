//! Settings ▸ Editor ▸ Color Scheme (D-592), IntelliJ's: the scheme in
//! use (a theme), with Duplicate, Rename, Delete and Restore Defaults;
//! every syntax capture and UI colour in a list, searchable, each with its
//! colour; the one selected with its colour well and, for syntax, bold,
//! italic, underline and strikethrough, or back to what the scheme
//! extends; and code in the scheme, as it changes.
//!
//! The page asks; the workbench writes the theme file and applies it
//! (`color_scheme`), then calls [`ColorSchemePage::refresh`].

use std::cell::RefCell;
use std::rc::Rc;

use oxide_render::{Color, SpanStyle};
use oxide_ui::color::Rgba;
use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, LengthPercentage, LengthPercentageAuto, Size, Style,
};
use oxide_ui::kit::widgets::{
    Button, CodeStyler, ColorWell, Label, ListView, Panel, PopUpButton, StyledRow, TextField,
    Toggle,
};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::theme::{self, SyntaxStyle, Theme};

use crate::language::SchemeDemo;

/// What the page asks the workbench to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// Use this scheme.
    Use(String),
    /// Copy the scheme in use, as the user's own.
    Duplicate,
    Rename(String),
    Delete,
    RestoreDefaults,
    /// Import Scheme… (S21): an `.icls` or a theme's file, chosen.
    Import,
    /// Export Scheme… (S21): the scheme as an `.icls`.
    Export,
    /// A colour key's colour (`editor.selection`), or the base's (`None`).
    Color(String, Option<Color>),
    /// A capture's style, or the base's (`None`).
    Syntax(String, Option<SyntaxStyle>),
}

#[derive(Clone, Debug, PartialEq)]
enum Req {
    Select(usize),
    Filter(String),
    Scheme(usize),
    Name(String),
    Color(Rgba),
    Flag(usize, bool),
    Inherit,
    Do(Ask),
}

/// A row: the key it edits (`syntax.keyword`, `editor.selection`).
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub key: String,
}

impl Row {
    fn syntax(&self) -> Option<&str> {
        self.key.strip_prefix("syntax.")
    }

    /// How the list shows it: `Syntax ▸ keyword`, `Editor ▸ selection`.
    fn title(&self) -> String {
        let (group, rest) = self.key.split_once('.').unwrap_or(("", &self.key));
        let group = match group {
            "syntax" => "Syntax".to_string(),
            "ui" => "UI".to_string(),
            g => {
                let mut c = g.chars();
                c.next()
                    .map(|f| f.to_uppercase().chain(c).collect())
                    .unwrap_or_default()
            }
        };
        format!("{group} ▸ {rest}")
    }
}

/// Every row, syntax first: the captures the scheme styles, then every
/// colour key; those whose title has every word of `filter`.
pub fn rows(t: &Theme, filter: &str) -> Vec<Row> {
    let words: Vec<String> = filter.split_whitespace().map(str::to_lowercase).collect();
    t.syntax_names()
        .into_iter()
        .map(|n| format!("syntax.{n}"))
        .chain(theme::KEYS.iter().map(|k| k.to_string()))
        .map(|key| Row { key })
        .filter(|r| {
            let title = r.title().to_lowercase();
            words.iter().all(|w| title.contains(w.as_str()))
        })
        .collect()
}

/// A row's colour and style in `t` (a syntax row without a colour of its
/// own: `None`).
pub fn look(t: &Theme, row: &Row) -> (Option<Color>, SyntaxStyle) {
    match row.syntax() {
        Some(n) => {
            let s = t.syntax(n).flatten().unwrap_or_default();
            (s.color, s)
        }
        None => {
            let i = theme::KEYS.iter().position(|k| *k == row.key);
            (i.map(|i| t.colors[i]), SyntaxStyle::default())
        }
    }
}

fn rgba(c: Color) -> Rgba {
    Rgba {
        r: c.r,
        g: c.g,
        b: c.b,
        a: c.a,
    }
}

fn color(c: Rgba) -> Color {
    Color::rgba(c.r, c.g, c.b, c.a)
}

/// What the list and the selected row's pane show, shared with the list's
/// row closure.
#[derive(Default)]
struct Shown {
    theme: Option<Theme>,
    rows: Vec<Row>,
}

pub struct ColorSchemePage {
    reqs: Rc<RefCell<Vec<Req>>>,
    shown: Rc<RefCell<Shown>>,
    /// The code preview's lines and their styles.
    preview_rows: Rc<RefCell<Vec<StyledRow>>>,
    scheme: WidgetId,
    name: WidgetId,
    rename: WidgetId,
    delete: WidgetId,
    restore: WidgetId,
    list: WidgetId,
    pane: WidgetId,
    preview: WidgetId,
    filter: String,
    selected: Option<String>,
    names: Vec<String>,
    /// What the pane was built for (the row and the theme's look of it,
    /// or no row); `None` before it's built.
    #[allow(clippy::type_complexity)]
    pane_for: Option<Option<(String, Option<Color>, SyntaxStyle, bool)>>,
    demo: Option<SchemeDemo>,
    styler: CodeStyler,
}

fn row_style() -> Style {
    Style {
        flex_direction: FlexDirection::Row,
        align_items: AlignItems::CENTER,
        gap: Size {
            width: LengthPercentage::length(8.0),
            height: LengthPercentage::length(0.0),
        },
        ..Default::default()
    }
}

fn column(grow: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Column,
        flex_grow: grow,
        gap: Size {
            width: LengthPercentage::length(0.0),
            height: LengthPercentage::length(8.0),
        },
        ..Default::default()
    }
}

impl ColorSchemePage {
    /// The page in `parent`, for the scheme `current` among `names`, its
    /// preview from the first of `demos` highlighted by `styler`.
    pub fn build(
        tree: &mut WidgetTree,
        parent: WidgetId,
        current: &Theme,
        names: Vec<String>,
        demos: &[SchemeDemo],
        styler: CodeStyler,
    ) -> Self {
        let reqs: Rc<RefCell<Vec<Req>>> = Rc::default();
        let shown: Rc<RefCell<Shown>> = Rc::default();
        let push = |r: &Rc<RefCell<Vec<Req>>>| {
            let r = r.clone();
            move |q: Req| r.borrow_mut().push(q)
        };
        // The scheme and what's done to it.
        let top = tree.add_child(parent, Panel::new(row_style()));
        tree.add_child(top, Label::new("Scheme:"));
        let selected = names.iter().position(|n| *n == current.name).unwrap_or(0);
        let p = push(&reqs);
        let scheme = tree.add_child(
            top,
            PopUpButton::new(names.clone(), selected).on_change(move |_, i| p(Req::Scheme(i))),
        );
        for (title, ask) in [
            ("Duplicate…", Ask::Duplicate),
            ("Restore Defaults", Ask::RestoreDefaults),
            ("Delete", Ask::Delete),
            ("Import Scheme…", Ask::Import),
            ("Export Scheme…", Ask::Export),
        ] {
            let p = push(&reqs);
            let b = tree.add_child(
                top,
                Button::new(title).on_click(move |_| p(Req::Do(ask.clone()))),
            );
            let _ = b;
        }
        let kids = tree.children(top).to_vec();
        let (restore, delete) = (kids[3], kids[4]);
        // Its name (the user's schemes).
        let naming = tree.add_child(parent, Panel::new(row_style()));
        tree.add_child(naming, Label::new("Name:"));
        let p = push(&reqs);
        let name = tree.add_child(
            naming,
            TextField::new("Name").on_change(move |_, t| p(Req::Name(t.to_string()))),
        );
        let rename = tree.add_child(naming, Button::new("Rename"));
        // Search, the rows, and the selected one's pane.
        let p = push(&reqs);
        tree.add_child(
            parent,
            TextField::new("Search colours").on_change(move |_, t| p(Req::Filter(t.to_string()))),
        );
        let body = tree.add_child(
            parent,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                flex_grow: 1.0,
                min_size: Size {
                    width: LengthPercentageAuto::length(0.0),
                    height: LengthPercentageAuto::length(260.0),
                },
                gap: Size {
                    width: LengthPercentage::length(12.0),
                    height: LengthPercentage::length(0.0),
                },
                ..Default::default()
            }),
        );
        let s = shown.clone();
        let p = push(&reqs);
        let list_box = tree.add_child(
            body,
            Panel::new(Style {
                flex_grow: 1.0,
                min_size: Size {
                    width: LengthPercentageAuto::length(0.0),
                    height: LengthPercentageAuto::length(0.0),
                },
                ..Default::default()
            }),
        );
        let list = tree.add_child(
            list_box,
            ListView::styled(0, move |i| row_view(&s.borrow(), i))
                .labeled("Colours")
                .on_select(move |_, i| p(Req::Select(i))),
        );
        let pane = tree.add_child(body, Panel::new(column(0.0)));
        if let Some(p) = tree.get_mut_quiet::<Panel>(pane) {
            p.style.size.width = Dimension::length(300.0);
        }
        // The code preview.
        let preview_rows: Rc<RefCell<Vec<StyledRow>>> = Rc::default();
        let pr = preview_rows.clone();
        let preview_box = tree.add_child(
            parent,
            Panel::new(Style {
                size: Size {
                    width: Dimension::percent(1.0),
                    height: Dimension::length(220.0),
                },
                flex_shrink: 0.0,
                ..Default::default()
            }),
        );
        let preview = tree.add_child(
            preview_box,
            ListView::styled(0, move |i| pr.borrow().get(i).cloned().unwrap_or_default())
                .labeled("Preview"),
        );
        let mut page = Self {
            reqs,
            shown,
            preview_rows,
            scheme,
            name,
            rename,
            delete,
            restore,
            list,
            pane,
            preview,
            filter: String::new(),
            selected: None,
            names,
            pane_for: None,
            demo: demos.first().cloned(),
            styler,
        };
        // Rename asks with the field's text.
        let r = page.reqs.clone();
        let field = name;
        let _ = field;
        if let Some(b) = tree.get_mut_quiet::<Button>(rename) {
            let r = r.clone();
            b.set_on_click(move |_| r.borrow_mut().push(Req::Do(Ask::Rename(String::new()))));
        }
        page.refresh(tree, current, page.names.clone());
        page
    }

    /// The scheme in use changed (an edit applied, another chosen, the
    /// list of schemes): everything shown again for `current`.
    pub fn refresh(&mut self, tree: &mut WidgetTree, current: &Theme, names: Vec<String>) {
        let user = current.path.is_some();
        if names != self.names
            && let Some(b) = tree.get_mut::<PopUpButton>(self.scheme)
        {
            b.set_options(names.clone());
        }
        self.names = names;
        if let Some(i) = self.names.iter().position(|n| *n == current.name)
            && let Some(b) = tree.get_mut::<PopUpButton>(self.scheme)
            && b.selected() != i
        {
            b.set_selected(i);
        }
        if let Some(f) = tree.get_mut::<TextField>(self.name)
            && f.text() != current.name
        {
            f.set_text(current.name.clone());
        }
        for (b, on) in [
            (self.rename, user),
            (self.delete, user),
            (self.restore, user),
        ] {
            if let Some(b) = tree.get_mut::<Button>(b) {
                b.set_enabled(on);
            }
        }
        let rows = rows(current, &self.filter);
        let same_rows = self.shown.borrow().rows == rows;
        {
            let mut s = self.shown.borrow_mut();
            s.theme = Some(current.clone());
            s.rows = rows;
        }
        if let Some(l) = tree.get_mut::<ListView>(self.list) {
            if same_rows {
                l.refresh();
            } else {
                let n = self.shown.borrow().rows.len();
                l.set_rows(n);
                let at = self
                    .selected
                    .as_ref()
                    .and_then(|k| self.shown.borrow().rows.iter().position(|r| r.key == *k));
                l.selected = at;
            }
        }
        let f = tree.frame(self.list);
        tree.invalidate(f);
        self.sync_pane(tree);
        // The preview in the scheme's colours.
        if let Some(d) = &self.demo {
            let styled = (self.styler)(d.language, d.text);
            let mono = SpanStyle {
                family: Some(theme::MONO_FONT),
                color: theme::TEXT.get(),
                ..Default::default()
            };
            let lines: Vec<StyledRow> = d
                .text
                .lines()
                .enumerate()
                .map(|(i, line)| {
                    let mut spans = vec![(0..line.len(), mono)];
                    for (r, st) in styled.get(i).into_iter().flatten() {
                        if r.end <= line.len() {
                            spans.push((
                                r.clone(),
                                SpanStyle {
                                    family: Some(theme::MONO_FONT),
                                    ..*st
                                },
                            ));
                        }
                    }
                    StyledRow {
                        text: line.to_string(),
                        spans,
                        indent: 0.0,
                        check: None,
                        mixed: false,
                    }
                })
                .collect();
            let n = lines.len();
            *self.preview_rows.borrow_mut() = lines;
            if let Some(l) = tree.get_mut::<ListView>(self.preview) {
                if l.rows() == n {
                    l.refresh();
                } else {
                    l.set_rows(n);
                }
            }
            let f = tree.frame(self.preview);
            tree.invalidate(f);
        }
    }

    /// The selected row's pane: its colour well, its styles (syntax), and
    /// back to the base's; built again when the row or its look changes.
    fn sync_pane(&mut self, tree: &mut WidgetTree) {
        let shown = self.shown.borrow();
        let Some(t) = &shown.theme else { return };
        let row = self
            .selected
            .as_ref()
            .and_then(|k| shown.rows.iter().find(|r| r.key == *k).cloned());
        let want = row.as_ref().map(|r| {
            let (c, s) = look(t, r);
            (r.key.clone(), c, s, t.path.is_some())
        });
        if self.pane_for.as_ref() == Some(&want) {
            return;
        }
        let built_in = t.path.is_none();
        let name = t.name.clone();
        drop(shown);
        self.pane_for = Some(want.clone());
        for c in tree.children(self.pane).to_vec() {
            tree.remove(c);
        }
        let Some((key, c, style, _)) = want else {
            tree.add_child(
                self.pane,
                Label::new("Choose a colour to change it.").color(theme::TEXT_MUTED),
            );
            return;
        };
        let row = Row { key };
        tree.add_child(self.pane, Label::new(row.title()).bold());
        let r = self.reqs.clone();
        tree.add_child(
            self.pane,
            ColorWell::new(rgba(c.unwrap_or(theme::TEXT.get())))
                .labeled(if c.is_some() {
                    "Colour"
                } else {
                    "Colour (the text's)"
                })
                .on_change(move |_, c| r.borrow_mut().push(Req::Color(c))),
        );
        if row.syntax().is_some() {
            for (i, (title, on)) in [
                ("Bold", style.bold),
                ("Italic", style.italic),
                ("Underline", style.underline),
                ("Strikethrough", style.strikethrough),
            ]
            .into_iter()
            .enumerate()
            {
                let r = self.reqs.clone();
                tree.add_child(
                    self.pane,
                    Toggle::new(title, on)
                        .on_change(move |_, on| r.borrow_mut().push(Req::Flag(i, on))),
                );
            }
        }
        let r = self.reqs.clone();
        tree.add_child(
            self.pane,
            Button::new("Use the Base Scheme's")
                .on_click(move |_| r.borrow_mut().push(Req::Inherit)),
        );
        if built_in {
            tree.add_child(
                self.pane,
                Label::new(format!(
                    "{name} is built in: a change makes a copy of it, your own, to change."
                ))
                .color(theme::TEXT_MUTED),
            );
        }
    }

    /// Each frame: what the page's controls asked, as the workbench's
    /// work. Selection and search are the page's own.
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Vec<Ask> {
        let reqs: Vec<Req> = self.reqs.borrow_mut().drain(..).collect();
        let mut asks = Vec::new();
        for r in reqs {
            match r {
                Req::Select(i) => {
                    self.selected = self.shown.borrow().rows.get(i).map(|r| r.key.clone());
                    self.sync_pane(tree);
                }
                Req::Filter(f) => {
                    self.filter = f;
                    let theme = self.shown.borrow().theme.clone();
                    if let Some(t) = theme {
                        let names = self.names.clone();
                        self.refresh(tree, &t, names);
                    }
                }
                Req::Scheme(i) => {
                    if let Some(n) = self.names.get(i) {
                        asks.push(Ask::Use(n.clone()));
                    }
                }
                Req::Name(_) => {}
                Req::Do(Ask::Rename(_)) => {
                    let name = tree
                        .get_mut_quiet::<TextField>(self.name)
                        .map(|f| f.text().trim().to_string())
                        .unwrap_or_default();
                    if !name.is_empty() {
                        asks.push(Ask::Rename(name));
                    }
                }
                Req::Do(a) => asks.push(a),
                Req::Color(c) => {
                    if let Some(a) = self.edit(|s, _| s.color = Some(color(c)), Some(color(c))) {
                        asks.push(a);
                    }
                }
                Req::Flag(i, on) => {
                    if let Some(a) = self.edit(
                        |s, _| match i {
                            0 => s.bold = on,
                            1 => s.italic = on,
                            2 => s.underline = on,
                            _ => s.strikethrough = on,
                        },
                        None,
                    ) {
                        asks.push(a);
                    }
                }
                Req::Inherit => {
                    if let Some(k) = &self.selected {
                        asks.push(match k.strip_prefix("syntax.") {
                            Some(n) => Ask::Syntax(n.to_string(), None),
                            None => Ask::Color(k.clone(), None),
                        });
                    }
                }
            }
        }
        asks
    }

    /// The edit of the selected row: its syntax style changed by `f`, or
    /// its colour key set to `color`.
    fn edit(&self, f: impl Fn(&mut SyntaxStyle, ()), color: Option<Color>) -> Option<Ask> {
        let key = self.selected.clone()?;
        let shown = self.shown.borrow();
        let t = shown.theme.as_ref()?;
        let row = Row { key: key.clone() };
        match row.syntax() {
            Some(n) => {
                let (_, mut s) = look(t, &row);
                f(&mut s, ());
                Some(Ask::Syntax(n.to_string(), Some(s)))
            }
            None => color.map(|c| Ask::Color(key, Some(c))),
        }
    }

    /// What the list's selection does (tests).
    pub fn select_for_tests(&self, i: usize) {
        self.reqs.borrow_mut().push(Req::Select(i));
    }

    /// What the colour well's change does (tests).
    pub fn color_for_tests(&self, c: Color) {
        self.reqs.borrow_mut().push(Req::Color(rgba(c)));
    }

    /// The selected row's key (tests).
    pub fn selected(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    /// The rows shown (tests).
    pub fn shown_rows(&self) -> Vec<Row> {
        self.shown.borrow().rows.clone()
    }
}

/// A row in the list: a swatch in its colour, then its title (a syntax
/// row's in its style).
fn row_view(shown: &Shown, i: usize) -> StyledRow {
    let Some(row) = shown.rows.get(i) else {
        return StyledRow::default();
    };
    let Some(t) = &shown.theme else {
        return StyledRow::default();
    };
    let (c, s) = look(t, row);
    let title = row.title();
    let text = format!("■  {title}");
    let swatch = "■".len();
    let mut spans = vec![(
        0..swatch,
        SpanStyle {
            color: c.unwrap_or(theme::TEXT.get()),
            ..Default::default()
        },
    )];
    if row.syntax().is_some() {
        spans.push((
            swatch + 2..text.len(),
            SpanStyle {
                color: theme::UI_TEXT.get(),
                bold: s.bold,
                italic: s.italic,
                underline: s.underline,
                strikethrough: s.strikethrough,
                family: None,
            },
        ));
    }
    StyledRow {
        text,
        spans,
        indent: 6.0,
        check: None,
        mixed: false,
    }
}
