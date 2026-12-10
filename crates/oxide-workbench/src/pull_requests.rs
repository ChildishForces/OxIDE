//! The Pull Requests tool window (S15), IntelliJ's GitHub pull requests:
//! the repository's pull requests, filtered by state (Open, Closed,
//! Merged, All), author (yours, or those asking for your review) and
//! text, with + to create one. Double-click (or Enter) opens one in a tab
//! of its own, drawn as GitHub's page (D-1148, `page`): its conversation
//! as cards down a timeline, its status checks, the merge box, a comment
//! box and a sidebar of reviewers, assignees and labels. The workbench does
//! the asking (off the UI thread, through `github` and `github_pr`).

mod format;
mod page;
mod rows;

pub use page::{Env, FilesAsk, PageAsk};

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, LengthPercentage, LengthPercentageAuto, Size, Style,
};
use oxide_ui::kit::widgets::{
    Avatar, CodeStyler, DocImage, DocPopup, IconBar, ImageLoader, ImagesArrived, Label, Panel,
    ScrollView, SearchField,
};
use oxide_ui::kit::{WidgetId, WidgetTree};

use crate::github::Pr;
use crate::github_pr::PrPage;
use crate::{Anchor, ToolWindow};

pub const ID: &str = "pullRequests";

/// The states to list, as the filter shows them, and the API's word.
pub const STATES: [(&str, &str); 4] = [
    ("Open", "open"),
    ("Closed", "closed"),
    ("Merged", "closed"),
    ("All", "all"),
];
const AUTHORS: [&str; 3] = ["Anyone", "Mine", "Review requested"];

/// The header's Filter (D-1151): a menu of the states and authors to
/// list.
pub const FILTER: oxide_ui::kit::Action = oxide_ui::kit::Action::new("pullRequests.filter");

/// The filter menu's rows' ids: a state's index, or an author's past
/// this.
const AUTHOR_ROW: usize = 100;

/// What the window and the pull requests' tabs ask of the workbench.
#[derive(Clone, Debug, PartialEq)]
pub enum PrAsk {
    /// List again (the API's state word).
    Refresh(&'static str),
    Create,
    Checkout(Pr),
    CheckoutWorktree(Pr),
    /// A menu of asks under (x, y) (window px).
    Menu(Vec<MenuItem>, (f32, f32)),
    /// Text copied (a comment's link).
    Copy(String),
    /// A comment's new text (GraphQL's type name and id; D-1148).
    EditComment {
        pr: Pr,
        kind: String,
        id: String,
        body: String,
    },
    /// A comment deleted, once you've said so.
    DeleteComment {
        pr: Pr,
        kind: String,
        id: String,
    },
    /// A reply in a review thread (its GraphQL id).
    ReplyInThread(Pr, String, String),
    /// A thread resolved (`true`) or unresolved.
    ResolveThread(Pr, String, bool),
    /// The repository's milestones offered in a menu under (x, y), the
    /// pull request's own ticked.
    Milestones(Pr, Option<u64>, (f32, f32)),
    /// The milestone set (its number), or cleared.
    SetMilestone(Pr, Option<u64>),
    /// A page's own control: its tab, a fold, the merge method.
    Page(u64, PageAsk),
    /// Merge with `merge`, `squash` or `rebase`, with this commit title
    /// and message.
    Merge(Pr, &'static str, String, String),
    UpdateBranch(Pr),
    /// A draft ready for review.
    Ready(Pr),
    /// Back to a draft (Still in progress? Convert to draft).
    ToDraft(Pr),
    /// Comment on the conversation.
    PostComment(Pr, String),
    /// Close (or reopen), commenting first if there's text.
    CloseWith(Pr, String),
    ReopenWith(Pr, String),
    /// Your reaction to a comment (GraphQL's subject and content), added
    /// or taken back.
    React {
        pr: u64,
        subject: String,
        content: String,
        add: bool,
    },
    /// Choose the labels, assignees or reviewers (those it has now) in a
    /// menu under (x, y), ticked as they're chosen (D-1150).
    Labels(Pr, Vec<String>, (f32, f32)),
    Assignees(Pr, Vec<String>, (f32, f32)),
    Reviewers(Pr, Vec<String>, (f32, f32)),
    /// A commit (its hash and page): in the Git log if it's here, else
    /// on GitHub.
    OpenCommit(String, String),
    /// Its tab: its details and conversation.
    Timeline(Pr),
    /// Review it: its files, their diffs and threads.
    Review(Pr),
    Browser(Pr),
    DeleteBranch(Pr),
    /// No account for the server: Manage GitHub Accounts….
    LogIn,
    /// Files changed (D-1150): its files read.
    Files(Pr),
    /// A file marked viewed, or not.
    Viewed(Pr, String, bool),
    /// A file's new version, to show more of it.
    FileText(Pr, String),
    /// A comment on lines, posted now.
    LineComment(Pr, crate::github::NewComment),
    /// Submit a review, with the comments kept for it.
    SubmitReview(Pr, Vec<crate::github::NewComment>),
    /// A file of the pull request opened in the editor (its path in the
    /// repository).
    OpenFile(String),
    /// A file's diff side by side, base against the pull request.
    FileDiff(Pr, String),
    OpenUrl(String),
}

/// A row of a page's menu: its title and what it asks (`None`: a
/// separator), shown in red when it destroys something, ticked when it's
/// what's chosen.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuItem {
    pub title: String,
    pub ask: Option<PrAsk>,
    pub danger: bool,
    pub checked: bool,
}

impl MenuItem {
    pub fn new(title: impl Into<String>, ask: PrAsk) -> Self {
        Self {
            title: title.into(),
            ask: Some(ask),
            danger: false,
            checked: false,
        }
    }

    pub fn separator() -> Self {
        Self {
            title: String::new(),
            ask: None,
            danger: false,
            checked: false,
        }
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    pub fn checked(mut self, on: bool) -> Self {
        self.checked = on;
        self
    }
}

#[derive(Default)]
struct Shared {
    prs: Vec<Pr>,
    /// Bumped whenever `prs` is replaced, so the list's rows follow.
    generation: u64,
    /// The ones shown (filtered), as indices into `prs`.
    shown: Vec<usize>,
    selected: Option<usize>,
    state: usize,
    author: usize,
    text: String,
    me: Option<String>,
    asks: Vec<PrAsk>,
    /// Shown instead of the list (no repository, no account, an error).
    message: Option<String>,
}

impl Shared {
    fn refilter(&mut self) {
        let t = self.text.to_lowercase();
        let which = STATES[self.state].0;
        self.shown = (0..self.prs.len())
            .filter(|&i| {
                let p = &self.prs[i];
                let state = match which {
                    "Open" => p.state == "open",
                    "Closed" => p.state == "closed" && !p.merged,
                    "Merged" => p.merged,
                    _ => true,
                };
                let author = match self.author {
                    1 => self.me.as_deref() == Some(p.author.as_str()),
                    2 => self.me.as_ref().is_some_and(|m| p.reviewers.contains(m)),
                    _ => true,
                };
                let text = t.is_empty()
                    || p.title.to_lowercase().contains(&t)
                    || p.number.to_string() == t.trim_start_matches('#')
                    || p.author.to_lowercase().contains(&t)
                    || p.head_ref.to_lowercase().contains(&t);
                state && author && text
            })
            .collect();
        if self.selected.is_some_and(|s| s >= self.shown.len()) {
            self.selected = (!self.shown.is_empty()).then_some(0);
        }
    }

    fn current(&self) -> Option<Pr> {
        let i = *self.shown.get(self.selected?)?;
        self.prs.get(i).cloned()
    }
}

/// What the list shows: the rows (indices), the selection, the message
/// and the data's generation.
type ListKey = (Vec<usize>, Option<usize>, Option<String>, u64);

#[derive(Clone, Copy)]
struct Ids {
    /// The list's scroll view, and the list in it.
    scroll: WidgetId,
    list: WidgetId,
    /// The message's panel (its words and Manage GitHub Accounts…).
    message: WidgetId,
    message_label: WidgetId,
}

/// A pull request's row in the list (D-1151).
fn item(p: &Pr, now: i64) -> rows::Item {
    let mut sub = format!("#{} \u{b7} {}", p.number, p.author);
    if !p.updated.is_empty() {
        sub.push_str(&format!(
            " \u{b7} updated {}",
            crate::github_pr::ago(&p.updated, now)
        ));
    }
    if !p.labels.is_empty() {
        sub.push_str(&format!(" \u{b7} {}", p.labels.join(", ")));
    }
    rows::Item {
        title: p.title.clone(),
        sub,
        status: p.status(),
        lines: p.lines,
    }
}

/// A row of the panel style the window uses.
fn bar_style() -> Style {
    Style {
        flex_direction: FlexDirection::Row,
        flex_shrink: 0.0,
        align_items: AlignItems::CENTER,
        gap: Size {
            width: LengthPercentage::length(6.0),
            height: LengthPercentage::length(6.0),
        },
        padding: oxide_ui::kit::taffy::Rect {
            left: LengthPercentage::length(8.0),
            right: LengthPercentage::length(6.0),
            top: LengthPercentage::length(4.0),
            bottom: LengthPercentage::length(2.0),
        },
        ..Default::default()
    }
}

fn fill(dir: FlexDirection, grow: f32) -> Style {
    Style {
        flex_direction: dir,
        flex_grow: grow,
        flex_basis: Dimension::length(0.0),
        min_size: Size {
            width: LengthPercentageAuto::length(0.0),
            height: LengthPercentageAuto::length(0.0),
        },
        ..Default::default()
    }
}

/// A picture decoded on a worker: its address and what it decoded to.
type Decoded = (String, Option<crate::editors::Decoded>);

/// Pictures for the pages (avatars, images in comments), fetched from
/// the web on workers (`web_images`, D-768) and decoded there.
#[derive(Default)]
struct Pictures {
    loaded: RefCell<HashMap<String, Option<Rc<DocImage>>>>,
    done: Arc<Mutex<Vec<Decoded>>>,
    wake: RefCell<Option<Arc<dyn Fn() + Send + Sync>>>,
}

impl Pictures {
    /// `src`'s picture if it's here; else it's fetched (once).
    fn get(&self, src: &str) -> Option<Rc<DocImage>> {
        if let Some(i) = self.loaded.borrow().get(src) {
            return i.clone();
        }
        let url = crate::web_images::web_url(src)?;
        if !crate::web_images::enabled() {
            return None;
        }
        self.loaded.borrow_mut().insert(src.to_string(), None);
        let (done, wake, src) = (
            self.done.clone(),
            self.wake.borrow().clone(),
            src.to_string(),
        );
        crate::web_images::WebImages::shared().request(url, move |r| {
            let decoded = r
                .ok()
                .and_then(|bytes| crate::editors::decode_bytes(&bytes, None));
            done.lock()
                .unwrap_or_else(|e| e.into_inner())
                .push((src, decoded));
            if let Some(w) = wake {
                w();
            }
        });
        None
    }

    /// What the workers decoded since: whether anything came.
    fn take_done(&self) -> bool {
        let done: Vec<_> = self
            .done
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .drain(..)
            .collect();
        let any = !done.is_empty();
        for (src, d) in done {
            let image = d.and_then(crate::editors::Decoded::into_image);
            self.loaded.borrow_mut().insert(src, image.map(Rc::new));
        }
        any
    }
}

/// How often a page whose checks are still running is read again.
pub const CHECKS_REFRESH: std::time::Duration = std::time::Duration::from_secs(30);

#[derive(Default)]
pub struct PullRequests {
    shared: Rc<RefCell<Shared>>,
    ids: Rc<RefCell<Option<Ids>>>,
    /// What the list last showed (redrawn when it changes).
    shown: Option<ListKey>,
    /// The pull requests open in tabs, as pages.
    pages: Vec<page::Page>,
    pictures: Rc<Pictures>,
    /// How code in comments is coloured (the workbench's grammars).
    styler: Option<CodeStyler>,
    /// Files' icons, by name.
    icons: Option<page::IconFor>,
    /// The merge method last chosen, by repository (`owner/name`).
    methods: HashMap<String, &'static str>,
    /// The filter's menu while it's open, and its choice.
    filter_menu: Option<(WidgetId, Rc<std::cell::Cell<Option<usize>>>)>,
}

impl PullRequests {
    pub fn action() -> oxide_ui::kit::Action {
        oxide_ui::kit::Action(format!("toolwindow.{ID}").into())
    }

    pub fn tool_window(&self) -> ToolWindow {
        let (shared, ids) = (self.shared.clone(), self.ids.clone());
        ToolWindow {
            controls: crate::Controls {
                custom: vec![crate::ToolControl {
                    icon: oxide_ui::icons::general_filter().clone(),
                    title: "Filter".into(),
                    action: FILTER,
                }],
                menus: vec![FILTER],
                ..Default::default()
            },
            id: ID.into(),
            title: "Pull Requests".into(),
            anchor: Anchor::Left,
            icon: Some(oxide_ui::icons::tool_window_pull_requests().clone()),
            stripe_label: "PR".into(),
            keys: None,
            open: false,
            title_widget: None,
            title_accessory: None,
            content: Box::new(move |tree: &mut WidgetTree, _| {
                let col = tree.add(Panel::new(Style {
                    size: Size {
                        width: Dimension::percent(1.0),
                        height: Dimension::percent(1.0),
                    },
                    ..fill(FlexDirection::Column, 1.0)
                }));
                // Search (the rest of the width), + and Refresh; the
                // states and authors are the header's Filter (D-1151).
                let bar = tree.add_child(col, Panel::new(bar_style()));
                let grow = tree.add_child(
                    bar,
                    Panel::new(Style {
                        justify_content: oxide_ui::kit::taffy::JustifyContent::CENTER,
                        ..fill(FlexDirection::Column, 1.0)
                    }),
                );
                let s = shared.clone();
                tree.add_child(
                    grow,
                    SearchField::new("Search").small().on_change(move |_, t| {
                        let mut s = s.borrow_mut();
                        s.text = t.to_string();
                        s.refilter();
                    }),
                );
                let s = shared.clone();
                tree.add_child(
                    bar,
                    IconBar::new(vec![
                        (
                            oxide_ui::icons::general_add().clone(),
                            "Create Pull Request".into(),
                        ),
                        (oxide_ui::icons::refresh().clone(), "Refresh".into()),
                    ])
                    .on_click(move |_, i| {
                        let mut s = s.borrow_mut();
                        let ask = if i == 0 {
                            PrAsk::Create
                        } else {
                            PrAsk::Refresh(STATES[s.state].1)
                        };
                        s.asks.push(ask);
                    }),
                );
                // The list, or a message in its place.
                let left = tree.add_child(col, Panel::new(fill(FlexDirection::Column, 1.0)));
                let message = tree.add_child(
                    left,
                    Panel::new(Style {
                        flex_direction: FlexDirection::Column,
                        gap: Size {
                            width: LengthPercentage::length(0.0),
                            height: LengthPercentage::length(6.0),
                        },
                        padding: oxide_ui::kit::taffy::Rect {
                            left: LengthPercentage::length(12.0),
                            right: LengthPercentage::length(12.0),
                            top: LengthPercentage::length(12.0),
                            bottom: LengthPercentage::length(0.0),
                        },
                        ..Default::default()
                    }),
                );
                let message_label = tree.add_child(
                    message,
                    Label::new("").color(oxide_ui::theme::UI_TEXT_SECONDARY),
                );
                tree.add_child(
                    message,
                    oxide_ui::kit::widgets::Link::new("Manage GitHub Accounts…").on_click({
                        let s = shared.clone();
                        move |_| s.borrow_mut().asks.push(PrAsk::LogIn)
                    }),
                );
                let (s2, s3) = (shared.clone(), shared.clone());
                let scroll = tree.add_child(left, ScrollView::new());
                // A line under the search while the list is scrolled.
                if let Some(v) = tree.get_mut_quiet::<ScrollView>(scroll) {
                    v.set_top_hairline(true);
                }
                let list = tree.add_child(
                    scroll,
                    rows::PrRows::new()
                        .on_select(move |_, i| s2.borrow_mut().selected = Some(i))
                        .on_activate(move |_, i| {
                            let mut s = s3.borrow_mut();
                            s.selected = Some(i);
                            if let Some(p) = s.current() {
                                s.asks.push(PrAsk::Timeline(p));
                            }
                        }),
                );
                *ids.borrow_mut() = Some(Ids {
                    scroll,
                    list,
                    message,
                    message_label,
                });
                col
            }),
        }
    }

    /// How code in comments is coloured, files' icons, and how to wake
    /// the UI when a picture arrives.
    pub fn set_env(
        &mut self,
        styler: CodeStyler,
        icons: page::IconFor,
        wake: Option<Arc<dyn Fn() + Send + Sync>>,
    ) {
        self.styler = Some(styler);
        self.icons = Some(icons);
        *self.pictures.wake.borrow_mut() = wake;
    }

    fn env(&self) -> Env {
        let p = self.pictures.clone();
        let images: ImageLoader = Rc::new(move |src: &str| p.get(src));
        Env {
            styler: self
                .styler
                .clone()
                .unwrap_or_else(|| Rc::new(|_: &str, _: &str| Vec::new())),
            images,
            now: crate::github_pr::now(),
            icons: self
                .icons
                .clone()
                .unwrap_or_else(|| Rc::new(|_: &str| oxide_ui::icons::folder().clone())),
        }
    }

    /// A pull request's page read: shown in its page if it has one open
    /// (`None`), else a new page whose host goes in a new tab.
    pub fn show_page(&mut self, tree: &mut WidgetTree, data: PrPage) -> Option<WidgetId> {
        let env = self.env();
        let n = data.pr.number;
        self.pages.retain(|p| tree.contains(p.host));
        if let Some(p) = self.pages.iter_mut().find(|p| p.number() == n) {
            p.set_data(tree, data, &self.shared, &env);
            return None;
        }
        let repo = page_repo(&data.pr.url);
        let method = self.methods.get(&repo).copied().unwrap_or("merge");
        let p = page::Page::new(tree, data, &self.shared, &env, method);
        let host = p.host;
        self.pages.push(p);
        Some(host)
    }

    /// Page `n` is being read again (not due again for a while).
    pub fn reading(&mut self, n: u64, now: std::time::Instant) {
        if let Some(p) = self.pages.iter_mut().find(|p| p.number() == n) {
            p.read_at = now;
        }
    }

    /// A page's own control used.
    pub fn page_ask(&mut self, tree: &mut WidgetTree, n: u64, ask: PageAsk) {
        let env = self.env();
        if let PageAsk::Method(m) = ask
            && let Some(p) = self.pages.iter().find(|p| p.number() == n)
        {
            self.methods.insert(page_repo(&p.data.pr.url), m);
        }
        if let Some(p) = self.pages.iter_mut().find(|p| p.number() == n) {
            p.ask(tree, ask, &self.shared, &env);
        }
    }

    /// Page `n`'s changed files read.
    pub fn set_files(
        &mut self,
        tree: &mut WidgetTree,
        n: u64,
        files: Vec<crate::pr_files::ChangedFile>,
    ) {
        let env = self.env();
        if let Some(p) = self.pages.iter_mut().find(|p| p.number() == n) {
            p.set_files(tree, files, &self.shared, &env);
        }
    }

    /// A file's new version arrived, for page `n`.
    pub fn set_text(&mut self, tree: &mut WidgetTree, n: u64, path: &str, text: &str) {
        let env = self.env();
        if let Some(p) = self.pages.iter_mut().find(|p| p.number() == n) {
            p.set_text(tree, path, text, &self.shared, &env);
        }
    }

    /// The pages whose checks are still running: when the next is due to
    /// be read again, and those due now.
    pub fn checks_due(&self, now: std::time::Instant) -> Option<(std::time::Instant, Vec<u64>)> {
        let pending: Vec<&page::Page> = self.pages.iter().filter(|p| p.data.pending()).collect();
        let next = pending.iter().map(|p| p.read_at + CHECKS_REFRESH).min()?;
        let due = pending
            .iter()
            .filter(|p| p.read_at + CHECKS_REFRESH <= now)
            .map(|p| p.number())
            .collect();
        Some((next, due))
    }

    /// The pages each frame: closed ones let go, each laid out for its
    /// width, data that waited for you to stop typing shown, pictures
    /// that arrived put in.
    fn sync_pages(&mut self, tree: &mut WidgetTree) {
        if self.pages.is_empty() {
            return;
        }
        self.pages.retain(|p| tree.contains(p.host));
        let env = self.env();
        for p in &mut self.pages {
            p.fit(tree);
            p.frame(tree, &self.shared, &env);
            if p.waiting.is_some() && !p.typing(tree) {
                let data = p.waiting.take().expect("checked");
                p.set_data(tree, data, &self.shared, &env);
            }
        }
        if !self.pictures.take_done() {
            return;
        }
        for p in &self.pages {
            for (url, id) in &p.avatars {
                let Some(Some(img)) = self.pictures.loaded.borrow().get(url).cloned() else {
                    continue;
                };
                let (DocImage::Pixels(f) | DocImage::Scaled(f, _)) = &*img else {
                    continue;
                };
                if let Some(a) = tree.get_mut::<Avatar>(*id)
                    && !a.has_image()
                {
                    a.set_image(f.clone());
                }
            }
            let clip = tree.frame(p.host);
            for &d in &p.docs {
                let arrived = tree
                    .get_mut_quiet::<DocPopup>(d)
                    .map(|d| d.images_arrived());
                match arrived {
                    Some(ImagesArrived::Repaint(rects)) => {
                        let f = tree.frame(d);
                        for r in rects {
                            let r = oxide_render::Rect::new(f.x + r.x, f.y + r.y, r.w, r.h)
                                .intersect(&clip);
                            if r.w > 0.0 && r.h > 0.0 {
                                tree.invalidate(r);
                            }
                        }
                    }
                    Some(ImagesArrived::Relayout) => {
                        let _ = tree.get_mut::<DocPopup>(d);
                    }
                    _ => {}
                }
            }
        }
    }

    /// The pull requests listed (and who you are, for the filters).
    pub fn set_prs(&self, prs: Vec<Pr>, me: Option<String>) {
        let mut s = self.shared.borrow_mut();
        let selected = s.current().map(|p| p.number);
        s.prs = prs;
        s.generation += 1;
        s.me = me;
        s.message = None;
        s.refilter();
        s.selected = selected
            .and_then(|n| s.shown.iter().position(|&i| s.prs[i].number == n))
            .or((!s.shown.is_empty()).then_some(0));
    }

    /// Instead of the list: why there's nothing (no account, an error).
    pub fn set_message(&self, m: &str) {
        let mut s = self.shared.borrow_mut();
        s.prs.clear();
        s.shown.clear();
        s.selected = None;
        s.message = Some(m.to_string());
    }

    /// The state filter's API word.
    /// The pull requests listed (S19: worktrees' rows name theirs).
    pub fn prs(&self) -> Vec<Pr> {
        self.shared.borrow().prs.clone()
    }

    pub fn state(&self) -> &'static str {
        STATES[self.shared.borrow().state].1
    }

    /// Each frame: the list as the data says; what's asked.
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Vec<PrAsk> {
        self.sync_pages(tree);
        let asks = std::mem::take(&mut self.shared.borrow_mut().asks);
        let Some(ids) = *self.ids.borrow() else {
            return asks;
        };
        let now = {
            let s = self.shared.borrow();
            (s.shown.clone(), s.selected, s.message.clone(), s.generation)
        };
        if self.shown.as_ref() != Some(&now) {
            let s = self.shared.borrow();
            let t = crate::github_pr::now();
            let items: Vec<rows::Item> = s
                .shown
                .iter()
                .filter_map(|&j| s.prs.get(j))
                .map(|p| item(p, t))
                .collect();
            if let Some(v) = tree.get_mut::<rows::PrRows>(ids.list) {
                v.set_items(items);
                v.selected = s.selected;
            }
            let f = tree.frame(ids.scroll);
            tree.invalidate(f);
            let has_message = s.message.is_some();
            tree.set_hidden(ids.message, !has_message);
            tree.set_hidden(ids.scroll, has_message);
            if let Some(l) = tree.get_mut::<Label>(ids.message_label) {
                l.set_text(s.message.clone().unwrap_or_default());
            }
            drop(s);
            tree.set_needs_layout();
            self.shown = Some(now);
        }
        asks
    }

    /// The header's Filter: the states, then the authors, the chosen
    /// ones ticked, under `at`.
    pub fn show_filter(&mut self, tree: &mut WidgetTree, at: (f32, f32)) {
        use oxide_ui::kit::widgets::{ContextMenu, MenuEntry, MenuRow};
        if let Some((m, _)) = self.filter_menu.take() {
            tree.close_overlay(m);
        }
        let s = self.shared.borrow();
        let row = |title: &str, id: usize, on: bool| -> MenuEntry {
            let r = MenuRow::new(title, id);
            if on {
                r.mark(oxide_ui::icons::actions_checked().clone()).into()
            } else {
                r.into()
            }
        };
        let mut entries = vec![MenuRow::new("State", usize::MAX).enabled(false).into()];
        for (i, (t, _)) in STATES.iter().enumerate() {
            entries.push(row(t, i, s.state == i));
        }
        entries.push(MenuEntry::Separator);
        entries.push(MenuRow::new("Author", usize::MAX).enabled(false).into());
        for (i, t) in AUTHORS.iter().enumerate() {
            entries.push(row(t, AUTHOR_ROW + i, s.author == i));
        }
        drop(s);
        let chosen: Rc<std::cell::Cell<Option<usize>>> = Rc::default();
        let menu = ContextMenu::show_menu(tree, ContextMenu::new(entries, chosen.clone()), at);
        self.filter_menu = Some((menu, chosen));
    }

    /// The filter's choice, if one was made (each frame).
    pub fn run_filter(&mut self, tree: &mut WidgetTree) {
        let Some((menu, chosen)) = &self.filter_menu else {
            return;
        };
        let Some(id) = chosen.take() else {
            if !tree.is_overlay(*menu) {
                self.filter_menu = None;
            }
            return;
        };
        let menu = *menu;
        self.filter_menu = None;
        tree.close_overlay(menu);
        self.choose_filter(id);
    }

    /// A filter row chosen: a state lists again, an author filters what's
    /// listed.
    fn choose_filter(&mut self, id: usize) {
        let mut s = self.shared.borrow_mut();
        if id < STATES.len() {
            if s.state != id {
                s.state = id;
                s.asks.push(PrAsk::Refresh(STATES[id].1));
            }
        } else if let Some(a) = id.checked_sub(AUTHOR_ROW).filter(|a| *a < AUTHORS.len()) {
            s.author = a;
            s.refilter();
        }
    }

    #[cfg(test)]
    pub fn shown_for_tests(&self) -> Vec<u64> {
        let s = self.shared.borrow();
        s.shown.iter().map(|&i| s.prs[i].number).collect()
    }

    #[cfg(test)]
    pub fn filter_for_tests(&self, state: usize, author: usize, text: &str) {
        let mut s = self.shared.borrow_mut();
        s.state = state;
        s.author = author;
        s.text = text.to_string();
        s.refilter();
    }
}

/// The repository a pull request's page is in (`owner/name`).
fn page_repo(url: &str) -> String {
    let rest = url.split("://").nth(1).unwrap_or(url);
    rest.split('/')
        .skip(1)
        .take(2)
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pr(n: u64, author: &str, merged: bool, state: &str, reviewers: &[&str]) -> Pr {
        Pr {
            number: n,
            title: format!("PR {n}"),
            state: state.into(),
            merged,
            author: author.into(),
            reviewers: reviewers.iter().map(|r| r.to_string()).collect(),
            ..Default::default()
        }
    }

    /// A row (D-1151): the title, the state, the number, author, age
    /// and labels under it, and the lines.
    #[test]
    fn the_filter_menu_lists_again_or_filters() {
        let mut w = PullRequests::default();
        // The state chosen already: nothing to do.
        w.choose_filter(0);
        assert!(w.shared.borrow().asks.is_empty());
        // Merged lists closed ones again.
        w.choose_filter(2);
        {
            let s = w.shared.borrow();
            assert_eq!(s.state, 2);
            assert_eq!(s.asks, [PrAsk::Refresh("closed")]);
        }
        // An author filters what's listed.
        w.choose_filter(AUTHOR_ROW + 1);
        assert_eq!(w.shared.borrow().author, 1);
        // A heading's row does nothing.
        w.choose_filter(usize::MAX);
        assert_eq!(w.shared.borrow().author, 1);
    }

    #[test]
    fn a_row_has_its_title_author_and_lines() {
        let p = Pr {
            number: 7,
            title: "Say hello".into(),
            state: "open".into(),
            author: "ann".into(),
            updated: "2026-12-01T10:00:00Z".into(),
            labels: vec!["bug".into()],
            lines: Some((120, 8)),
            ..Default::default()
        };
        let now = crate::github_pr::unix("2026-12-03T10:00:00Z").unwrap();
        let it = item(&p, now);
        assert_eq!(it.title, "Say hello");
        assert_eq!(it.status, "Open");
        assert!(
            it.sub
                .starts_with("#7 \u{b7} ann \u{b7} updated 2 days ago"),
            "{}",
            it.sub
        );
        assert!(it.sub.ends_with("\u{b7} bug"), "{}", it.sub);
        assert_eq!(it.lines, Some((120, 8)));
    }

    #[test]
    fn filters_by_state_author_and_text() {
        let p = PullRequests::default();
        p.set_prs(
            vec![
                pr(1, "me", false, "open", &[]),
                pr(2, "ann", false, "open", &["me"]),
                pr(3, "ann", true, "closed", &[]),
                pr(4, "bob", false, "closed", &[]),
            ],
            Some("me".into()),
        );
        p.filter_for_tests(3, 0, "");
        assert_eq!(p.shown_for_tests(), [1, 2, 3, 4]);
        p.filter_for_tests(0, 1, "");
        assert_eq!(p.shown_for_tests(), [1], "mine");
        p.filter_for_tests(0, 2, "");
        assert_eq!(p.shown_for_tests(), [2], "review requested");
        p.filter_for_tests(2, 0, "");
        assert_eq!(p.shown_for_tests(), [3], "merged");
        p.filter_for_tests(1, 0, "");
        assert_eq!(p.shown_for_tests(), [4], "closed, not merged");
        p.filter_for_tests(3, 0, "#2");
        assert_eq!(p.shown_for_tests(), [2], "by number");
    }
}
