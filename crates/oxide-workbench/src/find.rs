//! Find and replace in the file (⌘F / ⌘R, D-115): IntelliJ's find bar
//! above the editor. Typing searches as you go and selects the first match
//! from the caret; every match is highlighted. Enter / ⌘G go to the next,
//! ⇧Enter / ⇧⌘G to the previous; Escape closes. Options: match case,
//! whole words, regex. ⌘R adds a replace row: Replace (the current match)
//! and Replace All (one undo step).
//!
//! Matches are found with the `regex` crate on the whole text: plain text
//! is escaped, whole words wrap it in `\b`, and it's case-insensitive
//! unless Match Case is on. A replacement in regex mode expands `$1`.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use oxide_editor::EditorView;
use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, LengthPercentage, LengthPercentageAuto, Style,
};
use oxide_ui::kit::widgets::{Button, Label, Panel, TextField, Toggle};
use oxide_ui::kit::{AccessCx, Action, DrawCx, EventCx, Widget, WidgetId, WidgetTree, actions};
use oxide_ui::theme;

/// The most matches highlighted (and counted).
const MAX_MATCHES: usize = 10_000;

/// What to look for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Query {
    pub text: String,
    pub case: bool,
    pub words: bool,
    pub regex: bool,
}

impl Query {
    /// The compiled pattern, or a short reason it's invalid.
    pub fn regex(&self) -> Result<regex::Regex, String> {
        self.pattern().map_err(|e| match e {
            regex::Error::Syntax(_) => "Bad pattern".to_string(),
            _ => e.to_string(),
        })
    }

    fn pattern(&self) -> Result<regex::Regex, regex::Error> {
        let mut p = if self.regex {
            self.text.clone()
        } else {
            regex::escape(&self.text)
        };
        if self.words {
            p = format!(r"\b(?:{p})\b");
        }
        regex::RegexBuilder::new(&p)
            .case_insensitive(!self.case)
            .multi_line(true)
            .build()
    }

    /// Every match in `text` as char ranges (at most `MAX_MATCHES`), or
    /// why the pattern is invalid. Empty matches are skipped.
    pub fn find_all(&self, text: &str) -> Result<Vec<Range<usize>>, String> {
        if self.text.is_empty() {
            return Ok(Vec::new());
        }
        let re = self.pattern().map_err(|e| match e {
            regex::Error::Syntax(_) => "Bad pattern".to_string(),
            _ => e.to_string(),
        })?;
        // Byte offsets to char indices, walking forward once.
        let mut out = Vec::new();
        let (mut byte, mut chars) = (0usize, 0usize);
        let mut to_char = |b: usize| {
            chars += text[byte..b].chars().count();
            byte = b;
            chars
        };
        for m in re
            .find_iter(text)
            .filter(|m| !m.is_empty())
            .take(MAX_MATCHES)
        {
            let a = to_char(m.start());
            let b = to_char(m.end());
            out.push(a..b);
        }
        Ok(out)
    }

    /// What replacing `found` (the matched text) with `with` gives: `$1`
    /// and friends expand in regex mode.
    pub fn replacement(&self, found: &str, with: &str) -> String {
        if !self.regex {
            return with.to_string();
        }
        match self.pattern() {
            Ok(re) => match re.captures(found) {
                Some(caps) => {
                    let mut out = String::new();
                    caps.expand(with, &mut out);
                    out
                }
                None => with.to_string(),
            },
            Err(_) => with.to_string(),
        }
    }
}

/// Requests from the bar's widgets, handled by the workbench each frame.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Request {
    Next,
    Previous,
    Close,
    ReplaceOne,
    ReplaceAll,
    /// ⌃⌘G in the bar (S19): every match selected in the editor.
    SelectAll,
}

#[derive(Default)]
struct Shared {
    query: Query,
    replace: String,
    requests: Vec<Request>,
}

/// The bar's container: Enter goes to the next match, ⇧Enter to the
/// previous, Escape closes (the text fields don't take those).
struct FindBox {
    shared: Rc<RefCell<Shared>>,
}

impl Widget for FindBox {
    fn style(&self) -> Style {
        Style {
            flex_direction: FlexDirection::Column,
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::auto(),
            },
            padding: oxide_ui::kit::taffy::Rect {
                left: LengthPercentage::length(8.0),
                right: LengthPercentage::length(8.0),
                top: LengthPercentage::length(5.0),
                bottom: LengthPercentage::length(6.0),
            },
            gap: oxide_ui::kit::taffy::Size {
                width: LengthPercentage::length(0.0),
                height: LengthPercentage::length(5.0),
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
        // ⇧Enter is the same action as Enter; the modifier tells them apart.
        let r = if *action == actions::INSERT_NEWLINE {
            if cx.modifiers().shift_key() {
                Request::Previous
            } else {
                Request::Next
            }
        } else if *action == actions::CANCEL {
            Request::Close
        } else if *action == actions::SELECT_ALL_OCCURRENCES {
            Request::SelectAll
        } else {
            return false;
        };
        self.shared.borrow_mut().requests.push(r);
        true
    }

    fn validate(&self, action: &Action) -> bool {
        [
            actions::INSERT_NEWLINE,
            actions::CANCEL,
            actions::SELECT_ALL_OCCURRENCES,
        ]
        .contains(action)
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Search);
        cx.node.set_label("Find");
    }

    oxide_ui::impl_as_any!();
}

/// An open bar.
struct Bar {
    container: WidgetId,
    field: WidgetId,
    replace_row: WidgetId,
    replace_field: WidgetId,
    count: WidgetId,
    /// The editor group's container it sits in.
    group: WidgetId,
}

#[derive(Default)]
pub struct Find {
    shared: Rc<RefCell<Shared>>,
    bar: Option<Bar>,
    /// The editor searched, and what it was searched for (editor, text
    /// version, query): search again when any changes.
    searched: Option<(WidgetId, u64, Query)>,
    matches: Vec<Range<usize>>,
    /// The match the selection is on, if any.
    current: Option<usize>,
}

fn row() -> Style {
    Style {
        flex_direction: FlexDirection::Row,
        align_items: AlignItems::CENTER,
        gap: oxide_ui::kit::taffy::Size {
            width: LengthPercentage::length(8.0),
            height: LengthPercentage::length(0.0),
        },
        min_size: oxide_ui::kit::taffy::Size {
            width: LengthPercentageAuto::length(0.0),
            height: LengthPercentageAuto::length(0.0),
        },
        ..Default::default()
    }
}

impl Find {
    pub fn is_open(&self) -> bool {
        self.bar.is_some()
    }

    /// ⌘F / ⌘R: open the bar above the editor group `group` (after its
    /// tab bar), or focus it, with `seed` (the selection) as the query.
    pub fn open(
        &mut self,
        tree: &mut WidgetTree,
        group: WidgetId,
        seed: Option<String>,
        replace: bool,
    ) {
        if self.bar.as_ref().is_some_and(|b| b.group != group) {
            self.close(tree);
        }
        if self.bar.is_none() {
            self.build(tree, group);
        }
        let Some(bar) = &self.bar else { return };
        if let Some(seed) = seed.filter(|s| !s.is_empty() && !s.contains('\n')) {
            self.shared.borrow_mut().query.text = seed.clone();
            if let Some(f) = tree.get_mut::<TextField>(bar.field) {
                f.set_text(seed);
            }
        }
        if replace {
            tree.set_hidden(bar.replace_row, false);
        }
        tree.set_focus(Some(bar.field));
        tree.set_needs_layout();
    }

    fn build(&mut self, tree: &mut WidgetTree, group: WidgetId) {
        let container = tree.add(FindBox {
            shared: self.shared.clone(),
        });
        // Under the tab bar, above the editors.
        tree.insert_at(group, 1, container);
        let first = tree.add_child(container, Panel::new(row()));
        let s = self.shared.clone();
        let text = self.shared.borrow().query.text.clone();
        let mut field = TextField::new("Find").width(280.0).on_change(move |_, t| {
            s.borrow_mut().query.text = t.to_string();
        });
        field.set_text(text);
        let field = tree.add_child(first, field);
        let opts = |title: &str, on: bool, set: fn(&mut Query, bool)| {
            let s = self.shared.clone();
            Toggle::new(title, on).on_change(move |_, v| set(&mut s.borrow_mut().query, v))
        };
        let q = self.shared.borrow().query.clone();
        tree.add_child(first, opts("Cc", q.case, |q, v| q.case = v));
        tree.add_child(first, opts("W", q.words, |q, v| q.words = v));
        tree.add_child(first, opts(".*", q.regex, |q, v| q.regex = v));
        let count = tree.add_child(first, Label::new("").color(theme::TEXT_MUTED).size(12.0));
        let req = |r: Request| {
            let s = self.shared.clone();
            move |_: &mut EventCx| s.borrow_mut().requests.push(r)
        };
        tree.add_child(first, Button::new("↑").on_click(req(Request::Previous)));
        tree.add_child(first, Button::new("↓").on_click(req(Request::Next)));
        tree.add_child(first, Button::new("×").on_click(req(Request::Close)));

        let replace_row = tree.add_child(container, Panel::new(row()));
        let s = self.shared.clone();
        let with = self.shared.borrow().replace.clone();
        let mut rf = TextField::new("Replace")
            .width(280.0)
            .on_change(move |_, t| {
                s.borrow_mut().replace = t.to_string();
            });
        rf.set_text(with);
        let replace_field = tree.add_child(replace_row, rf);
        tree.add_child(
            replace_row,
            Button::new("Replace").on_click(req(Request::ReplaceOne)),
        );
        tree.add_child(
            replace_row,
            Button::new("Replace All").on_click(req(Request::ReplaceAll)),
        );
        tree.set_hidden(replace_row, true);
        self.bar = Some(Bar {
            container,
            field,
            replace_row,
            replace_field,
            count,
            group,
        });
        self.searched = None;
    }

    /// Close the bar and clear the highlights in `editor`.
    pub fn close(&mut self, tree: &mut WidgetTree) {
        if let Some(bar) = self.bar.take() {
            tree.remove(bar.container);
            tree.set_needs_layout();
        }
        if let Some((editor, ..)) = self.searched.take()
            && let Some(e) = tree.get_mut_quiet::<EditorView>(editor)
        {
            for r in e.set_search(Vec::new()) {
                tree.invalidate(r);
            }
        }
        self.matches.clear();
        self.current = None;
    }

    /// ⌘G / ⇧⌘G from anywhere.
    pub fn step(&mut self, forward: bool) {
        self.shared.borrow_mut().requests.push(if forward {
            Request::Next
        } else {
            Request::Previous
        });
    }

    /// Each frame: search `editor` (the bar's group's shown editor) again
    /// if the query or the text changed, and act on requests. Returns
    /// true if the bar closed (focus goes back to the editor).
    pub fn sync(&mut self, tree: &mut WidgetTree, editor: Option<WidgetId>) -> bool {
        let requests = std::mem::take(&mut self.shared.borrow_mut().requests);
        let Some(bar) = &self.bar else { return false };
        let (count_id, field_id, replace_field) = (bar.count, bar.field, bar.replace_field);
        if requests.contains(&Request::Close) || editor.is_none() {
            self.close(tree);
            return true;
        }
        let editor = editor.unwrap();
        let query = self.shared.borrow().query.clone();
        let Some(version) = tree
            .get_mut_quiet::<EditorView>(editor)
            .map(|e| e.buffer.version())
        else {
            return false;
        };
        let fresh = self
            .searched
            .as_ref()
            .is_some_and(|(e, v, q)| *e == editor && *v == version && *q == query);
        let mut status = None;
        if !fresh {
            // Another editor: clear the old one's highlights.
            if let Some((old, ..)) = &self.searched
                && *old != editor
                && let Some(e) = tree.get_mut_quiet::<EditorView>(*old)
            {
                for r in e.set_search(Vec::new()) {
                    tree.invalidate(r);
                }
            }
            let query_changed = self.searched.as_ref().is_none_or(|(_, _, q)| *q != query);
            let text = tree
                .get_mut_quiet::<EditorView>(editor)
                .map(|e| e.buffer.text())
                .unwrap_or_default();
            match query.find_all(&text) {
                Ok(m) => self.matches = m,
                Err(e) => {
                    self.matches.clear();
                    status = Some(e);
                }
            }
            self.searched = Some((editor, version, query.clone()));
            let mut damage = Vec::new();
            if let Some(e) = tree.get_mut_quiet::<EditorView>(editor) {
                damage.extend(e.set_search(self.matches.clone()));
                // Typing a query jumps to the first match from the
                // selection's start (as IntelliJ, so it doesn't skip the
                // one the caret is in).
                if query_changed {
                    let from = e.buffer.sel.range().start;
                    self.current = self
                        .matches
                        .iter()
                        .position(|r| r.start >= from)
                        .or((!self.matches.is_empty()).then_some(0));
                    if let Some(i) = self.current {
                        damage.extend(e.select_range(self.matches[i].clone()));
                    }
                } else {
                    // Edited text: the selection decides which is current.
                    let sel = e.buffer.sel.range();
                    self.current = self.matches.iter().position(|r| *r == sel);
                }
            }
            for r in damage {
                tree.invalidate(r);
            }
        }
        for r in requests {
            match r {
                Request::Next | Request::Previous => self.go(tree, editor, r == Request::Next),
                Request::ReplaceOne => {
                    let with = self.shared.borrow().replace.clone();
                    self.replace_one(tree, editor, &query, &with);
                }
                Request::ReplaceAll => {
                    let with = self.shared.borrow().replace.clone();
                    let n = self.replace_all(tree, editor, &query, &with);
                    status = Some(format!("Replaced {n}"));
                }
                Request::SelectAll => {
                    // Every match a selection, and the editor focused to
                    // type over them (IntelliJ's).
                    if !self.matches.is_empty()
                        && let Some(e) = tree.get_mut::<EditorView>(editor)
                    {
                        let all: Vec<oxide_text::Selection> = self
                            .matches
                            .iter()
                            .map(|m| oxide_text::Selection {
                                anchor: m.start,
                                head: m.end,
                            })
                            .collect();
                        e.buffer.set_selections(&all);
                        tree.set_focus(Some(editor));
                    }
                }
                Request::Close => {}
            }
        }
        let text = status.unwrap_or_else(|| match (self.matches.len(), self.current) {
            (_, _) if query.text.is_empty() => String::new(),
            (0, _) => "0 results".into(),
            (n, Some(i)) => format!("{}/{n}", i + 1),
            (n, None) => format!("{n} results"),
        });
        crate::set_label(tree, count_id, text);
        let _ = (field_id, replace_field);
        false
    }

    /// Select the next (or previous) match from the selection, wrapping.
    fn go(&mut self, tree: &mut WidgetTree, editor: WidgetId, forward: bool) {
        if self.matches.is_empty() {
            return;
        }
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return;
        };
        let sel = e.buffer.sel.range();
        let n = self.matches.len();
        let i = if forward {
            self.matches
                .iter()
                .position(|r| r.start >= sel.end && *r != sel)
                .unwrap_or(0)
        } else {
            self.matches
                .iter()
                .rposition(|r| r.end <= sel.start && *r != sel)
                .unwrap_or(n - 1)
        };
        self.current = Some(i);
        for r in e.select_range(self.matches[i].clone()) {
            tree.invalidate(r);
        }
    }

    /// Replace the current match (the selection) and go to the next.
    fn replace_one(&mut self, tree: &mut WidgetTree, editor: WidgetId, query: &Query, with: &str) {
        let Some(i) = self.current else {
            self.go(tree, editor, true);
            return;
        };
        let r = self.matches[i].clone();
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return;
        };
        let found = e.buffer.rope().slice(r.clone()).to_string();
        let new = query.replacement(&found, with);
        let after = r.start + new.chars().count();
        e.buffer.apply_edits(vec![(r, new)], after);
        let f = tree.frame(editor);
        tree.invalidate(f);
        // Search the new text, then go on from the replacement.
        self.searched = None;
        let _ = self.sync_matches(tree, editor);
        self.go(tree, editor, true);
    }

    /// Replace every match, as one undo step. Returns how many.
    fn replace_all(
        &mut self,
        tree: &mut WidgetTree,
        editor: WidgetId,
        query: &Query,
        with: &str,
    ) -> usize {
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return 0;
        };
        let edits: Vec<(Range<usize>, String)> = {
            let rope = e.buffer.rope();
            self.matches
                .iter()
                .map(|r| {
                    let found = rope.slice(r.clone()).to_string();
                    (r.clone(), query.replacement(&found, with))
                })
                .collect()
        };
        let n = edits.len();
        let caret = e.buffer.caret();
        e.buffer.apply_edits(edits, caret);
        let f = tree.frame(editor);
        tree.invalidate(f);
        self.searched = None;
        let _ = self.sync_matches(tree, editor);
        n
    }

    /// Search `editor` again now (after a replacement).
    fn sync_matches(&mut self, tree: &mut WidgetTree, editor: WidgetId) -> Option<()> {
        let query = self.shared.borrow().query.clone();
        let e = tree.get_mut_quiet::<EditorView>(editor)?;
        self.matches = query.find_all(&e.buffer.text()).unwrap_or_default();
        self.searched = Some((editor, e.buffer.version(), query));
        for r in e.set_search(self.matches.clone()) {
            tree.invalidate(r);
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(text: &str) -> Query {
        Query {
            text: text.into(),
            ..Default::default()
        }
    }

    /// The bar over an editor: (tree, find, group, editor).
    fn bar(text: &str) -> (WidgetTree, Find, WidgetId, WidgetId) {
        let mut tree = WidgetTree::new();
        let group = tree.add(Panel::new(Style::default()));
        tree.set_root(group);
        tree.add_child(group, Panel::new(Style::default())); // the tab bar
        let editor = tree.add_child(group, EditorView::new(text, None, Box::new(|_| Vec::new())));
        let mut text_system = oxide_render::TextSystem::new();
        tree.layout((800.0, 600.0), 2.0, &mut text_system);
        (tree, Find::default(), group, editor)
    }

    #[test]
    fn typing_selects_the_first_match_and_steps_wrap() {
        let (mut tree, mut find, group, editor) = bar("a foo\nb foo\nc foo\n");
        find.open(&mut tree, group, Some("foo".into()), false);
        assert_eq!(
            tree.children(group).len(),
            3,
            "the bar sits after the tab bar"
        );
        find.sync(&mut tree, Some(editor));
        assert_eq!(find.matches.len(), 3);
        assert_eq!(find.current, Some(0));
        let sel = |t: &mut WidgetTree| {
            t.get_mut_quiet::<EditorView>(editor)
                .unwrap()
                .buffer
                .sel
                .range()
        };
        assert_eq!(sel(&mut tree), 2..5);
        find.step(true);
        find.step(true);
        find.step(true);
        find.sync(&mut tree, Some(editor));
        assert_eq!(sel(&mut tree), 2..5, "wraps to the first");
        find.step(false);
        find.sync(&mut tree, Some(editor));
        assert_eq!(sel(&mut tree), 14..17, "back to the last");
        // ⌃⌘G in the bar: all three selected, the editor focused.
        find.shared.borrow_mut().requests.push(Request::SelectAll);
        find.sync(&mut tree, Some(editor));
        let all = tree
            .get_mut_quiet::<EditorView>(editor)
            .unwrap()
            .buffer
            .selections()
            .iter()
            .map(|s| s.range())
            .collect::<Vec<_>>();
        assert_eq!(all.len(), 3, "{all:?}");
        assert_eq!(tree.focused(), Some(editor));
        // Escape (via the request) closes it and clears the highlights.
        find.shared.borrow_mut().requests.push(Request::Close);
        assert!(find.sync(&mut tree, Some(editor)));
        assert!(!find.is_open());
        assert_eq!(tree.children(group).len(), 2);
    }

    #[test]
    fn replace_one_then_all_in_one_undo_step() {
        let (mut tree, mut find, group, editor) = bar("x1 x2 x3\n");
        find.open(&mut tree, group, None, true);
        {
            let mut sh = find.shared.borrow_mut();
            sh.query = Query {
                text: r"x(\d)".into(),
                regex: true,
                ..Default::default()
            };
            sh.replace = "y$1".into();
        }
        find.sync(&mut tree, Some(editor));
        let text =
            |t: &mut WidgetTree| t.get_mut_quiet::<EditorView>(editor).unwrap().buffer.text();
        find.shared.borrow_mut().requests.push(Request::ReplaceOne);
        find.sync(&mut tree, Some(editor));
        assert_eq!(text(&mut tree), "y1 x2 x3\n");
        assert_eq!(find.matches.len(), 2);
        find.shared.borrow_mut().requests.push(Request::ReplaceAll);
        find.sync(&mut tree, Some(editor));
        assert_eq!(text(&mut tree), "y1 y2 y3\n");
        tree.get_mut_quiet::<EditorView>(editor)
            .unwrap()
            .buffer
            .undo();
        assert_eq!(
            text(&mut tree),
            "y1 x2 x3\n",
            "Replace All is one undo step"
        );
    }

    #[test]
    fn finds_plain_words_and_regex_in_chars() {
        let t = "let é = Foo; foo(); food";
        assert_eq!(
            q("foo").find_all(t).unwrap(),
            [8..11, 13..16, 20..23],
            "any case"
        );
        let case = Query {
            case: true,
            ..q("foo")
        };
        assert_eq!(case.find_all(t).unwrap(), [13..16, 20..23]);
        let words = Query {
            words: true,
            ..q("foo")
        };
        assert_eq!(words.find_all(t).unwrap(), [8..11, 13..16], "not food");
        // Plain text is literal; regex isn't.
        assert_eq!(q("f.o").find_all(t).unwrap(), Vec::<Range<usize>>::new());
        let re = Query {
            regex: true,
            ..q(r"f(o+)")
        };
        assert_eq!(re.find_all(t).unwrap().len(), 3);
        assert_eq!(re.replacement("foo", "b$1"), "boo");
        assert!(
            Query {
                regex: true,
                ..q("(")
            }
            .find_all(t)
            .is_err()
        );
        assert!(q("").find_all(t).unwrap().is_empty());
    }
}
