//! The Documentation window (D-431; Help ▸ OxIDE Documentation): a titled
//! window of its own laid out as the UI kitchen sink (D-399): two islands
//! on the shell, a sidebar with the brand, a search field and the pages by
//! group; a bar with the page's path, Back and Forward and Copy as
//! Markdown; the page under it: its group, title and summary over the body
//! (Markdown as a document, `DocPopup`), then the previous and next pages;
//! at the right, the page's outline (D-470), which stays put as the page
//! scrolls and marks the section being read.
//!
//! Typing in the search keeps the pages that match in the sidebar and
//! shows the sections that match best, each with the line that did; Enter
//! opens the first. Links between pages (`doc:id#section`) open them and
//! scroll to the section; `action:id` performs an action in the IDE; other
//! links open in the browser. The IDE stays usable meanwhile.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use oxide_render::{Icon, Quad, Rect};
use oxide_ui::icons;
use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, FlexWrap, JustifyContent, LengthPercentage,
    LengthPercentageAuto, Size, Style,
};
use oxide_ui::kit::widgets::{
    CodeStyler, DocPopup, Label, Link, NavItem, Panel, Prose, ScrollView, SearchField, scroll_view,
};
use oxide_ui::kit::{
    AccessCx, Action, DrawCx, Event, EventCx, Widget, WidgetId, WidgetTree, WinId, WindowSpec,
    WindowStyle, actions,
};
use oxide_ui::theme;

use super::Docs;

/// Its size when first opened, and the smallest.
const SIZE: (f32, f32) = (1240.0, 820.0);
const MIN_SIZE: (f32, f32) = (760.0, 520.0);
/// The sidebar's width.
const SIDEBAR: f32 = 252.0;
/// The widest the page's text runs (a readable measure).
const MEASURE: f32 = 780.0;
/// The outline's width at the right (D-470), and the least room the page
/// keeps beside it: narrower, the outline goes.
const OUTLINE: f32 = 220.0;
const OUTLINE_ROOM: f32 = 620.0;
/// An outline item's height, and how far below the top of the page a
/// section counts as the one being read.
const OUTLINE_ROW: f32 = 26.0;
const OUTLINE_READING: f32 = 48.0;
/// How long to wait for a page to be laid out before scrolling to a
/// section of it, and how many times.
const ANCHOR_WAIT: Duration = Duration::from_millis(16);
const ANCHOR_TRIES: u8 = 30;

#[derive(Clone, Debug, PartialEq)]
enum Req {
    Show(usize),
    Link(String),
    Back,
    Forward,
    Close,
    OpenFirst,
    Copy,
    FocusSearch,
}

type Reqs = Rc<RefCell<Vec<Req>>>;

fn push(reqs: &Reqs, r: Req) {
    reqs.borrow_mut().push(r);
}

/// What the page shows.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Shown {
    Page(usize),
    Results,
}

struct Open {
    win: WinId,
    reqs: Reqs,
    docs: Rc<Docs>,
    /// The sidebar's items (by page) and group captions.
    nav: Vec<WidgetId>,
    captions: Vec<(WidgetId, String)>,
    nav_list: WidgetId,
    nav_scroll: WidgetId,
    nav_line: WidgetId,
    nav_scrolled: bool,
    search: WidgetId,
    query: String,
    crumb: WidgetId,
    /// The page's scroll view and its column.
    scroll: WidgetId,
    content: WidgetId,
    /// The page's body, and a section to scroll to once it's laid out.
    body: Option<WidgetId>,
    anchor: Option<(String, u8)>,
    shown: Option<Shown>,
    back: Vec<usize>,
    forward: Vec<usize>,
    back_link: WidgetId,
    forward_link: WidgetId,
    /// The page's outline at the right (D-470): its column (shown when
    /// the page has two sections or more and there's room), its list,
    /// each item and its section's anchor, the one being read, and the
    /// scroll offset, page and page height that was worked out for.
    outline: WidgetId,
    outline_list: WidgetId,
    outline_items: Vec<(WidgetId, String)>,
    outline_active: Option<usize>,
    outline_at: Option<(f32, WidgetId, f32)>,
    stage: WidgetId,
    /// The pages' screenshots, decoded as they're shown (D-1045), and the
    /// theme the page shown was laid out for (its pictures are that
    /// theme's).
    shots: Rc<super::screenshot::Loader>,
    dark: bool,
}

/// The window, open or not, and where it was.
#[derive(Default)]
pub struct DocsWindow {
    open: Option<Open>,
    /// Where the window was (screen, logical px), to open there again.
    pub frame: Option<Rect>,
    /// Colours code blocks (the syntax layer's; none in tests).
    pub styler: Option<CodeStyler>,
    /// The icon for a file of this name (the languages'; none in tests):
    /// a page's own icon (`DocPage::icon`, D-469).
    pub file_icon: Option<FileIconFn>,
    /// Brings a frame when a screenshot has been decoded (D-1045).
    pub wake: Option<crate::live_preview::Wake>,
}

/// The icon for a file of a name (`DocsWindow::file_icon`).
pub type FileIconFn = Rc<dyn Fn(&str) -> Icon>;

impl DocsWindow {
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Open the window (or bring it forward), on page `page` (`id` or
    /// `id#section`) if given, else where it was (the first page when new).
    pub fn show(&mut self, main: &mut WidgetTree, docs: &Rc<Docs>, page: Option<&str>) {
        if let Some(o) = &self.open
            && main.window(o.win).is_some()
        {
            if let Some(w) = main.window_mut(o.win) {
                w.focus();
            }
            if let Some(p) = page {
                self.go(main, p, true);
            }
            return;
        }
        self.open = None;
        let frame = self.frame.unwrap_or_else(|| {
            let (ox, oy) = main.screen_origin();
            let size = main
                .root()
                .map(|r| main.frame(r))
                .map_or(SIZE, |f| (f.w, f.h));
            let (w, h) = (SIZE.0.min(size.0.max(MIN_SIZE.0)), SIZE.1);
            Rect::new(
                ox + ((size.0 - w) / 2.0).max(0.0),
                oy + ((size.1 - h) / 2.0).max(0.0),
                w,
                h,
            )
        });
        let reqs: Reqs = Rc::default();
        let win = main.open_window(
            WindowSpec {
                title: "OxIDE Documentation".into(),
                frame,
                min_size: MIN_SIZE,
                style: WindowStyle::Titled {
                    title_bar: 40.0,
                    maximizable: true,
                },
            },
            DocsRoot { reqs: reqs.clone() },
        );
        let tree = main.window_tree(win).expect("just opened");
        let root = tree.root().expect("its root");
        let parts = build(tree, root, &reqs);
        self.open = Some(Open {
            win,
            reqs,
            docs: docs.clone(),
            nav: Vec::new(),
            captions: Vec::new(),
            nav_list: parts.nav_list,
            nav_scroll: parts.nav_scroll,
            nav_line: parts.nav_line,
            nav_scrolled: false,
            search: parts.search,
            query: String::new(),
            crumb: parts.crumb,
            scroll: parts.scroll,
            content: parts.content,
            body: None,
            anchor: None,
            shown: None,
            back: Vec::new(),
            forward: Vec::new(),
            back_link: parts.back,
            forward_link: parts.forward,
            outline: parts.outline,
            outline_list: parts.outline_list,
            outline_items: Vec::new(),
            outline_active: None,
            outline_at: None,
            stage: parts.stage,
            shots: super::screenshot::Loader::new(docs.screenshots(), self.wake.clone()),
            dark: theme::is_dark(),
        });
        self.fill_nav(main);
        self.go(main, page.unwrap_or("welcome"), false);
    }

    /// New docs (the keymap or plugins changed): the sidebar and the page
    /// again, on the same page.
    pub fn set_docs(&mut self, main: &mut WidgetTree, docs: &Rc<Docs>) {
        let Some(o) = &mut self.open else {
            return;
        };
        let id = match o.shown {
            Some(Shown::Page(i)) => o.docs.pages.get(i).map(|p| p.id.clone()),
            _ => None,
        };
        o.docs = docs.clone();
        o.shots = super::screenshot::Loader::new(docs.screenshots(), self.wake.clone());
        o.back.clear();
        o.forward.clear();
        o.shown = None;
        self.fill_nav(main);
        let query = self
            .open
            .as_ref()
            .map(|o| o.query.clone())
            .unwrap_or_default();
        if query.is_empty() {
            self.go(main, id.as_deref().unwrap_or("welcome"), false);
        } else {
            self.show_results(main);
        }
    }

    pub fn close(&mut self, main: &mut WidgetTree) {
        if let Some(o) = self.open.take() {
            if let Some(w) = main.window(o.win) {
                self.frame = Some(w.frame);
            }
            main.close_window(o.win);
        }
    }

    /// Its requests, once a frame: the page asked for, the search, links.
    /// Returns actions a page's `action:` links asked the IDE to perform.
    pub fn poll(&mut self, main: &mut WidgetTree) -> Vec<Action> {
        let mut perform = Vec::new();
        let Some(o) = &mut self.open else {
            return perform;
        };
        // Closed by its button.
        let Some(w) = main.window(o.win) else {
            self.open = None;
            return perform;
        };
        self.frame = Some(w.frame);
        let win = o.win;
        // The theme changed: the page again, with that theme's pictures.
        if o.dark != theme::is_dark()
            && let Some(Shown::Page(i)) = o.shown
        {
            let offset = main.window_tree(win).and_then(|t| {
                t.get_mut_quiet::<ScrollView>(o.scroll)
                    .map(|s| s.offset().1)
            });
            self.show_page(main, i, None, false);
            let Some(o) = &mut self.open else {
                return perform;
            };
            if let (Some(y), Some(t)) = (offset, main.window_tree(o.win))
                && let Some(s) = t.get_mut::<ScrollView>(o.scroll)
            {
                s.set_offset_y(y);
            }
        }
        let Some(o) = &mut self.open else {
            return perform;
        };
        let Some(tree) = main.window_tree(win) else {
            return perform;
        };
        // Screenshots decoded since: taken in without parsing the page
        // again; only their own rects painted when they fit their places,
        // else laid out again (as a preview's images, D-768).
        if o.shots.take_done()
            && let Some(body) = o.body
        {
            let arrived = tree
                .get_mut_quiet::<DocPopup>(body)
                .map(|d| d.images_arrived());
            match arrived {
                Some(oxide_ui::kit::widgets::ImagesArrived::Repaint(rects)) => {
                    let (f, clip) = (tree.frame(body), tree.frame(o.scroll));
                    for r in rects {
                        let r = Rect::new(f.x + r.x, f.y + r.y, r.w, r.h).intersect(&clip);
                        if r.w > 0.0 && r.h > 0.0 {
                            tree.invalidate(r);
                        }
                    }
                }
                Some(oxide_ui::kit::widgets::ImagesArrived::Relayout) => {
                    let _ = tree.get_mut::<DocPopup>(body);
                }
                _ => {}
            }
        }
        // The hairline under the search while the pages are scrolled.
        let scrolled = tree
            .get_mut_quiet::<ScrollView>(o.nav_scroll)
            .is_some_and(|s| s.offset().1 > 0.0);
        if scrolled != o.nav_scrolled {
            o.nav_scrolled = scrolled;
            let paint: theme::Paint = if scrolled {
                theme::SEPARATOR.into()
            } else {
                theme::PANEL.into()
            };
            if let Some(p) = tree.get_mut_quiet::<Panel>(o.nav_line) {
                p.background = Some(paint);
            }
            let f = tree.frame(o.nav_line);
            tree.invalidate(f);
        }
        // The search.
        let q = tree
            .get_mut_quiet::<SearchField>(o.search)
            .map(|f| f.text().to_string())
            .unwrap_or_default();
        let searched = q != o.query;
        o.query = q;
        // The outline: shown with room, its section being read marked.
        // Shown or hidden just now, the page is laid out again narrower or
        // wider and its headings move: a section to scroll to waits for
        // that layout.
        let relaid = follow_outline(tree, o);
        if relaid && o.anchor.is_some() {
            main.invalidate_at(Rect::new(0.0, 0.0, 1.0, 1.0), Instant::now() + ANCHOR_WAIT);
        }
        let Some(tree) = main.window_tree(win) else {
            return perform;
        };
        let Some(o) = &mut self.open else {
            return perform;
        };
        // A section to scroll to, once the page is laid out.
        if !relaid
            && let Some((anchor, tries)) = o.anchor.take()
            && let Some(body) = o.body
        {
            let top = tree
                .get_mut_quiet::<DocPopup>(body)
                .and_then(|d| d.heading_top(&anchor));
            match top {
                Some(top) => {
                    let y = tree.frame(body).y - tree.frame(o.content).y + top - 16.0;
                    if let Some(s) = tree.get_mut::<ScrollView>(o.scroll) {
                        s.set_offset_y(y);
                    }
                    let f = tree.frame(o.scroll);
                    tree.invalidate(f);
                    // The outline marks the section scrolled to now, not
                    // on whatever next brings a frame.
                    o.outline_at = None;
                    follow_outline(tree, o);
                }
                None if tries > 0 => {
                    o.anchor = Some((anchor, tries - 1));
                    // A frame here again after its window has drawn.
                    main.invalidate_at(Rect::new(0.0, 0.0, 1.0, 1.0), Instant::now() + ANCHOR_WAIT);
                }
                None => {}
            }
        }
        let reqs: Vec<Req> = self
            .open
            .as_ref()
            .map(|o| o.reqs.borrow_mut().drain(..).collect())
            .unwrap_or_default();
        if searched {
            let empty = self
                .open
                .as_ref()
                .is_some_and(|o| o.query.trim().is_empty());
            self.filter_nav(main);
            if empty {
                let last = self.open.as_ref().and_then(|o| o.back.last().copied());
                match last {
                    Some(i) => {
                        if let Some(o) = &mut self.open {
                            o.back.pop();
                        }
                        self.show_page(main, i, None, false);
                    }
                    None => self.go(main, "welcome", false),
                }
            } else {
                self.show_results(main);
            }
        }
        for r in reqs {
            match r {
                Req::Show(i) => self.show_page(main, i, None, true),
                Req::Link(url) => {
                    if let Some(a) = super::action_link(&url) {
                        perform.push(a);
                    } else if let Some(anchor) = url.strip_prefix('#') {
                        if let Some(o) = &mut self.open {
                            o.anchor = Some((anchor.to_string(), ANCHOR_TRIES));
                        }
                        main.invalidate_at(Rect::new(0.0, 0.0, 1.0, 1.0), Instant::now());
                    } else if url.starts_with("doc:") || !url.contains(':') {
                        self.go(main, url.trim_start_matches("doc:"), true);
                    } else {
                        oxide_ui::open_url(&url);
                    }
                }
                Req::Back => self.step(main, true),
                Req::Forward => self.step(main, false),
                Req::Close => self.close(main),
                Req::OpenFirst => {
                    let first = self.open.as_ref().and_then(|o| {
                        o.docs
                            .search(&o.query, 1)
                            .first()
                            .map(|h| (o.docs.pages[h.page].id.clone(), h.section, h.page))
                    });
                    if let Some((id, section, page)) = first {
                        let anchor = self.open.as_ref().and_then(|o| {
                            o.docs.sections(page).nth(section).map(|s| s.anchor.clone())
                        });
                        let target = match anchor.filter(|a| !a.is_empty()) {
                            Some(a) => format!("{id}#{a}"),
                            None => id,
                        };
                        self.go(main, &target, true);
                    }
                }
                Req::Copy => {
                    if let Some(o) = &self.open
                        && let Some(Shown::Page(i)) = o.shown
                    {
                        oxide_ui::clipboard::set(&o.docs.pages[i].markdown());
                    }
                }
                Req::FocusSearch => {
                    if let Some(o) = &self.open
                        && let Some(t) = main.window_tree(o.win)
                    {
                        t.set_focus(Some(o.search));
                    }
                }
            }
        }
        perform
    }

    /// The page with `target` (`id` or `id#section`); `remember`: Back
    /// comes here.
    fn go(&mut self, main: &mut WidgetTree, target: &str, remember: bool) {
        let Some(o) = &self.open else {
            return;
        };
        let (id, anchor) = match target.split_once('#') {
            Some((i, a)) => (i, Some(a.to_string())),
            None => (target, None),
        };
        let i = o
            .docs
            .find(id)
            .or_else(|| o.docs.find("welcome"))
            .unwrap_or(0);
        if o.docs.pages.is_empty() {
            return;
        }
        // Leaving the search for a page: the search is done.
        if !o.query.is_empty() {
            let (win, search) = (o.win, o.search);
            if let Some(t) = main.window_tree(win)
                && let Some(f) = t.get_mut::<SearchField>(search)
            {
                f.set_text("");
            }
            if let Some(o) = &mut self.open {
                o.query.clear();
            }
            self.filter_nav(main);
        }
        self.show_page(main, i, anchor, remember);
    }

    /// Back or forward through the pages seen.
    fn step(&mut self, main: &mut WidgetTree, back: bool) {
        let Some(o) = &mut self.open else {
            return;
        };
        let current = match o.shown {
            Some(Shown::Page(i)) => Some(i),
            _ => None,
        };
        let to = if back { o.back.pop() } else { o.forward.pop() };
        let Some(to) = to else {
            return;
        };
        if let Some(c) = current {
            if back {
                o.forward.push(c);
            } else {
                o.back.push(c);
            }
        }
        self.show_page(main, to, None, false);
    }

    /// Fill the sidebar from the docs: a caption per group, an item per
    /// page.
    fn fill_nav(&mut self, main: &mut WidgetTree) {
        let file_icon = self.file_icon.clone();
        let Some(o) = &mut self.open else {
            return;
        };
        let Some(tree) = main.window_tree(o.win) else {
            return;
        };
        for c in tree.children(o.nav_list).to_vec() {
            tree.remove(c);
        }
        o.nav.clear();
        o.captions.clear();
        for (n, (group, pages)) in o.docs.groups().into_iter().enumerate() {
            let mut c = column(0.0);
            c.padding = pad(if n == 0 { 4.0 } else { 16.0 }, 8.0, 6.0, 8.0);
            let c = tree.add_child(o.nav_list, Panel::new(c));
            tree.add_child(c, eyebrow(group));
            o.captions.push((c, group.to_string()));
            for i in pages {
                let p = &o.docs.pages[i];
                let r = o.reqs.clone();
                let own = p.icon.as_deref().zip(file_icon.as_ref()).map(|(n, f)| f(n));
                let icon = own.as_ref().unwrap_or_else(|| icon_for(&p.id, &p.group));
                let item = tree.add_child(
                    o.nav_list,
                    NavItem::new(&p.title, icon, move |_| push(&r, Req::Show(i))),
                );
                o.nav.push(item);
            }
        }
        tree.set_needs_layout();
        tree.invalidate_all();
    }

    /// Hide the pages the search doesn't match (and groups left empty).
    fn filter_nav(&mut self, main: &mut WidgetTree) {
        let Some(o) = &mut self.open else {
            return;
        };
        let Some(tree) = main.window_tree(o.win) else {
            return;
        };
        let q = o.query.trim();
        let matching = if q.is_empty() {
            (0..o.docs.pages.len()).collect()
        } else {
            o.docs.matching_pages(q)
        };
        for (i, id) in o.nav.iter().enumerate() {
            tree.set_hidden(*id, !matching.contains(&i));
        }
        for (c, group) in &o.captions {
            let any = matching.iter().any(|i| o.docs.pages[*i].group == *group);
            tree.set_hidden(*c, !any);
        }
        tree.set_needs_layout();
        tree.invalidate_all();
    }

    /// Show page `i` (scrolled to `anchor`'s section if given).
    fn show_page(
        &mut self,
        main: &mut WidgetTree,
        i: usize,
        anchor: Option<String>,
        remember: bool,
    ) {
        let styler = self.styler.clone();
        let Some(o) = &mut self.open else {
            return;
        };
        let Some(page) = o.docs.pages.get(i).cloned() else {
            return;
        };
        if remember
            && let Some(Shown::Page(c)) = o.shown
            && c != i
        {
            o.back.push(c);
            o.forward.clear();
        }
        let Some(tree) = main.window_tree(o.win) else {
            return;
        };
        if let Some(Shown::Page(old)) = o.shown
            && let Some(n) = tree.get_mut::<NavItem>(o.nav[old])
        {
            n.set_selected(false);
        }
        if let Some(n) = o.nav.get(i).and_then(|id| tree.get_mut::<NavItem>(*id)) {
            n.set_selected(true);
        }
        tree.reveal(o.nav[i]);
        o.shown = Some(Shown::Page(i));
        if let Some(l) = tree.get_mut::<Label>(o.crumb) {
            l.set_text(format!("{}  ›  {}", page.group, page.title));
        }
        for c in tree.children(o.content).to_vec() {
            tree.remove(c);
        }
        let doc = o.content;
        // The head: group, title, summary.
        let head = tree.add_child(doc, Panel::new(column(10.0)));
        tree.add_child(
            head,
            Label::new(page.group.to_uppercase())
                .size(11.0)
                .bold()
                .color(theme::LINK_BRIGHT),
        );
        tree.add_child(head, Label::new(page.title.as_str()).size(30.0).bold());
        if !page.summary.is_empty() {
            tree.add_child(
                head,
                Prose::new(&oxide_ui::i18n::respelled(&page.summary))
                    .size(15.0)
                    .color(theme::UI_TEXT_SECONDARY)
                    .max_width(MEASURE - 60.0),
            );
        }
        // The body, as a document; links come back as requests.
        let mut holder = column(0.0);
        holder.max_size.width = LengthPercentageAuto::length(MEASURE);
        holder.size.width = Dimension::percent(1.0);
        let holder = tree.add_child(doc, Panel::new(holder));
        let r = o.reqs.clone();
        // Its screenshots in this theme's pictures (D-1045).
        let mut popup = DocPopup::embedded("", styler.as_ref())
            .document()
            .on_link(move |url| push(&r, Req::Link(url.to_string())));
        popup.set_images(Some(o.shots.image_loader()));
        // In the UI's English (English (UK) respells it, D-1063).
        popup.set_markdown(&oxide_ui::i18n::respelled(&page.body), styler.as_ref());
        o.dark = theme::is_dark();
        let body = tree.add_child(holder, popup);
        o.body = Some(body);
        // The start page: every group and its pages, as cards.
        if page.id == "welcome" {
            contents(tree, doc, &o.docs, &o.reqs);
        }
        // The pages before and after.
        let mut foot = row(16.0);
        foot.flex_wrap = FlexWrap::NoWrap;
        foot.align_items = AlignItems::STRETCH;
        foot.max_size.width = LengthPercentageAuto::length(MEASURE);
        foot.size.width = Dimension::percent(1.0);
        let foot = tree.add_child(doc, Panel::new(foot));
        for (title, to, end) in [
            ("Previous", i.checked_sub(1), false),
            (
                "Next",
                Some(i + 1).filter(|n| *n < o.docs.pages.len()),
                true,
            ),
        ] {
            let mut st = column(6.0);
            st.flex_grow = 1.0;
            st.flex_basis = Dimension::length(0.0);
            st.min_size = shrinkable();
            st.padding = pad(14.0, 18.0, 16.0, 18.0);
            if end {
                st.align_items = AlignItems::FLEX_END;
            }
            let Some(to) = to else {
                tree.add_child(foot, Panel::new(st));
                continue;
            };
            let card = tree.add_child(foot, card(st));
            tree.add_child(card, eyebrow(title));
            let r = o.reqs.clone();
            let p = &o.docs.pages[to];
            let text = if end {
                format!("{} →", p.title)
            } else {
                format!("← {}", p.title)
            };
            tree.add_child(
                card,
                Link::new(text).on_click(move |_| push(&r, Req::Show(to))),
            );
        }
        // Its outline: the sections under the title.
        let sections: Vec<(String, u8, String)> = o
            .docs
            .sections(i)
            .filter(|s| (2..=4).contains(&s.level) && !s.anchor.is_empty())
            .map(|s| (s.heading.clone(), s.level, s.anchor.clone()))
            .collect();
        fill_outline(tree, o, &sections);
        o.anchor = anchor.filter(|a| !a.is_empty()).map(|a| (a, ANCHOR_TRIES));
        if let Some(s) = tree.get_mut::<ScrollView>(o.scroll) {
            s.set_offset_y(0.0);
        }
        set_link_enabled(tree, o.back_link, !o.back.is_empty());
        set_link_enabled(tree, o.forward_link, !o.forward.is_empty());
        tree.set_needs_layout();
        tree.invalidate_all();
        if o.anchor.is_some() {
            main.invalidate_at(Rect::new(0.0, 0.0, 1.0, 1.0), Instant::now() + ANCHOR_WAIT);
        }
    }

    /// The search's results: the sections that match, best first.
    fn show_results(&mut self, main: &mut WidgetTree) {
        let Some(o) = &mut self.open else {
            return;
        };
        let Some(tree) = main.window_tree(o.win) else {
            return;
        };
        if let Some(Shown::Page(old)) = o.shown {
            if let Some(n) = tree.get_mut::<NavItem>(o.nav[old]) {
                n.set_selected(false);
            }
            if o.back.last() != Some(&old) {
                o.back.push(old);
            }
        }
        o.shown = Some(Shown::Results);
        o.body = None;
        o.anchor = None;
        fill_outline(tree, o, &[]);
        let hits = o.docs.search(&o.query, 30);
        if let Some(l) = tree.get_mut::<Label>(o.crumb) {
            l.set_text("Search");
        }
        for c in tree.children(o.content).to_vec() {
            tree.remove(c);
        }
        let doc = o.content;
        let head = tree.add_child(doc, Panel::new(column(10.0)));
        tree.add_child(
            head,
            Label::new("SEARCH")
                .size(11.0)
                .bold()
                .color(theme::LINK_BRIGHT),
        );
        tree.add_child(
            head,
            Label::new(format!("“{}”", o.query.trim()))
                .size(30.0)
                .bold(),
        );
        let lead = match hits.len() {
            0 => "Nothing matches every word. Try fewer words, or other ones.".to_string(),
            1 => "One section matches. Press Enter to open it.".to_string(),
            n => format!("{n} sections match, best first. Press Enter to open the first."),
        };
        tree.add_child(
            head,
            Prose::new(&oxide_ui::i18n::tr(&lead))
                .size(15.0)
                .color(theme::UI_TEXT_SECONDARY)
                .max_width(MEASURE),
        );
        let mut list = column(10.0);
        list.max_size.width = LengthPercentageAuto::length(MEASURE);
        list.size.width = Dimension::percent(1.0);
        let list = tree.add_child(doc, Panel::new(list));
        for h in &hits {
            let p = &o.docs.pages[h.page];
            let s = o.docs.sections(h.page).nth(h.section).cloned();
            let mut st = column(6.0);
            st.padding = pad(14.0, 18.0, 14.0, 18.0);
            let c = tree.add_child(list, card(st));
            tree.add_child(c, eyebrow(&p.group));
            let (title, target) = match &s {
                Some(s) if h.section > 0 => (
                    format!("{}  ›  {}", p.title, s.heading),
                    format!("{}#{}", p.id, s.anchor),
                ),
                _ => (p.title.clone(), p.id.clone()),
            };
            let r = o.reqs.clone();
            tree.add_child(
                c,
                Link::new(title).on_click(move |_| push(&r, Req::Link(format!("doc:{target}")))),
            );
            if !h.snippet.is_empty() {
                tree.add_child(
                    c,
                    Prose::new(&oxide_ui::i18n::respelled(&h.snippet))
                        .size(13.0)
                        .color(theme::UI_TEXT_LABEL),
                );
            }
        }
        if let Some(s) = tree.get_mut::<ScrollView>(o.scroll) {
            s.set_offset_y(0.0);
        }
        set_link_enabled(tree, o.back_link, !o.back.is_empty());
        set_link_enabled(tree, o.forward_link, false);
        tree.set_needs_layout();
        tree.invalidate_all();
    }

    /// The page shown (its id), for tests and the snapshot.
    pub fn shown_page(&self) -> Option<&str> {
        let o = self.open.as_ref()?;
        match o.shown? {
            Shown::Page(i) => o.docs.pages.get(i).map(|p| p.id.as_str()),
            Shown::Results => None,
        }
    }

    /// The outline (tests): whether it shows, and each item's anchor,
    /// frame and whether it's the section being read.
    pub fn outline(&self, main: &mut WidgetTree) -> (bool, Vec<(String, Rect, bool)>) {
        let Some(o) = &self.open else {
            return (false, Vec::new());
        };
        let Some(t) = main.window_tree(o.win) else {
            return (false, Vec::new());
        };
        let items = o
            .outline_items
            .iter()
            .map(|(id, a)| {
                let on = t
                    .get_mut_quiet::<OutlineItem>(*id)
                    .is_some_and(|i| i.active);
                (a.clone(), t.frame(*id), on)
            })
            .collect();
        (!t.is_hidden(o.outline), items)
    }

    /// The page's scroll offset (tests).
    pub fn page_offset(&self, main: &mut WidgetTree) -> f32 {
        self.open
            .as_ref()
            .and_then(|o| {
                main.window_tree(o.win)?
                    .get_mut_quiet::<ScrollView>(o.scroll)
                    .map(|s| s.offset().1)
            })
            .unwrap_or(0.0)
    }

    /// The window's tree (tests).
    pub fn tree<'a>(&self, main: &'a mut WidgetTree) -> Option<&'a mut WidgetTree> {
        main.window_tree(self.open.as_ref()?.win)
    }

    /// Type `text` in the search (tests).
    pub fn set_search(&mut self, main: &mut WidgetTree, text: &str) {
        if let Some(o) = &self.open
            && let Some(t) = main.window_tree(o.win)
            && let Some(f) = t.get_mut::<SearchField>(o.search)
        {
            f.set_text(text);
        }
    }

    /// Click a link (tests): as a page's link would ask.
    pub fn follow(&mut self, link: &str) {
        if let Some(o) = &self.open {
            push(&o.reqs, Req::Link(link.to_string()));
        }
    }
}

/// The outline's items for `sections` (heading, level, anchor): shown
/// when there are two or more.
fn fill_outline(tree: &mut WidgetTree, o: &mut Open, sections: &[(String, u8, String)]) {
    for c in tree.children(o.outline_list).to_vec() {
        tree.remove(c);
    }
    o.outline_items.clear();
    o.outline_active = None;
    o.outline_at = None;
    for (heading, level, anchor) in sections {
        let id = tree.add_child(
            o.outline_list,
            OutlineItem::new(heading, *level, anchor, &o.reqs),
        );
        o.outline_items.push((id, anchor.clone()));
    }
    o.outline_at = None;
    let room = tree.frame(o.stage).w - OUTLINE >= OUTLINE_ROOM;
    tree.set_hidden(o.outline, sections.len() < 2 || !room);
}

/// Once a frame: the outline shown only with room beside the page, and
/// its item for the section being read marked (the last whose heading is
/// above the top of the view, give or take; the last of all once the page
/// is scrolled to its end). Worked out only when the page scrolled or
/// changed. Whether it was shown or hidden just now (the page will be laid
/// out again at another width).
fn follow_outline(tree: &mut WidgetTree, o: &mut Open) -> bool {
    if o.outline_items.len() < 2 {
        return false;
    }
    let room = tree.frame(o.stage).w - OUTLINE >= OUTLINE_ROOM;
    if tree.is_hidden(o.outline) == room {
        tree.set_hidden(o.outline, !room);
        tree.set_needs_layout();
        let f = tree.frame(o.stage);
        tree.invalidate(f);
        o.outline_at = None;
        return true;
    }
    let Some(body) = o.body else {
        return false;
    };
    if !room {
        return false;
    }
    let Some((offset, at_end)) = tree
        .get_mut_quiet::<ScrollView>(o.scroll)
        .map(|s| (s.offset().1, s.is_at_end()))
    else {
        return false;
    };
    // Keyed by the page's height too: a page laid out again (its width
    // settled) moves its headings without scrolling.
    let key = (offset, body, tree.frame(body).h);
    if o.outline_at == Some(key) {
        return false;
    }
    let base = tree.frame(body).y - tree.frame(o.content).y;
    let Some(doc) = tree.get_mut_quiet::<DocPopup>(body) else {
        return false;
    };
    let tops: Vec<Option<f32>> = o
        .outline_items
        .iter()
        .map(|(_, a)| doc.heading_top(a).map(|t| base + t))
        .collect();
    // Not laid out yet: try again next time.
    if tops.iter().all(Option::is_none) {
        return false;
    }
    o.outline_at = Some(key);
    let reading = if at_end && offset > 0.0 {
        tops.iter().rposition(Option::is_some)
    } else {
        tops.iter()
            .rposition(|t| t.is_some_and(|t| t <= offset + OUTLINE_READING))
    }
    .unwrap_or(0);
    if o.outline_active == Some(reading) {
        return false;
    }
    for (n, (id, _)) in o.outline_items.iter().enumerate() {
        let on = n == reading;
        if let Some(item) = tree.get_mut_quiet::<OutlineItem>(*id)
            && item.active != on
        {
            item.active = on;
            item.shaped = None;
            let f = tree.frame(*id);
            tree.invalidate(f);
        }
    }
    o.outline_active = Some(reading);
    let id = o.outline_items[reading].0;
    tree.reveal(id);
    false
}

fn set_link_enabled(tree: &mut WidgetTree, id: WidgetId, on: bool) {
    if let Some(l) = tree.get_mut::<NavLink>(id)
        && l.enabled != on
    {
        l.enabled = on;
        let f = tree.frame(id);
        tree.invalidate(f);
    }
}

/// The start page's contents: a card per group with its pages.
fn contents(tree: &mut WidgetTree, doc: WidgetId, docs: &Docs, reqs: &Reqs) {
    let s = tree.add_child(doc, Panel::new(column(14.0)));
    tree.add_child(s, Label::new("Contents").size(17.0).bold());
    let mut g = row(14.0);
    g.align_items = AlignItems::STRETCH;
    g.max_size.width = LengthPercentageAuto::length(MEASURE + 140.0);
    let grid = tree.add_child(s, Panel::new(g));
    for (group, pages) in docs.groups() {
        let mut st = column(8.0);
        st.flex_shrink = 0.0;
        st.size.width = Dimension::length(220.0);
        st.padding = pad(16.0, 18.0, 18.0, 18.0);
        let c = tree.add_child(grid, card(st));
        tree.add_child(c, eyebrow(group));
        for i in pages {
            let r = reqs.clone();
            tree.add_child(
                c,
                Link::new(docs.pages[i].title.as_str()).on_click(move |_| push(&r, Req::Show(i))),
            );
        }
    }
}

/// The widgets `show` keeps.
struct Parts {
    nav_list: WidgetId,
    nav_scroll: WidgetId,
    nav_line: WidgetId,
    search: WidgetId,
    crumb: WidgetId,
    scroll: WidgetId,
    content: WidgetId,
    back: WidgetId,
    forward: WidgetId,
    outline: WidgetId,
    outline_list: WidgetId,
    stage: WidgetId,
}

/// The window's frame: the sidebar and the page, two islands.
fn build(tree: &mut WidgetTree, root: WidgetId, reqs: &Reqs) -> Parts {
    // ── The sidebar: the brand, the search, the pages by group.
    let mut side = column(0.0);
    side.flex_shrink = 0.0;
    side.size.width = Dimension::length(SIDEBAR);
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
    let brand = tree.add_child(sidebar, Grip::new(brand));
    let mut mark = sized(30.0, 30.0);
    mark.align_items = AlignItems::CENTER;
    mark.justify_content = JustifyContent::CENTER;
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
        Label::new("Documentation")
            .size(12.0)
            .color(theme::UI_TEXT_SECONDARY),
    );
    let mut find = sized(SIDEBAR - 32.0, 30.0);
    find.margin.left = LengthPercentageAuto::length(16.0);
    find.margin.bottom = LengthPercentageAuto::length(10.0);
    let find = tree.add_child(sidebar, Panel::new(find));
    let search = tree.add_child(
        find,
        SearchField::new("Search docs")
            // Enter opens the first result, the focus staying here.
            .pass_through(|a, _| *a == actions::INSERT_NEWLINE),
    );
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
    let list = tree.add_child(
        sidebar,
        Panel::new(Style {
            flex_grow: 1.0,
            min_size: shrinkable(),
            ..column(0.0)
        }),
    );
    let mut items = column(1.0);
    items.padding = pad(4.0, 10.0, 16.0, 10.0);
    let (nav_scroll, nav_list) = scroll_view(tree, list, items);

    // ── The page: a bar, then the page (scrolling).
    let mut main_style = column(0.0);
    main_style.flex_grow = 1.0;
    main_style.min_size = shrinkable();
    let stage = tree.add_child(
        root,
        Panel::new(main_style)
            .island(10.0, theme::SHELL)
            .background(theme::BG),
    );
    let mut bar = row(14.0);
    bar.flex_wrap = FlexWrap::NoWrap;
    bar.flex_shrink = 0.0;
    bar.justify_content = JustifyContent::SPACE_BETWEEN;
    bar.padding = pad(11.0, 18.0, 11.0, 24.0);
    let bar = tree.add_child(stage, Grip::new(bar));
    let crumb = tree.add_child(
        bar,
        Label::new("")
            .size(12.0)
            .color(theme::UI_TEXT_SECONDARY)
            .elide(),
    );
    let mut tools = row(14.0);
    tools.flex_wrap = FlexWrap::NoWrap;
    tools.flex_shrink = 0.0;
    let tools = tree.add_child(bar, Panel::new(tools));
    let back = tree.add_child(
        tools,
        NavLink::new(icons::general_left(), "Back", Req::Back, reqs),
    );
    let forward = tree.add_child(
        tools,
        NavLink::new(icons::general_right(), "Forward", Req::Forward, reqs),
    );
    let r = reqs.clone();
    tree.add_child(
        tools,
        Link::new("Copy as Markdown").on_click(move |_| push(&r, Req::Copy)),
    );
    rule(tree, stage);
    // The page, and its outline beside it (D-470): outside the page's
    // scroll view, so it stays put as the page scrolls.
    let mut split = row(0.0);
    split.flex_wrap = FlexWrap::NoWrap;
    split.align_items = AlignItems::STRETCH;
    split.flex_grow = 1.0;
    split.min_size = shrinkable();
    let split = tree.add_child(stage, Panel::new(split));
    let body = tree.add_child(
        split,
        Panel::new(Style {
            flex_grow: 1.0,
            flex_basis: Dimension::length(0.0),
            min_size: shrinkable(),
            ..column(0.0)
        }),
    );
    let mut doc = column(40.0);
    doc.padding = pad(36.0, 48.0, 64.0, 48.0);
    doc.size.width = Dimension::percent(1.0);
    let (scroll, content) = scroll_view(tree, body, doc);
    let mut side = column(10.0);
    side.flex_shrink = 0.0;
    side.size.width = Dimension::length(OUTLINE);
    side.min_size = shrinkable();
    side.padding = pad(40.0, 16.0, 0.0, 0.0);
    let outline = tree.add_child(split, Panel::new(side));
    let mut cap = row(0.0);
    cap.padding = pad(0.0, 0.0, 0.0, 12.0);
    let cap = tree.add_child(outline, Panel::new(cap));
    tree.add_child(cap, eyebrow("On this page"));
    let list = tree.add_child(
        outline,
        Panel::new(Style {
            flex_grow: 1.0,
            min_size: shrinkable(),
            ..column(0.0)
        }),
    );
    let mut items = column(0.0);
    items.padding = pad(0.0, 0.0, 24.0, 0.0);
    let (_, outline_list) = scroll_view(tree, list, items);
    tree.set_hidden(outline, true);
    Parts {
        nav_list,
        nav_scroll,
        nav_line,
        search,
        crumb,
        scroll,
        content,
        back,
        forward,
        outline,
        outline_list,
        stage,
    }
}

/// A page's icon in the sidebar: its own, else its group's.
fn icon_for(id: &str, group: &str) -> &'static Icon {
    match id {
        "welcome" => icons::help(),
        "getting-started" => icons::general_right(),
        "agents-and-docs" | "coding-agents" | "mcp-server" => icons::tool_window_agents(),
        "editor" => icons::doc_edit(),
        "completion" => icons::text(),
        "code-actions" => icons::edit(),
        "find-replace" => icons::tool_window_find(),
        "local-history" => icons::general_history(),
        "file-previews" | "live-preview" => icons::preview(),
        "search-everywhere" => icons::general_search(),
        "navigation" => icons::locate(),
        "tool-windows" => icons::split_right(),
        "project-view" => icons::tool_window_project(),
        "terminal" => icons::tool_window_terminal(),
        "problems" => icons::tool_window_problems(),
        "git" => icons::vcs_branch(),
        "run-configurations" => icons::run_run(),
        "tests" => icons::test_passed(),
        "debugger" => icons::run_debug(),
        "settings" | "keymap" => icons::general_settings(),
        "appearance" => icons::picture(),
        "voice-input" => icons::microphone(),
        "diagrams" => icons::module(),
        "languages-and-profiles" => icons::script(),
        _ => match group {
            "Languages" => icons::module(),
            "Plugins" => icons::general_add(),
            "Agents" => icons::tool_window_agents(),
            _ => icons::doc_read(),
        },
    }
}

// ── Its widgets ────────────────────────────────────────────────────────

/// The window's root: the shell behind two islands, and its keys.
struct DocsRoot {
    reqs: Reqs,
}

impl Widget for DocsRoot {
    fn style(&self) -> Style {
        let mut s = row(6.0);
        s.flex_wrap = FlexWrap::NoWrap;
        s.align_items = AlignItems::STRETCH;
        s.size = Size {
            width: Dimension::percent(1.0),
            height: Dimension::percent(1.0),
        };
        s.padding = pad(6.0, 6.0, 6.0, 6.0);
        s
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        cx.scene.quad(Quad::fill(b, theme::SHELL.get()));
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        let req = if *action == actions::INSERT_NEWLINE {
            Req::OpenFirst
        } else if *action == actions::NAVIGATE_BACK {
            Req::Back
        } else if *action == actions::NAVIGATE_FORWARD {
            Req::Forward
        } else if *action == actions::FIND || action.as_str() == "ide.findInPath" {
            Req::FocusSearch
        } else if action.as_str() == "editor.closeTab" {
            // ⌘W closes this window, not an editor tab behind it.
            Req::Close
        } else if action.as_str() == "ide.documentation" {
            // Open already.
            return true;
        } else {
            return false;
        };
        push(&self.reqs, req);
        cx.set_needs_display();
        true
    }

    fn validate(&self, action: &Action) -> bool {
        *action == actions::NAVIGATE_BACK
            || *action == actions::NAVIGATE_FORWARD
            || *action == actions::FIND
            || action.as_str() == "editor.closeTab"
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Window);
        cx.node.set_label("OxIDE Documentation");
    }

    oxide_ui::impl_as_any!();
}

/// A panel that drags the window by its empty parts (the brand, the bar:
/// the window's title bar is see-through over them).
struct Grip {
    style: Style,
}

impl Grip {
    fn new(style: Style) -> Self {
        Self { style }
    }
}

impl Widget for Grip {
    fn style(&self) -> Style {
        self.style.clone()
    }

    fn draw(&mut self, _cx: &mut DrawCx) {}

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseDown { .. } => {
                if let Some(w) = cx.window() {
                    let _ = w.drag_window();
                }
                true
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } => true,
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Group);
    }

    oxide_ui::impl_as_any!();
}

/// Back or Forward: an arrow, dimmed when there's nowhere to go.
struct NavLink {
    icon: &'static Icon,
    tip: &'static str,
    req: Req,
    reqs: Reqs,
    enabled: bool,
    hover: bool,
}

impl NavLink {
    fn new(icon: &'static Icon, tip: &'static str, req: Req, reqs: &Reqs) -> Self {
        Self {
            icon,
            tip,
            req,
            reqs: reqs.clone(),
            enabled: false,
            hover: false,
        }
    }
}

impl Widget for NavLink {
    fn style(&self) -> Style {
        sized(24.0, 24.0)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        if self.enabled && self.hover {
            cx.scene
                .quad(Quad::fill(b, theme::HOVER_STRONG.get()).rounded(5.0));
        }
        cx.text.paint_icon(
            cx.scene,
            self.icon,
            (b.x + (b.w - 16.0) / 2.0, b.y + (b.h - 16.0) / 2.0),
            16.0,
            if self.enabled { 1.0 } else { 0.35 },
        );
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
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
                if self.enabled {
                    push(&self.reqs, self.req.clone());
                }
                true
            }
            Event::MouseUp { .. } => true,
            _ => false,
        }
    }

    fn tooltip(&self, _pos: (f32, f32)) -> Option<String> {
        Some(self.tip.to_string())
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Button);
        cx.node.set_label(self.tip);
        if !self.enabled {
            cx.node.set_disabled();
        }
        cx.node.add_action(accesskit::Action::Click);
    }

    oxide_ui::impl_as_any!();
}

/// A section in the page's outline (D-470): its heading, indented by
/// level, on a rail whose stretch beside the section being read is the
/// accent; a click scrolls the page to it.
struct OutlineItem {
    title: String,
    level: u8,
    anchor: String,
    reqs: Reqs,
    active: bool,
    hover: bool,
    /// Its text as last shaped: for this width, scale and colour, and
    /// whether it was cut short.
    shaped: Option<(
        f32,
        f32,
        oxide_render::Color,
        oxide_render::ShapedLine,
        bool,
    )>,
}

impl OutlineItem {
    fn new(title: &str, level: u8, anchor: &str, reqs: &Reqs) -> Self {
        Self {
            title: title.to_string(),
            level,
            anchor: anchor.to_string(),
            reqs: reqs.clone(),
            active: false,
            hover: false,
            shaped: None,
        }
    }

    fn indent(&self) -> f32 {
        12.0 + 12.0 * f32::from(self.level.saturating_sub(2))
    }
}

impl Widget for OutlineItem {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(OUTLINE_ROW),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        // The rail, the accent beside the section being read.
        let (w, rail) = if self.active {
            (2.0, theme::ACCENT.get())
        } else {
            (1.0, theme::SEPARATOR.get())
        };
        cx.scene.quad(Quad::fill(Rect::new(b.x, b.y, w, b.h), rail));
        let color = if self.active || self.hover {
            theme::UI_TEXT.get()
        } else {
            theme::UI_TEXT_SECONDARY.get()
        };
        let room = (b.w - self.indent() - 4.0).max(0.0);
        if self
            .shaped
            .as_ref()
            .is_none_or(|(rw, sc, c, _, _)| *rw != room || *sc != s || *c != color)
        {
            let mut st = oxide_ui::kit::widgets::ui_style(12.5);
            if self.active {
                st.weight = 500.0;
            }
            let whole = cx.text.shape_line(&self.title, &[], color, &st, s);
            let cut = whole.width / s > room;
            let line = if cut {
                oxide_ui::kit::widgets::elide(cx.text, &self.title, room, color, false, &st, s)
            } else {
                whole
            };
            self.shaped = Some((room, s, color, line, cut));
        }
        let line = self.shaped.as_ref().unwrap().3.clone();
        let y = ((b.y + (b.h - line.height / s) / 2.0) * s).round() / s;
        cx.text
            .paint_line(cx.scene, &line, (b.x + self.indent(), y));
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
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
                push(&self.reqs, Req::Link(format!("#{}", self.anchor)));
                true
            }
            Event::MouseUp { .. } => true,
            _ => false,
        }
    }

    fn tooltip(&self, _pos: (f32, f32)) -> Option<String> {
        // Its whole heading, when it's cut short.
        self.shaped
            .as_ref()
            .filter(|(.., cut)| *cut)
            .map(|_| self.title.clone())
    }

    fn theme_changed(&mut self) {
        self.shaped = None;
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Link);
        cx.node.set_label(self.title.as_str());
        if self.active {
            cx.node.set_selected(true);
        }
        cx.node.add_action(accesskit::Action::Click);
    }

    oxide_ui::impl_as_any!();
}

// ── Layout helpers (the kitchen sink's) ────────────────────────────────

fn px(v: f32) -> LengthPercentage {
    LengthPercentage::length(v)
}

fn pad(
    top: f32,
    right: f32,
    bottom: f32,
    left: f32,
) -> oxide_ui::kit::taffy::Rect<LengthPercentage> {
    oxide_ui::kit::taffy::Rect {
        left: px(left),
        right: px(right),
        top: px(top),
        bottom: px(bottom),
    }
}

fn shrinkable() -> Size<LengthPercentageAuto> {
    Size {
        width: LengthPercentageAuto::length(0.0),
        height: LengthPercentageAuto::length(0.0),
    }
}

fn column(g: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Column,
        gap: Size {
            width: px(g),
            height: px(g),
        },
        ..Default::default()
    }
}

/// A wrapping row, its items centred across it.
fn row(g: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Row,
        flex_wrap: FlexWrap::Wrap,
        align_items: AlignItems::CENTER,
        gap: Size {
            width: px(g),
            height: px(g),
        },
        ..Default::default()
    }
}

fn sized(w: f32, h: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Column,
        flex_shrink: 0.0,
        size: Size {
            width: Dimension::length(w),
            height: Dimension::length(h),
        },
        ..Default::default()
    }
}

/// A 1 px rule across its parent.
fn rule(tree: &mut WidgetTree, parent: WidgetId) {
    tree.add_child(
        parent,
        Panel::new(Style {
            flex_shrink: 0.0,
            size: Size {
                width: Dimension::auto(),
                height: Dimension::length(1.0),
            },
            ..Default::default()
        })
        .background(theme::SEPARATOR),
    );
}

/// A card: a group of links, a result, the next page.
fn card(style: Style) -> Panel {
    Panel::new(style)
        .background(theme::CARD)
        .border(1.0, theme::BORDER_STRONG)
        .rounded(10.0)
}

/// A group's name over its items, in small capitals.
fn eyebrow(text: &str) -> Label {
    Label::new(text.to_uppercase())
        .size(10.5)
        .bold()
        .color(theme::UI_TEXT_MUTED)
}
