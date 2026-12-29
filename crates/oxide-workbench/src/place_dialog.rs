//! Where changes go (Rebase, Duplicate, Squash Into, Move Selected
//! Changes): what's moved, the changes it can go to as the log shows them,
//! and for a rebase what the log will look like.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use oxide_ui::icons;
use oxide_ui::kit::taffy::{AlignItems, Dimension, FlexDirection, Size, Style};
use oxide_ui::kit::widgets::{
    CARD_ROW, Dialog, DialogHeader, Label, ListView, Panel, SearchField, SegmentedControl,
};
use oxide_ui::kit::{Action, DrawCx, EventCx, Widget, WidgetId, WidgetTree, actions};
use oxide_ui::theme;
use oxide_vcs::{Commit, Moved, Place, Ref, RefKind};

use crate::log_changes::Wanted;
use crate::mcp_pages::{column, row};
use crate::place_preview::{PlacePreview, Refused, Spot, after, under_fixed};
use crate::vcs_cards::{self, count};

/// The most changes offered: older ones are found through a branch.
const OFFERED: usize = 500;
/// The most of what's moved shown as cards.
const SHOWN: usize = 3;

const WIDE: f32 = 460.0;
const PREVIEW: f32 = 270.0;
const LIST: f32 = 238.0;

/// What's to choose from: the log's commits, their branches, and those
/// that can be chosen, newest first.
pub(crate) struct Offered {
    commits: Vec<Commit>,
    refs: Vec<Ref>,
    places: Vec<usize>,
}

impl Offered {
    pub fn new(wanted: &Wanted, commits: Vec<Commit>, refs: Vec<Ref>) -> Self {
        let ok = |c: &Commit| {
            !wanted.ids().contains(&c.id)
                && c.change.as_ref().is_some_and(|change| {
                    !wanted.rewrites() || (!change.fixed && c.parents.len() < 2)
                })
        };
        let named = |c: &Commit| refs.iter().any(|r| r.commit == c.id);
        let all = commits.iter().enumerate().filter(|(_, c)| ok(c));
        let some = all.enumerate();
        let places = some
            .filter(|(n, (_, c))| *n < OFFERED || named(c))
            .map(|(_, (i, _))| i)
            .collect();
        Self {
            commits,
            refs,
            places,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.places.is_empty()
    }

    /// Those with every word of `filter` in what's shown of them.
    fn found(&self, filter: &str) -> Vec<usize> {
        let words: Vec<String> = filter.split_whitespace().map(str::to_lowercase).collect();
        let has = |i: &usize| {
            let c = &self.commits[*i];
            let refs = self.refs.iter().filter(|r| r.commit == c.id);
            let mut all = format!("{} {} {}", c.summary, c.shown_id(), c.author);
            for r in refs {
                all = format!("{all} {}", r.name);
            }
            if c.change.as_ref().is_some_and(|c| c.current) {
                all.push_str(" current");
            }
            let all = all.to_lowercase();
            words.iter().all(|w| all.contains(w))
        };
        self.places.iter().copied().filter(has).collect()
    }

    /// The likeliest: what the changes are on, to squash into; a branch,
    /// to rebase onto.
    fn first(&self, wanted: &Wanted) -> Option<usize> {
        let id = |i: &&usize| self.commits[**i].id.as_str();
        let likely = |i: &&usize| match wanted.rewrites() {
            true => {
                let of = self.commits.iter().filter(|c| wanted.ids().contains(&c.id));
                of.flat_map(|c| &c.parents).any(|p| p == id(i))
            }
            false => {
                let local = self.refs.iter().filter(|r| r.kind == RefKind::Local);
                local.map(|r| r.commit.as_str()).any(|c| c == id(i))
            }
        };
        let of = &self.places;
        of.iter().find(likely).or(of.first()).copied()
    }

    #[cfg(test)]
    pub fn names_for_tests(&self, filter: &str) -> Vec<String> {
        let name = |i: usize| self.commits[i].id.clone();
        self.found(filter).into_iter().map(name).collect()
    }
}

/// What's chosen so far.
struct Form {
    wanted: Wanted,
    offered: Offered,
    filter: String,
    /// What the filter leaves, and the commit chosen.
    found: Vec<usize>,
    at: Option<usize>,
    moved: usize,
    side: usize,
    /// A row was double-clicked, or Enter pressed on it.
    done: bool,
}

const MOVED: [Moved; 3] = [Moved::Alone, Moved::WithLater, Moved::Line];

impl Form {
    fn filter(&mut self, text: &str) {
        self.filter = text.to_string();
        self.found = self.offered.found(text);
        if self.at.is_none_or(|at| !self.found.contains(&at)) {
            self.at = self.found.first().copied();
        }
    }

    fn row(&self) -> Option<usize> {
        let at = self.at?;
        self.found.iter().position(|i| *i == at)
    }

    /// Where they'd go, what's said about it and what the log will look
    /// like, all worked out at once: a long log takes a while.
    fn outcome(&self) -> Outcome {
        let mut out = Outcome {
            place: None,
            said: explain(self.side),
            spots: Vec::new(),
        };
        let Some(at) = self.at else {
            return out;
        };
        let commits = &self.offered.commits;
        let at = commits[at].id.clone();
        let place = match self.side {
            1 => Place::After(at),
            2 => Place::Before(at),
            _ => Place::On(at),
        };
        let moved = MOVED[self.moved];
        let spots = match &self.wanted {
            Wanted::Rebase(ids) => after(commits, ids, moved, &place),
            _ if under_fixed(commits, &place) => Err(Refused::UnderFixed),
            _ => Ok(Vec::new()),
        };
        match spots {
            Ok(spots) => (out.place, out.spots) = (Some((moved, place)), spots),
            Err(why) => out.said = refused(why, self.side),
        }
        out
    }
}

/// What the choices lead to.
struct Outcome {
    /// `None`: they can't go there.
    place: Option<(Moved, Place)>,
    said: &'static str,
    spots: Vec<Spot>,
}

/// Why they can't go to `side` of the change chosen.
fn refused(why: Refused, side: usize) -> &'static str {
    match (why, side) {
        (Refused::Along, _) => "That change is moving too: choose one that stays.",
        (Refused::MovesFixed, _) => "This would move changes that can't be rewritten.",
        (Refused::UnderFixed, 1) => {
            "What's after that change can't be rewritten, so nothing can go between them."
        }
        (Refused::UnderFixed, _) => "That change can't be rewritten, so nothing can go before it.",
    }
}

/// What's said under the choice of a side.
fn explain(side: usize) -> &'static str {
    match side {
        1 => "What's after that change now goes on top of what's put there.",
        2 => "That change, and what's after it, goes on top of what's put there.",
        _ => "What's on that change already stays as it is.",
    }
}

pub(crate) struct PlaceDialog {
    overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    form: Rc<RefCell<Form>>,
    list: Rc<Cell<Option<WidgetId>>>,
    preview: Rc<Cell<Option<WidgetId>>>,
    explained: Rc<Cell<Option<WidgetId>>>,
    /// Where they'd go as things are chosen, if they can.
    place: Option<(Moved, Place)>,
    /// What the list and the preview were last given.
    shown: Option<(String, Option<usize>, usize, usize)>,
}

impl PlaceDialog {
    pub fn show(tree: &mut WidgetTree, wanted: Wanted, offered: Offered) -> Self {
        let (title, ok, icon, color) = match &wanted {
            Wanted::Rebase(_) => (
                "Rebase Changes",
                "Rebase",
                icons::vcs_branch(),
                theme::ACCENT,
            ),
            Wanted::Duplicate(_) => (
                "Duplicate Changes",
                "Duplicate",
                icons::general_copy(),
                theme::GRAPH_4,
            ),
            Wanted::SquashInto(_) => (
                "Squash Into",
                "Next",
                icons::hierarchy_subtypes(),
                theme::GRAPH_3,
            ),
            Wanted::MoveFiles(..) => (
                "Move Selected Changes",
                "Move",
                icons::vcs_diff(),
                theme::GRAPH_2,
            ),
        };
        let n = wanted.ids().len();
        let these = if n == 1 {
            "this change"
        } else {
            "these changes"
        };
        let about = match &wanted {
            Wanted::Rebase(_) => format!("Put {these} somewhere else in the history."),
            Wanted::Duplicate(_) => format!("Put a copy of {these} somewhere else in the history."),
            Wanted::SquashInto(_) => {
                format!("Choose the change to put {these} in. Its description comes next.")
            }
            Wanted::MoveFiles(_, files) => format!(
                "Choose the change that gets what this one does to {}.",
                count(files.len(), "file")
            ),
        };
        let at = offered.first(&wanted);
        let found = offered.found("");
        let rebase = matches!(wanted, Wanted::Rebase(_));
        let sides = !wanted.rewrites();
        let form = Rc::new(RefCell::new(Form {
            wanted,
            offered,
            filter: String::new(),
            found,
            at,
            moved: 0,
            side: 0,
            done: false,
        }));
        let (list, preview, explained): (Rc<Cell<_>>, Rc<Cell<_>>, Rc<Cell<_>>) =
            (Rc::default(), Rc::default(), Rc::default());
        let ids = (list.clone(), preview.clone(), explained.clone());
        let tab: Rc<Cell<Vec<WidgetId>>> = Rc::default();
        let stops = tab.clone();
        let f = form.clone();
        let content = move |tree: &mut WidgetTree, body: WidgetId| {
            let both = tree.add_child(body, Panel::new(row_top(18.0)));
            let left = tree.add_child(both, Panel::new(sized(column(12.0), WIDE)));
            chosen(tree, left, &f.borrow());
            let mut all = Vec::new();
            if rebase {
                let of = match n {
                    1 => ["Only This", "With Later Ones", "Whole Line"],
                    _ => ["Only These", "With Later Ones", "Whole Lines"],
                };
                let f = f.clone();
                let moved = move |i| f.borrow_mut().moved = i;
                all.push(segments(tree, left, "Move", of, moved));
            }
            if sides {
                let f = f.clone();
                let of = ["On Top Of", "Right After", "Right Before"];
                let side = move |i| f.borrow_mut().side = i;
                all.push(segments(tree, left, "Put", of, side));
            }
            all.extend(places(tree, left, &f, &ids.0));
            stops.set(all);
            if sides && !rebase {
                ids.2.set(Some(tree.add_child(left, explanation())));
            }
            if rebase {
                let right = tree.add_child(both, Panel::new(sized(column(8.0), PREVIEW)));
                vcs_cards::caption(tree, right, "The log after this");
                let height = Dimension::length(crate::place_preview::ROWS * 34.0 + 8.0);
                let frame = vcs_cards::frame(Dimension::percent(1.0), height);
                let frame = tree.add_child(right, frame.background(theme::CARD));
                let spots = f.borrow().outcome().spots;
                ids.1
                    .set(Some(tree.add_child(frame, PlacePreview::new(spots))));
                ids.2.set(Some(tree.add_child(right, explanation())));
            }
        };
        let header = DialogHeader {
            icon,
            color: color.into(),
            title,
            about: &about,
        };
        let buttons = [ok, "Cancel"];
        let (overlay, choice) =
            Dialog::show_headed(tree, header, Box::new(content), &buttons, 0, 1);
        Dialog::set_stops(tree, overlay, tab.take());
        Self {
            overlay,
            choice,
            form,
            list,
            preview,
            explained,
            place: None,
            shown: None,
        }
    }

    /// The list, the preview and what's said follow what's chosen.
    fn follow(&mut self, tree: &mut WidgetTree) {
        let form = self.form.borrow();
        let now = (form.filter.clone(), form.at, form.moved, form.side);
        if self.shown.as_ref() == Some(&now) {
            return;
        }
        let filtered = self.shown.as_ref().is_some_and(|was| was.0 != now.0);
        if let Some(id) = self.list.get()
            && let Some(view) = tree.get_mut_quiet::<ListView>(id)
            && (filtered || view.selected != form.row())
            && let Some(view) = tree.get_mut::<ListView>(id)
        {
            if filtered {
                view.set_rows(form.found.len());
            }
            view.choose(form.row());
        }
        let Outcome { place, said, spots } = form.outcome();
        if let Some(id) = self.explained.get()
            && let Some(label) = tree.get_mut::<Label>(id)
        {
            label.set_text(said);
        }
        if let Some(id) = self.preview.get()
            && let Some(preview) = tree.get_mut::<PlacePreview>(id)
            && preview.spots() != spots.as_slice()
        {
            preview.set(spots);
        }
        self.place = place;
        drop(form);
        self.shown = Some(now);
    }

    /// Each frame: what was asked for and the answer (`None`: canceled),
    /// once there's one.
    #[allow(clippy::type_complexity)]
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Option<(Wanted, Option<(Moved, Place)>)> {
        self.follow(tree);
        let place = self.place.clone();
        Dialog::set_default_enabled(tree, self.overlay, place.is_some());
        let done = std::mem::take(&mut self.form.borrow_mut().done);
        let chosen = self.choice.take().or(done.then_some(0))?;
        if chosen == 0 && place.is_none() {
            return None;
        }
        tree.close_overlay(self.overlay);
        let wanted = self.form.borrow().wanted.clone();
        Some((wanted, place.filter(|_| chosen == 0)))
    }

    /// Fields set and the button pressed (tests).
    #[cfg(test)]
    pub fn answer_for_tests(&self, moved: &str, side: &str, filter: &str) {
        let mut form = self.form.borrow_mut();
        let of = |all: [&str; 3], one: &str| all.iter().position(|a| *a == one).unwrap();
        form.moved = of(["alone", "later", "line"], moved);
        form.side = of(["on", "after", "before"], side);
        form.filter(filter);
        self.choice.set(Some(0));
    }
}

fn row_top(gap: f32) -> Style {
    Style {
        align_items: AlignItems::FLEX_START,
        ..row(gap)
    }
}

fn sized(style: Style, width: f32) -> Style {
    Style {
        flex_shrink: 0.0,
        size: Size {
            width: Dimension::length(width),
            height: Dimension::auto(),
        },
        ..style
    }
}

fn explanation() -> Label {
    let look = Label::new(explain(0)).size(12.0);
    look.color(theme::UI_TEXT_SECONDARY).wrap(f32::INFINITY)
}

/// What's moved, as a line of the log.
fn chosen(tree: &mut WidgetTree, parent: WidgetId, form: &Form) {
    let ids = form.wanted.ids();
    let Offered { commits, refs, .. } = &form.offered;
    let now = vcs_cards::now();
    let of = commits.iter().filter(|c| ids.contains(&c.id));
    let mut cards: Vec<_> = of.map(|c| vcs_cards::commit(c, refs, now)).collect();
    let more = cards.len().saturating_sub(SHOWN);
    cards.truncate(SHOWN);
    vcs_cards::group(tree, parent, vcs_cards::joined(cards));
    if more > 0 {
        vcs_cards::caption(tree, parent, &format!("and {}", count(more, "more change")));
    }
}

/// A choice of three beside its name.
fn segments(
    tree: &mut WidgetTree,
    parent: WidgetId,
    name: &str,
    of: [&str; 3],
    mut chosen: impl FnMut(usize) + 'static,
) -> WidgetId {
    let line = tree.add_child(parent, Panel::new(row(10.0)));
    let named = Style {
        flex_shrink: 0.0,
        size: Size {
            width: Dimension::length(38.0),
            height: Dimension::auto(),
        },
        ..Default::default()
    };
    let look = Label::new(name).size(12.0).color(theme::UI_TEXT_SECONDARY);
    tree.add_child(line, look.with_style(named));
    let fills = Panel::new(Style {
        flex_grow: 1.0,
        size: Size {
            width: Dimension::length(0.0),
            height: Dimension::auto(),
        },
        ..Default::default()
    });
    let fills = tree.add_child(line, fills);
    let of = of.map(str::to_string).to_vec();
    let control = SegmentedControl::new(of, 0).on_change(move |cx, i| {
        chosen(i);
        cx.set_needs_display();
    });
    tree.add_child(fills, control)
}

/// The filter, and the changes it leaves. The arrows move in the list
/// while the filter's typed in.
fn places(
    tree: &mut WidgetTree,
    parent: WidgetId,
    form: &Rc<RefCell<Form>>,
    list: &Rc<Cell<Option<WidgetId>>>,
) -> [WidgetId; 2] {
    let both = tree.add_child(parent, Panel::new(column(8.0)));
    let f = form.clone();
    let field = SearchField::new("Filter by branch, ID or description")
        .on_change(move |_, text| f.borrow_mut().filter(text));
    let field = field.pass_through(|action, _| step(action).is_some());
    let holder = tree.add_child(both, Arrows(form.clone()));
    let field = tree.add_child(holder, field);
    let height = Dimension::length(LIST);
    let frame = vcs_cards::frame(Dimension::percent(1.0), height);
    let frame = tree.add_child(both, frame);
    let (shown, picked, done) = (form.clone(), form.clone(), form.clone());
    let now = vcs_cards::now();
    let card = move |i: usize| {
        let form = shown.borrow();
        let Offered { commits, refs, .. } = &form.offered;
        let of = form.found.get(i).map(|i| &commits[*i]);
        of.map(|c| vcs_cards::commit(c, refs, now))
            .unwrap_or_default()
    };
    let (n, at) = (form.borrow().found.len(), form.borrow().row());
    let mut view = ListView::cards(n, card)
        .labeled("Changes")
        .led()
        .empty_text("No changes match")
        .on_select(move |_, i| {
            let mut form = picked.borrow_mut();
            form.at = form.found.get(i).copied();
        })
        .on_activate(move |_, _| done.borrow_mut().done = true);
    view.choose(at);
    let view = tree.add_child(frame, view);
    list.set(Some(view));
    tree.set_focus(Some(field));
    [field, view]
}

/// How far an action moves in the list.
fn step(action: &Action) -> Option<isize> {
    let page = (LIST / CARD_ROW) as isize - 1;
    let of = [
        (actions::MOVE_UP, -1),
        (actions::MOVE_DOWN, 1),
        (actions::PAGE_UP, -page),
        (actions::PAGE_DOWN, page),
    ];
    of.iter().find(|(a, _)| a == action).map(|(_, by)| *by)
}

/// Around the filter: its arrows choose in the list.
struct Arrows(Rc<RefCell<Form>>);

impl Widget for Arrows {
    fn style(&self) -> Style {
        Style {
            flex_direction: FlexDirection::Column,
            size: Size {
                width: Dimension::percent(1.0),
                height: Dimension::auto(),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, _cx: &mut DrawCx) {}

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        let Some(by) = step(action) else {
            return false;
        };
        let mut form = self.0.borrow_mut();
        let last = form.found.len().saturating_sub(1);
        let row = form.row().unwrap_or(0).saturating_add_signed(by).min(last);
        form.at = form.found.get(row).copied();
        cx.set_needs_display();
        true
    }

    fn validate(&self, action: &Action) -> bool {
        step(action).is_some()
    }

    oxide_ui::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use oxide_vcs::LogChange;

    use super::*;

    fn change(id: &str, on: &[&str], fixed: bool) -> Commit {
        Commit {
            id: id.into(),
            parents: on.iter().map(|p| p.to_string()).collect(),
            summary: format!("About {id}"),
            change: Some(LogChange {
                id: format!("k{id}"),
                fixed,
                current: id == "d",
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    fn log() -> (Vec<Commit>, Vec<Ref>) {
        let log = vec![
            change("d", &["c"], false),
            change("c", &["b"], false),
            change("b", &["a"], false),
            change("a", &[], true),
        ];
        let named = |name: &str, commit: &str| Ref {
            name: name.into(),
            commit: commit.into(),
            kind: RefKind::Local,
        };
        (log, vec![named("mine", "c"), named("main", "a")])
    }

    #[test]
    fn where_changes_can_go() {
        let of = |wanted: &Wanted| {
            let (log, refs) = log();
            Offered::new(wanted, log, refs)
        };
        let first = |wanted: &Wanted| {
            let of = of(wanted);
            of.first(wanted).map(|i| of.commits[i].id.clone()).unwrap()
        };
        let rebase = Wanted::Rebase(vec!["c".into()]);
        assert_eq!(of(&rebase).names_for_tests(""), ["d", "b", "a"]);
        assert_eq!(of(&rebase).names_for_tests("A Main"), ["a"]);
        assert_eq!(of(&rebase).names_for_tests("current"), ["d"]);
        assert_eq!(first(&rebase), "a", "a branch");
        let squash = Wanted::SquashInto(vec!["c".into()]);
        assert_eq!(of(&squash).names_for_tests(""), ["d", "b"], "a is fixed");
        assert_eq!(first(&squash), "b", "what it's on");
    }

    /// The filter's arrows choose in the list, and the preview follows.
    #[test]
    fn the_filter_leads_the_list() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let mut text = oxide_render::TextSystem::new();
        let wanted = Wanted::Rebase(vec!["c".into()]);
        let (log, refs) = log();
        let offered = Offered::new(&wanted, log, refs);
        let mut d = PlaceDialog::show(&mut tree, wanted, offered);
        tree.layout((1000.0, 700.0), 1.0, &mut text);
        assert!(d.sync(&mut tree).is_none());
        let spots = |d: &PlaceDialog, tree: &mut WidgetTree| {
            let id = d.preview.get().unwrap();
            let p = tree.get_mut_quiet::<PlacePreview>(id).unwrap();
            p.spots().iter().map(|s| s.id.clone()).collect::<Vec<_>>()
        };
        let chosen = |d: &PlaceDialog, tree: &mut WidgetTree| {
            let id = d.list.get().unwrap();
            tree.get_mut_quiet::<ListView>(id).unwrap().selected
        };
        assert_eq!(chosen(&d, &mut tree), Some(2));
        let was = spots(&d, &mut tree);
        assert!(was.contains(&"c".to_string()));
        tree.perform_action(&actions::MOVE_UP);
        tree.perform_action(&actions::MOVE_UP);
        assert!(d.sync(&mut tree).is_none());
        assert_eq!(chosen(&d, &mut tree), Some(0));
        assert_ne!(spots(&d, &mut tree), was);
        tree.perform_action(&actions::INSERT_NEWLINE);
        let (_, answer) = d.sync(&mut tree).unwrap();
        assert_eq!(answer, Some((Moved::Alone, Place::On("d".into()))));
    }

    /// What the system would refuse can't be chosen, and why is said.
    #[test]
    fn a_place_that_cant_be() {
        let (log, refs) = log();
        let wanted = Wanted::Rebase(vec!["c".into()]);
        let offered = Offered::new(&wanted, log, refs);
        let mut form = Form {
            found: offered.found(""),
            at: Some(3),
            wanted,
            offered,
            filter: String::new(),
            moved: 0,
            side: 2,
            done: false,
        };
        assert_eq!(form.outcome().place, None, "a is fixed");
        assert!(form.outcome().said.contains("can't be rewritten"));
        form.side = 1;
        assert!(form.outcome().place.is_some());
        form.filter("current");
        assert!(form.outcome().place.is_some(), "d stays");
        form.moved = 1;
        assert_eq!(form.outcome().place, None, "d goes with c");
        assert!(form.outcome().said.contains("moving too"));
        assert!(form.outcome().spots.is_empty());
        // A copy can't go under what can't be rewritten either.
        (form.moved, form.side) = (0, 1);
        form.wanted = Wanted::Duplicate(vec!["d".into()]);
        form.filter("main");
        assert!(form.outcome().place.is_some());
        form.offered.commits[2].change.as_mut().unwrap().fixed = true;
        assert_eq!(form.outcome().place, None, "b is on a");
        assert!(form.outcome().said.contains("between them"));
    }
}
