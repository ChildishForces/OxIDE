//! Search in the terminal (⌘F with the focus in a session, S12), as
//! IntelliJ's: a find bar over the session; typing searches everything the
//! session holds (the scrollback too) and goes to the newest match; every
//! match is highlighted and the current one selected (⌘C copies it). Enter
//! or ⌘G goes to the one above, ⇧Enter or ⇧⌘G below (as the Run console's,
//! D-176), wrapping; ↑ and ↓ do the same. Match Case, Words and Regex as
//! the editor's find bar (`find::Query`). Output arriving searches again
//! (at most every 250 ms), keeping the current match. Escape closes it and
//! the highlights go.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, Instant};

use oxide_terminal::{Found, TerminalView};
use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, LengthPercentage, LengthPercentageAuto, Style,
};
use oxide_ui::kit::widgets::{Button, Label, Panel, TextField, Toggle};
use oxide_ui::kit::{AccessCx, Action, DrawCx, EventCx, Widget, WidgetId, WidgetTree, actions};
use oxide_ui::theme;

use crate::find::Query;

/// Output searched again at most this often while the bar is open.
const RESEARCH: Duration = Duration::from_millis(250);

/// What the bar's widgets ask.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Request {
    /// To the match above (older).
    Up,
    /// To the match below (newer).
    Down,
    Close,
}

#[derive(Default)]
pub(crate) struct Shared {
    pub query: Query,
    pub requests: Vec<Request>,
}

/// The bar's container: Enter, ⇧Enter, ⌘G, ⇧⌘G and Escape (the field
/// doesn't take them).
struct FindBox {
    shared: Rc<RefCell<Shared>>,
}

impl Widget for FindBox {
    fn style(&self) -> Style {
        Style {
            flex_direction: FlexDirection::Row,
            flex_shrink: 0.0,
            align_items: AlignItems::CENTER,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::auto(),
            },
            min_size: oxide_ui::kit::taffy::Size {
                width: LengthPercentageAuto::length(0.0),
                height: LengthPercentageAuto::length(0.0),
            },
            padding: oxide_ui::kit::taffy::Rect {
                left: LengthPercentage::length(8.0),
                right: LengthPercentage::length(8.0),
                top: LengthPercentage::length(4.0),
                bottom: LengthPercentage::length(5.0),
            },
            gap: oxide_ui::kit::taffy::Size {
                width: LengthPercentage::length(8.0),
                height: LengthPercentage::length(0.0),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        cx.scene.quad(oxide_render::Quad::fill(b, theme::BG.get()));
        cx.scene.quad(oxide_render::Quad::fill(
            oxide_render::Rect::new(b.x, b.y + b.h - 1.0, b.w, 1.0),
            theme::SHELL.get(),
        ));
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        let r = if *action == actions::INSERT_NEWLINE {
            // ⇧Enter is Enter's action; the modifier tells them apart.
            if cx.modifiers().shift_key() {
                Request::Down
            } else {
                Request::Up
            }
        } else if *action == actions::FIND_NEXT {
            Request::Up
        } else if *action == actions::FIND_PREVIOUS {
            Request::Down
        } else if *action == actions::CANCEL {
            Request::Close
        } else {
            return false;
        };
        self.shared.borrow_mut().requests.push(r);
        true
    }

    fn validate(&self, action: &Action) -> bool {
        [
            actions::INSERT_NEWLINE,
            actions::FIND_NEXT,
            actions::FIND_PREVIOUS,
            actions::CANCEL,
        ]
        .contains(action)
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Search);
        cx.node.set_label("Find in terminal");
    }

    oxide_ui::impl_as_any!();
}

/// A session's open find bar.
pub(crate) struct FindBar {
    pub bar: WidgetId,
    field: WidgetId,
    count: WidgetId,
    pub shared: Rc<RefCell<Shared>>,
    /// What was searched: the session's content version and the query.
    searched: Option<(u64, Query)>,
    searched_at: Option<Instant>,
    /// The current match, as a line from the scrollback's top and a
    /// column (kept through new output).
    current: Option<(i64, usize)>,
    /// Why the query can't search (a bad pattern).
    error: Option<String>,
}

impl FindBar {
    /// Open a bar at the top of `pane` (before the session's view), its
    /// field focused, with `seed` (the selection) as the query.
    pub fn open(tree: &mut WidgetTree, pane: WidgetId, query: Query) -> Self {
        let shared = Rc::new(RefCell::new(Shared {
            query: query.clone(),
            requests: Vec::new(),
        }));
        let bar = tree.add(FindBox {
            shared: shared.clone(),
        });
        tree.insert_at(pane, 0, bar);
        let s = shared.clone();
        let mut field = TextField::new("Find")
            .width(260.0)
            .on_change(move |_, t| s.borrow_mut().query.text = t.to_string());
        field.set_text(query.text.clone());
        let n = query.text.chars().count();
        field.select(0..n);
        let field = tree.add_child(bar, field);
        let toggle = |title: &str, on: bool, set: fn(&mut Query, bool)| {
            let s = shared.clone();
            Toggle::new(title, on).on_change(move |_, v| set(&mut s.borrow_mut().query, v))
        };
        tree.add_child(bar, toggle("Cc", query.case, |q, v| q.case = v));
        tree.add_child(bar, toggle("W", query.words, |q, v| q.words = v));
        tree.add_child(bar, toggle(".*", query.regex, |q, v| q.regex = v));
        let count = tree.add_child(bar, Label::new("").color(theme::TEXT_MUTED).size(12.0));
        tree.add_child(
            bar,
            Panel::new(Style {
                flex_grow: 1.0,
                ..Default::default()
            }),
        );
        let req = |r: Request| {
            let s = shared.clone();
            move |_: &mut EventCx| s.borrow_mut().requests.push(r)
        };
        tree.add_child(bar, Button::new("↑").on_click(req(Request::Up)));
        tree.add_child(bar, Button::new("↓").on_click(req(Request::Down)));
        tree.add_child(bar, Button::new("×").on_click(req(Request::Close)));
        tree.set_focus(Some(field));
        tree.set_needs_layout();
        Self {
            bar,
            field,
            count,
            shared,
            searched: None,
            searched_at: None,
            current: None,
            error: None,
        }
    }

    /// ⌘F again: the field focused, its text selected (or `seed` in it).
    pub fn focus(&mut self, tree: &mut WidgetTree, seed: Option<String>) {
        if let Some(seed) = seed {
            self.shared.borrow_mut().query.text = seed.clone();
            if let Some(f) = tree.get_mut::<TextField>(self.field) {
                f.set_text(seed);
            }
        }
        if let Some(f) = tree.get_mut_quiet::<TextField>(self.field) {
            let n = f.text().chars().count();
            f.select(0..n);
        }
        tree.set_focus(Some(self.field));
        let r = tree.frame(self.field);
        tree.invalidate(r);
    }

    /// Whether the focus is in the bar.
    pub fn has_focus(&self, tree: &WidgetTree) -> bool {
        tree.focused()
            .is_some_and(|f| tree.is_descendant_or_self(f, self.bar))
    }

    /// ⌘G / ⇧⌘G with the focus in the session.
    pub fn step(&mut self, up: bool) {
        self.shared
            .borrow_mut()
            .requests
            .push(if up { Request::Up } else { Request::Down });
    }

    /// Each frame: search `view` again when the query or its content
    /// changed (output at most every 250 ms), act on the requests and show
    /// the count. Returns true if the bar closed (its highlights gone).
    pub fn sync(&mut self, tree: &mut WidgetTree, view: WidgetId) -> bool {
        let requests = std::mem::take(&mut self.shared.borrow_mut().requests);
        if requests.contains(&Request::Close) {
            self.close(tree, view);
            return true;
        }
        let query = self.shared.borrow().query.clone();
        let Some(version) = tree
            .get_mut_quiet::<TerminalView>(view)
            .map(|v| v.session.version)
        else {
            return false;
        };
        let now = Instant::now();
        let query_changed = self.searched.as_ref().is_none_or(|(_, q)| *q != query);
        let output = self.searched.as_ref().is_some_and(|(v, _)| *v != version);
        let due = self
            .searched_at
            .is_none_or(|t| now.duration_since(t) >= RESEARCH);
        if query_changed || (output && due) {
            self.search(tree, view, &query, version, query_changed);
            self.searched_at = Some(now);
        } else if output {
            // Searched again once the output settles a little.
            if let Some(t) = self.searched_at {
                tree.invalidate_at(oxide_render::Rect::new(0.0, 0.0, 1.0, 1.0), t + RESEARCH);
            }
        }
        for r in requests {
            self.go(tree, view, r == Request::Up);
        }
        self.show_count(tree, view, &query);
        false
    }

    /// Close the bar: its highlights go, the focus back to the session.
    pub fn close(&mut self, tree: &mut WidgetTree, view: WidgetId) {
        let had_focus = self.has_focus(tree);
        tree.remove(self.bar);
        tree.set_needs_layout();
        if let Some(v) = tree.get_mut_quiet::<TerminalView>(view) {
            for r in v.set_search(Vec::new(), None) {
                tree.invalidate(r);
            }
        }
        if had_focus {
            tree.set_focus(Some(view));
        }
    }

    fn search(
        &mut self,
        tree: &mut WidgetTree,
        view: WidgetId,
        query: &Query,
        version: u64,
        fresh: bool,
    ) {
        self.searched = Some((version, query.clone()));
        let Some(v) = tree.get_mut_quiet::<TerminalView>(view) else {
            return;
        };
        let found = match matcher(query) {
            Ok(Some(m)) => {
                self.error = None;
                v.session.find(&m)
            }
            Ok(None) => {
                self.error = None;
                Vec::new()
            }
            Err(e) => {
                self.error = Some(e);
                Vec::new()
            }
        };
        let history = v.session.history_size() as i64;
        // A new query goes to the newest match; new output keeps the one
        // it was on (else the nearest after it).
        let current = if fresh {
            found.len().checked_sub(1)
        } else {
            self.current.and_then(|(abs, col)| {
                let line = abs - history;
                found
                    .iter()
                    .position(|f| (f.start.line as i64, f.start.col) >= (line, col))
                    .or(found.len().checked_sub(1))
            })
        };
        self.current = current.map(|i| abs(&found[i], history));
        let reveal = current.map(|i| found[i]);
        let mut damage = v.set_search(found, current);
        if fresh && let Some(f) = reveal {
            v.reveal(f);
            damage.push(tree.frame(view));
        }
        for r in damage {
            tree.invalidate(r);
        }
    }

    /// To the match above (`up`) or below the current one, wrapping.
    fn go(&mut self, tree: &mut WidgetTree, view: WidgetId, up: bool) {
        let Some(v) = tree.get_mut_quiet::<TerminalView>(view) else {
            return;
        };
        let found: Vec<Found> = v.search().to_vec();
        let n = found.len();
        if n == 0 {
            return;
        }
        let history = v.session.history_size() as i64;
        let at = self
            .current
            .and_then(|c| found.iter().position(|f| abs(f, history) == c));
        let i = match (at, up) {
            (Some(i), true) => (i + n - 1) % n,
            (Some(i), false) => (i + 1) % n,
            (None, true) => n - 1,
            (None, false) => 0,
        };
        self.current = Some(abs(&found[i], history));
        let mut damage = v.set_search(found.clone(), Some(i));
        v.reveal(found[i]);
        damage.push(tree.frame(view));
        for r in damage {
            tree.invalidate(r);
        }
    }

    fn show_count(&self, tree: &mut WidgetTree, view: WidgetId, query: &Query) {
        let (n, i) = tree
            .get_mut_quiet::<TerminalView>(view)
            .map(|v| {
                let history = v.session.history_size() as i64;
                let i = self
                    .current
                    .and_then(|c| v.search().iter().position(|f| abs(f, history) == c));
                (v.search().len(), i)
            })
            .unwrap_or((0, None));
        let text = match (&self.error, n, i) {
            (Some(e), ..) => e.clone(),
            _ if query.text.is_empty() => String::new(),
            (_, 0, _) => "0 results".into(),
            (_, n, Some(i)) => format!("{}/{n}", i + 1),
            (_, n, None) => format!("{n} results"),
        };
        crate::set_label(tree, self.count, text);
    }
}

/// A match's start as a line from the scrollback's top and a column.
fn abs(f: &Found, history: i64) -> (i64, usize) {
    (history + f.start.line as i64, f.start.col)
}

/// The query as a matcher of one line's text, giving char ranges; `None`
/// for an empty query; or why the pattern is bad.
#[allow(clippy::type_complexity)]
pub(crate) fn matcher(
    query: &Query,
) -> Result<Option<impl Fn(&str) -> Vec<Range<usize>> + use<>>, String> {
    if query.text.is_empty() {
        return Ok(None);
    }
    let re = query.regex()?;
    Ok(Some(move |text: &str| {
        let mut out = Vec::new();
        let (mut byte, mut chars) = (0usize, 0usize);
        for m in re.find_iter(text).filter(|m| !m.is_empty()).take(10_000) {
            chars += text[byte..m.start()].chars().count();
            let a = chars;
            chars += text[m.start()..m.end()].chars().count();
            byte = m.end();
            out.push(a..chars);
        }
        out
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_matcher_gives_char_ranges_with_the_query_options() {
        let q = |text: &str| Query {
            text: text.into(),
            ..Default::default()
        };
        let m = matcher(&q("ab")).unwrap().unwrap();
        assert_eq!(m("é ab AB"), [2..4, 5..7], "any case, in chars");
        let case = Query {
            case: true,
            ..q("ab")
        };
        assert_eq!(matcher(&case).unwrap().unwrap()("ab AB"), vec![0..2]);
        let re = Query {
            regex: true,
            ..q(r"error\[E\d+\]")
        };
        assert_eq!(
            matcher(&re).unwrap().unwrap()("x error[E0308]: y"),
            vec![2..14]
        );
        assert!(matcher(&q("")).unwrap().is_none());
        assert!(
            matcher(&Query {
                regex: true,
                ..q("(")
            })
            .is_err()
        );
    }
}
