//! The UI kitchen sink and style guide (D-369, D-398): every reusable
//! `oxide-ui` widget with what it's for, a playground to try its options
//! (the preview and its Rust follow them), its variants, and how to use it
//! well; and the foundations they share: colour, type, icons, spacing.
//!
//! ```text
//! cargo run --release -p oxide-ui --example kitchen-sink [-- --story Tabs] [--light] [--snapshot out.png]
//! ```
//!
//! The sidebar lists the pages by group (type in its field to filter
//! them); the header switches Dark and Light live; the console at the
//! bottom shows what the widgets report (clicks, toggles, selections,
//! reorders). `--story` opens on a page by name, `--light` starts in the
//! Light theme, and `--snapshot` renders one frame to a PNG and exits
//! (with `OXIDE_SNAPSHOT_WAIT`/`_INPUT` as any app's).
//!
//! A page is a [`Story`]: a blurb, options ([`Knob`]s), a function that
//! builds the preview from their values, one that writes its code, a
//! gallery of variants, and do's and don'ts.

mod chrome;
mod components;
mod foundations;
mod motion;

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use chrome::{
    NavItem, Prose, Stage, card, chip, column, eyebrow, heading, pad, row, rule, select_nav,
    shrinkable, sized,
};
use oxide_render::Icon;
use oxide_ui::kit::taffy::{AlignItems, Dimension, FlexDirection, FlexWrap, Size, Style};
use oxide_ui::kit::widgets::{
    CodeStyler, ContextMenu, DiagramRenderer, Dialog, DialogHeader, DocPopup, Label, MenuEntry,
    MenuRow, OutlineTable, Panel, PopUpButton, RadioGroup, ScrollView, SearchField,
    SegmentedControl, TabBar, TableSpot, TableView, TextField, Toast, Toaster, Toggle, scroll_view,
};
use oxide_ui::kit::{KitWindow, WidgetId, WidgetTree, WindowDelegate};
use oxide_ui::{Cx, HostOptions, icons, theme};

// ── Pages ──────────────────────────────────────────────────────────────

/// The sidebar's groups, in order.
pub const GROUPS: &[&str] = &[
    "Start",
    "Foundations",
    "Actions",
    "Inputs",
    "Navigation",
    "Collections",
    "Layout",
    "Content",
    "Feedback",
    "Overlays",
];

/// What a page builds into: the requests its widgets make, and the code
/// colours and diagrams the Markdown pages draw with.
pub struct Ctx {
    pub requests: Requests,
    pub looks: Rc<(CodeStyler, DiagramRenderer)>,
}

pub type Build = fn(&mut WidgetTree, WidgetId, &Ctx);
pub type Play = fn(&mut WidgetTree, WidgetId, &Knobs, &Ctx);

/// A page of the guide.
pub struct Story {
    pub group: &'static str,
    pub name: &'static str,
    pub icon: fn() -> &'static Icon,
    /// What it's for, in a sentence or two (shown large, under the title).
    pub lead: &'static str,
    /// Its type's path, and decisions that shaped it.
    pub api: &'static str,
    pub refs: &'static [&'static str],
    /// The playground: its options, the preview built from their values,
    /// and the code that makes that preview.
    pub knobs: &'static [Knob],
    pub play: Option<Play>,
    pub code: fn(&Knobs) -> String,
    /// Variants side by side (a foundation's whole page).
    pub gallery: Option<Build>,
    pub dos: &'static [&'static str],
    pub donts: &'static [&'static str],
}

fn stories() -> &'static [Story] {
    use std::sync::OnceLock;
    static ALL: OnceLock<Vec<Story>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut all = vec![foundations::overview()];
        all.extend(foundations::stories());
        all.extend(components::stories());
        // In the sidebar's order: by group, then as listed.
        all.sort_by_key(|s| GROUPS.iter().position(|g| *g == s.group).unwrap_or(99));
        all
    })
}

// ── Knobs: a playground's options ──────────────────────────────────────

/// An option in a playground.
#[derive(Clone, Copy, Debug)]
pub enum Knob {
    /// On or off.
    Toggle(&'static str, bool),
    /// One of a few (a segmented control, or a pop-up past four).
    Choice(&'static str, &'static [&'static str], usize),
    /// One of a few, stacked as radio buttons (titles too long for a
    /// segmented control).
    Radio(&'static str, &'static [&'static str], usize),
    /// Free text.
    Text(&'static str, &'static str),
}

impl Knob {
    fn name(&self) -> &'static str {
        match self {
            Knob::Toggle(n, _)
            | Knob::Choice(n, _, _)
            | Knob::Radio(n, _, _)
            | Knob::Text(n, _) => n,
        }
    }

    fn default(&self) -> Value {
        match self {
            Knob::Toggle(_, on) => Value::On(*on),
            Knob::Choice(_, _, i) | Knob::Radio(_, _, i) => Value::Pick(*i),
            Knob::Text(_, t) => Value::Text(t.to_string()),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    On(bool),
    Pick(usize),
    Text(String),
}

/// A playground's options and their values, read by name.
pub struct Knobs {
    defs: &'static [Knob],
    values: Vec<Value>,
}

impl Knobs {
    fn new(defs: &'static [Knob]) -> Self {
        Self {
            defs,
            values: defs.iter().map(Knob::default).collect(),
        }
    }

    fn at(&self, name: &str) -> (&Knob, &Value) {
        let i = self
            .defs
            .iter()
            .position(|k| k.name() == name)
            .unwrap_or_else(|| panic!("no knob named {name}"));
        (&self.defs[i], &self.values[i])
    }

    /// Whether the page has an option of this name (pages that share a
    /// preview differ in theirs).
    pub fn has(&self, name: &str) -> bool {
        self.defs.iter().any(|k| k.name() == name)
    }

    /// A toggle's value.
    pub fn on(&self, name: &str) -> bool {
        matches!(self.at(name).1, Value::On(true))
    }

    /// A choice's index.
    pub fn pick(&self, name: &str) -> usize {
        match self.at(name).1 {
            Value::Pick(i) => *i,
            _ => 0,
        }
    }

    /// A choice's option.
    pub fn choice(&self, name: &str) -> &'static str {
        match self.at(name) {
            (Knob::Choice(_, options, _) | Knob::Radio(_, options, _), Value::Pick(i)) => {
                options[*i]
            }
            _ => "",
        }
    }

    /// A text option's value.
    pub fn text(&self, name: &str) -> &str {
        match self.at(name).1 {
            Value::Text(t) => t,
            _ => "",
        }
    }
}

// ── Requests: what widgets ask the window for ──────────────────────────

#[derive(Clone, Debug)]
pub enum Request {
    /// A line in the console.
    Log(String),
    /// Show a page.
    Show(usize),
    /// Filter the sidebar.
    Filter(String),
    /// A playground option changed; put them all back.
    Knob(usize, Value),
    Reset,
    /// Open a dialog, a context menu at a point.
    Dialog,
    HeadedDialog,
    Menu((f32, f32)),
    /// Reorder a tab bar's tabs.
    Reorder(WidgetId, usize, usize),
    /// Play a fade again in a holder.
    Replay(WidgetId),
    /// Start or stop these buttons loading.
    Loading(Vec<WidgetId>),
    /// Switch the theme (0: Dark, 1: Light).
    Theme(usize),
    /// Show these toasts (the window's toaster gives their ids).
    Toasts(Vec<Toast>),
    /// An outline table's rows filtered.
    OutlineFilter(WidgetId, String),
    /// A table's rows filtered; its right-click menu (D-386).
    TableFilter(WidgetId, String),
    TableMenu(WidgetId, (f32, f32), TableSpot),
}

pub type Requests = Rc<RefCell<Vec<Request>>>;

pub fn log(r: &Requests, text: impl Into<String>) {
    r.borrow_mut().push(Request::Log(text.into()));
}

/// Code colours and diagrams as OxIDE's previews draw them (D-385).
fn doc_looks() -> (CodeStyler, DiagramRenderer) {
    use oxide_workbench::language::{self, Language};
    let langs: Vec<Box<dyn Language>> = vec![
        Box::new(oxide_lang_rust::Rust),
        Box::new(oxide_lang_typescript::TypeScript),
        Box::new(oxide_lang_json::Json),
        Box::new(oxide_lang_mermaid::Mermaid),
    ];
    let c = language::contributions(&langs);
    (
        language::code_styler(c.grammars),
        language::diagram_renderer(&c.diagrams),
    )
}

/// Code as a Markdown fence, for a `DocPopup`.
fn fenced(code: &str) -> String {
    format!("```rust\n{}\n```", code.trim_end())
}

// ── The window ─────────────────────────────────────────────────────────

struct Sink {
    ctx: Ctx,
    shown: Option<usize>,
    /// The sidebar's items (by page) and group captions (by group).
    nav: Vec<WidgetId>,
    captions: Vec<(WidgetId, &'static str)>,
    crumb: WidgetId,
    content: WidgetId,
    /// The playground's options, its stage and its code.
    knobs: Knobs,
    stage: Option<WidgetId>,
    code: Option<WidgetId>,
    console: WidgetId,
    lines: Vec<String>,
    menu_chosen: Rc<Cell<Option<usize>>>,
    /// A table's open menu: the table and the choice.
    table_menu: Option<(WidgetId, Rc<Cell<Option<usize>>>)>,
    /// The dialog shown, and the cell its choice lands in.
    dialog: Option<(WidgetId, Rc<Cell<Option<usize>>>)>,
    /// The sidebar's list, and the hairline under the filter that shows
    /// while it's scrolled (and whether it does).
    nav_scroll: WidgetId,
    nav_line: WidgetId,
    nav_scrolled: bool,
    /// Toasts, at the window's bottom right; the last one's id.
    toaster: Toaster,
    toast_id: u64,
}

impl Sink {
    /// Build page `i`; `keep` keeps the playground's values (a theme
    /// switch), else they start from their defaults.
    fn show(&mut self, tree: &mut WidgetTree, i: usize, keep: bool) {
        let story = &stories()[i];
        if let Some(old) = self.shown {
            select_nav(tree, self.nav[old], false);
        }
        select_nav(tree, self.nav[i], true);
        if !keep || self.shown != Some(i) {
            self.knobs = Knobs::new(story.knobs);
        }
        self.shown = Some(i);
        for c in tree.children(self.content).to_vec() {
            tree.remove(c);
        }
        if let Some(l) = tree.get_mut::<Label>(self.crumb) {
            l.set_text(format!("{}  ›  {}", story.group, story.name));
        }
        self.stage = None;
        self.code = None;
        let doc = self.content;
        self.page_head(tree, doc, story);
        if let Some(play) = story.play {
            self.playground(tree, doc, story, play);
        }
        if let Some(gallery) = story.gallery {
            let body = if story.play.is_some() {
                heading(
                    tree,
                    doc,
                    "Variants",
                    Some("The states and variants you'll meet, side by side."),
                )
            } else {
                doc
            };
            gallery(tree, body, &self.ctx);
        }
        if !story.dos.is_empty() || !story.donts.is_empty() {
            guidelines(tree, doc, story);
        }
        tree.set_needs_layout();
        tree.invalidate_all();
    }

    fn page_head(&self, tree: &mut WidgetTree, doc: WidgetId, story: &Story) {
        let head = tree.add_child(doc, Panel::new(column(10.0)));
        tree.add_child(
            head,
            Label::new(story.group.to_uppercase())
                .size(11.0)
                .bold()
                .color(theme::LINK_BRIGHT),
        );
        tree.add_child(head, Label::new(story.name).size(30.0).bold());
        tree.add_child(
            head,
            Prose::new(story.lead)
                .size(15.0)
                .color(theme::UI_TEXT_SECONDARY)
                .max_width(720.0),
        );
        if !story.api.is_empty() || !story.refs.is_empty() {
            let mut chips = row(6.0);
            chips.margin.top = oxide_ui::kit::taffy::LengthPercentageAuto::length(6.0);
            let chips = tree.add_child(head, Panel::new(chips));
            if !story.api.is_empty() {
                chip(tree, chips, story.api, true);
            }
            for r in story.refs {
                chip(tree, chips, r, false);
            }
        }
    }

    /// The playground: the stage and its options side by side, the code
    /// under them.
    fn playground(&mut self, tree: &mut WidgetTree, doc: WidgetId, story: &Story, play: Play) {
        let s = heading(
            tree,
            doc,
            "Playground",
            Some("Change the options: the preview and its code follow."),
        );
        let frame = tree.add_child(s, card(column(0.0)).clipping());
        let mut top = row(0.0);
        top.flex_wrap = FlexWrap::NoWrap;
        top.align_items = AlignItems::STRETCH;
        let top = tree.add_child(frame, Panel::new(top));
        let mut holder = column(0.0);
        holder.flex_grow = 1.0;
        holder.min_size = shrinkable();
        holder.padding = pad(16.0, 16.0, 16.0, 16.0);
        let holder = tree.add_child(top, Panel::new(holder));
        let stage = tree.add_child(holder, Stage::new(240.0));
        play(tree, stage, &self.knobs, &self.ctx);
        self.stage = Some(stage);

        if !story.knobs.is_empty() {
            tree.add_child(
                top,
                Panel::new(Style {
                    flex_shrink: 0.0,
                    size: Size {
                        width: Dimension::length(1.0),
                        height: Dimension::auto(),
                    },
                    ..Default::default()
                })
                .background(theme::SEPARATOR),
            );
            let mut side = column(16.0);
            side.flex_shrink = 0.0;
            side.size.width = Dimension::length(252.0);
            side.padding = pad(18.0, 20.0, 18.0, 20.0);
            let side = tree.add_child(top, Panel::new(side));
            let mut head = row(0.0);
            head.flex_wrap = FlexWrap::NoWrap;
            head.justify_content = oxide_ui::kit::taffy::JustifyContent::SPACE_BETWEEN;
            let head = tree.add_child(side, Panel::new(head));
            tree.add_child(head, eyebrow("Options"));
            let r = self.ctx.requests.clone();
            tree.add_child(
                head,
                oxide_ui::kit::widgets::Link::new("Reset")
                    .on_click(move |_| r.borrow_mut().push(Request::Reset)),
            );
            for (i, knob) in story.knobs.iter().enumerate() {
                self.control(tree, side, i, knob);
            }
        }

        rule(tree, frame);
        let mut foot = column(8.0);
        foot.padding = pad(14.0, 20.0, 16.0, 20.0);
        let foot = tree.add_child(frame, Panel::new(foot));
        tree.add_child(foot, eyebrow("Rust"));
        let code = DocPopup::embedded(&fenced(&(story.code)(&self.knobs)), Some(&self.ctx.looks.0));
        self.code = Some(tree.add_child(foot, code));
    }

    /// A control for option `i`, showing its current value.
    fn control(&self, tree: &mut WidgetTree, side: WidgetId, i: usize, knob: &Knob) {
        let r = self.ctx.requests.clone();
        let value = self.knobs.values[i].clone();
        let send = move |v: Value| r.borrow_mut().push(Request::Knob(i, v));
        if let Knob::Toggle(name, _) = knob {
            tree.add_child(
                side,
                Toggle::new(*name, value == Value::On(true))
                    .on_change(move |_, on| send(Value::On(on))),
            );
            return;
        }
        let field = tree.add_child(side, Panel::new(column(6.0)));
        tree.add_child(
            field,
            Label::new(knob.name())
                .size(12.0)
                .color(theme::UI_TEXT_SECONDARY),
        );
        match (knob, value) {
            (Knob::Choice(_, options, _), Value::Pick(at)) => {
                let names: Vec<String> = options.iter().map(|o| o.to_string()).collect();
                let chars: usize = options.iter().map(|o| o.chars().count()).sum();
                if options.len() <= 4 && chars <= 26 {
                    // It fills its parent's width: a box for it.
                    let b = tree.add_child(field, Panel::new(sized(212.0, 28.0)));
                    tree.add_child(
                        b,
                        SegmentedControl::new(names, at)
                            .on_change(move |_, i| send(Value::Pick(i))),
                    );
                } else {
                    tree.add_child(
                        field,
                        PopUpButton::new(names, at)
                            .width(212.0)
                            .on_change(move |_, i| send(Value::Pick(i))),
                    );
                }
            }
            (Knob::Radio(name, options, _), Value::Pick(at)) => {
                let names: Vec<String> = options.iter().map(|o| o.to_string()).collect();
                tree.add_child(
                    field,
                    RadioGroup::new(names, at)
                        .labeled(*name)
                        .on_change(move |_, i| send(Value::Pick(i))),
                );
            }
            (Knob::Text(name, _), Value::Text(t)) => {
                let mut f = TextField::new(*name).width(212.0);
                f.set_text(t);
                tree.add_child(
                    field,
                    f.on_change(move |_, t| send(Value::Text(t.to_string()))),
                );
            }
            _ => {}
        }
    }

    /// An option changed: the preview and its code again.
    fn replay(&mut self, tree: &mut WidgetTree) {
        let (Some(i), Some(stage)) = (self.shown, self.stage) else {
            return;
        };
        let story = &stories()[i];
        let Some(play) = story.play else {
            return;
        };
        for c in tree.children(stage).to_vec() {
            tree.remove(c);
        }
        play(tree, stage, &self.knobs, &self.ctx);
        let f = tree.frame(stage);
        tree.invalidate(f);
        if let Some(code) = self.code {
            let md = fenced(&(story.code)(&self.knobs));
            let looks = self.ctx.looks.clone();
            if let Some(d) = tree.get_mut::<DocPopup>(code) {
                d.set_markdown(&md, Some(&looks.0));
            }
        }
        tree.set_needs_layout();
    }

    fn note(&mut self, tree: &mut WidgetTree, line: String) {
        self.lines.push(line);
        let start = self.lines.len().saturating_sub(4);
        let text = self.lines[start..].join("     ");
        if let Some(l) = tree.get_mut::<Label>(self.console) {
            l.set_text(text);
            l.set_color(theme::UI_TEXT_LABEL);
        }
    }

    /// Hide the pages (and groups) whose names don't hold `text`.
    fn filter(&mut self, tree: &mut WidgetTree, text: &str) {
        let text = text.to_lowercase();
        let all = stories();
        for (i, id) in self.nav.iter().enumerate() {
            let s = &all[i];
            let shown = text.is_empty()
                || s.name.to_lowercase().contains(&text)
                || s.group.to_lowercase().contains(&text);
            tree.set_hidden(*id, !shown);
        }
        for (id, group) in &self.captions {
            let any = all
                .iter()
                .zip(&self.nav)
                .any(|(s, n)| s.group == *group && !tree.is_hidden(*n));
            tree.set_hidden(*id, !any);
        }
        tree.set_needs_layout();
    }
}

/// Do's and don'ts, side by side.
fn guidelines(tree: &mut WidgetTree, doc: WidgetId, story: &Story) {
    let s = heading(tree, doc, "Guidelines", None);
    let mut both = row(16.0);
    both.flex_wrap = FlexWrap::NoWrap;
    both.align_items = AlignItems::STRETCH;
    let both = tree.add_child(s, Panel::new(both));
    for (title, items, mark, color) in [
        ("Do", story.dos, "✓", theme::SUCCESS),
        ("Don't", story.donts, "×", theme::ERROR_TEXT),
    ] {
        if items.is_empty() {
            continue;
        }
        let mut st = column(12.0);
        st.flex_grow = 1.0;
        st.flex_basis = Dimension::length(0.0);
        st.min_size = shrinkable();
        st.padding = pad(18.0, 20.0, 20.0, 20.0);
        let c = tree.add_child(both, card(st));
        // A bar of the verdict's colour along the top.
        tree.add_child(
            c,
            Panel::new(sized(28.0, 3.0)).background(color).rounded(1.5),
        );
        tree.add_child(c, Label::new(title).size(14.0).bold().color(color));
        for item in items {
            let mut line = row(10.0);
            line.flex_wrap = FlexWrap::NoWrap;
            line.align_items = AlignItems::FLEX_START;
            let l = tree.add_child(c, Panel::new(line));
            tree.add_child(l, Label::new(mark).size(12.0).bold().color(color));
            let mut p = Prose::new(item).color(theme::UI_TEXT_LABEL);
            p = p.max_width(f32::INFINITY);
            tree.add_child(l, p);
        }
    }
}

impl WindowDelegate for Sink {
    fn will_draw(&mut self, tree: &mut WidgetTree, _cx: &Cx) {
        if let Some((id, chosen)) = &self.table_menu
            && let Some(i) = chosen.take()
        {
            let id = *id;
            self.table_menu = None;
            if let Some(t) = tree.get_mut::<TableView>(id) {
                match i {
                    0 | 1 => t.insert_row(i == 1),
                    2 => t.delete_rows(),
                    3 | 4 => t.insert_column(i == 4, "new"),
                    _ => t.delete_column(),
                }
            }
            self.note(tree, format!("Table: menu item {i}"));
        }
        // A button or Escape answered the dialog: close it.
        if let Some((id, choice)) = &self.dialog
            && let Some(i) = choice.take()
        {
            let id = *id;
            self.dialog = None;
            tree.close_overlay(id);
            let button = if i == 1 { "OK" } else { "Cancel" };
            self.note(tree, format!("Dialog: {button}"));
        }
        // The hairline under the sidebar's filter, while its list is
        // scrolled (one read of the offset a frame).
        let scrolled = tree
            .get_mut_quiet::<ScrollView>(self.nav_scroll)
            .is_some_and(|s| s.offset().1 > 0.0);
        if scrolled != self.nav_scrolled {
            self.nav_scrolled = scrolled;
            let paint: oxide_ui::theme::Paint = if scrolled {
                theme::SEPARATOR.into()
            } else {
                theme::PANEL.into()
            };
            if let Some(p) = tree.get_mut_quiet::<Panel>(self.nav_line) {
                p.background = Some(paint);
            }
            let f = tree.frame(self.nav_line);
            tree.invalidate(f);
        }
        if let Some(i) = self.menu_chosen.take() {
            self.note(tree, format!("Context menu: item {i}"));
        }
        let requests: Vec<Request> = self.ctx.requests.borrow_mut().drain(..).collect();
        let mut replay = false;
        for r in requests {
            match r {
                Request::Log(line) => self.note(tree, line),
                Request::Show(i) => {
                    if Some(i) != self.shown && i < stories().len() {
                        self.show(tree, i, false);
                    }
                }
                Request::Filter(text) => self.filter(tree, &text),
                Request::Knob(i, v) => {
                    if self.knobs.values.get(i) != Some(&v) && i < self.knobs.values.len() {
                        self.knobs.values[i] = v;
                        replay = true;
                    }
                }
                Request::Reset => {
                    if let Some(i) = self.shown {
                        self.show(tree, i, false);
                    }
                }
                Request::Dialog => {
                    self.dialog = Some(Dialog::show(
                        tree,
                        "Delete the file?",
                        &["It goes to the Trash; Local History keeps its text."],
                        &["Cancel", "Delete"],
                        1,
                        0,
                    ));
                }
                Request::HeadedDialog => {
                    let header = DialogHeader {
                        icon: icons::vcs_branch(),
                        color: theme::ACCENT.into(),
                        title: "Name the Branch",
                        about: "It starts at the current commit.",
                    };
                    let form = |tree: &mut WidgetTree, body: WidgetId| {
                        let field = TextField::new("feature/name").width(360.0);
                        let field = tree.add_child(body, field);
                        tree.set_focus(Some(field));
                    };
                    let buttons = ["Cancel", "Create"];
                    let form = Box::new(form);
                    self.dialog = Some(Dialog::show_headed(tree, header, form, &buttons, 1, 0));
                }
                Request::Menu(at) => {
                    ContextMenu::show(
                        tree,
                        components::menu_entries(),
                        at,
                        self.menu_chosen.clone(),
                    );
                }
                Request::TableFilter(id, text) => {
                    if let Some(t) = tree.get_mut::<TableView>(id) {
                        t.set_filter(&text);
                    }
                }
                Request::OutlineFilter(id, text) => {
                    if let Some(t) = tree.get_mut::<OutlineTable>(id) {
                        t.set_filter(&text);
                    }
                }
                Request::TableMenu(id, at, spot) => {
                    let row = |t: &str, i| MenuEntry::Item(MenuRow::new(t, i));
                    let on_cell = !matches!(spot, TableSpot::Empty);
                    let entries = vec![
                        row("Insert Row Above", 0),
                        row("Insert Row Below", 1),
                        MenuEntry::Item(MenuRow::new("Delete Rows", 2).enabled(on_cell)),
                        MenuEntry::Separator,
                        row("Insert Column Left", 3),
                        row("Insert Column Right", 4),
                        MenuEntry::Item(MenuRow::new("Delete Column", 5).enabled(on_cell)),
                    ];
                    let chosen: Rc<Cell<Option<usize>>> = Rc::default();
                    ContextMenu::show(tree, entries, at, chosen.clone());
                    self.table_menu = Some((id, chosen));
                }
                Request::Reorder(bar, from, to) => {
                    if let Some(b) = tree.get_mut::<TabBar>(bar) {
                        let mut items = b.tabs().to_vec();
                        let t = items.remove(from);
                        items.insert(to.min(items.len()), t);
                        b.set_tabs(items, Some(to));
                    }
                    self.note(tree, format!("Tabs: moved {from} to {to}"));
                }
                Request::Replay(holder) => components::fade_into(tree, holder),
                Request::Loading(ids) => {
                    let mut on = false;
                    for id in ids {
                        if let Some(b) = tree.get_mut::<oxide_ui::kit::widgets::Button>(id) {
                            on = !b.is_loading();
                            b.set_loading(on);
                        }
                    }
                    self.note(tree, format!("Loading: {on}"));
                }
                Request::Toasts(toasts) => {
                    for mut t in toasts {
                        self.toast_id += 1;
                        t.id = self.toast_id;
                        self.toaster.push(t);
                    }
                }
                Request::Theme(i) => {
                    let name = if i == 0 { "Dark" } else { "Light" };
                    if let Some(t) = theme::builtin(name) {
                        theme::set_current(t.clone());
                        tree.theme_changed();
                        tree.invalidate_all();
                        // Code colours and diagrams carry the theme's
                        // colours, and swatches print them: the page
                        // again, its options kept.
                        self.ctx.looks = Rc::new(doc_looks());
                        if let Some(s) = self.shown {
                            self.show(tree, s, true);
                        }
                    }
                }
            }
        }
        if let Some(root) = tree.root() {
            let area = tree.frame(root);
            self.toaster.run(tree, area);
        }
        for (id, link) in self.toaster.take_clicked() {
            self.note(tree, format!("Toast {id}: link {link}"));
        }
        if replay {
            self.replay(tree);
        }
    }
}

fn main() {
    let mut start = 0;
    let mut light = false;
    let mut snapshot = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--story" => {
                let name = args.next().unwrap_or_default().to_lowercase();
                start = stories()
                    .iter()
                    .position(|s| s.name.to_lowercase().starts_with(&name))
                    .unwrap_or(0);
            }
            "--light" => light = true,
            "--snapshot" => snapshot = args.next().map(PathBuf::from),
            _ => {}
        }
    }
    if light && let Some(t) = theme::builtin("Light") {
        theme::set_current(t.clone());
    }
    let requests: Requests = Rc::default();
    let ctx = Ctx {
        requests: requests.clone(),
        looks: Rc::new(doc_looks()),
    };

    // The window: two islands on the shell, as OxIDE's own frame.
    let mut tree = WidgetTree::new();
    let mut root = row(6.0);
    root.flex_wrap = FlexWrap::NoWrap;
    root.align_items = AlignItems::STRETCH;
    root.size = Size {
        width: Dimension::percent(1.0),
        height: Dimension::percent(1.0),
    };
    root.padding = pad(6.0, 6.0, 6.0, 6.0);
    let root = tree.add(Panel::new(root).background(theme::SHELL));
    tree.set_root(root);

    // ── The sidebar: the brand, a filter, the pages by group.
    let mut side = column(0.0);
    side.flex_shrink = 0.0;
    side.size.width = Dimension::length(248.0);
    let sidebar = tree.add_child(
        root,
        Panel::new(side)
            .island(10.0, theme::SHELL)
            .background(theme::PANEL),
    );
    let mut brand = row(10.0);
    brand.flex_wrap = FlexWrap::NoWrap;
    brand.flex_shrink = 0.0;
    // Room for the window's buttons above it.
    brand.padding = pad(44.0, 16.0, 14.0, 16.0);
    let brand = tree.add_child(sidebar, Panel::new(brand));
    let mut mark = sized(30.0, 30.0);
    mark.align_items = AlignItems::CENTER;
    mark.justify_content = oxide_ui::kit::taffy::JustifyContent::CENTER;
    let mark = tree.add_child(
        brand,
        Panel::new(mark).background(theme::ACCENT).rounded(8.0),
    );
    tree.add_child(
        mark,
        Label::new("Ox")
            .size(13.0)
            .bold()
            .color(theme::TEXT_ON_ACCENT),
    );
    let names = tree.add_child(brand, Panel::new(column(1.0)));
    tree.add_child(names, Label::new("OxIDE").size(14.0).bold());
    tree.add_child(
        names,
        Label::new("Design System")
            .size(12.0)
            .color(theme::UI_TEXT_SECONDARY),
    );
    let mut find = sized(216.0, 30.0);
    find.margin.left = oxide_ui::kit::taffy::LengthPercentageAuto::length(16.0);
    find.margin.bottom = oxide_ui::kit::taffy::LengthPercentageAuto::length(10.0);
    let find = tree.add_child(sidebar, Panel::new(find));
    let r = requests.clone();
    tree.add_child(
        find,
        SearchField::new("Filter pages")
            .on_change(move |_, t| r.borrow_mut().push(Request::Filter(t.to_string()))),
    );
    let mut list = Style {
        flex_grow: 1.0,
        min_size: shrinkable(),
        ..column(0.0)
    };
    list.flex_direction = FlexDirection::Column;
    // A hairline under the filter while the pages are scrolled under it
    // (always its row, so showing it moves nothing).
    let nav_line = tree.add_child(
        sidebar,
        Panel::new(Style {
            flex_shrink: 0.0,
            size: Size {
                width: Dimension::auto(),
                height: Dimension::length(1.0),
            },
            ..Default::default()
        })
        .background(theme::PANEL),
    );
    let list = tree.add_child(sidebar, Panel::new(list));
    let mut items = column(1.0);
    items.padding = pad(4.0, 10.0, 16.0, 10.0);
    let (nav_scroll, items) = scroll_view(&mut tree, list, items);
    let mut nav = Vec::new();
    let mut captions = Vec::new();
    let mut group = "";
    for (i, s) in stories().iter().enumerate() {
        if s.group != group {
            group = s.group;
            let mut c = column(0.0);
            c.padding = pad(if i == 0 { 4.0 } else { 16.0 }, 8.0, 6.0, 8.0);
            let c = tree.add_child(items, Panel::new(c));
            tree.add_child(c, eyebrow(group));
            captions.push((c, group));
        }
        let r = requests.clone();
        nav.push(tree.add_child(
            items,
            NavItem::new(s.name, (s.icon)(), move |_| {
                r.borrow_mut().push(Request::Show(i))
            }),
        ));
    }

    // ── The page: a bar, the page (scrolling), the console.
    let mut main_style = column(0.0);
    main_style.flex_grow = 1.0;
    main_style.min_size = shrinkable();
    let stage = tree.add_child(
        root,
        Panel::new(main_style)
            .island(10.0, theme::SHELL)
            .background(theme::BG),
    );
    let mut bar = row(12.0);
    bar.flex_wrap = FlexWrap::NoWrap;
    bar.flex_shrink = 0.0;
    bar.justify_content = oxide_ui::kit::taffy::JustifyContent::SPACE_BETWEEN;
    bar.padding = pad(10.0, 14.0, 10.0, 24.0);
    let bar = tree.add_child(stage, Panel::new(bar));
    let crumb = tree.add_child(
        bar,
        Label::new("").size(12.0).color(theme::UI_TEXT_SECONDARY),
    );
    let r = requests.clone();
    // The theme switch, in a box of its own (it fills its width).
    let switch = tree.add_child(bar, Panel::new(sized(150.0, 28.0)));
    tree.add_child(
        switch,
        SegmentedControl::new(vec!["Dark".into(), "Light".into()], usize::from(light))
            .on_change(move |_, i| r.borrow_mut().push(Request::Theme(i))),
    );
    rule(&mut tree, stage);
    let body = tree.add_child(
        stage,
        Panel::new(Style {
            flex_grow: 1.0,
            min_size: shrinkable(),
            ..column(0.0)
        }),
    );
    let mut doc = column(44.0);
    doc.padding = pad(36.0, 48.0, 56.0, 48.0);
    doc.max_size.width = oxide_ui::kit::taffy::LengthPercentageAuto::length(1080.0);
    let (_, content) = scroll_view(&mut tree, body, doc);
    rule(&mut tree, stage);
    let mut foot = row(10.0);
    foot.flex_wrap = FlexWrap::NoWrap;
    foot.flex_shrink = 0.0;
    foot.padding = pad(8.0, 24.0, 9.0, 24.0);
    let footer = tree.add_child(stage, Panel::new(foot));
    tree.add_child(footer, eyebrow("Console"));
    let mut console_text = oxide_ui::kit::widgets::ui_style(11.5);
    console_text.family = theme::MONO_FONT.into();
    let console = tree.add_child(
        footer,
        Label::new("Events from the widgets show here.")
            .text_style(console_text)
            .color(theme::UI_TEXT_MUTED)
            .elide(),
    );

    let mut sink = Sink {
        ctx,
        shown: None,
        nav,
        captions,
        crumb,
        content,
        knobs: Knobs::new(&[]),
        stage: None,
        code: None,
        console,
        lines: Vec::new(),
        menu_chosen: Rc::default(),
        table_menu: None,
        dialog: None,
        nav_scroll,
        nav_line,
        nav_scrolled: false,
        toaster: Toaster::new(),
        toast_id: 0,
    };
    sink.show(&mut tree, start, false);
    oxide_ui::run(
        KitWindow::new("OxIDE Design System", tree, sink),
        HostOptions {
            title: "OxIDE Design System".into(),
            size: (1320.0, 860.0),
            frame: None,
            background: theme::SHELL.into(),
            snapshot,
            transparent_titlebar: true,
        },
    );
}
