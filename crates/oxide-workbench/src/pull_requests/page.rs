//! A pull request's page (D-1148), as GitHub draws it: a column at most
//! 1280 px wide, centred in the tab. The title and state are on top, and
//! under them the Conversation, Commits, Checks and Files changed tabs
//! (Files changed in `files.rs`). The conversation is a timeline down a rail: a card
//! for each comment beside its author's avatar, a line for each thing that
//! happened, reviews with their threads, the merge box and a comment box at
//! the end. A sidebar to the right (above, when the tab is narrow) lists
//! the reviewers, assignees, labels, milestone and participants.
//!
//! The page is built again from its data when that changes, or when a tab
//! or a fold is switched. What's typed in the comment box survives that.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use oxide_render::{Color, Icon, Quad, Rect, ShapedLine, TextStyle};
use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, FlexWrap, JustifyContent, LengthPercentage,
    LengthPercentageAuto, Size, Style,
};
use oxide_ui::kit::widgets::doc_popup::DocPopup;
use oxide_ui::kit::widgets::{
    Avatar, Button, ButtonSize, CodeStyler, DocImage, Hairline, IconBar, ImageLoader, Label, Link,
    Panel, ScrollView, Spinner, TabBar, TabItem, TextField, ui_style,
};
use oxide_ui::kit::{AccessCx, DrawCx, Event, EventCx, MeasureCx, Widget, WidgetId, WidgetTree};
use oxide_ui::theme::{self, Paint, Token};

use super::format::{self, Format};

mod files;
use super::{MenuItem, PrAsk, Shared};
use crate::github_pr::{
    self, CheckState, Comment, Event as PrEvent, Item, PageThread, Person, PrPage,
};
pub use files::FilesAsk;

/// The page's column at its widest, padding included (GitHub's 1280 px
/// container).
pub const PAGE_WIDTH: f32 = 1280.0;
/// The page's column's padding at either side.
const PAGE_PAD: f32 = 32.0;
/// The sidebar's width beside the timeline.
const SIDEBAR_W: f32 = 256.0;
/// Narrower than this, the sidebar goes above the timeline.
pub const NARROW: f32 = 900.0;
/// An author's avatar beside their card, and the gap to it.
const AVATAR: f32 = 40.0;
const GUTTER: f32 = 16.0;
/// Where the timeline's rail runs, from the timeline's left.
const RAIL_X: f32 = AVATAR + GUTTER + 20.0;
/// An event's icon's disc, centred on the rail.
const DISC: f32 = 28.0;
/// Pictures are fetched at this size (twice the largest shown).
const AVATAR_PX: u32 = 80;

/// The page's tabs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Conversation,
    Commits,
    Checks,
    /// Files changed (D-1150).
    Files,
}

/// What a page's own controls change (handled by the page, through the
/// workbench, which passes them back).
#[derive(Clone, Debug, PartialEq)]
pub enum PageAsk {
    Tab(Tab),
    Preview(bool),
    /// Show a resolved thread's comments, or fold them again.
    Resolved(String),
    /// The merge box's checks shown or hidden.
    Checks,
    /// Merge with this method: the confirmation shown (`None`: cancelled).
    Confirm(Option<&'static str>),
    /// The merge button's method.
    Method(&'static str),
    /// A comment (its id) opened for editing, or the editor closed.
    Edit(Option<String>),
    /// A comment's new text (its id), shown at once while GitHub saves it.
    Edited(String, String),
    /// A thread's reply box (its id) opened, or closed.
    Reply(Option<String>),
    /// A comment quoted in the comment box (Quote Reply).
    Quote(String),
    /// A formatting toolbar's button, on its field's selection.
    Format(Field, Format),
    /// The Files changed tab's own controls.
    Files(FilesAsk),
}

/// The page's text fields, which keep the focus through a rebuild.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Composer,
    Editor,
    Reply,
    /// A comment on a line in Files changed.
    Line,
}

/// A file's icon by its name.
/// What a control asks for, given where its menu goes.
type AskAt = Box<dyn Fn((f32, f32)) -> PrAsk>;

pub type IconFor = Rc<dyn Fn(&str) -> Icon>;

/// What the page needs from the workbench to draw: how code is coloured
/// and where pictures come from.
#[derive(Clone)]
pub struct Env {
    pub styler: CodeStyler,
    pub images: ImageLoader,
    pub now: i64,
    /// A file's icon by its name.
    pub icons: IconFor,
}

/// A pull request's page in its tab.
pub struct Page {
    pub data: PrPage,
    pub host: WidgetId,
    /// The viewers' header (D-1112) over the page: its row (the actions
    /// at the right) and its info line.
    bar: WidgetId,
    info: WidgetId,
    /// The page's column's scroll view, and the column.
    scroll: WidgetId,
    doc: WidgetId,
    /// Files changed: its files, state and widgets.
    pub files: files::FilesState,
    /// The timeline and the sidebar, side by side or stacked.
    row: Option<(WidgetId, WidgetId)>,
    narrow: Option<bool>,
    pub tab: Tab,
    /// The column's width while it widens to the tab's (Files changed)
    /// or narrows back to the page's: a spring, and when it last moved.
    widen: Option<(oxide_ui::anim::Spring, std::time::Instant)>,
    /// Which way it's going (to Files changed's width, true).
    wide: bool,
    preview: bool,
    resolved_open: HashSet<String>,
    checks_open: bool,
    confirm: Option<&'static str>,
    pub method: &'static str,
    draft: Rc<RefCell<String>>,
    merge_text: Rc<RefCell<(String, String)>>,
    composer: Option<WidgetId>,
    /// The comment being edited (its id), its text and field.
    editing: Option<String>,
    edit_text: Rc<RefCell<String>>,
    editor: Option<WidgetId>,
    /// The thread being replied in (its id), the reply and its field.
    replying: Option<String>,
    reply_text: Rc<RefCell<String>>,
    replier: Option<WidgetId>,
    /// The field to focus once the page is built.
    focus_next: Option<Field>,
    /// Avatars waiting for their pictures (the picture's address).
    pub avatars: Vec<(String, WidgetId)>,
    /// Documents whose pictures may arrive.
    pub docs: Vec<WidgetId>,
    /// Data that came while you were typing, shown once you aren't.
    pub waiting: Option<PrPage>,
    /// When it was last read.
    pub read_at: std::time::Instant,
}

/// A picture's address at the size the page fetches.
pub fn avatar_url(url: &str) -> String {
    if url.is_empty() {
        return String::new();
    }
    let sep = if url.contains('?') { '&' } else { '?' };
    format!("{url}{sep}s={AVATAR_PX}")
}

impl Page {
    /// A new page for `data`, built under a new host.
    pub fn new(
        tree: &mut WidgetTree,
        data: PrPage,
        shared: &Rc<RefCell<Shared>>,
        env: &Env,
        method: &'static str,
    ) -> Self {
        let host = tree.add(
            Panel::new(Style {
                flex_direction: FlexDirection::Column,
                size: Size {
                    width: Dimension::percent(1.0),
                    height: Dimension::percent(1.0),
                },
                ..Default::default()
            })
            .background(theme::BG),
        );
        // The viewers' header, fixed over the scrolling page: what it is
        // at the left, Checkout and Open in Browser at the right.
        let (bar, info) = crate::viewers::header(tree, host, "");
        // A column at most 1280 px wide, centred, as Agents' log (D-271).
        let scroll = tree.add_child(host, ScrollView::new());
        let doc = tree.add_child(scroll, Panel::new(page_style()));
        let method = allowed(&data, method);
        let mut fs = files::FilesState::default();
        fs.area(tree, host, shared, data.pr.number);
        let mut page = Self {
            data,
            host,
            bar,
            info,
            scroll,
            doc,
            files: fs,
            row: None,
            narrow: None,
            tab: Tab::Conversation,
            widen: None,
            wide: false,
            preview: false,
            resolved_open: HashSet::new(),
            checks_open: false,
            confirm: None,
            method,
            draft: Rc::default(),
            merge_text: Rc::default(),
            composer: None,
            editing: None,
            edit_text: Rc::default(),
            editor: None,
            replying: None,
            reply_text: Rc::default(),
            replier: None,
            focus_next: None,
            avatars: Vec::new(),
            docs: Vec::new(),
            waiting: None,
            read_at: std::time::Instant::now(),
        };
        page.build(tree, shared, env);
        page
    }

    pub fn number(&self) -> u64 {
        self.data.pr.number
    }

    /// New data: shown now, or once you've stopped typing in the comment
    /// box.
    pub fn set_data(
        &mut self,
        tree: &mut WidgetTree,
        data: PrPage,
        shared: &Rc<RefCell<Shared>>,
        env: &Env,
    ) {
        self.read_at = std::time::Instant::now();
        if self.typing(tree) {
            self.waiting = Some(data);
            return;
        }
        self.method = allowed(&data, self.method);
        // Pushed to: its files read again.
        if data.pr.head_sha != self.data.pr.head_sha {
            self.files.asked = false;
        }
        self.data = data;
        self.build(tree, shared, env);
    }

    /// One of the page's fields (the comment box, a comment being edited,
    /// a reply) has the focus and something in it.
    pub fn typing(&self, tree: &WidgetTree) -> bool {
        let text = match self.focused(tree) {
            Some(Field::Composer) => &self.draft,
            Some(Field::Editor) => &self.edit_text,
            Some(Field::Reply) => &self.reply_text,
            Some(Field::Line) => &self.files.line_text,
            None => return false,
        };
        !text.borrow().is_empty()
    }

    /// Which of the page's fields has the focus.
    fn focused(&self, tree: &WidgetTree) -> Option<Field> {
        let f = tree.focused()?;
        [
            (Field::Composer, self.composer),
            (Field::Editor, self.editor),
            (Field::Reply, self.replier),
            (Field::Line, self.files.line_field),
        ]
        .into_iter()
        .find(|(_, w)| *w == Some(f))
        .map(|(k, _)| k)
    }

    /// One of the page's own controls was used.
    pub fn ask(
        &mut self,
        tree: &mut WidgetTree,
        ask: PageAsk,
        shared: &Rc<RefCell<Shared>>,
        env: &Env,
    ) {
        if let PageAsk::Format(field, f) = ask {
            // In place, not rebuilt: the field keeps its caret and undo.
            let (id, text) = match field {
                Field::Composer => (self.composer, &self.draft),
                Field::Editor => (self.editor, &self.edit_text),
                Field::Reply => (self.replier, &self.reply_text),
                Field::Line => (self.files.line_field, &self.files.line_text),
            };
            if let Some(id) = id
                && let Some(tf) = tree.get_mut::<TextField>(id)
            {
                let e = format::apply(f, tf.text(), tf.selection());
                tf.replace(e.range, &e.text, e.select);
                *text.borrow_mut() = tf.text().to_string();
                tree.set_focus(Some(id));
            }
            return;
        }
        if let PageAsk::Files(a) = ask {
            let focus = matches!(a, FilesAsk::Comment(Some(_)));
            let (asks, rebuild) = self.files.ask(tree, a, &self.data.pr);
            shared.borrow_mut().asks.extend(asks);
            if focus {
                self.focus_next = Some(Field::Line);
            }
            if rebuild {
                self.build(tree, shared, env);
            }
            return;
        }
        match ask {
            PageAsk::Tab(t) => {
                // To or from Files changed: the column widens or narrows.
                if (t == Tab::Files) != (self.tab == Tab::Files) {
                    self.wide = t == Tab::Files;
                    // From where it is: retargeted mid-flight, its speed
                    // kept (an interrupted change doesn't jump).
                    let full = tree.frame(self.host).w;
                    let now = self
                        .widen
                        .map_or(if self.wide { PAGE_WIDTH } else { full }, |(s, _)| s.value);
                    let mut sp = self
                        .widen
                        .map_or(theme::motion::SPRING_WIDEN.spring(now), |(s, _)| s);
                    sp.target = if self.wide { full } else { PAGE_WIDTH };
                    self.widen = Some((sp, std::time::Instant::now()));
                }
                self.tab = t;
            }
            PageAsk::Preview(p) => self.preview = p,
            PageAsk::Resolved(id) => {
                if !self.resolved_open.remove(&id) {
                    self.resolved_open.insert(id);
                }
            }
            PageAsk::Checks => self.checks_open = !self.checks_open,
            PageAsk::Confirm(m) => {
                if let Some(m) = m {
                    let pr = &self.data.pr;
                    let title = match m {
                        "merge" => {
                            format!("Merge pull request #{} from {}", pr.number, pr.head_ref)
                        }
                        _ => format!("{} (#{})", pr.title, pr.number),
                    };
                    let body = match m {
                        "merge" => pr.title.clone(),
                        _ => self
                            .data
                            .commits
                            .iter()
                            .map(|c| format!("* {}", c.headline))
                            .collect::<Vec<_>>()
                            .join("\n"),
                    };
                    *self.merge_text.borrow_mut() = (title, body);
                }
                self.confirm = m;
            }
            PageAsk::Method(m) => {
                self.method = m;
                self.confirm = None;
            }
            PageAsk::Edit(id) => {
                let body = id
                    .as_deref()
                    .and_then(|id| self.comment(id))
                    .map(|c| c.body.clone());
                *self.edit_text.borrow_mut() = body.unwrap_or_default();
                self.focus_next = id.is_some().then_some(Field::Editor);
                self.editing = id;
            }
            PageAsk::Edited(id, body) => {
                if let Some(c) = self.comment_mut(&id) {
                    c.body = body;
                    c.edited = true;
                }
                self.editing = None;
            }
            PageAsk::Reply(id) => {
                if id != self.replying {
                    self.reply_text.borrow_mut().clear();
                }
                self.focus_next = id.is_some().then_some(Field::Reply);
                self.replying = id;
            }
            PageAsk::Format(..) | PageAsk::Files(_) => unreachable!("handled above"),
            PageAsk::Quote(body) => {
                let quoted: String = body
                    .trim_end()
                    .lines()
                    .map(|l| {
                        if l.is_empty() {
                            ">\n".to_string()
                        } else {
                            format!("> {l}\n")
                        }
                    })
                    .collect();
                let mut d = self.draft.borrow_mut();
                if !d.trim().is_empty() {
                    d.push_str("\n\n");
                }
                d.push_str(&quoted);
                d.push('\n');
                drop(d);
                self.tab = Tab::Conversation;
                self.preview = false;
                self.focus_next = Some(Field::Composer);
            }
        }
        self.build(tree, shared, env);
    }

    /// The comment with this id: the description, one on the
    /// conversation, a review's or one in a thread.
    fn comment(&self, id: &str) -> Option<&Comment> {
        let d = &self.data;
        std::iter::once(&d.description)
            .chain(d.items.iter().filter_map(|i| match i {
                Item::Comment(c) | Item::Review(c, _) => Some(c),
                _ => None,
            }))
            .chain(d.threads.iter().flat_map(|t| &t.comments))
            .find(|c| c.id == id)
    }

    fn comment_mut(&mut self, id: &str) -> Option<&mut Comment> {
        let d = &mut self.data;
        std::iter::once(&mut d.description)
            .chain(d.items.iter_mut().filter_map(|i| match i {
                Item::Comment(c) | Item::Review(c, _) => Some(c),
                _ => None,
            }))
            .chain(d.threads.iter_mut().flat_map(|t| &mut t.comments))
            .find(|c| c.id == id)
    }

    /// Side by side or stacked, as the tab's width says: whether it
    /// changed.
    pub fn fit(&mut self, tree: &mut WidgetTree) -> bool {
        let w = tree.frame(self.host).w;
        let Some((row, side)) = self.row else {
            return false;
        };
        if w <= 0.0 {
            return false;
        }
        let narrow = w < NARROW;
        if self.narrow == Some(narrow) {
            return false;
        }
        self.narrow = Some(narrow);
        if let Some(p) = tree.get_mut::<Panel>(row) {
            p.style.flex_direction = if narrow {
                FlexDirection::ColumnReverse
            } else {
                FlexDirection::Row
            };
        }
        if let Some(p) = tree.get_mut::<Panel>(side) {
            p.style.size.width = if narrow {
                Dimension::percent(1.0)
            } else {
                Dimension::length(SIDEBAR_W)
            };
        }
        tree.set_needs_layout();
        true
    }

    /// Each frame: Files changed's sticky header and the tree follow the
    /// scroll.
    pub fn frame(&mut self, tree: &mut WidgetTree, shared: &Rc<RefCell<Shared>>, env: &Env) {
        self.widen(tree);
        if self.tab != Tab::Files {
            return;
        }
        if let Some(f) = self.files.focus_later.take()
            && tree.contains(f)
        {
            tree.set_focus(Some(f));
        }
        let mut b = Builder::new(tree, shared, env, &self.data.pr);
        self.files.frame_with(&mut b);
    }

    /// The column's width: the page's (1280 px at most) on the other
    /// tabs, the tab's on Files changed, sprung from one to the other as
    /// the tab changes (`motion::SPRING_WIDEN`); a frame at a time until
    /// it's there.
    fn widen(&mut self, tree: &mut WidgetTree) {
        let full = tree.frame(self.host).w;
        let (w, more) = match &mut self.widen {
            Some((sp, last)) if full > PAGE_WIDTH && !theme::motion::instant() => {
                // The tab's width as it is now (the window may be resized).
                sp.target = if self.wide { full } else { PAGE_WIDTH };
                let now = std::time::Instant::now();
                let moving = sp.step(now.duration_since(*last).as_secs_f32());
                *last = now;
                (Some(sp.value.round()), moving)
            }
            _ => (None, false),
        };
        if !more {
            self.widen = None;
        }
        let max = |w: Option<f32>| match w {
            Some(w) => LengthPercentageAuto::length(w),
            None => LengthPercentageAuto::auto(),
        };
        // At rest: the page's column at 1280 px, Files changed's at the
        // tab's whole width.
        let (doc, area) = match w {
            Some(w) => (Some(w), Some(w)),
            None => (Some(PAGE_WIDTH), None),
        };
        let area_id = self.files.ui.as_ref().map(|u| u.area);
        for (id, w) in [(Some(self.doc), doc), (area_id, area)] {
            let Some(id) = id else { continue };
            // Measured again only when it changes.
            let same = tree
                .get_mut_quiet::<Panel>(id)
                .is_none_or(|p| p.style.max_size.width == max(w));
            if !same && let Some(p) = tree.get_mut::<Panel>(id) {
                p.style.max_size.width = max(w);
            }
        }
        if more {
            let f = tree.frame(self.host);
            tree.invalidate_at(f, std::time::Instant::now() + theme::motion::FRAME);
        }
    }

    /// Files changed's files read (or why not).
    pub fn set_files(
        &mut self,
        tree: &mut WidgetTree,
        files: Vec<crate::pr_files::ChangedFile>,
        shared: &Rc<RefCell<Shared>>,
        env: &Env,
    ) {
        self.files.set_files(files);
        if self.tab == Tab::Files {
            self.build(tree, shared, env);
        }
    }

    /// A file's new version, for showing more of it.
    pub fn set_text(
        &mut self,
        tree: &mut WidgetTree,
        path: &str,
        text: &str,
        shared: &Rc<RefCell<Shared>>,
        env: &Env,
    ) {
        self.files.set_text(path, text);
        if self.tab == Tab::Files {
            self.build(tree, shared, env);
        }
    }

    /// The page made again from its data.
    pub fn build(&mut self, tree: &mut WidgetTree, shared: &Rc<RefCell<Shared>>, env: &Env) {
        let refocus = self.focus_next.take().or(self.focused(tree));
        for c in tree.children(self.doc).to_vec() {
            tree.remove(c);
        }
        self.avatars.clear();
        self.docs.clear();
        self.composer = None;
        self.editor = None;
        self.replier = None;
        self.files.line_field = None;
        let mut b = Builder::new(tree, shared, env, &self.data.pr);
        if let Some(l) = b.tree.get_mut::<Label>(self.info) {
            l.set_text(info_line(&self.data, env.now));
        }
        for c in b.tree.children(self.bar).to_vec() {
            if c != self.info {
                b.tree.remove(c);
            }
        }
        b.actions(self.bar, &self.data);
        // Files changed fills the tab below the header bar; the others
        // are the centred column.
        let files_area = self.files.ui.as_ref().map(|u| u.area);
        let on_files = self.tab == Tab::Files;
        b.tree.set_hidden(self.scroll, on_files);
        if let Some(a) = files_area {
            b.tree.set_hidden(a, !on_files);
        }
        if !on_files {
            b.header(self.doc, &self.data);
            b.tabs(self.doc, &self.data, self.tab);
        }
        match self.tab {
            Tab::Conversation => {
                let row = b.tree.add_child(
                    self.doc,
                    Panel::new(Style {
                        flex_direction: if self.narrow == Some(true) {
                            FlexDirection::ColumnReverse
                        } else {
                            FlexDirection::Row
                        },
                        align_items: AlignItems::FLEX_START,
                        gap: Size {
                            width: LengthPercentage::length(24.0),
                            height: LengthPercentage::length(20.0),
                        },
                        ..Default::default()
                    }),
                );
                // The timeline down its rail, ending at the merge box;
                // the comment box under it, off the rail (GitHub's).
                let main = b.tree.add_child(row, Panel::new(grow(column_style(16.0))));
                let rail = b.tree.add_child(main, Rail::new());
                b.conversation(rail, main, self);
                let side = b.tree.add_child(
                    row,
                    Panel::new(Style {
                        flex_direction: FlexDirection::Column,
                        flex_shrink: 0.0,
                        size: Size {
                            width: if self.narrow == Some(true) {
                                Dimension::percent(1.0)
                            } else {
                                Dimension::length(SIDEBAR_W)
                            },
                            height: Dimension::auto(),
                        },
                        gap: Size {
                            width: LengthPercentage::length(0.0),
                            height: LengthPercentage::length(12.0),
                        },
                        ..Default::default()
                    }),
                );
                b.sidebar(side, &self.data);
                self.row = Some((row, side));
            }
            Tab::Commits => {
                b.commits(self.doc, &self.data);
                self.row = None;
            }
            Tab::Checks => {
                b.checks_page(self.doc, &self.data);
                self.row = None;
            }
            Tab::Files => {
                if !self.files.asked {
                    self.files.asked = true;
                    b.shared
                        .borrow_mut()
                        .asks
                        .push(PrAsk::Files(self.data.pr.clone()));
                }
                b.files_tab(self);
                self.row = None;
            }
        }
        self.avatars = std::mem::take(&mut b.avatars);
        self.docs = std::mem::take(&mut b.docs);
        self.composer = b.composer;
        self.editor = b.editor;
        self.replier = b.replier;
        self.files.line_field = b.line_field;
        let field = match refocus {
            Some(Field::Composer) => self.composer,
            Some(Field::Editor) => self.editor,
            Some(Field::Reply) => self.replier,
            Some(Field::Line) => self.files.line_field,
            None => None,
        };
        if refocus == Some(Field::Line) && field.is_some() {
            // Laid out first: focusing reveals it, which needs its frame
            // (a new field's is nowhere yet, and the files would jump).
            self.files.focus_later = field;
        } else if let Some(f) = field {
            tree.set_focus(Some(f));
        }
        // The first frame at the width it eases from.
        self.widen(tree);
        tree.set_needs_layout();
    }
}

/// The header's info line: the repository and number, the state, and
/// when it last changed ("octo/hello #7 · Open · updated 3 hours ago").
fn info_line(d: &PrPage, now: i64) -> String {
    let pr = &d.pr;
    let mut s = format!("{} #{} \u{b7} {}", repo_of(&pr.url), pr.number, pr.status());
    if !pr.updated.is_empty() {
        s.push_str(&format!(
            " \u{b7} updated {}",
            github_pr::ago(&pr.updated, now)
        ));
    }
    s
}

/// The method chosen if GitHub allows it here, else the first it allows.
fn allowed(data: &PrPage, want: &'static str) -> &'static str {
    let m = data.methods;
    let ok = |x: &str| match x {
        "merge" => m.merge,
        "squash" => m.squash,
        "rebase" => m.rebase,
        _ => false,
    };
    if ok(want) {
        return want;
    }
    ["merge", "squash", "rebase"]
        .into_iter()
        .find(|x| ok(x))
        .unwrap_or("merge")
}

fn method_title(m: &str) -> &'static str {
    match m {
        "squash" => "Squash and merge",
        "rebase" => "Rebase and merge",
        _ => "Merge pull request",
    }
}

/// The centred column (Agents' log's way, D-271).
fn page_style() -> Style {
    let pad = LengthPercentage::length;
    Style {
        flex_direction: FlexDirection::Column,
        size: Size {
            width: Dimension::percent(1.0),
            height: Dimension::auto(),
        },
        max_size: Size {
            width: LengthPercentageAuto::length(PAGE_WIDTH),
            height: LengthPercentageAuto::auto(),
        },
        margin: oxide_ui::kit::taffy::Rect {
            left: LengthPercentageAuto::auto(),
            right: LengthPercentageAuto::auto(),
            top: LengthPercentageAuto::length(0.0),
            bottom: LengthPercentageAuto::length(0.0),
        },
        padding: oxide_ui::kit::taffy::Rect {
            left: pad(PAGE_PAD),
            right: pad(PAGE_PAD),
            top: pad(24.0),
            bottom: pad(48.0),
        },
        gap: Size {
            width: pad(0.0),
            height: pad(16.0),
        },
        ..Default::default()
    }
}

fn row_style(gap: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Row,
        align_items: AlignItems::CENTER,
        gap: Size {
            width: LengthPercentage::length(gap),
            height: LengthPercentage::length(gap),
        },
        ..Default::default()
    }
}

fn wrap_style(gap: f32) -> Style {
    Style {
        flex_wrap: FlexWrap::Wrap,
        ..row_style(gap)
    }
}

fn column_style(gap: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Column,
        gap: Size {
            width: LengthPercentage::length(gap),
            height: LengthPercentage::length(gap),
        },
        ..Default::default()
    }
}

fn padded(mut s: Style, h: f32, v: f32) -> Style {
    s.padding = oxide_ui::kit::taffy::Rect {
        left: LengthPercentage::length(h),
        right: LengthPercentage::length(h),
        top: LengthPercentage::length(v),
        bottom: LengthPercentage::length(v),
    };
    s
}

/// Takes the room left in a row.
fn spacer() -> Panel {
    Panel::new(Style {
        flex_grow: 1.0,
        ..Default::default()
    })
}

/// Fills the width it's given, shrinking below its content.
fn grow(mut s: Style) -> Style {
    s.flex_grow = 1.0;
    s.flex_basis = Dimension::length(0.0);
    s.min_size.width = LengthPercentageAuto::length(0.0);
    s
}

fn muted(text: impl Into<String>) -> Label {
    Label::new(text).color(theme::TEXT_MUTED)
}

fn bold(text: impl Into<String>) -> Label {
    Label::new(text).bold()
}

fn mono() -> TextStyle {
    let mut s = ui_style(theme::UI_FONT_SIZE - 1.0);
    s.family = theme::MONO_FONT.into();
    s
}

fn open_url(url: &str) {
    if !url.is_empty() {
        oxide_ui::open_url(url);
    }
}

/// A label's colour from GitHub's `rrggbb`.
fn hex(c: &str) -> Color {
    u32::from_str_radix(c.trim_start_matches('#'), 16)
        .map(Color::hex)
        .unwrap_or(Color::hex(0x808080))
}

/// Black or white text, whichever reads on `c`.
fn text_on(c: Color) -> Color {
    let l = 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
    if l > 0.55 {
        Color::hex(0x1f2328)
    } else {
        Color::hex(0xffffff)
    }
}

/// A check state's icon (none while it runs: a spinner shows instead).
fn check_icon(s: CheckState) -> Option<&'static Icon> {
    Some(match s {
        CheckState::Success => oxide_ui::icons::test_passed(),
        CheckState::Failure => oxide_ui::icons::test_failed(),
        CheckState::Cancelled => oxide_ui::icons::test_terminated(),
        CheckState::Skipped => oxide_ui::icons::test_ignored(),
        CheckState::Neutral => oxide_ui::icons::test_not_run(),
        CheckState::Pending => return None,
    })
}

fn check_name(s: CheckState) -> &'static str {
    match s {
        CheckState::Success => "Successful",
        CheckState::Failure => "Failing",
        CheckState::Cancelled => "Canceled",
        CheckState::Skipped => "Skipped",
        CheckState::Neutral => "Neutral",
        CheckState::Pending => "In progress",
    }
}

/// Builds a page's widgets, keeping what arrives later (pictures).
struct Builder<'a> {
    tree: &'a mut WidgetTree,
    shared: Rc<RefCell<Shared>>,
    env: &'a Env,
    /// The pull request the page is for.
    pr: crate::github::Pr,
    number: u64,
    avatars: Vec<(String, WidgetId)>,
    docs: Vec<WidgetId>,
    composer: Option<WidgetId>,
    editor: Option<WidgetId>,
    replier: Option<WidgetId>,
    line_field: Option<WidgetId>,
}

impl<'a> Builder<'a> {
    fn new(
        tree: &'a mut WidgetTree,
        shared: &Rc<RefCell<Shared>>,
        env: &'a Env,
        pr: &crate::github::Pr,
    ) -> Self {
        Builder {
            tree,
            shared: shared.clone(),
            env,
            pr: pr.clone(),
            number: pr.number,
            avatars: Vec::new(),
            docs: Vec::new(),
            composer: None,
            editor: None,
            replier: None,
            line_field: None,
        }
    }
}

impl Builder<'_> {
    fn add(&mut self, parent: WidgetId, w: impl Widget + 'static) -> WidgetId {
        self.tree.add_child(parent, w)
    }

    fn panel(&mut self, parent: WidgetId, style: Style) -> WidgetId {
        self.tree.add_child(parent, Panel::new(style))
    }

    /// A click that asks the workbench (or the page) for something.
    fn asker(&self, ask: PrAsk) -> impl FnMut(&mut EventCx) + 'static {
        let s = self.shared.clone();
        move |_| s.borrow_mut().asks.push(ask.clone())
    }

    /// A click that opens a menu of asks under what was clicked.
    fn menu(&self, items: Vec<(String, PrAsk)>) -> impl FnMut(&mut EventCx) + 'static {
        self.menu_of(
            items
                .into_iter()
                .map(|(t, a)| MenuItem::new(t, a))
                .collect(),
        )
    }

    /// A click that opens a menu of rows under what was clicked.
    fn menu_of(&self, items: Vec<MenuItem>) -> impl FnMut(&mut EventCx) + 'static {
        let s = self.shared.clone();
        move |cx| {
            let b = cx.bounds();
            s.borrow_mut()
                .asks
                .push(PrAsk::Menu(items.clone(), (b.x, b.y + b.h + 2.0)));
        }
    }

    fn page(&self, n: u64, a: PageAsk) -> PrAsk {
        PrAsk::Page(n, a)
    }

    fn avatar(&mut self, parent: WidgetId, p: &Person, size: f32) -> WidgetId {
        let url = avatar_url(&p.avatar);
        let mut a = Avatar::new(p.login.clone(), size);
        if !url.is_empty()
            && let Some(img) = (self.env.images)(&url)
            && let DocImage::Pixels(f) | DocImage::Scaled(f, _) = &*img
        {
            a.set_image(f.clone());
        }
        let id = self.add(parent, a);
        if !url.is_empty() {
            self.avatars.push((url, id));
        }
        id
    }

    fn markdown(&mut self, parent: WidgetId, text: &str) -> WidgetId {
        let text = if text.trim().is_empty() {
            "*No description provided.*"
        } else {
            text
        };
        let mut d = DocPopup::embedded(text, Some(&self.env.styler)).on_link(open_url);
        d.set_images(Some(self.env.images.clone()));
        let id = self.add(parent, d);
        self.docs.push(id);
        id
    }

    fn ago(&mut self, parent: WidgetId, prefix: &str, iso: &str) -> WidgetId {
        let mut l = muted(format!("{prefix}{}", github_pr::ago(iso, self.env.now)));
        l.set_tooltip(Some(github_pr::long_date(iso)));
        self.add(parent, l)
    }

    // ── Header and tabs ──

    fn header(&mut self, parent: WidgetId, d: &PrPage) {
        let pr = &d.pr;
        let title = self.panel(parent, column_style(8.0));
        let line = self.panel(title, wrap_style(8.0));
        self.add(line, Label::new(pr.title.clone()).size(26.0));
        self.add(
            line,
            Label::new(format!("#{}", pr.number))
                .size(26.0)
                .color(theme::TEXT_MUTED),
        );
        let sub = self.panel(title, wrap_style(6.0));
        let (state, fill) = match pr.status() {
            "Merged" => ("Merged", theme::PR_MERGED),
            "Closed" => ("Closed", theme::PR_CLOSED),
            "Draft" => ("Draft", theme::PR_DRAFT),
            _ => ("Open", theme::PR_OPEN),
        };
        self.add(
            sub,
            Chip::new(state)
                .fill(fill)
                .color(theme::PR_PILL_TEXT)
                .bold()
                .height(30.0),
        );
        self.add(sub, bold(pr.author.clone()));
        let n = d.commit_count;
        let commits = if n == 1 {
            "1 commit".to_string()
        } else {
            format!("{n} commits")
        };
        let verb = if pr.merged {
            "merged"
        } else {
            "wants to merge"
        };
        self.add(sub, muted(format!("{verb} {commits} into")));
        self.branch(sub, &pr.base_ref);
        self.add(sub, muted("from"));
        let head = if pr.head_repo.is_empty() || pr.head_repo == repo_of(&pr.url) {
            pr.head_ref.clone()
        } else {
            format!(
                "{}:{}",
                pr.head_repo.split('/').next().unwrap_or(""),
                pr.head_ref
            )
        };
        self.branch(sub, &head);
    }

    /// The header's actions (at its right): Checkout ▾ while it's open,
    /// and Open in Browser.
    fn actions(&mut self, bar: WidgetId, d: &PrPage) {
        let pr = &d.pr;
        if pr.state == "open" {
            let menu = self.menu(vec![
                ("Checkout".into(), PrAsk::Checkout(pr.clone())),
                (
                    "Checkout in Worktree".into(),
                    PrAsk::CheckoutWorktree(pr.clone()),
                ),
            ]);
            self.add(
                bar,
                Button::new("Checkout")
                    .size(ButtonSize::Compact)
                    .on_click(self.asker(PrAsk::Checkout(pr.clone())))
                    .menu(menu)
                    .menu_titled("Checkout options"),
            );
        }
        // IntelliJ's review: the files' diffs side by side, as tabs.
        self.add(
            bar,
            Button::new("Open in Review")
                .size(ButtonSize::Compact)
                .on_click(self.asker(PrAsk::Review(pr.clone()))),
        );
        self.add(
            bar,
            Button::new("Open in Browser")
                .size(ButtonSize::Compact)
                .on_click(self.asker(PrAsk::Browser(pr.clone()))),
        );
    }

    /// A branch's name: copied when clicked.
    fn branch(&mut self, parent: WidgetId, name: &str) {
        let copy = name.to_string();
        self.add(
            parent,
            Chip::new(name)
                .mono()
                .fill(theme::FILL)
                .color(theme::LINK)
                .tooltip("Copy the branch's name")
                .on_click(move |_| oxide_ui::clipboard::set(&copy)),
        );
    }

    fn tabs(&mut self, parent: WidgetId, d: &PrPage, tab: Tab) -> WidgetId {
        let n = d.pr.number;
        let row = self.panel(parent, row_style(0.0));
        let items = vec![
            ("Conversation".to_string(), d.conversation_count()),
            ("Commits".to_string(), d.commit_count as usize),
            ("Checks".to_string(), d.checks.len()),
            ("Files changed".to_string(), d.changed_files as usize),
        ];
        let selected = match tab {
            Tab::Conversation => 0,
            Tab::Commits => 1,
            Tab::Checks => 2,
            Tab::Files => 3,
        };
        let s = self.shared.clone();
        // The kit's tab bar (no closing, no dragging), each with its count.
        let items = items
            .into_iter()
            .map(|(title, n)| TabItem {
                title,
                badge: Some(n.to_string()),
                ..Default::default()
            })
            .collect();
        let mut bar = TabBar::new().inline().on_select(move |_, i| {
            let ask = match i {
                0 => PrAsk::Page(n, PageAsk::Tab(Tab::Conversation)),
                1 => PrAsk::Page(n, PageAsk::Tab(Tab::Commits)),
                2 => PrAsk::Page(n, PageAsk::Tab(Tab::Checks)),
                _ => PrAsk::Page(n, PageAsk::Tab(Tab::Files)),
            };
            s.borrow_mut().asks.push(ask);
        });
        bar.set_tabs(items, Some(selected));
        self.add(row, bar);
        self.add(row, spacer());
        self.add(
            row,
            Label::new(format!("+{}", d.additions)).color(theme::AGENT_ADDED),
        );
        self.add(
            row,
            Label::new(format!("  \u{2212}{}", d.deletions)).color(theme::AGENT_REMOVED),
        );
        self.add(parent, Hairline(theme::BORDER.into()));
        row
    }

    // ── The conversation ──

    fn conversation(&mut self, main: WidgetId, below: WidgetId, page: &Page) {
        let d = &page.data;
        self.comment_row(main, &d.description, page, "opened this pull request");
        let mut commits: Vec<&github_pr::Commit> = Vec::new();
        for item in &d.items {
            if let Item::Commit(c) = item {
                commits.push(c);
                continue;
            }
            if !commits.is_empty() {
                self.commit_group(main, &std::mem::take(&mut commits));
            }
            match item {
                Item::Comment(c) => self.comment_row(main, c, page, "commented"),
                Item::Review(c, state) => self.review(main, c, state, page),
                Item::Event { actor, at, what } => self.event(main, actor, at, what),
                Item::Commit(_) => {}
            }
        }
        if !commits.is_empty() {
            self.commit_group(main, &commits);
        }
        self.merge_box(main, page);
        let pr = &d.pr;
        if pr.state == "open" && !pr.draft && d.can_update {
            // GitHub's line under the merge box.
            let row = self.panel(below, {
                let mut s = row_style(4.0);
                s.justify_content = JustifyContent::FLEX_END;
                s
            });
            self.add(row, muted("Still in progress?"));
            self.add(
                row,
                Link::new("Convert to draft").on_click(self.asker(PrAsk::ToDraft(pr.clone()))),
            );
        }
        self.composer(below, page);
    }

    /// A comment beside its author: their avatar, a card with who and
    /// when on top, the text, and its reactions.
    fn comment_row(&mut self, parent: WidgetId, c: &Comment, page: &Page, verb: &str) {
        let d = &page.data;
        let row = self.panel(parent, {
            let mut s = row_style(GUTTER);
            s.align_items = AlignItems::FLEX_START;
            s
        });
        self.avatar(row, &c.author, AVATAR);
        let mine = c.author.login == d.viewer.login;
        let card = self.card(row, if mine { theme::ACCENT } else { theme::BORDER });
        let head = self.card_header(card, mine);
        self.add(head, bold(c.author.login.clone()));
        self.ago(head, &format!("{verb} "), &c.created);
        if c.edited {
            self.add(head, muted("\u{b7} edited"));
        }
        self.add(head, spacer());
        if c.author.login == d.pr.author && verb != "opened this pull request" {
            self.add(head, badge("Author"));
        }
        if let Some(a) = github_pr::association(&c.association) {
            self.add(head, badge(a));
        }
        self.reaction_button(head, d.pr.number, &c.id);
        self.comment_menu(head, c, page);
        let body = self.panel(card, padded(column_style(8.0), 16.0, 12.0));
        self.comment_body(body, c, page);
    }

    /// A comment's ⋯: Copy Link, Quote Reply, and Edit and Delete where
    /// you may.
    fn comment_menu(&mut self, head: WidgetId, c: &Comment, page: &Page) {
        let pr = &page.data.pr;
        let n = pr.number;
        let mut items = Vec::new();
        if !c.url.is_empty() {
            items.push(MenuItem::new("Copy Link", PrAsk::Copy(c.url.clone())));
        }
        if !c.body.trim().is_empty() {
            items.push(MenuItem::new(
                "Quote Reply",
                PrAsk::Page(n, PageAsk::Quote(c.body.clone())),
            ));
        }
        if (c.can_edit || c.can_delete) && !items.is_empty() {
            items.push(MenuItem::separator());
        }
        if c.can_edit {
            items.push(MenuItem::new(
                "Edit",
                PrAsk::Page(n, PageAsk::Edit(Some(c.id.clone()))),
            ));
        }
        if c.can_delete {
            items.push(
                MenuItem::new(
                    "Delete",
                    PrAsk::DeleteComment {
                        pr: pr.clone(),
                        kind: c.kind.clone(),
                        id: c.id.clone(),
                    },
                )
                .danger(),
            );
        }
        if items.is_empty() {
            return;
        }
        let menu = self.menu_of(items);
        self.add(
            head,
            Chip::new("\u{22ef}")
                .color(theme::TEXT_MUTED)
                .tooltip("More")
                .on_click(menu),
        );
    }

    /// A comment's text and reactions, or, while it's being edited, a
    /// field with its text and Cancel and Update Comment.
    fn comment_body(&mut self, parent: WidgetId, c: &Comment, page: &Page) {
        let n = page.data.pr.number;
        if page.editing.as_deref() != Some(c.id.as_str()) {
            self.markdown(parent, &c.body);
            self.reactions(parent, n, c);
            return;
        }
        let text = page.edit_text.clone();
        let t2 = text.clone();
        self.md_toolbar_row(parent, n, Field::Editor);
        let mut field = TextField::new("Leave a comment")
            .max_lines(16)
            .min_lines(4)
            .on_change(move |_, s| *t2.borrow_mut() = s.to_string());
        field.set_text(text.borrow().clone());
        self.editor = Some(self.add(parent, field));
        let buttons = self.panel(parent, {
            let mut s = row_style(8.0);
            s.justify_content = JustifyContent::FLEX_END;
            s
        });
        self.add(
            buttons,
            Button::new("Cancel")
                .outlined()
                .on_click(self.asker(PrAsk::Page(n, PageAsk::Edit(None)))),
        );
        let (s, pr, kind, id) = (
            self.shared.clone(),
            page.data.pr.clone(),
            c.kind.clone(),
            c.id.clone(),
        );
        let description = kind == "PullRequest";
        self.add(
            buttons,
            Button::new("Update Comment")
                .default_button()
                .on_click(move |_| {
                    let body = text.borrow().clone();
                    if body.trim().is_empty() && !description {
                        return;
                    }
                    let mut sh = s.borrow_mut();
                    sh.asks
                        .push(PrAsk::Page(n, PageAsk::Edited(id.clone(), body.clone())));
                    sh.asks.push(PrAsk::EditComment {
                        pr: pr.clone(),
                        kind: kind.clone(),
                        id: id.clone(),
                        body,
                    });
                }),
        );
    }

    /// The reactions under a comment, each a pill you can add yourself to
    /// or leave.
    fn reactions(&mut self, parent: WidgetId, n: u64, c: &Comment) {
        if c.reactions.is_empty() {
            return;
        }
        let row = self.panel(parent, wrap_style(6.0));
        for r in &c.reactions {
            let ask = PrAsk::React {
                pr: n,
                subject: c.id.clone(),
                content: r.content.clone(),
                add: !r.mine,
            };
            let mut chip = Chip::new(format!("{} {}", r.emoji(), r.count))
                .edge(if r.mine { theme::ACCENT } else { theme::BORDER })
                .on_click(self.asker(ask));
            if r.mine {
                chip = chip.fill_paint(Paint::Faded(theme::ACCENT, 0.15));
            }
            self.add(
                row,
                chip.tooltip(if r.mine {
                    "Remove your reaction"
                } else {
                    "Add your reaction"
                }),
            );
        }
    }

    /// The smiley that adds a reaction: a menu of GitHub's.
    fn reaction_button(&mut self, parent: WidgetId, n: u64, subject: &str) {
        let items = github_pr::REACTIONS
            .iter()
            .map(|(content, emoji)| {
                (
                    format!("{emoji}  {}", reaction_name(content)),
                    PrAsk::React {
                        pr: n,
                        subject: subject.to_string(),
                        content: content.to_string(),
                        add: true,
                    },
                )
            })
            .collect();
        let menu = self.menu(items);
        self.add(
            parent,
            Chip::new("\u{263a}\u{fe0e}+")
                .color(theme::TEXT_MUTED)
                .tooltip("Add a reaction")
                .on_click(menu),
        );
    }

    /// A card: a bordered, rounded column on the page's background.
    fn card(&mut self, parent: WidgetId, edge: Token) -> WidgetId {
        self.tree.add_child(
            parent,
            // An island on the page: its header strip and merge footer
            // stay inside the rounded outline, the border drawn over them.
            Panel::new(grow(column_style(0.0)))
                .background(theme::BG)
                .border(1.0, edge)
                .island(6.0, theme::BG),
        )
    }

    /// A card's header strip: who and when, then a hairline.
    fn card_header(&mut self, card: WidgetId, mine: bool) -> WidgetId {
        let head = self.tree.add_child(
            card,
            Panel::new(padded(row_style(6.0), 16.0, 8.0)).background(if mine {
                Paint::Faded(theme::ACCENT, 0.1)
            } else {
                theme::PR_STRIP.into()
            }),
        );
        self.add(
            card,
            Hairline(if mine { theme::ACCENT } else { theme::BORDER }.into()),
        );
        head
    }

    /// An event's line on the rail: its icon in a disc, who, what, when.
    fn event_line(
        &mut self,
        parent: WidgetId,
        icon: &Icon,
        fill: Option<Token>,
        actor: &Person,
        at: &str,
    ) -> WidgetId {
        let row = self.panel(parent, {
            let mut s = wrap_style(6.0);
            s.padding.left = LengthPercentage::length(RAIL_X - DISC / 2.0);
            s
        });
        self.add(row, Disc::new(icon.clone(), DISC, fill));
        self.avatar(row, actor, 20.0);
        self.add(row, bold(actor.login.clone()));
        // The time goes last: the caller adds what happened, then
        // `ago` (`end_event`).
        let _ = at;
        row
    }

    fn event(&mut self, parent: WidgetId, actor: &Person, at: &str, what: &PrEvent) {
        use oxide_ui::icons as i;
        let (icon, fill) = match what {
            PrEvent::Labeled(_) | PrEvent::Unlabeled(_) => (i::vcs_tag(), None),
            PrEvent::Assigned(_) | PrEvent::Unassigned(_) | PrEvent::ReviewRequested(_) => {
                (i::general_user(), None)
            }
            PrEvent::ForcePushed { .. } => (i::vcs_push(), None),
            PrEvent::Merged { .. } => (i::tool_window_pull_requests(), Some(theme::PR_MERGED)),
            PrEvent::Closed => (i::tool_window_pull_requests(), Some(theme::PR_CLOSED)),
            PrEvent::Reopened | PrEvent::ReadyForReview => {
                (i::tool_window_pull_requests(), Some(theme::PR_OPEN))
            }
            PrEvent::ConvertedToDraft => (i::tool_window_pull_requests(), None),
            PrEvent::BranchDeleted(_) => (i::vcs_branch(), None),
            PrEvent::Renamed { .. } => (i::edit(), None),
            PrEvent::Referenced { .. } => (i::vcs_incoming(), None),
        };
        let row = self.event_line(parent, icon, fill, actor, at);
        match what {
            PrEvent::Labeled(t) | PrEvent::Unlabeled(t) => {
                let verb = if matches!(what, PrEvent::Labeled(_)) {
                    "added the"
                } else {
                    "removed the"
                };
                self.add(row, muted(verb));
                self.add(row, label_chip(&t.name, &t.color));
                self.add(row, muted("label"));
            }
            PrEvent::Assigned(who) => {
                self.add(row, muted("assigned"));
                self.add(row, bold(who.clone()));
            }
            PrEvent::Unassigned(who) => {
                self.add(row, muted("unassigned"));
                self.add(row, bold(who.clone()));
            }
            PrEvent::ReviewRequested(who) => {
                self.add(row, muted("requested a review from"));
                self.add(row, bold(who.clone()));
            }
            PrEvent::ForcePushed { before, after } => {
                self.add(row, muted("force-pushed the branch from"));
                self.add(row, Chip::new(before.clone()).mono().fill(theme::FILL));
                self.add(row, muted("to"));
                self.add(row, Chip::new(after.clone()).mono().fill(theme::FILL));
            }
            PrEvent::Merged { commit, into } => {
                self.add(row, muted("merged commit"));
                self.add(row, Chip::new(commit.clone()).mono().fill(theme::FILL));
                self.add(row, muted("into"));
                self.branch(row, into);
            }
            PrEvent::Closed => {
                self.add(row, muted("closed this"));
            }
            PrEvent::Reopened => {
                self.add(row, muted("reopened this"));
            }
            PrEvent::ReadyForReview => {
                self.add(row, muted("marked this pull request as ready for review"));
            }
            PrEvent::ConvertedToDraft => {
                self.add(row, muted("marked this pull request as draft"));
            }
            PrEvent::BranchDeleted(b) => {
                self.add(row, muted("deleted the"));
                self.branch(row, b);
                self.add(row, muted("branch"));
            }
            PrEvent::Renamed { from, to } => {
                self.add(row, muted("changed the title"));
                self.add(row, Label::new(from.clone()).color(theme::TEXT_MUTED));
                self.add(row, Label::new(to.clone()));
            }
            PrEvent::Referenced { title, number, url } => {
                self.add(row, muted("mentioned this in"));
                let u = url.clone();
                self.add(
                    row,
                    Link::new(format!("{title} #{number}")).on_click(move |_| open_url(&u)),
                );
            }
        }
        self.ago(row, "", at);
    }

    /// Commits pushed together: who added how many, then each.
    fn commit_group(&mut self, parent: WidgetId, commits: &[&github_pr::Commit]) {
        let first = commits[0];
        let row = self.event_line(parent, oxide_ui::icons::vcs_push(), None, &first.author, "");
        let n = commits.len();
        self.add(
            row,
            muted(if n == 1 {
                "added 1 commit".to_string()
            } else {
                format!("added {n} commits")
            }),
        );
        self.ago(row, "", &first.date);
        let list = self.panel(parent, {
            let mut s = column_style(4.0);
            s.padding.left = LengthPercentage::length(RAIL_X - 10.0);
            s
        });
        for c in commits {
            self.commit_line(list, c, false);
        }
    }

    /// A commit: its dot on the rail, its headline (it opens), its checks
    /// and its short hash (copied when clicked).
    fn commit_line(&mut self, parent: WidgetId, c: &github_pr::Commit, author: bool) {
        let row = self.panel(parent, row_style(8.0));
        self.add(
            row,
            Disc::new(oxide_ui::icons::vcs_commit().clone(), 20.0, None),
        );
        if author {
            self.avatar(row, &c.author, 20.0);
        }
        let (oid, url) = (c.oid.clone(), c.url.clone());
        let s = self.shared.clone();
        self.add(
            row,
            Chip::new(c.headline.clone())
                .color(theme::TEXT)
                .plain()
                .tooltip("Show the commit")
                .on_click(move |_| {
                    s.borrow_mut()
                        .asks
                        .push(PrAsk::OpenCommit(oid.clone(), url.clone()))
                }),
        );
        if author {
            self.add(row, muted(format!("{} committed", c.author.login)));
            self.ago(row, "", &c.date);
        }
        self.add(row, spacer());
        if let Some(st) = c.checks {
            self.state_icon(row, st);
        }
        let short: String = c.oid.chars().take(7).collect();
        let full = c.oid.clone();
        self.add(
            row,
            Chip::new(short)
                .mono()
                .color(theme::TEXT_MUTED)
                .tooltip("Copy the full hash")
                .on_click(move |_| oxide_ui::clipboard::set(&full)),
        );
    }

    fn state_icon(&mut self, parent: WidgetId, s: CheckState) {
        match check_icon(s) {
            Some(icon) => {
                self.add(parent, Glyph::new(icon.clone(), 16.0).named(check_name(s)));
            }
            None => {
                let b = self.panel(
                    parent,
                    Style {
                        flex_shrink: 0.0,
                        size: Size {
                            width: Dimension::length(16.0),
                            height: Dimension::length(16.0),
                        },
                        align_items: AlignItems::CENTER,
                        justify_content: JustifyContent::CENTER,
                        ..Default::default()
                    },
                );
                self.add(b, Spinner::default());
            }
        }
    }

    /// A review: what they decided on the rail, then its text and the
    /// threads it started, in a card beside the rail.
    fn review(&mut self, parent: WidgetId, c: &Comment, state: &str, page: &Page) {
        let d = &page.data;
        let threads: Vec<&PageThread> = d.threads_of(&c.id).collect();
        if state == "PENDING"
            || (state == "COMMENTED" && c.body.trim().is_empty() && threads.is_empty())
        {
            return;
        }
        let (icon, fill, verb) = match state {
            "APPROVED" => (
                oxide_ui::icons::test_passed(),
                Some(theme::PR_OPEN),
                "approved these changes",
            ),
            "CHANGES_REQUESTED" => (
                oxide_ui::icons::test_failed(),
                Some(theme::PR_CLOSED),
                "requested changes",
            ),
            "DISMISSED" => (
                oxide_ui::icons::general_remove(),
                None,
                "had a review dismissed",
            ),
            _ => (oxide_ui::icons::gutter_note(), None, "reviewed"),
        };
        let row = self.event_line(parent, icon, fill, &c.author, &c.created);
        self.add(row, muted(verb));
        self.ago(row, "", &c.created);
        if c.body.trim().is_empty() && threads.is_empty() {
            return;
        }
        let inner = self.panel(parent, {
            let mut s = column_style(12.0);
            s.padding.left = LengthPercentage::length(AVATAR + GUTTER);
            s
        });
        if !c.body.trim().is_empty() {
            let card = self.card(inner, theme::BORDER);
            let head = self.card_header(card, false);
            self.add(head, bold(c.author.login.clone()));
            self.add(head, muted("left a comment"));
            self.add(head, spacer());
            if let Some(a) = github_pr::association(&c.association) {
                self.add(head, badge(a));
            }
            self.reaction_button(head, d.pr.number, &c.id);
            self.comment_menu(head, c, page);
            let body = self.panel(card, padded(column_style(8.0), 16.0, 12.0));
            self.comment_body(body, c, page);
        }
        for t in threads {
            self.thread(inner, t, page);
        }
    }

    /// A thread on a line: the file, the lines it's about, its comments;
    /// folded when resolved, until it's opened.
    fn thread(&mut self, parent: WidgetId, t: &PageThread, page: &Page) {
        self.thread_with(parent, t, page, false);
    }

    /// A thread, in the conversation (its file and the lines above it) or
    /// under its line in Files changed (`in_diff`).
    fn thread_with(&mut self, parent: WidgetId, t: &PageThread, page: &Page, in_diff: bool) {
        let n = page.data.pr.number;
        let card = self.card(parent, theme::BORDER);
        let head = self.card_header(card, false);
        if in_diff {
            let side = if t.side == "LEFT" { "L" } else { "R" };
            let n = t.comments.len();
            self.add(
                head,
                muted(format!(
                    "Line {side}{} \u{b7} {n} comment{}",
                    t.line.unwrap_or(0),
                    if n == 1 { "" } else { "s" }
                )),
            );
        } else {
            let mut path = Label::new(t.path.clone()).text_style(mono()).elide();
            if let Some(l) = t.line {
                path.set_tooltip(Some(format!("{}:{l}", t.path)));
            }
            self.add(head, path);
        }
        if t.outdated {
            self.add(head, badge("Outdated"));
        }
        self.add(head, spacer());
        let open = !t.resolved || page.resolved_open.contains(&t.id);
        if t.resolved {
            self.add(head, badge("Resolved"));
            let ask = self.page(n, PageAsk::Resolved(t.id.clone()));
            self.add(
                head,
                Link::new(if open {
                    "Hide resolved"
                } else {
                    "Show resolved"
                })
                .on_click(self.asker(ask)),
            );
        }
        if !open {
            return;
        }
        if !t.hunk.is_empty() && !in_diff {
            let lines: Vec<&str> = t.hunk.lines().collect();
            let tail = lines[lines.len().saturating_sub(4)..].join("\n");
            let hunk = self.panel(card, padded(column_style(0.0), 8.0, 4.0));
            self.markdown(hunk, &format!("```diff\n{tail}\n```"));
        }
        let list = self.panel(card, padded(column_style(10.0), 16.0, 12.0));
        for (i, c) in t.comments.iter().enumerate() {
            if i > 0 {
                self.add(list, Hairline(theme::BORDER.into()));
            }
            let row = self.panel(list, {
                let mut s = row_style(10.0);
                s.align_items = AlignItems::FLEX_START;
                s
            });
            self.avatar(row, &c.author, 24.0);
            let col = self.panel(row, grow(column_style(4.0)));
            let who = self.panel(col, row_style(6.0));
            self.add(who, bold(c.author.login.clone()));
            self.ago(who, "", &c.created);
            self.add(who, spacer());
            self.reaction_button(who, n, &c.id);
            self.comment_menu(who, c, page);
            self.comment_body(col, c, page);
        }
        self.thread_foot(list, t, page);
    }

    /// Under a thread: Reply… (a field once opened, with Cancel and
    /// Reply), Resolve Conversation or Unresolve Conversation, and the
    /// thread in the review.
    fn thread_foot(&mut self, list: WidgetId, t: &PageThread, page: &Page) {
        let pr = &page.data.pr;
        let n = pr.number;
        self.add(list, Hairline(theme::BORDER.into()));
        if t.can_reply && page.replying.as_deref() == Some(t.id.as_str()) {
            let text = page.reply_text.clone();
            let t2 = text.clone();
            self.md_toolbar_row(list, n, Field::Reply);
            let mut field = TextField::new("Reply\u{2026}")
                .max_lines(12)
                .min_lines(3)
                .on_change(move |_, s| *t2.borrow_mut() = s.to_string());
            field.set_text(text.borrow().clone());
            self.replier = Some(self.add(list, field));
            let buttons = self.panel(list, {
                let mut s = row_style(8.0);
                s.justify_content = JustifyContent::FLEX_END;
                s
            });
            self.add(
                buttons,
                Button::new("Cancel")
                    .outlined()
                    .on_click(self.asker(PrAsk::Page(n, PageAsk::Reply(None)))),
            );
            let (s, p, id) = (self.shared.clone(), pr.clone(), t.id.clone());
            self.add(
                buttons,
                Button::new("Reply").default_button().on_click(move |_| {
                    let body = text.borrow().trim().to_string();
                    if body.is_empty() {
                        return;
                    }
                    text.borrow_mut().clear();
                    let mut sh = s.borrow_mut();
                    sh.asks.push(PrAsk::Page(n, PageAsk::Reply(None)));
                    sh.asks
                        .push(PrAsk::ReplyInThread(p.clone(), id.clone(), body));
                }),
            );
        } else if t.can_reply {
            let row = self.panel(list, row_style(10.0));
            self.avatar(row, &page.data.viewer, 24.0);
            let open = self.asker(PrAsk::Page(n, PageAsk::Reply(Some(t.id.clone()))));
            self.add(
                row,
                Chip::new("Reply\u{2026}")
                    .field()
                    .edge(theme::BORDER)
                    .color(theme::TEXT_MUTED)
                    .on_click(open),
            );
        }
        let foot = self.panel(list, row_style(8.0));
        if t.resolved && t.can_unresolve {
            self.add(
                foot,
                Button::new("Unresolve Conversation")
                    .outlined()
                    .on_click(self.asker(PrAsk::ResolveThread(pr.clone(), t.id.clone(), false))),
            );
        } else if !t.resolved && t.can_resolve {
            self.add(
                foot,
                Button::new("Resolve Conversation")
                    .outlined()
                    .on_click(self.asker(PrAsk::ResolveThread(pr.clone(), t.id.clone(), true))),
            );
        }
        self.add(foot, spacer());
        self.add(
            foot,
            Link::new("Open in Review").on_click(self.asker(PrAsk::Review(pr.clone()))),
        );
    }

    // ── The merge box ──

    fn merge_box(&mut self, parent: WidgetId, page: &Page) {
        let d = &page.data;
        let pr = &d.pr;
        let (fill, edge) = if pr.merged {
            (theme::PR_MERGED, theme::PR_MERGED)
        } else if pr.state != "open" {
            (theme::PR_CLOSED, theme::PR_CLOSED)
        } else if pr.draft || d.mergeable == "CONFLICTING" {
            (theme::PR_DRAFT, theme::BORDER)
        } else {
            (theme::PR_OPEN, theme::BORDER)
        };
        let row = self.panel(parent, {
            let mut s = row_style(GUTTER);
            s.align_items = AlignItems::FLEX_START;
            s
        });
        self.add(
            row,
            Disc::new(
                oxide_ui::icons::tool_window_pull_requests().clone(),
                AVATAR,
                Some(fill),
            ),
        );
        let card = self.card(row, edge);
        if pr.merged || pr.state != "open" {
            let (title, sub) = if pr.merged {
                (
                    "Pull request successfully merged and closed".to_string(),
                    format!(
                        "You're all set: the {} branch can be safely deleted.",
                        pr.head_ref
                    ),
                )
            } else {
                (
                    "Closed with unmerged commits".to_string(),
                    format!(
                        "This pull request is closed, but the {} branch has unmerged commits.",
                        pr.head_ref
                    ),
                )
            };
            let sec = self.section(card, None, &title, &sub);
            self.add(
                sec,
                Button::new("Delete Branch").on_click(self.asker(PrAsk::DeleteBranch(pr.clone()))),
            );
            return;
        }
        // Reviews.
        let (icon, title, sub) = match d.review_decision.as_deref() {
            Some("APPROVED") => (
                Some(oxide_ui::icons::test_passed()),
                "Changes approved",
                "This pull request has the approvals it needs.".to_string(),
            ),
            Some("CHANGES_REQUESTED") => {
                let n = d
                    .reviewers
                    .iter()
                    .filter(|r| r.state.as_deref() == Some("CHANGES_REQUESTED"))
                    .count();
                (
                    Some(oxide_ui::icons::test_failed()),
                    "Changes requested",
                    if n == 1 {
                        "1 review is requesting changes.".to_string()
                    } else {
                        format!("{n} reviews are requesting changes.")
                    },
                )
            }
            Some("REVIEW_REQUIRED") => (
                Some(oxide_ui::icons::status_warning()),
                "Review required",
                "At least one approving review is required to merge.".to_string(),
            ),
            _ => (
                Some(oxide_ui::icons::test_passed()),
                "No review required",
                if d.reviewers.is_empty() {
                    "No one has been asked to review.".to_string()
                } else {
                    let names: Vec<_> = d
                        .reviewers
                        .iter()
                        .map(|r| r.person.login.as_str())
                        .collect();
                    format!("Reviewers: {}", names.join(", "))
                },
            ),
        };
        self.section(card, icon, title, &sub);
        // Checks.
        if !d.checks.is_empty() {
            self.add(card, Hairline(theme::BORDER.into()));
            let count = |s: CheckState| d.checks.iter().filter(|c| c.state == s).count();
            let failing = d.checks.iter().filter(|c| c.state.failing()).count();
            let pending = count(CheckState::Pending);
            let passed = count(CheckState::Success);
            let skipped = count(CheckState::Skipped) + count(CheckState::Neutral);
            let (icon, title) = if failing > 0 {
                (
                    Some(oxide_ui::icons::test_failed()),
                    "Some checks were not successful",
                )
            } else if pending > 0 {
                (None, "Some checks haven't completed yet")
            } else {
                (
                    Some(oxide_ui::icons::test_passed()),
                    "All checks have passed",
                )
            };
            let mut parts = Vec::new();
            for (k, word) in [
                (failing, "failing"),
                (pending, "in progress"),
                (skipped, "skipped"),
                (passed, "successful"),
            ] {
                if k > 0 {
                    parts.push(format!("{k} {word}"));
                }
            }
            let sub = format!(
                "{} check{}",
                parts.join(", "),
                if d.checks.len() == 1 { "" } else { "s" }
            );
            let sec = self.section(card, icon, title, &sub);
            if icon.is_none() {
                // A spinner in the icon's place.
                if let Some(&first) = self.tree.children(sec).first() {
                    self.state_icon(first, CheckState::Pending);
                }
            }
            let ask = self.page(pr.number, PageAsk::Checks);
            self.add(
                sec,
                Link::new(if page.checks_open {
                    "Hide all checks"
                } else {
                    "Show all checks"
                })
                .on_click(self.asker(ask)),
            );
            if page.checks_open {
                let list = self.tree.add_child(
                    card,
                    Panel::new(padded(column_style(0.0), 16.0, 4.0)).background(theme::PR_STRIP),
                );
                for c in &d.checks {
                    self.check_row(list, c);
                }
            }
        }
        // Whether it can be merged.
        self.add(card, Hairline(theme::BORDER.into()));
        if pr.draft {
            let sec = self.section(
                card,
                Some(oxide_ui::icons::status_info()),
                "This pull request is still a work in progress",
                "Draft pull requests cannot be merged.",
            );
            self.add(
                sec,
                Button::new("Ready for Review").on_click(self.asker(PrAsk::Ready(pr.clone()))),
            );
            return;
        }
        let conflicting = d.mergeable == "CONFLICTING";
        let (icon, title, sub) = match (d.mergeable.as_str(), d.merge_state.as_str()) {
            ("CONFLICTING", _) | (_, "DIRTY") => (
                Some(oxide_ui::icons::test_failed()),
                "This branch has conflicts that must be resolved",
                "Resolve them locally (Checkout), then push.".to_string(),
            ),
            ("UNKNOWN", _) | (_, "UNKNOWN") => (
                None,
                "Checking for the ability to merge automatically\u{2026}",
                "Hang on, GitHub is working it out.".to_string(),
            ),
            (_, "BEHIND") => (
                Some(oxide_ui::icons::status_warning()),
                "This branch is out-of-date with the base branch",
                format!(
                    "Merge the latest changes from {} into this branch.",
                    pr.base_ref
                ),
            ),
            (_, "BLOCKED") => (
                Some(oxide_ui::icons::status_warning()),
                "Merging is blocked",
                "The base branch's rules aren't met yet.".to_string(),
            ),
            _ => (
                Some(oxide_ui::icons::test_passed()),
                "This branch has no conflicts with the base branch",
                "Merging can be performed automatically.".to_string(),
            ),
        };
        let sec = self.section(card, icon, title, &sub);
        if icon.is_none()
            && let Some(&first) = self.tree.children(sec).first()
        {
            self.state_icon(first, CheckState::Pending);
        }
        if d.merge_state == "BEHIND" {
            self.add(
                sec,
                Button::new("Update Branch").on_click(self.asker(PrAsk::UpdateBranch(pr.clone()))),
            );
        }
        // Merge, or confirm it.
        let foot = self.tree.add_child(
            card,
            Panel::new(padded(column_style(8.0), 16.0, 12.0)).background(theme::PR_STRIP),
        );
        match page.confirm {
            Some(m) => {
                let text = page.merge_text.clone();
                let t = text.borrow().clone();
                let (t1, t2) = (text.clone(), text.clone());
                let mut title = TextField::new("Commit title")
                    .on_change(move |_, s| t1.borrow_mut().0 = s.to_string());
                title.set_text(t.0);
                self.add(foot, title);
                let mut body = TextField::new("Commit message")
                    .max_lines(10)
                    .min_lines(3)
                    .on_change(move |_, s| t2.borrow_mut().1 = s.to_string());
                body.set_text(t.1);
                self.add(foot, body);
                let buttons = self.panel(foot, row_style(8.0));
                let (s, p) = (self.shared.clone(), pr.clone());
                self.add(
                    buttons,
                    Button::new(match m {
                        "squash" => "Confirm Squash and Merge",
                        "rebase" => "Confirm Rebase and Merge",
                        _ => "Confirm Merge",
                    })
                    .default_button()
                    .on_click(move |_| {
                        let (title, message) = text.borrow().clone();
                        s.borrow_mut()
                            .asks
                            .push(PrAsk::Merge(p.clone(), m, title, message));
                    }),
                );
                let ask = self.page(pr.number, PageAsk::Confirm(None));
                self.add(buttons, Button::new("Cancel").on_click(self.asker(ask)));
            }
            None => {
                let buttons = self.panel(foot, row_style(8.0));
                let methods: Vec<(String, PrAsk)> = [
                    ("merge", d.methods.merge),
                    ("squash", d.methods.squash),
                    ("rebase", d.methods.rebase),
                ]
                .into_iter()
                .filter(|(_, ok)| *ok)
                .map(|(m, _)| {
                    (
                        method_title(m).to_string(),
                        PrAsk::Page(pr.number, PageAsk::Method(m)),
                    )
                })
                .collect();
                let ask = self.page(pr.number, PageAsk::Confirm(Some(page.method)));
                let mut b = Button::new(method_title(page.method))
                    .default_button()
                    .on_click(self.asker(ask));
                if methods.len() > 1 {
                    b = b
                        .menu(self.menu(methods))
                        .menu_titled("Choose how to merge");
                }
                let id = self.add(buttons, b);
                // As GitHub: not while it conflicts or its rules block it.
                if (conflicting || d.merge_state == "BLOCKED" || d.merge_state == "DIRTY")
                    && let Some(b) = self.tree.get_mut::<Button>(id)
                {
                    b.set_enabled(false);
                }
                self.add(
                    buttons,
                    muted("You can also merge it on the command line after Checkout."),
                );
            }
        }
    }

    /// A merge box's section: an icon, a title and what it means, with
    /// room after for a button. The row, its first child the icon's place.
    fn section(&mut self, card: WidgetId, icon: Option<&Icon>, title: &str, sub: &str) -> WidgetId {
        let row = self.panel(card, padded(row_style(12.0), 16.0, 12.0));
        let slot = self.panel(
            row,
            Style {
                flex_shrink: 0.0,
                size: Size {
                    width: Dimension::length(16.0),
                    height: Dimension::length(16.0),
                },
                ..Default::default()
            },
        );
        if let Some(i) = icon {
            self.add(slot, Glyph::new(i.clone(), 16.0));
        }
        let text = self.panel(row, grow(column_style(2.0)));
        self.add(text, bold(title.to_string()));
        self.add(text, muted(sub.to_string()).elide());
        row
    }

    fn check_row(&mut self, parent: WidgetId, c: &github_pr::Check) {
        let row = self.panel(parent, padded(row_style(8.0), 0.0, 6.0));
        self.state_icon(row, c.state);
        let name = if c.group.is_empty() {
            c.name.clone()
        } else {
            format!("{} / {}", c.group, c.name)
        };
        self.add(row, bold(name));
        self.add(row, muted(c.summary.clone()));
        self.add(row, spacer());
        if !c.url.is_empty() {
            let u = c.url.clone();
            self.add(row, Link::new("Details").on_click(move |_| open_url(&u)));
        }
    }

    /// GitHub's formatting toolbar for one of the page's fields.
    fn md_toolbar(&mut self, parent: WidgetId, n: u64, field: Field) {
        let s = self.shared.clone();
        self.add(
            parent,
            IconBar::new(
                Format::ALL
                    .iter()
                    .map(|(f, name)| (f.icon().clone(), (*name).to_string()))
                    .collect(),
            )
            .groups(&Format::GROUPS)
            .small_hover()
            .on_click(move |_, i| {
                s.borrow_mut()
                    .asks
                    .push(PrAsk::Page(n, PageAsk::Format(field, Format::ALL[i].0)));
            }),
        );
    }

    /// A field's toolbar on a row of its own, at the right (a comment
    /// being edited, a reply).
    fn md_toolbar_row(&mut self, parent: WidgetId, n: u64, field: Field) {
        let row = self.panel(parent, {
            let mut s = row_style(0.0);
            s.justify_content = JustifyContent::FLEX_END;
            s
        });
        self.md_toolbar(row, n, field);
    }

    // ── The comment box ──

    fn composer(&mut self, parent: WidgetId, page: &Page) {
        let d = &page.data;
        let pr = &d.pr;
        let n = pr.number;
        // As GitHub's: your avatar, then "Add a comment" over a box whose
        // header has Write and Preview and the formatting toolbar, the
        // field, "Markdown is supported"; the buttons under the box.
        let row = self.panel(parent, {
            let mut s = row_style(GUTTER);
            s.align_items = AlignItems::FLEX_START;
            s
        });
        self.avatar(row, &d.viewer, AVATAR);
        let col = self.panel(row, grow(column_style(8.0)));
        self.add(col, Label::new("Add a comment").size(16.0).bold());
        let card = self.card(col, theme::BORDER);
        let head = self.card_header(card, false);
        let s = self.shared.clone();
        let mut tabs = TabBar::new().inline().small().on_select(move |_, i| {
            s.borrow_mut()
                .asks
                .push(PrAsk::Page(n, PageAsk::Preview(i == 1)));
        });
        tabs.set_tabs(
            ["Write", "Preview"]
                .into_iter()
                .map(|t| TabItem {
                    title: t.into(),
                    ..Default::default()
                })
                .collect(),
            Some(usize::from(page.preview)),
        );
        self.add(head, tabs);
        self.add(head, spacer());
        if !page.preview {
            self.md_toolbar(head, n, Field::Composer);
        }
        let body = self.panel(card, padded(column_style(8.0), 16.0, 12.0));
        let draft = page.draft.clone();
        if page.preview {
            let text = draft.borrow().clone();
            self.markdown(
                body,
                if text.trim().is_empty() {
                    "*Nothing to preview*"
                } else {
                    &text
                },
            );
        } else {
            let d2 = draft.clone();
            let mut field = TextField::new("Add your comment here\u{2026}")
                .max_lines(16)
                .min_lines(4)
                .on_change(move |_, s| *d2.borrow_mut() = s.to_string());
            field.set_text(draft.borrow().clone());
            self.composer = Some(self.add(body, field));
        }
        self.add(body, muted("Markdown is supported"));
        let buttons = self.panel(col, {
            let mut s = row_style(8.0);
            s.justify_content = JustifyContent::FLEX_END;
            s
        });
        let (s, p, dr) = (self.shared.clone(), pr.clone(), draft.clone());
        if pr.state == "open" {
            self.add(
                buttons,
                Button::new(if draft.borrow().trim().is_empty() {
                    "Close Pull Request"
                } else {
                    "Close with Comment"
                })
                .icon(oxide_ui::icons::tool_window_pull_requests().clone())
                .outlined()
                .on_click(move |_| {
                    let text = std::mem::take(&mut *dr.borrow_mut());
                    s.borrow_mut().asks.push(PrAsk::CloseWith(p.clone(), text));
                }),
            );
        } else if !pr.merged {
            self.add(
                buttons,
                Button::new("Reopen Pull Request")
                    .outlined()
                    .on_click(move |_| {
                        let text = std::mem::take(&mut *dr.borrow_mut());
                        s.borrow_mut().asks.push(PrAsk::ReopenWith(p.clone(), text));
                    }),
            );
        }
        let (s, p, dr) = (self.shared.clone(), pr.clone(), draft);
        self.add(
            buttons,
            Button::new("Comment").default_button().on_click(move |_| {
                let text = dr.borrow().trim().to_string();
                if text.is_empty() {
                    return;
                }
                dr.borrow_mut().clear();
                s.borrow_mut()
                    .asks
                    .push(PrAsk::PostComment(p.clone(), text));
            }),
        );
    }

    // ── The sidebar ──

    /// A sidebar section's heading, with a gear (when it can be changed)
    /// asking for its menu under the gear (D-1150).
    fn side_heading(&mut self, parent: WidgetId, title: &str, edit: Option<AskAt>) -> WidgetId {
        let head = self.panel(parent, row_style(6.0));
        self.add(
            head,
            Label::new(title.to_string())
                .bold()
                .size(theme::UI_FONT_SIZE - 1.0)
                .color(theme::TEXT_MUTED),
        );
        self.add(head, spacer());
        if let Some(ask) = edit {
            let s = self.shared.clone();
            self.add(
                head,
                Glyph::new(oxide_ui::icons::general_settings().clone(), 16.0)
                    .named("Edit")
                    .on_click(move |cx| {
                        // The menu's right edge under the gear's.
                        let b = cx.bounds();
                        s.borrow_mut()
                            .asks
                            .push(ask((b.x + b.w - 260.0, b.y + b.h + 4.0)));
                    }),
            );
        }
        head
    }

    fn sidebar(&mut self, side: WidgetId, d: &PrPage) {
        let pr = &d.pr;
        let can = d.can_update && pr.state == "open";
        // Reviewers.
        let sec = self.panel(side, column_style(8.0));
        let asked = pr.reviewers.clone();
        let p = pr.clone();
        self.side_heading(
            sec,
            "Reviewers",
            can.then(|| -> AskAt {
                Box::new(move |at| PrAsk::Reviewers(p.clone(), asked.clone(), at))
            }),
        );
        if d.reviewers.is_empty() {
            self.add(sec, muted("No reviews"));
        }
        for r in &d.reviewers {
            let row = self.panel(sec, row_style(8.0));
            self.avatar(row, &r.person, 20.0);
            self.add(row, Label::new(r.person.login.clone()).elide());
            self.add(row, spacer());
            let (icon, name) = match r.state.as_deref() {
                Some("APPROVED") => (oxide_ui::icons::test_passed(), "Approved"),
                Some("CHANGES_REQUESTED") => (oxide_ui::icons::test_failed(), "Requested changes"),
                Some(_) => (oxide_ui::icons::gutter_note(), "Commented"),
                None => (oxide_ui::icons::queued(), "Awaiting review"),
            };
            self.add(row, Glyph::new(icon.clone(), 16.0).named(name));
        }
        self.add(side, Hairline(theme::BORDER.into()));
        // Assignees.
        let sec = self.panel(side, column_style(8.0));
        let names: Vec<String> = d.assignees.iter().map(|p| p.login.clone()).collect();
        let p = pr.clone();
        self.side_heading(
            sec,
            "Assignees",
            d.can_update.then(|| -> AskAt {
                Box::new(move |at| PrAsk::Assignees(p.clone(), names.clone(), at))
            }),
        );
        if d.assignees.is_empty() {
            self.add(sec, muted("No one assigned"));
        }
        for p in &d.assignees {
            let row = self.panel(sec, row_style(8.0));
            self.avatar(row, p, 20.0);
            self.add(row, Label::new(p.login.clone()).elide());
        }
        self.add(side, Hairline(theme::BORDER.into()));
        // Labels.
        let sec = self.panel(side, column_style(8.0));
        let names: Vec<String> = d.labels.iter().map(|l| l.name.clone()).collect();
        let p = pr.clone();
        self.side_heading(
            sec,
            "Labels",
            d.can_update.then(|| -> AskAt {
                Box::new(move |at| PrAsk::Labels(p.clone(), names.clone(), at))
            }),
        );
        if d.labels.is_empty() {
            self.add(sec, muted("None yet"));
        } else {
            let wrap = self.panel(sec, wrap_style(4.0));
            for l in &d.labels {
                self.add(wrap, label_chip(&l.name, &l.color));
            }
        }
        self.add(side, Hairline(theme::BORDER.into()));
        // Milestone.
        let sec = self.panel(side, column_style(8.0));
        let head = self.side_heading(sec, "Milestone", None);
        if d.can_update {
            let (s, p, on) = (self.shared.clone(), pr.clone(), d.milestone_number);
            self.add(
                head,
                Glyph::new(oxide_ui::icons::general_settings().clone(), 16.0)
                    .named("Edit")
                    .on_click(move |cx| {
                        let b = cx.bounds();
                        s.borrow_mut().asks.push(PrAsk::Milestones(
                            p.clone(),
                            on,
                            (b.x + b.w - 220.0, b.y + b.h + 2.0),
                        ));
                    }),
            );
        }
        self.add(
            sec,
            match &d.milestone {
                Some(m) => Label::new(m.clone()),
                None => muted("No milestone"),
            },
        );
        self.add(side, Hairline(theme::BORDER.into()));
        // Participants.
        let sec = self.panel(side, column_style(8.0));
        let n = d.participants.len();
        self.side_heading(
            sec,
            &if n == 1 {
                "1 participant".to_string()
            } else {
                format!("{n} participants")
            },
            None,
        );
        let wrap = self.panel(sec, wrap_style(4.0));
        for p in &d.participants {
            self.avatar(wrap, p, 26.0);
        }
    }

    // ── Commits and Checks ──

    fn commits(&mut self, parent: WidgetId, d: &PrPage) {
        if d.commits.is_empty() {
            self.add(parent, muted("No commits"));
            return;
        }
        let mut day = String::new();
        let mut card = None;
        for c in &d.commits {
            let this = github_pr::long_date(&c.date);
            if card.is_none() || this != day {
                day = this;
                let head = self.panel(parent, row_style(8.0));
                self.add(
                    head,
                    Glyph::new(oxide_ui::icons::vcs_commit().clone(), 16.0),
                );
                self.add(head, muted(format!("Commits on {day}")));
                card = Some(self.card(parent, theme::BORDER));
            } else if let Some(card) = card {
                self.add(card, Hairline(theme::BORDER.into()));
            }
            let Some(card) = card else { continue };
            let row = self.panel(card, padded(column_style(0.0), 12.0, 8.0));
            self.commit_line(row, c, true);
        }
    }

    fn checks_page(&mut self, parent: WidgetId, d: &PrPage) {
        if d.checks.is_empty() {
            self.add(parent, muted("No checks ran on the last commit."));
            return;
        }
        let count = |s: CheckState| d.checks.iter().filter(|c| c.state == s).count();
        let failing = d.checks.iter().filter(|c| c.state.failing()).count();
        let summary = format!(
            "{} successful, {} failing, {} in progress, {} skipped",
            count(CheckState::Success),
            failing,
            count(CheckState::Pending),
            count(CheckState::Skipped) + count(CheckState::Neutral)
        );
        let head = self.panel(parent, row_style(8.0));
        if let Some(r) = d.rollup {
            self.state_icon(head, r);
        }
        self.add(head, muted(summary));
        let mut groups: Vec<&str> = Vec::new();
        for c in &d.checks {
            if !groups.contains(&c.group.as_str()) {
                groups.push(&c.group);
            }
        }
        for g in groups {
            let card = self.card(parent, theme::BORDER);
            let h = self.card_header(card, false);
            self.add(
                h,
                bold(if g.is_empty() {
                    "Commit statuses".to_string()
                } else {
                    g.to_string()
                }),
            );
            let list = self.panel(card, padded(column_style(0.0), 16.0, 4.0));
            for c in d.checks.iter().filter(|c| c.group == g) {
                let mut c = c.clone();
                c.group.clear();
                self.check_row(list, &c);
            }
        }
    }
}

/// The repository of a pull request's page (`owner/name`).
fn repo_of(url: &str) -> String {
    let rest = url.split("://").nth(1).unwrap_or(url);
    rest.split('/')
        .skip(1)
        .take(2)
        .collect::<Vec<_>>()
        .join("/")
}

fn reaction_name(content: &str) -> &'static str {
    match content {
        "THUMBS_UP" => "+1",
        "THUMBS_DOWN" => "-1",
        "LAUGH" => "Laugh",
        "HOORAY" => "Hooray",
        "CONFUSED" => "Confused",
        "HEART" => "Heart",
        "ROCKET" => "Rocket",
        "EYES" => "Eyes",
        _ => "",
    }
}

/// A grey outlined badge (Author, Member, Outdated…).
fn badge(text: &str) -> Chip {
    Chip::new(text)
        .edge(theme::BORDER)
        .color(theme::TEXT_MUTED)
        .height(20.0)
        .size(theme::UI_FONT_SIZE - 1.0)
}

/// A label, in its own colour.
fn label_chip(name: &str, color: &str) -> Chip {
    let c = hex(color);
    Chip::new(name)
        .fill_paint(Paint::Fixed(c))
        .color_paint(Paint::Fixed(text_on(c)))
        .height(20.0)
        .size(theme::UI_FONT_SIZE - 1.0)
        .bold()
}

// ── The page's own small widgets ──

/// What a click on a chip or a glyph does.
type Click = Box<dyn FnMut(&mut EventCx)>;

/// A pill of text: a state, a label, a branch's name, a reaction; it may
/// be clicked.
pub struct Chip {
    text: String,
    style: TextStyle,
    height: f32,
    fill: Option<Paint>,
    edge: Option<Paint>,
    color: Paint,
    /// No padding or pill: a clickable line of text.
    plain: bool,
    /// A field's look: as wide as it can be, its text at the left, a
    /// rounded rectangle (a thread's Reply… before it's opened).
    field: bool,
    tooltip: Option<String>,
    on_click: Option<Click>,
    hover: bool,
    shaped: Option<(f32, Color, ShapedLine)>,
}

impl Chip {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            style: ui_style(theme::UI_FONT_SIZE),
            height: 22.0,
            fill: None,
            edge: None,
            color: theme::TEXT.into(),
            plain: false,
            field: false,
            tooltip: None,
            on_click: None,
            hover: false,
            shaped: None,
        }
    }
    fn fill(self, t: Token) -> Self {
        self.fill_paint(t.into())
    }
    fn fill_paint(mut self, p: Paint) -> Self {
        self.fill = Some(p);
        self
    }
    fn edge(mut self, t: Token) -> Self {
        self.edge = Some(t.into());
        self
    }
    fn color(self, t: Token) -> Self {
        self.color_paint(t.into())
    }
    fn color_paint(mut self, p: Paint) -> Self {
        self.color = p;
        self
    }
    fn bold(mut self) -> Self {
        self.style.weight = 600.0;
        self
    }
    fn mono(mut self) -> Self {
        self.style = mono();
        self
    }
    fn plain(mut self) -> Self {
        self.plain = true;
        self.style.weight = 600.0;
        self
    }
    fn field(mut self) -> Self {
        self.field = true;
        self.height = 30.0;
        self
    }
    fn height(mut self, h: f32) -> Self {
        self.height = h;
        self
    }
    fn size(mut self, s: f32) -> Self {
        self.style.size = s;
        self
    }
    fn tooltip(mut self, t: &str) -> Self {
        self.tooltip = Some(t.to_string());
        self
    }
    fn on_click(mut self, f: impl FnMut(&mut EventCx) + 'static) -> Self {
        self.on_click = Some(Box::new(f));
        self
    }
    fn pad(&self) -> f32 {
        if self.plain {
            0.0
        } else if self.height >= 28.0 {
            12.0
        } else {
            8.0
        }
    }
    fn shaped(&mut self, text: &mut oxide_render::TextSystem, scale: f32) -> ShapedLine {
        let c = self.color.get();
        if self
            .shaped
            .as_ref()
            .is_none_or(|(s, col, _)| *s != scale || *col != c)
        {
            let line = text.shape_line(&self.text, &[], c, &self.style, scale);
            self.shaped = Some((scale, c, line));
        }
        self.shaped
            .as_ref()
            .map(|s| s.2.clone())
            .expect("shaped above")
    }
}

impl Widget for Chip {
    fn theme_changed(&mut self) {
        self.shaped = None;
    }
    fn style(&self) -> Style {
        Style {
            flex_grow: if self.field { 1.0 } else { 0.0 },
            flex_shrink: if self.plain || self.field { 1.0 } else { 0.0 },
            min_size: Size {
                width: LengthPercentageAuto::length(0.0),
                height: LengthPercentageAuto::auto(),
            },
            ..Default::default()
        }
    }
    fn measure(&mut self, cx: &mut MeasureCx, _w: Option<f32>) -> (f32, f32) {
        let line = self.shaped(cx.text, cx.scale);
        let h = if self.plain {
            line.height / cx.scale
        } else {
            self.height
        };
        (line.width / cx.scale + 2.0 * self.pad(), h)
    }
    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let r = if self.field { 6.0 } else { b.h / 2.0 };
        if !self.plain {
            if let Some(f) = self.fill {
                cx.scene.quad(Quad::fill(b, f.get()).rounded(r));
            }
            if let Some(e) = self.edge {
                cx.scene.quad(
                    Quad::fill(b, Color::TRANSPARENT)
                        .rounded(r)
                        .border(1.0, e.get()),
                );
            }
            if self.hover && self.on_click.is_some() {
                cx.scene.quad(Quad::fill(b, theme::HOVER.get()).rounded(r));
            }
        }
        let line = self.shaped(cx.text, s);
        let (w, h) = (line.width / s, line.height / s);
        let x = if self.plain {
            b.x
        } else if self.field {
            b.x + 10.0
        } else {
            b.x + (b.w - w) / 2.0
        };
        let x = (x * s).round() / s;
        let y = ((b.y + (b.h - h) / 2.0) * s).round() / s;
        cx.scene.push_clip(b);
        cx.text.paint_line(cx.scene, &line, (x, y));
        cx.scene.pop_clip();
        if self.plain && self.hover && self.on_click.is_some() {
            cx.scene.quad(Quad::fill(
                Rect::new(x, y + h - 1.0, w.min(b.w), 1.0),
                self.color.get(),
            ));
        }
    }
    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        if self.on_click.is_none() {
            return false;
        }
        match event {
            Event::MouseEntered | Event::MouseMoved { .. } => {
                if !self.hover {
                    self.hover = true;
                    cx.set_needs_display();
                }
                if let Some(w) = cx.window() {
                    w.set_cursor(winit::window::CursorIcon::Pointer);
                }
                true
            }
            Event::MouseExited => {
                self.hover = false;
                cx.set_needs_display();
                if let Some(w) = cx.window() {
                    w.set_cursor(winit::window::CursorIcon::Default);
                }
                true
            }
            Event::MouseDown { .. } => {
                if let Some(f) = &mut self.on_click {
                    f(cx);
                }
                true
            }
            Event::MouseUp { .. } => true,
            _ => false,
        }
    }
    fn tooltip(&self, _pos: (f32, f32)) -> Option<String> {
        self.tooltip.clone()
    }
    fn accessibility(&mut self, cx: &mut AccessCx) {
        if self.on_click.is_some() {
            cx.node.set_role(accesskit::Role::Button);
            cx.node.add_action(accesskit::Action::Click);
        } else {
            cx.node.set_role(accesskit::Role::Label);
        }
        match &self.tooltip {
            Some(t) => cx.node.set_label(format!("{} ({t})", self.text)),
            None => cx.node.set_label(self.text.as_str()),
        }
    }
    oxide_ui::impl_as_any!();
}

/// An icon, optionally named (its tooltip) and clickable (a gear).
pub struct Glyph {
    icon: Icon,
    size: f32,
    name: Option<&'static str>,
    on_click: Option<Click>,
    hover: bool,
}

impl Glyph {
    fn new(icon: Icon, size: f32) -> Self {
        Self {
            icon,
            size,
            name: None,
            on_click: None,
            hover: false,
        }
    }
    fn named(mut self, name: &'static str) -> Self {
        self.name = Some(name);
        self
    }
    fn on_click(mut self, f: impl FnMut(&mut EventCx) + 'static) -> Self {
        self.on_click = Some(Box::new(f));
        self
    }
}

/// Room round a clickable glyph's icon: its hover's rounded square, and
/// what a click hits, inside its bounds (so a repaint covers it).
const GLYPH_PAD: f32 = 4.0;

impl Glyph {
    /// Its square: the icon, and room round it when it's a button.
    fn side(&self) -> f32 {
        if self.on_click.is_some() {
            self.size + 2.0 * GLYPH_PAD
        } else {
            self.size
        }
    }
}

impl Widget for Glyph {
    fn style(&self) -> Style {
        let side = self.side();
        Style {
            flex_shrink: 0.0,
            size: Size {
                width: Dimension::length(side),
                height: Dimension::length(side),
            },
            ..Default::default()
        }
    }
    fn measure(&mut self, _cx: &mut MeasureCx, _w: Option<f32>) -> (f32, f32) {
        let side = self.side();
        (side, side)
    }
    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        if self.hover && self.on_click.is_some() {
            cx.scene
                .quad(Quad::fill(b, theme::HOVER_STRONG.get()).rounded(6.0));
        }
        let inset = (b.w - self.size) / 2.0;
        cx.text.paint_icon(
            cx.scene,
            &self.icon,
            (b.x + inset, b.y + inset),
            self.size,
            1.0,
        );
    }
    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        if self.on_click.is_none() {
            return false;
        }
        match event {
            Event::MouseEntered | Event::MouseMoved { .. } => {
                if !self.hover {
                    self.hover = true;
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseExited => {
                self.hover = false;
                cx.set_needs_display();
                true
            }
            Event::MouseDown { .. } => {
                // A menu it opens takes the mouse: no exit comes, so the
                // hover goes now (it shows again when the mouse moves).
                self.hover = false;
                cx.set_needs_display();
                if let Some(f) = &mut self.on_click {
                    f(cx);
                }
                true
            }
            Event::MouseUp { .. } => true,
            _ => false,
        }
    }
    fn tooltip(&self, _pos: (f32, f32)) -> Option<String> {
        self.name.map(str::to_string)
    }
    fn accessibility(&mut self, cx: &mut AccessCx) {
        if self.on_click.is_some() {
            cx.node.set_role(accesskit::Role::Button);
            cx.node.add_action(accesskit::Action::Click);
        } else {
            cx.node.set_role(accesskit::Role::Image);
        }
        if let Some(n) = self.name {
            cx.node.set_label(n);
        }
    }
    oxide_ui::impl_as_any!();
}

/// An icon in a disc: an event's mark on the rail, the merge box's state.
pub struct Disc {
    icon: Icon,
    size: f32,
    fill: Option<Token>,
}

impl Disc {
    fn new(icon: Icon, size: f32, fill: Option<Token>) -> Self {
        Self { icon, size, fill }
    }
}

impl Widget for Disc {
    fn style(&self) -> Style {
        Glyph::new(self.icon.clone(), self.size).style()
    }
    fn measure(&mut self, _cx: &mut MeasureCx, _w: Option<f32>) -> (f32, f32) {
        (self.size, self.size)
    }
    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let r = b.w / 2.0;
        // The page's background first: the rail stops at the disc.
        cx.scene.quad(Quad::fill(b, theme::BG.get()).rounded(r));
        let fill = self.fill.unwrap_or(theme::FILL);
        cx.scene.quad(Quad::fill(b, fill.get()).rounded(r));
        let i = (self.size * 0.55).clamp(12.0, 20.0);
        cx.text.paint_icon(
            cx.scene,
            &self.icon,
            (b.x + (b.w - i) / 2.0, b.y + (b.h - i) / 2.0),
            i,
            1.0,
        );
    }
    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Image);
    }
    oxide_ui::impl_as_any!();
}

/// The conversation's column: a rail runs down it behind the events and
/// cards, as GitHub's timeline.
pub struct Rail;

impl Rail {
    fn new() -> Self {
        Rail
    }
}

impl Widget for Rail {
    fn style(&self) -> Style {
        grow(column_style(16.0))
    }
    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        cx.scene.quad(Quad::fill(
            Rect::new(b.x + RAIL_X - 1.0, b.y + 8.0, 2.0, (b.h - 8.0).max(0.0)),
            theme::BORDER.get(),
        ));
    }
    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::List);
        cx.node.set_label("Conversation");
    }
    oxide_ui::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_are_fetched_at_one_size() {
        assert_eq!(
            avatar_url("https://avatars.githubusercontent.com/u/1?v=4"),
            "https://avatars.githubusercontent.com/u/1?v=4&s=80"
        );
        assert_eq!(
            avatar_url("https://a.example/x"),
            "https://a.example/x?s=80"
        );
        assert_eq!(avatar_url(""), "");
    }

    pub(super) fn test_env() -> Env {
        Env {
            styler: Rc::new(|_: &str, _: &str| Vec::new()),
            images: Rc::new(|_: &str| None),
            now: 0,
            icons: Rc::new(|_: &str| oxide_ui::icons::folder().clone()),
        }
    }

    pub(super) fn page(tree: &mut WidgetTree, shared: &Rc<RefCell<Shared>>) -> Page {
        let data = github_pr::parse_page(
            &github_pr::tests::fixture()["data"],
            &crate::github::Repo {
                server: "https://github.com".into(),
                owner: "octo".into(),
                name: "hello".into(),
                remote: "origin".into(),
            },
        )
        .unwrap();
        let env = Env {
            styler: Rc::new(|_: &str, _: &str| Vec::new()),
            images: Rc::new(|_: &str| None),
            now: github_pr::unix("2026-12-03T12:00:00Z").unwrap(),
            icons: Rc::new(|_: &str| oxide_ui::icons::folder().clone()),
        };
        let p = Page::new(tree, data, shared, &env, "rebase");
        tree.set_root(p.host);
        p
    }

    /// Wide, the sidebar is beside the timeline; narrow, above it. The
    /// column is never wider than GitHub's.
    #[test]
    fn the_sidebar_goes_above_the_timeline_when_narrow() {
        let mut tree = WidgetTree::new();
        let shared = Rc::default();
        let mut p = page(&mut tree, &shared);
        assert_eq!(p.method, "merge", "rebase isn't allowed here");
        let mut text = oxide_render::TextSystem::new();
        tree.layout((1800.0, 900.0), 1.0, &mut text);
        p.fit(&mut tree);
        tree.layout((1800.0, 900.0), 1.0, &mut text);
        let (row, side) = p.row.unwrap();
        let main = tree.children(row)[0];
        let (m, s, d) = (tree.frame(main), tree.frame(side), tree.frame(p.doc));
        assert!(d.w <= PAGE_WIDTH + 0.5, "{d:?}");
        assert!((d.x - (1800.0 - d.w) / 2.0).abs() < 1.0, "centred: {d:?}");
        assert!(
            s.x > m.x + m.w - 1.0 && (s.w - SIDEBAR_W).abs() < 0.5,
            "{m:?} {s:?}"
        );
        tree.layout((760.0, 900.0), 1.0, &mut text);
        assert!(p.fit(&mut tree));
        tree.layout((760.0, 900.0), 1.0, &mut text);
        let (m, s) = (tree.frame(main), tree.frame(side));
        assert!(s.y + s.h <= m.y + 0.5, "above: {m:?} {s:?}");
        assert!((s.w - m.w).abs() < 0.5, "as wide: {m:?} {s:?}");
    }

    /// The tabs switch pages, and what's typed in the comment box stays
    /// through a rebuild.
    #[test]
    fn tabs_switch_and_the_draft_stays() {
        let mut tree = WidgetTree::new();
        let shared: Rc<RefCell<Shared>> = Rc::default();
        let mut p = page(&mut tree, &shared);
        let env = test_env();
        *p.draft.borrow_mut() = "Looks good".into();
        p.ask(&mut tree, PageAsk::Tab(Tab::Checks), &shared, &env);
        assert!(p.row.is_none() && p.composer.is_none());
        p.ask(&mut tree, PageAsk::Tab(Tab::Conversation), &shared, &env);
        let c = p.composer.unwrap();
        assert_eq!(tree.get_mut::<TextField>(c).unwrap().text(), "Looks good");
        // Squash: its confirmation, titled from the pull request.
        p.ask(&mut tree, PageAsk::Confirm(Some("squash")), &shared, &env);
        assert_eq!(p.merge_text.borrow().0, "Say hello by name (#7)");
        assert!(p.merge_text.borrow().1.contains("* Borrow the name"));
    }

    /// A comment edited in place: its editor opens with its text, keeps
    /// the focus through a rebuild, and Update shows the new text at once.
    /// Quote Reply quotes into the comment box; a thread's Reply… opens a
    /// field of its own.
    #[test]
    fn the_toolbar_formats_the_field_in_place() {
        let mut tree = WidgetTree::new();
        let shared: Rc<RefCell<Shared>> = Rc::default();
        let mut p = page(&mut tree, &shared);
        let env = test_env();
        let c = p.composer.expect("the comment box");
        {
            let f = tree.get_mut::<TextField>(c).unwrap();
            f.set_text("make this loud");
            f.select(5..9);
        }
        p.ask(
            &mut tree,
            PageAsk::Format(Field::Composer, Format::Bold),
            &shared,
            &env,
        );
        // The same field (not rebuilt), its text and the draft changed,
        // the word still selected, the focus in it.
        assert_eq!(p.composer, Some(c));
        let f = tree.get_mut::<TextField>(c).unwrap();
        assert_eq!(f.text(), "make **this** loud");
        assert_eq!(f.selection(), 7..11);
        assert_eq!(*p.draft.borrow(), "make **this** loud");
        assert_eq!(tree.focused(), Some(c));
    }

    #[test]
    fn comments_edit_in_place_and_threads_take_replies() {
        let mut tree = WidgetTree::new();
        let shared: Rc<RefCell<Shared>> = Rc::default();
        let mut p = page(&mut tree, &shared);
        let env = test_env();
        assert!(p.editor.is_none() && p.replier.is_none());
        p.ask(&mut tree, PageAsk::Edit(Some("IC_1".into())), &shared, &env);
        let e = p.editor.expect("the editor");
        assert_eq!(tree.focused(), Some(e));
        assert_eq!(
            tree.get_mut::<TextField>(e).unwrap().text(),
            "Thanks! Looking now."
        );
        *p.edit_text.borrow_mut() = "Thanks! Looking now, ann.".into();
        assert!(p.typing(&tree), "new data waits while you edit");
        p.build(&mut tree, &shared, &env);
        let e = p.editor.unwrap();
        assert_eq!(tree.focused(), Some(e), "the focus stays");
        assert_eq!(
            tree.get_mut::<TextField>(e).unwrap().text(),
            "Thanks! Looking now, ann."
        );
        p.ask(
            &mut tree,
            PageAsk::Edited("IC_1".into(), "Thanks! Looking now, ann.".into()),
            &shared,
            &env,
        );
        assert!(p.editor.is_none());
        assert_eq!(p.comment("IC_1").unwrap().body, "Thanks! Looking now, ann.");
        // Quote Reply.
        *p.draft.borrow_mut() = "Agreed.".into();
        p.ask(
            &mut tree,
            PageAsk::Quote("One line\n\nAnother".into()),
            &shared,
            &env,
        );
        assert_eq!(
            &*p.draft.borrow(),
            "Agreed.\n\n> One line\n>\n> Another\n\n"
        );
        assert_eq!(tree.focused(), p.composer);
        // A thread's reply.
        p.ask(
            &mut tree,
            PageAsk::Reply(Some("THREAD_1".into())),
            &shared,
            &env,
        );
        assert!(p.replier.is_some());
        assert_eq!(tree.focused(), p.replier);
        p.ask(&mut tree, PageAsk::Reply(None), &shared, &env);
        assert!(p.replier.is_none());
    }

    #[test]
    fn a_label_reads_on_its_colour() {
        assert_eq!(text_on(hex("ffffff")), Color::hex(0x1f2328));
        assert_eq!(text_on(hex("d73a4a")), Color::hex(0xffffff));
        assert_eq!(
            repo_of("https://github.com/octo/hello/pull/7"),
            "octo/hello"
        );
    }
}
