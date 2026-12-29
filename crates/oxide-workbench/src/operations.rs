//! What was done to a repository, and taking it back, in a system that
//! records it (`oxide_vcs::Operations`; ADR 0028): the version control
//! window's Operations tab, Undo Last Operation, and the Undo link after
//! changes are rewritten from the log.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use oxide_render::{Quad, Rect, ShapedLine};
use oxide_ui::kit::taffy::{Dimension, FlexDirection, LengthPercentageAuto, Size, Style};
use oxide_ui::kit::widgets::{IconBar, MenuEntry, MenuRow, Panel, scroll_view, ui_style};
use oxide_ui::kit::{
    AccessCx, Action, DrawCx, Event, EventCx, MeasureCx, Widget, WidgetId, WidgetTree, actions,
};
use oxide_ui::theme;
use oxide_vcs::{Logged, Repository};

use crate::{CtxAct, HistoryThen, Workbench};

/// Take back the newest that hasn't been.
pub const UNDO: Action = Action::new("vcs.undoOperation");
/// The Operations tab.
pub const SHOW: Action = Action::new("vcs.showOperations");

/// How many the tab lists.
const LISTED: usize = 500;
/// The most one action from the log makes; more, and it has no Undo link.
const AT_ONCE: usize = 50;
const NONE: &str = "This version control system doesn't record its operations";
/// The notifications' keys.
pub(crate) const KEY: &str = "undo:";
const LINK: &str = "Undo";

const ROW: f32 = 24.0;
const PAD: f32 = 10.0;
const GAP: f32 = 16.0;
const TIME_W: f32 = 130.0;

fn of(repo: &dyn Repository) -> Result<&dyn oxide_vcs::Operations, String> {
    repo.operations().ok_or_else(|| NONE.to_string())
}

/// What the page asks of the workbench. Operations go by their ids.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    Refresh,
    UndoLast,
    /// Back to before this one: those after it go too, so it asks, if
    /// there are any.
    Back(String),
    Copy(String),
    /// A row's menu, at this point.
    Menu(String, (f32, f32)),
}

pub type Requests = Rc<RefCell<Vec<Request>>>;

/// The toolbar's buttons, in order.
const UNDO_LAST: usize = 0;
const BACK: usize = 1;
const REFRESH: usize = 2;

/// Something done from the log that can be taken back: the operations it
/// made, from the first to the last.
#[derive(Clone, Debug, PartialEq)]
pub struct Did {
    root: PathBuf,
    first: String,
    last: String,
}

/// Do `op`, and say what was recorded of it.
fn recorded(
    repo: &dyn Repository,
    op: impl FnOnce() -> Result<String, String>,
) -> (Result<String, String>, Option<Did>) {
    let newest = |n| repo.operations()?.list(n).ok();
    let before = newest(1).and_then(|l| Some(l.first()?.id.clone()));
    let done = op();
    let did = before.filter(|_| done.is_ok()).and_then(|before| {
        let mut made = newest(AT_ONCE)?;
        made.truncate(made.iter().position(|o| o.id == before)?);
        Some(Did {
            root: repo.root().to_path_buf(),
            first: made.last()?.id.clone(),
            last: made.first()?.id.clone(),
        })
    });
    (done, did)
}

/// Take back the operation `id`, which was the `n`th newest when asked
/// about, and those after it: nothing the question didn't say.
pub(crate) fn back(repo: &dyn Repository, id: &str, n: usize) -> Result<(), String> {
    let operations = of(repo)?;
    let newest = operations.list(n)?;
    if newest.len() != n || newest.last().is_none_or(|o| o.id != id) {
        return Err("Something else was done meanwhile: look again".into());
    }
    operations.undo(id, n > 1)
}

/// Take `did` back, unless something else was done since.
fn take_back(repo: &dyn Repository, did: &Did) -> Result<String, String> {
    let operations = of(repo)?;
    let newest = operations.list(1)?;
    if newest.first().is_none_or(|o| o.id != did.last) {
        return Err("Something else was done since: see the Operations tab".into());
    }
    operations.undo(&did.first, true)?;
    Ok(String::new())
}

pub struct OperationList {
    items: Vec<Logged>,
    /// Not listed yet, or why it couldn't be.
    said: Option<String>,
    selected: Option<usize>,
    /// Each row's text, command and time, shaped at a scale.
    shaped: Vec<Option<(f32, [ShapedLine; 3])>>,
    requests: Requests,
    bar: Option<WidgetId>,
}

/// What a row says.
fn columns(o: &Logged, now: i64) -> [String; 3] {
    [
        o.what.clone(),
        o.command.clone(),
        oxide_vcs::when(o.time, o.offset, now),
    ]
}

impl OperationList {
    /// The list as read (through `tree.get_mut`, which measures it
    /// again); the selection stays on its operation.
    pub fn set(&mut self, result: Result<Vec<Logged>, String>) {
        let was = self.selected().map(|o| o.id.clone());
        (self.items, self.said) = match result {
            Ok(items) => (items, None),
            Err(e) => (Vec::new(), Some(e)),
        };
        self.selected = was.and_then(|id| self.items.iter().position(|o| o.id == id));
        self.shaped = vec![None; self.items.len()];
    }

    pub fn selected(&self) -> Option<&Logged> {
        self.items.get(self.selected?)
    }

    fn select(&mut self, cx: &mut EventCx, i: Option<usize>) {
        if i == self.selected {
            return;
        }
        let b = cx.bounds();
        for i in [self.selected, i].into_iter().flatten() {
            cx.invalidate(Self::row(b, i));
        }
        self.selected = i;
        let on = self.can();
        if let Some(bar) = self.bar.and_then(|b| cx.widget_mut::<IconBar>(b)) {
            for r in enable(bar, on) {
                cx.invalidate(r);
            }
        }
    }

    /// Whether something can be taken back, and the selected one.
    fn can(&self) -> [bool; 2] {
        [
            self.items.iter().any(|o| o.undoable()),
            self.selected().is_some_and(|o| o.undoable()),
        ]
    }

    fn row(b: Rect, i: usize) -> Rect {
        Rect::new(b.x, b.y + i as f32 * ROW, b.w, ROW)
    }

    fn row_at(&self, b: Rect, y: f32) -> Option<usize> {
        let i = ((y - b.y) / ROW).floor();
        (i >= 0.0 && (i as usize) < self.items.len()).then_some(i as usize)
    }

    fn ask(&self, request: impl Fn(String) -> Request) {
        if let Some(o) = self.selected() {
            self.requests.borrow_mut().push(request(o.id.clone()));
        }
    }
}

fn enable(bar: &mut IconBar, [any, back]: [bool; 2]) -> Vec<Rect> {
    let undo = bar.set_enabled(UNDO_LAST, any);
    let back = bar.set_enabled(BACK, back);
    undo.into_iter().chain(back).collect()
}

fn now() -> i64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    now.map_or(0, |d| d.as_secs() as i64)
}

impl Widget for OperationList {
    fn selection_rect(&self) -> Option<Rect> {
        let i = self.selected?;
        Some(Rect::new(0.0, i as f32 * ROW, 1.0, ROW))
    }

    fn theme_changed(&mut self) {
        self.shaped = vec![None; self.items.len()];
    }

    fn style(&self) -> Style {
        Style {
            size: Size {
                width: Dimension::percent(1.0),
                height: Dimension::auto(),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, _cx: &mut MeasureCx, _width: Option<f32>) -> (f32, f32) {
        (0.0, self.items.len().max(1) as f32 * ROW)
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let (b, s) = (cx.bounds(), cx.scale);
        let style = ui_style(theme::UI_FONT_SIZE);
        if self.items.is_empty() {
            let said = self.said.as_deref().unwrap_or("No operations");
            let color = theme::TEXT_MUTED.get();
            let l = cx.text.shape_line(said, &[], color, &style, s);
            let at = (b.x + PAD, b.y + (ROW - l.height / s) / 2.0);
            cx.text.paint_line(cx.scene, &l, at);
            return;
        }
        let time_x = b.x + b.w - PAD - TIME_W;
        let half = ((time_x - b.x - PAD) / 2.0).max(0.0);
        let command_x = b.x + PAD + half;
        let now = now();
        for (i, o) in self.items.iter().enumerate() {
            let r = Self::row(b, i);
            if !cx.scene.shows(r) {
                continue;
            }
            if self.selected == Some(i) {
                let c = match cx.is_focused() {
                    true => theme::TREE_SELECTION,
                    false => theme::TREE_SELECTION_INACTIVE,
                };
                cx.scene.quad(Quad::fill(r, c.get()));
            }
            if self.shaped[i].as_ref().is_none_or(|(at, _)| *at != s) {
                let [what, command, time] = columns(o, now);
                let mut line =
                    |t: &str, c: theme::Token| cx.text.shape_line(t, &[], c.get(), &style, s);
                self.shaped[i] = Some((
                    s,
                    [
                        line(&what, theme::UI_TEXT),
                        line(&command, theme::UI_TEXT_SECONDARY),
                        line(&time, theme::UI_TEXT_SECONDARY),
                    ],
                ));
            }
            let lines = &self.shaped[i].as_ref().unwrap().1;
            let places = [
                (b.x + PAD, half - GAP),
                (command_x, half - GAP),
                (time_x, TIME_W),
            ];
            for (l, (x, w)) in lines.iter().zip(places) {
                let y = ((r.y + (ROW - l.height / s) / 2.0) * s).round() / s;
                cx.scene.push_clip(Rect::new(x, r.y, w.max(0.0), ROW));
                cx.text.paint_line(cx.scene, l, (x, y));
                cx.scene.pop_clip();
            }
        }
    }

    /// A row's whole text, as the columns cut it.
    fn tooltip(&self, pos: (f32, f32)) -> Option<String> {
        let o = self.items.get((pos.1 / ROW).floor().max(0.0) as usize)?;
        let lines = [&o.what, &o.command].map(String::as_str);
        let lines: Vec<&str> = lines.into_iter().filter(|l| !l.is_empty()).collect();
        Some(lines.join("\n"))
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseDown { pos, button, .. } => {
                cx.request_focus();
                let i = self.row_at(cx.bounds(), pos.1);
                self.select(cx, i);
                let menu = *button == winit::event::MouseButton::Right
                    || (cfg!(target_os = "macos") && cx.modifiers().control_key());
                if menu {
                    self.ask(|id| Request::Menu(id, *pos));
                }
                true
            }
            Event::FocusGained | Event::FocusLost => {
                cx.set_needs_display();
                true
            }
            _ => false,
        }
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        let Some(last) = self.items.len().checked_sub(1) else {
            return false;
        };
        if *action == actions::MOVE_DOWN {
            let i = self.selected.map_or(0, |i| (i + 1).min(last));
            self.select(cx, Some(i));
        } else if *action == actions::MOVE_UP {
            let i = self.selected.map_or(0, |i| i.saturating_sub(1));
            self.select(cx, Some(i));
        } else if *action == actions::COPY {
            let o = self.selected().map(|o| match o.command.is_empty() {
                true => o.what.clone(),
                false => o.command.clone(),
            });
            let Some(text) = o else { return false };
            self.requests.borrow_mut().push(Request::Copy(text));
        } else {
            return false;
        }
        true
    }

    fn validate(&self, action: &Action) -> bool {
        [actions::MOVE_DOWN, actions::MOVE_UP].contains(action)
            || (*action == actions::COPY && self.selected.is_some())
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::List);
        cx.node.set_label("Operations");
        let (b, now) = (cx.bounds, now());
        for (i, o) in self.items.iter().enumerate() {
            let mut n = accesskit::Node::new(accesskit::Role::ListItem);
            n.set_label(columns(o, now).join(", "));
            if self.selected == Some(i) {
                n.set_selected(true);
            }
            n.set_bounds(cx.rect(Self::row(b, i)));
            cx.add_virtual_child(i as u32, n);
        }
    }

    oxide_ui::impl_as_any!();
}

/// The Operations page: the toolbar on the left, the list beside it.
/// Returns the page and the list.
pub fn page(tree: &mut WidgetTree, requests: Requests) -> (WidgetId, WidgetId) {
    let page = tree.add(Panel::new(Style {
        flex_direction: FlexDirection::Row,
        flex_grow: 1.0,
        min_size: Size {
            width: LengthPercentageAuto::length(0.0),
            height: LengthPercentageAuto::length(0.0),
        },
        ..Default::default()
    }));
    let (asked, list) = (requests.clone(), Rc::new(Cell::new(None::<WidgetId>)));
    let of_bar = list.clone();
    let mut bar = IconBar::new(vec![
        (
            oxide_ui::icons::vcs_revert().clone(),
            "Undo Last Operation".into(),
        ),
        (
            oxide_ui::icons::general_history().clone(),
            "Go Back to Before the Selected Operation\u{2026}".into(),
        ),
        (oxide_ui::icons::refresh().clone(), "Refresh".into()),
    ])
    .vertical()
    .small_hover()
    .groups(&[2, 1])
    .on_click(move |cx, i| {
        let list = of_bar.get();
        let list = list.and_then(|l| cx.widget_mut::<OperationList>(l));
        let selected = list.and_then(|l| Some(l.selected()?.id.clone()));
        asked.borrow_mut().push(match (i, selected) {
            (UNDO_LAST, _) => Request::UndoLast,
            (BACK, Some(id)) => Request::Back(id),
            (REFRESH, _) => Request::Refresh,
            _ => return,
        });
    });
    enable(&mut bar, [false; 2]);
    let column = crate::log::toolbar_box(tree, page);
    let bar = tree.add_child(column, bar);
    crate::build::hairline(tree, page, true);
    let grow = Style {
        flex_grow: 1.0,
        ..Default::default()
    };
    let (_, doc) = scroll_view(tree, page, grow);
    let made = tree.add_child(
        doc,
        OperationList {
            items: Vec::new(),
            said: Some("Loading\u{2026}".into()),
            selected: None,
            shaped: Vec::new(),
            requests,
            bar: Some(bar),
        },
    );
    list.set(Some(made));
    (page, made)
}

/// The list read: shown, with the toolbar's buttons for it.
pub(crate) fn show(tree: &mut WidgetTree, list: WidgetId, read: Result<Vec<Logged>, String>) {
    let Some(l) = tree.get_mut::<OperationList>(list) else {
        return;
    };
    l.set(read);
    let (bar, on) = (l.bar, l.can());
    if let Some(bar) = bar {
        let rects = tree.get_mut_quiet::<IconBar>(bar).map(|b| enable(b, on));
        for r in rects.into_iter().flatten() {
            tree.invalidate(r);
        }
    }
}

impl Workbench {
    /// Do `op` in the repository at `root`; once it's done, `said` in a
    /// notification, with Undo if the system can.
    pub(crate) fn run_undoable(
        &mut self,
        root: &std::path::Path,
        title: &str,
        said: String,
        op: impl FnOnce(&dyn Repository) -> Result<String, String> + Send + 'static,
    ) {
        let answer = self.git.answer();
        let key = title.to_string();
        self.git.run_repo(root, title, move |repo| {
            let (done, did) = recorded(repo, || op(repo));
            if let Some(did) = did {
                answer(crate::git::Done::Did(key, said, did));
            }
            done
        });
    }

    /// An operation ended: its notification with Undo, if it has one,
    /// which is what to say.
    pub(crate) fn undoable_done(
        &mut self,
        title: &str,
        result: &Result<String, String>,
    ) -> Option<String> {
        let (_, mut text, did) = self.did.take_if(|(t, ..)| t == title)?;
        let more = result.as_ref().ok()?.trim();
        if !more.is_empty() {
            text = format!("{text}\n{more}");
        }
        let key = format!("{KEY}{}", self.undoable.len());
        self.notifications
            .post(&text, now(), &key, vec![LINK.into()]);
        self.undoable.push(did);
        Some(text)
    }

    /// The Undo link of a notification.
    pub(crate) fn undo_link(&mut self, tree: &mut WidgetTree, key: &str) {
        let at = key.strip_prefix(KEY).and_then(|n| n.parse::<usize>().ok());
        let Some(did) = at.and_then(|n| self.undoable.get(n)).cloned() else {
            return;
        };
        self.save_everything(tree);
        let root = did.root.clone();
        self.git
            .run_repo(&root, LINK, move |repo| take_back(repo, &did));
    }

    pub(crate) fn run_operations_request(&mut self, tree: &mut WidgetTree, r: Request) {
        match r {
            Request::Refresh => self.git.list_operations(LISTED),
            Request::UndoLast => {
                let Some(root) = self.git.primary_root() else {
                    return;
                };
                self.save_everything(tree);
                self.git.run_repo(&root, LINK, |repo| {
                    let operations = of(repo)?;
                    let last = operations.last()?.ok_or("There's nothing to undo")?;
                    operations.undo(&last.id, true)?;
                    Ok(last.what)
                });
            }
            Request::Back(id) => {
                let list = self.git_log.operation_list();
                let list = list.and_then(|l| tree.get_mut_quiet::<OperationList>(l));
                // Those after it that stay aren't undone with it.
                let Some((at, after, what)) = list.and_then(|l| {
                    let at = l.items.iter().position(|o| o.id == id && o.undoable())?;
                    let after = l.items[..at].iter().filter(|o| !o.stays).count();
                    Some((at, after, l.items[at].what.clone()))
                }) else {
                    return;
                };
                let then = HistoryThen::Back(id, at + 1);
                if after == 0 {
                    return self.go_back(tree, then);
                }
                let ask = format!(
                    "This undoes \u{201c}{what}\u{201d} and {} after it.\n\
                     Going back is an operation too, so you can undo it.",
                    match after {
                        1 => "the operation".to_string(),
                        n => format!("the {n} operations"),
                    }
                );
                self.history_ask(tree, "Go Back to Before This", &ask, "Go Back", then);
            }
            Request::Copy(text) => {
                oxide_ui::clipboard::set(&text);
            }
            Request::Menu(id, at) => self.operation_menu(tree, &id, at),
        }
    }

    /// Going back confirmed: to before the `n`th newest, as it was asked.
    pub(crate) fn go_back(&mut self, tree: &mut WidgetTree, then: HistoryThen) {
        let (HistoryThen::Back(id, n), Some(root)) = (then, self.git.primary_root()) else {
            return;
        };
        self.save_everything(tree);
        let title = if n == 1 { LINK } else { "Go Back" };
        self.git.run_repo(&root, title, move |repo| {
            back(repo, &id, n).map(|()| String::new())
        });
    }

    fn operation_menu(&mut self, tree: &mut WidgetTree, id: &str, at: (f32, f32)) {
        let list = self.git_log.operation_list();
        let list = list.and_then(|l| tree.get_mut_quiet::<OperationList>(l));
        let Some((newest, o)) = list.and_then(|l| {
            let o = l.selected().filter(|o| o.id == id)?.clone();
            Some((l.selected == Some(0), o))
        }) else {
            return;
        };
        let back = match newest {
            true => LINK,
            false => "Go Back to Before This\u{2026}",
        };
        let rows = [
            (back, Request::Back(o.id.clone()), o.undoable()),
            (
                "Copy Command",
                Request::Copy(o.command.clone()),
                !o.command.is_empty(),
            ),
            ("Copy Operation ID", Request::Copy(o.id), true),
        ];
        let mut acts = Vec::new();
        let mut entries: Vec<MenuEntry> = Vec::new();
        for (title, request, on) in rows {
            entries.push(MenuRow::new(title, acts.len()).enabled(on).into());
            acts.push(CtxAct::Operation(request));
        }
        entries.insert(1, MenuEntry::Separator);
        self.show_ctx_menu(tree, entries, acts, at);
    }

    /// Whether the project's own repository records its operations.
    pub(crate) fn has_operations(&self) -> bool {
        self.git.vcs().is_some_and(|r| r.operations().is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::change_view::tests::{Bench, bench};
    use crate::log::{CommitOp, Page};
    use crate::log_changes::ChangeOp;

    /// A repository that records operations: `o1` its first, then two.
    fn recording(name: &str) -> (Bench, WidgetId) {
        let mut b = bench(name);
        *b.told.recorded.lock().unwrap() = Some(Vec::new());
        for what in ["init", "fetch", "describe"] {
            b.told.record(what, false);
        }
        let window = b.wb.git_log.tool_window(
            b.wb.root_dir.clone(),
            Rc::new(|_: &str| oxide_ui::icons::folder().clone()),
        );
        let content = (window.content)(&mut b.tree, &crate::WorkbenchHandle::default());
        b.tree.set_root(content);
        b.wb.git_log.set_offers(b.wb.git.branches_offer());
        b.wb.git.log();
        b.until("the log", |b| b.wb.git_log.loaded(&mut b.tree).0.len() == 4);
        let list = b.wb.git_log.operation_list().unwrap();
        (b, list)
    }

    fn done(b: &mut Bench) -> String {
        let told = b.told.clone();
        b.until("something done", move |b| {
            b.wb.run_history_dialog(&mut b.tree);
            !told.steps.lock().unwrap().is_empty()
        });
        b.steps().join("; ")
    }

    fn links(b: &Bench) -> Vec<(String, String, Vec<String>)> {
        let store = b.wb.notifications.store.borrow();
        let items = store.items.iter().filter(|n| n.key.starts_with(KEY));
        items
            .map(|n| (n.key.clone(), n.title.clone(), n.actions.clone()))
            .collect()
    }

    fn notice(b: &mut Bench, with: &'static str) {
        b.until(with, |b| {
            b.wb.notice.as_ref().is_some_and(|n| n.contains(with))
        });
    }

    #[test]
    fn the_tab_lists_operations_and_goes_back() {
        let (mut b, list) = recording("operations");
        let pages = b.wb.git_log.open_pages_for_tests();
        assert_eq!(pages, [Page::Log, Page::Operations]);
        let ids = |b: &mut Bench| -> Vec<String> {
            let l = b.tree.get_mut::<OperationList>(list).unwrap();
            l.items.iter().map(|o| o.id.clone()).collect()
        };
        assert!(ids(&mut b).is_empty(), "read once it's looked at");
        b.wb.perform_action_without_cx(&mut b.tree, &SHOW);
        b.until("the list", |b| {
            b.wb.git_log.sync(&mut b.tree);
            ids(b).len() == 3
        });
        assert_eq!(ids(&mut b), ["o3", "o2", "o1"]);

        // The newest goes at once; others are asked about; the first can't.
        let ask = |b: &mut Bench, r| b.wb.run_operations_request(&mut b.tree, r);
        ask(&mut b, Request::Back("o1".into()));
        assert!(b.wb.history_dialog.is_none());
        // Nor can one that stays.
        let stays = |b: &mut Bench, stays| {
            let l = b.tree.get_mut::<OperationList>(list).unwrap();
            l.items[0].stays = stays;
        };
        stays(&mut b, true);
        ask(&mut b, Request::Back("o3".into()));
        assert!(b.wb.history_dialog.is_none() && b.steps().is_empty());
        stays(&mut b, false);
        ask(&mut b, Request::Back("o2".into()));
        let text = format!("{:?}", b.tree.accessibility("t"));
        assert!(text.contains("and the operation after it"), "{text}");
        let Some(crate::HistoryDialog::Ask(_, choice, _)) = &b.wb.history_dialog else {
            panic!("not asked");
        };
        choice.set(Some(0));
        assert_eq!(done(&mut b), "undo o2 true");
        // The log's read again after it, and the list with it.
        b.wb.git.log();
        b.until("the list again", |b| ids(b).len() == 4);
        ask(&mut b, Request::Back("o4".into()));
        assert_eq!(done(&mut b), "undo o4 false");
        ask(&mut b, Request::UndoLast);
        assert_eq!(done(&mut b), "undo o5 true");

        // One more since the list was read: nothing's undone unasked.
        ask(&mut b, Request::Back("o4".into()));
        notice(&mut b, "look again");
        assert!(b.steps().is_empty());
    }

    #[test]
    fn abandoning_doesnt_ask_and_has_undo() {
        let (mut b, _) = recording("undo-link");
        let abandon = |b: &mut Bench| {
            let op = ChangeOp::Abandon(vec!["r3".into()]);
            b.wb.commit_op(&mut b.tree, CommitOp::Change(op));
            assert!(b.wb.history_dialog.is_none());
            assert_eq!(done(b), "drop r3");
        };
        abandon(&mut b);
        b.until("its notification", |b| links(b).len() == 1);
        let (key, text, actions) = links(&b).remove(0);
        assert_eq!(text, "Abandoned \u{201c}About r3\u{201d}");
        assert_eq!(actions, [LINK]);
        b.wb.undo_link(&mut b.tree, &key);
        assert_eq!(done(&mut b), "undo o4 true");
        // Again: it's not the newest any more.
        b.wb.undo_link(&mut b.tree, &key);
        notice(&mut b, "Something else was done since");
        assert!(b.steps().is_empty());

        // Without operations: asked, as before.
        *b.told.recorded.lock().unwrap() = None;
        let op = ChangeOp::Abandon(vec!["r3".into()]);
        b.wb.commit_op(&mut b.tree, CommitOp::Change(op));
        assert!(b.wb.history_dialog.is_some());
    }
}
