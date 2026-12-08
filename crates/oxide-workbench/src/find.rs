//! Find and replace in the file (⌘F / ⌘R, D-115, D-1097): IntelliJ's find
//! bar above the editor. At its start a disclosure shows or hides the
//! replace row. The query is a search field: recent searches at its start
//! (shared with Find in Files), New Line, Match Case, Words and Regex at
//! its end; it grows a line for each line break. After it come the count,
//! Previous and Next Occurrence, the search context (Filter: anywhere, in
//! or except comments and string literals) and ⋮ (Open in Find Window,
//! Add Selection for Next Occurrence, Unselect Occurrence, Select All
//! Occurrences, In Selection), and Close at the end.
//!
//! Typing searches as you go and selects the first match from the caret;
//! every match is highlighted. Enter / ⌘G go to the next, ⇧Enter / ⇧⌘G to
//! the previous; Escape closes. ⌘R shows the replace row (⌘F hides it):
//! the replacement (with Preserve Case), Replace (the current match; Enter
//! in the field), Replace All (one undo step) and Exclude (the current
//! match left out). A selection over several lines opens the bar In
//! Selection, searching only there.
//!
//! Matches are found with the `regex` crate on the whole text: plain text
//! is escaped, whole words wrap it in `\b`, and it's case-insensitive
//! unless Match Case is on. A replacement in regex mode expands `$1`.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use oxide_editor::EditorView;
use oxide_render::Rect;
use oxide_text::Selection;
use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, LengthPercentage, LengthPercentageAuto, Size, Style,
};
use oxide_ui::kit::widgets::{
    Button, ButtonSize, ContextMenu, IconBar, Label, MenuEntry, MenuRow, Panel, Popup, PopupItem,
    PopupList, SearchField,
};
use oxide_ui::kit::{
    AccessCx, Action, DrawCx, EventCx, OverlayOptions, Placement, Widget, WidgetId, WidgetTree,
    actions,
};
use oxide_ui::theme;

use crate::find_in_files::{CONTEXTS, Classifier, Context, Region, Regions, Scope, Search};
use crate::usages::Usage;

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

/// The most recent searches kept.
const HISTORY: usize = 20;
/// The query's and the replacement's width (IntelliJ's find bar's).
const FIELD_W: f32 = 340.0;
/// A row's height: the fields' first line.
const ROW_H: f32 = oxide_ui::kit::widgets::search_field::HEIGHT;

/// The recent searches, newest first: one list for the find bar and Find
/// in Files, as IntelliJ's (D-1097).
#[derive(Clone, Default)]
pub struct History(Rc<RefCell<Vec<String>>>);

impl History {
    /// Keep `text` as the most recent search (not a blank one: it'd show
    /// as an empty row).
    pub fn remember(&self, text: &str) {
        if text.trim().is_empty() {
            return;
        }
        let mut h = self.0.borrow_mut();
        h.retain(|t| t != text);
        h.insert(0, text.to_string());
        h.truncate(HISTORY);
    }

    pub fn items(&self) -> Vec<String> {
        self.0.borrow().clone()
    }

    pub fn get(&self, i: usize) -> Option<String> {
        self.0.borrow().get(i).cloned()
    }

    pub fn is_empty(&self) -> bool {
        self.0.borrow().is_empty()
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
    /// Leave the current match out of replacing (IntelliJ's Exclude).
    Exclude,
    /// ⌃⌘G in the bar (S19): every match selected in the editor.
    SelectAll,
    /// ⌃G: the next match selected too.
    AddOccurrence,
    /// ⌃⇧G: the match last added unselected.
    RemoveOccurrence,
    /// The matches in the Find window.
    FindWindow,
    /// The disclosure: the replace row shown or hidden.
    ToggleReplace,
    /// Search only in the selection (or everywhere again).
    InSelection,
    /// The recent searches, under the field's leading icon.
    History(Rect),
    /// The recent replacements, under the replace field's.
    ReplaceHistory(Rect),
    /// The search context's menu, under the filter button.
    Filter,
    /// The ⋮ menu.
    More,
}

#[derive(Default)]
struct Shared {
    query: Query,
    replace: String,
    preserve_case: bool,
    context: Context,
    requests: Vec<Request>,
}

/// What the workbench does after the bar's frame.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    None,
    /// The bar closed: the editor takes the focus back.
    Closed,
    /// Open in Find Window: the file's matches, titled by the query.
    FindWindow(String, Vec<Usage>, Search),
}

/// The bar's container: Enter goes to the next match, ⇧Enter to the
/// previous, Escape closes, and ⌃G, ⌃⇧G and ⌃⌘G select matches in the
/// editor (the fields don't take those).
struct FindBox {
    shared: Rc<RefCell<Shared>>,
}

impl Widget for FindBox {
    fn style(&self) -> Style {
        Style {
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::FLEX_START,
            flex_shrink: 0.0,
            size: Size {
                width: Dimension::percent(1.0),
                height: Dimension::auto(),
            },
            padding: oxide_ui::kit::taffy::Rect {
                left: LengthPercentage::length(4.0),
                right: LengthPercentage::length(6.0),
                top: LengthPercentage::length(4.0),
                bottom: LengthPercentage::length(5.0),
            },
            gap: Size {
                width: LengthPercentage::length(4.0),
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
        } else if *action == actions::ADD_NEXT_OCCURRENCE {
            Request::AddOccurrence
        } else if *action == actions::UNSELECT_OCCURRENCE {
            Request::RemoveOccurrence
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
            actions::ADD_NEXT_OCCURRENCE,
            actions::UNSELECT_OCCURRENCE,
        ]
        .contains(action)
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Search);
        cx.node.set_label("Find");
    }

    oxide_ui::impl_as_any!();
}

/// The replace row: Enter in its field replaces the current match and
/// goes to the next, as IntelliJ's.
struct ReplaceRow {
    shared: Rc<RefCell<Shared>>,
}

impl Widget for ReplaceRow {
    fn style(&self) -> Style {
        row()
    }

    fn draw(&mut self, _cx: &mut DrawCx) {}

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        if *action != actions::INSERT_NEWLINE || cx.modifiers().shift_key() {
            return false;
        }
        self.shared.borrow_mut().requests.push(Request::ReplaceOne);
        true
    }

    fn validate(&self, action: &Action) -> bool {
        *action == actions::INSERT_NEWLINE
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Group);
        cx.node.set_label("Replace");
    }

    oxide_ui::impl_as_any!();
}

/// The menus the bar opens.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Menu {
    History,
    ReplaceHistory,
    Filter,
    More,
}

/// The ⋮ menu's rows.
const MORE_FIND_WINDOW: usize = 0;
const MORE_ADD: usize = 1;
const MORE_REMOVE: usize = 2;
const MORE_SELECT_ALL: usize = 3;
const MORE_IN_SELECTION: usize = 4;

/// The nav bar's buttons.
const NAV_PREVIOUS: usize = 0;
const NAV_NEXT: usize = 1;
const NAV_FILTER: usize = 2;
const NAV_MORE: usize = 3;

type Chosen = Rc<Cell<Option<usize>>>;

/// An open bar.
struct Bar {
    container: WidgetId,
    chevron: WidgetId,
    field: WidgetId,
    count: WidgetId,
    nav: WidgetId,
    replace_row: WidgetId,
    replace_field: WidgetId,
    /// The editor group's container it sits in.
    group: WidgetId,
    /// An open menu: its overlay, which, and what was chosen.
    menu: Option<(WidgetId, Menu, Chosen)>,
}

/// What the matches were found for: search again when any of it changes.
#[derive(Clone, Debug, PartialEq)]
struct Searched {
    editor: WidgetId,
    version: u64,
    query: Query,
    context: Context,
    /// In Selection's range now.
    scope: Option<Range<usize>>,
    /// The excluded matches' ranges now.
    excluded: Vec<Range<usize>>,
}

#[derive(Default)]
pub struct Find {
    shared: Rc<RefCell<Shared>>,
    bar: Option<Bar>,
    searched: Option<Searched>,
    matches: Vec<Range<usize>>,
    /// The match the selection is on, if any.
    current: Option<usize>,
    /// Why the query can't search (a bad pattern), or what Replace All
    /// did, shown in place of the count.
    status: Option<String>,
    /// The recent searches (Find in Files' too).
    pub history: History,
    /// The recent replacements.
    replaced: History,
    /// Comments and strings, for the search context (D-199).
    classify: Option<Classifier>,
    /// The regions last classified: the editor and its text's version.
    regions: Option<(WidgetId, u64, Rc<Regions>)>,
    /// In Selection: the editor and the marker keeping its range through
    /// edits.
    scope: Option<(WidgetId, usize)>,
    /// Excluded matches: markers in the searched editor.
    excluded: Vec<usize>,
}

fn row() -> Style {
    Style {
        flex_direction: FlexDirection::Row,
        align_items: AlignItems::FLEX_START,
        gap: Size {
            width: LengthPercentage::length(6.0),
            height: LengthPercentage::length(0.0),
        },
        min_size: Size {
            width: LengthPercentageAuto::length(0.0),
            height: LengthPercentageAuto::length(0.0),
        },
        ..Default::default()
    }
}

/// A row's part centred on its first line (a field may grow below it).
fn first_line(child_w: Option<f32>, grow: bool) -> Style {
    Style {
        flex_direction: FlexDirection::Row,
        align_items: AlignItems::CENTER,
        flex_shrink: 0.0,
        flex_grow: if grow { 1.0 } else { 0.0 },
        gap: Size {
            width: LengthPercentage::length(6.0),
            height: LengthPercentage::length(0.0),
        },
        size: Size {
            width: child_w.map_or(Dimension::auto(), Dimension::length),
            height: Dimension::length(ROW_H),
        },
        ..Default::default()
    }
}

/// A field's room: `FIELD_W` wide, as tall as the field.
fn field_box() -> Style {
    Style {
        flex_direction: FlexDirection::Column,
        flex_shrink: 0.0,
        size: Size {
            width: Dimension::length(FIELD_W),
            height: Dimension::auto(),
        },
        ..Default::default()
    }
}

impl Find {
    pub fn is_open(&self) -> bool {
        self.bar.is_some()
    }

    /// Where comments and strings are, for the search context (from the
    /// syntax layer).
    pub fn set_classifier(&mut self, classify: Classifier) {
        self.classify = Some(classify);
    }

    /// ⌘F / ⌘R: open the bar above the editor group `group` (after its
    /// tab bar), or focus it, with `seed` (the selection) as the query;
    /// ⌘R shows the replace row, ⌘F hides it (IntelliJ's). A selection
    /// over several lines turns In Selection on instead (`editor`'s).
    pub fn open(
        &mut self,
        tree: &mut WidgetTree,
        group: WidgetId,
        editor: Option<WidgetId>,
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
        let field = bar.field;
        match seed.filter(|s| !s.is_empty()) {
            Some(s) if s.contains('\n') => {
                if let Some(e) = editor {
                    self.set_scope(tree, e, true);
                }
            }
            Some(seed) => {
                self.shared.borrow_mut().query.text = seed.clone();
                if let Some(f) = tree.get_mut::<SearchField>(field) {
                    f.set_text(seed);
                }
            }
            None => {}
        }
        // The query selected, to type over (IntelliJ's).
        if let Some(f) = tree.get_mut::<SearchField>(field) {
            let n = f.text().len();
            f.select(0..n);
        }
        self.show_replace(tree, replace);
        tree.set_focus(Some(field));
        tree.set_needs_layout();
    }

    /// The replace row shown or hidden, the disclosure turned to match.
    fn show_replace(&mut self, tree: &mut WidgetTree, on: bool) {
        let Some(bar) = &self.bar else { return };
        tree.set_hidden(bar.replace_row, !on);
        let (icon, name) = if on {
            (oxide_ui::icons::chevron_down(), "Hide Replace Field")
        } else {
            (oxide_ui::icons::chevron_right(), "Show Replace Field")
        };
        if let Some(c) = tree.get_mut_quiet::<IconBar>(bar.chevron)
            && let Some(r) = c.set_icon(0, icon.clone(), name)
        {
            tree.invalidate(r);
        }
        tree.set_needs_layout();
    }

    fn replacing(&self, tree: &WidgetTree) -> bool {
        self.bar
            .as_ref()
            .is_some_and(|b| !tree.is_hidden(b.replace_row))
    }

    fn build(&mut self, tree: &mut WidgetTree, group: WidgetId) {
        let sh = self.shared.clone();
        let container = tree.add(FindBox { shared: sh.clone() });
        // Under the tab bar, above the editors.
        tree.insert_at(group, 1, container);
        let push = |r: Request| {
            let s = sh.clone();
            move || s.borrow_mut().requests.push(r)
        };

        // The disclosure, centred on the query's first line.
        let left = tree.add_child(container, Panel::new(first_line(None, false)));
        let toggle = push(Request::ToggleReplace);
        let chevron = tree.add_child(
            left,
            IconBar::new(vec![(
                oxide_ui::icons::chevron_right().clone(),
                "Show Replace Field".into(),
            )])
            .small_hover()
            .on_click(move |_, _| toggle()),
        );

        let rows = tree.add_child(
            container,
            Panel::new(Style {
                flex_direction: FlexDirection::Column,
                flex_grow: 1.0,
                gap: Size {
                    width: LengthPercentage::length(0.0),
                    height: LengthPercentage::length(4.0),
                },
                min_size: Size {
                    width: LengthPercentageAuto::length(0.0),
                    height: LengthPercentageAuto::length(0.0),
                },
                ..Default::default()
            }),
        );

        // The query: recent searches at its start; New Line, Match Case,
        // Words and Regex at its end.
        let search_row = tree.add_child(rows, Panel::new(row()));
        let q = sh.borrow().query.clone();
        let (s1, s2, s3) = (sh.clone(), sh.clone(), sh.clone());
        let mut field = SearchField::new("Search")
            .multiline()
            .leading(
                oxide_ui::icons::inline_search_history().clone(),
                move |_, r| s1.borrow_mut().requests.push(Request::History(r)),
            )
            .toggle(
                oxide_ui::icons::inline_match_case().clone(),
                "Match Case",
                q.case,
            )
            .toggle(oxide_ui::icons::inline_words().clone(), "Words", q.words)
            .toggle(oxide_ui::icons::inline_regex().clone(), "Regex", q.regex)
            .on_change(move |_, t| s2.borrow_mut().query.text = t.to_string())
            .on_toggle(move |_, i, on| {
                let q = &mut s3.borrow_mut().query;
                match i {
                    0 => q.case = on,
                    1 => q.words = on,
                    _ => q.regex = on,
                }
            });
        field.set_text(q.text.clone());
        let field_room = tree.add_child(search_row, Panel::new(field_box()));
        let field = tree.add_child(field_room, field);

        // The count, the arrows, the filter and ⋮, then (at the end) close.
        let tools = tree.add_child(search_row, Panel::new(first_line(None, true)));
        let count = tree.add_child(tools, Label::new("").color(theme::TEXT_MUTED).size(12.0));
        let s4 = sh.clone();
        let nav = tree.add_child(
            tools,
            IconBar::new(vec![
                (
                    oxide_ui::icons::arrow_up().clone(),
                    "Previous Occurrence".into(),
                ),
                (
                    oxide_ui::icons::arrow_down().clone(),
                    "Next Occurrence".into(),
                ),
                (
                    oxide_ui::icons::general_filter().clone(),
                    "Filter Search Results".into(),
                ),
                (oxide_ui::icons::more_vertical().clone(), "More".into()),
            ])
            .small_hover()
            .on_click(move |_, i| {
                s4.borrow_mut().requests.push(match i {
                    NAV_PREVIOUS => Request::Previous,
                    NAV_NEXT => Request::Next,
                    NAV_FILTER => Request::Filter,
                    _ => Request::More,
                })
            }),
        );
        tree.add_child(
            tools,
            Panel::new(Style {
                flex_grow: 1.0,
                ..Default::default()
            }),
        );
        let close = push(Request::Close);
        tree.add_child(
            tools,
            IconBar::new(vec![(
                oxide_ui::icons::close_small().clone(),
                "Close".into(),
            )])
            // Round, as a tab's close button (D-1098).
            .hover_icon(0, oxide_ui::icons::close_small_hovered().clone())
            .on_click(move |_, _| close()),
        );

        // The replacement, Preserve Case at its end; Replace, Replace All
        // and Exclude.
        let replace_row = tree.add_child(rows, ReplaceRow { shared: sh.clone() });
        let (s5, s6, s7) = (sh.clone(), sh.clone(), sh.clone());
        let (with, preserve) = {
            let s = sh.borrow();
            (s.replace.clone(), s.preserve_case)
        };
        let mut rf = SearchField::new("Replace")
            .multiline()
            .leading(
                oxide_ui::icons::inline_search_history().clone(),
                move |_, r| s7.borrow_mut().requests.push(Request::ReplaceHistory(r)),
            )
            .toggle(
                oxide_ui::icons::inline_preserve_case().clone(),
                "Preserve Case",
                preserve,
            )
            .on_change(move |_, t| s5.borrow_mut().replace = t.to_string())
            .on_toggle(move |_, _, on| s6.borrow_mut().preserve_case = on);
        rf.set_text(with);
        let replace_room = tree.add_child(replace_row, Panel::new(field_box()));
        let replace_field = tree.add_child(replace_room, rf);
        let buttons = tree.add_child(replace_row, Panel::new(first_line(None, false)));
        for (title, r) in [
            ("Replace", Request::ReplaceOne),
            ("Replace All", Request::ReplaceAll),
            ("Exclude", Request::Exclude),
        ] {
            let f = push(r);
            tree.add_child(
                buttons,
                Button::new(title)
                    .size(ButtonSize::Compact)
                    .on_click(move |_| f()),
            );
        }
        tree.set_hidden(replace_row, true);
        self.bar = Some(Bar {
            container,
            chevron,
            field,
            count,
            nav,
            replace_row,
            replace_field,
            group,
            menu: None,
        });
        self.searched = None;
    }

    /// Close the bar and clear the highlights in the editor searched.
    pub fn close(&mut self, tree: &mut WidgetTree) {
        if let Some(mut bar) = self.bar.take() {
            if let Some((m, ..)) = bar.menu.take() {
                tree.close_overlay(m);
            }
            tree.remove(bar.container);
            tree.set_needs_layout();
        }
        let text = self.shared.borrow().query.text.clone();
        self.history.remember(&text);
        if let Some(s) = self.searched.take()
            && let Some(e) = tree.get_mut_quiet::<EditorView>(s.editor)
        {
            for r in e.set_search(Vec::new()) {
                tree.invalidate(r);
            }
        }
        self.drop_markers(tree);
        self.matches.clear();
        self.current = None;
        self.status = None;
    }

    /// Forget In Selection's range and the excluded matches.
    fn drop_markers(&mut self, tree: &mut WidgetTree) {
        if let Some((e, m)) = self.scope.take()
            && let Some(v) = tree.get_mut_quiet::<EditorView>(e)
        {
            v.buffer.remove_marker(m);
        }
        self.drop_excluded(tree);
    }

    fn drop_excluded(&mut self, tree: &mut WidgetTree) {
        let editor = self.searched.as_ref().map(|s| s.editor);
        let ids = std::mem::take(&mut self.excluded);
        if let Some(e) = editor
            && let Some(v) = tree.get_mut_quiet::<EditorView>(e)
        {
            for m in ids {
                v.buffer.remove_marker(m);
            }
        }
    }

    /// In Selection on (over `editor`'s selection now) or off.
    fn set_scope(&mut self, tree: &mut WidgetTree, editor: WidgetId, on: bool) {
        if let Some((e, m)) = self.scope.take()
            && let Some(v) = tree.get_mut_quiet::<EditorView>(e)
        {
            v.buffer.remove_marker(m);
        }
        if on && let Some(v) = tree.get_mut_quiet::<EditorView>(editor) {
            let r = v.buffer.sel.range();
            if !r.is_empty() {
                self.scope = Some((editor, v.buffer.add_marker(r)));
            }
        }
    }

    /// ⌘G / ⇧⌘G from anywhere.
    pub fn step(&mut self, forward: bool) {
        self.shared.borrow_mut().requests.push(if forward {
            Request::Next
        } else {
            Request::Previous
        });
    }

    /// Each frame: search `active` (the bar's group's shown editor and its
    /// file) again if the query, the options or the text changed, and act
    /// on requests.
    pub fn sync(&mut self, tree: &mut WidgetTree, active: Option<(WidgetId, PathBuf)>) -> Outcome {
        let Some(bar) = &self.bar else {
            self.shared.borrow_mut().requests.clear();
            return Outcome::None;
        };
        let (field, count, nav) = (bar.field, bar.count, bar.nav);
        self.run_menu(tree);
        let requests = std::mem::take(&mut self.shared.borrow_mut().requests);
        let Some((editor, path)) = active else {
            self.close(tree);
            return Outcome::Closed;
        };
        if requests.contains(&Request::Close) {
            self.close(tree);
            return Outcome::Closed;
        }
        // Another editor: its own scope and exclusions, the old one's
        // highlights gone.
        if let Some(s) = &self.searched
            && s.editor != editor
        {
            let old = s.editor;
            self.drop_excluded(tree);
            if let Some(e) = tree.get_mut_quiet::<EditorView>(old) {
                for r in e.set_search(Vec::new()) {
                    tree.invalidate(r);
                }
            }
            self.searched = None;
        }
        if self.scope.is_some_and(|(e, _)| e != editor) {
            self.set_scope(tree, editor, false);
        }
        self.refresh(tree, editor, &path);
        let mut outcome = Outcome::None;
        for r in requests {
            match r {
                Request::Next | Request::Previous => {
                    self.remember();
                    self.go(tree, editor, r == Request::Next);
                }
                Request::ReplaceOne => {
                    self.remember();
                    self.remember_replacement();
                    self.replace_one(tree, editor, &path);
                }
                Request::ReplaceAll => {
                    self.remember();
                    self.remember_replacement();
                    let n = self.replace_all(tree, editor, &path);
                    self.status = Some(format!("Replaced {n}"));
                }
                Request::Exclude => self.exclude(tree, editor, &path),
                Request::SelectAll => self.select_all(tree, editor),
                Request::AddOccurrence => self.add_occurrence(tree, editor),
                Request::RemoveOccurrence => remove_occurrence(tree, editor),
                Request::FindWindow => {
                    self.remember();
                    if let Some(o) = self.find_window(tree, editor, &path) {
                        outcome = o;
                    }
                }
                Request::ToggleReplace => {
                    let on = !self.replacing(tree);
                    self.show_replace(tree, on);
                }
                Request::InSelection => {
                    let on = self.scope.is_none();
                    self.set_scope(tree, editor, on);
                    self.refresh(tree, editor, &path);
                }
                Request::History(at) => self.show_history(tree, at, Menu::History),
                Request::ReplaceHistory(at) => self.show_history(tree, at, Menu::ReplaceHistory),
                Request::Filter => self.show_filter(tree),
                Request::More => self.show_more(tree),
                Request::Close => {}
            }
        }
        // The count (or why there's none), the arrows, the filter's state
        // and a bad pattern's red border.
        let query = self.shared.borrow().query.clone();
        let context = self.shared.borrow().context;
        let text = match &self.status {
            Some(s) => s.clone(),
            None => match (self.matches.len(), self.current) {
                _ if query.text.is_empty() => String::new(),
                (0, _) => "0 results".into(),
                (n, Some(i)) => format!("{}/{n}", i + 1),
                (1, None) => "1 result".into(),
                (n, None) => format!("{n} results"),
            },
        };
        crate::set_label(tree, count, text);
        let bad = query.regex && !query.text.is_empty() && query.regex().is_err();
        if tree
            .get_mut_quiet::<SearchField>(field)
            .is_some_and(|f| f.error != bad)
            && let Some(f) = tree.get_mut::<SearchField>(field)
        {
            f.error = bad;
        }
        let any = !self.matches.is_empty();
        if let Some(n) = tree.get_mut_quiet::<IconBar>(nav) {
            let mut damage: Vec<Rect> = Vec::new();
            damage.extend(n.set_enabled(NAV_PREVIOUS, any));
            damage.extend(n.set_enabled(NAV_NEXT, any));
            damage.extend(n.set_on(NAV_FILTER, context != Context::Anywhere));
            for r in damage {
                tree.invalidate(r);
            }
        }
        outcome
    }

    fn remember(&self) {
        self.history.remember(&self.shared.borrow().query.text);
    }

    fn remember_replacement(&self) {
        self.replaced.remember(&self.shared.borrow().replace);
    }

    /// What the matches depend on, as they are now.
    fn key(&self, tree: &mut WidgetTree, editor: WidgetId) -> Option<Searched> {
        let e = tree.get_mut_quiet::<EditorView>(editor)?;
        let s = self.shared.borrow();
        Some(Searched {
            editor,
            version: e.buffer.version(),
            query: s.query.clone(),
            context: s.context,
            scope: self.scope.and_then(|(_, m)| e.buffer.marker(m)),
            excluded: self
                .excluded
                .iter()
                .filter_map(|m| e.buffer.marker(*m))
                .collect(),
        })
    }

    /// Search `editor` again if what the matches depend on changed. A new
    /// query (or option) selects the first match from the selection's
    /// start (as IntelliJ, so it doesn't skip the one the caret is in);
    /// edited text keeps the current match where the selection is.
    fn refresh(&mut self, tree: &mut WidgetTree, editor: WidgetId, path: &Path) {
        let Some(key) = self.key(tree, editor) else {
            return;
        };
        if self.searched.as_ref() == Some(&key) {
            return;
        }
        let query_changed = self.searched.as_ref().is_none_or(|s| {
            s.query != key.query
                || s.context != key.context
                || s.scope.is_some() != key.scope.is_some()
        });
        if query_changed {
            // Exclusions were for the old query's matches.
            self.drop_excluded(tree);
        }
        let key = if query_changed {
            match self.key(tree, editor) {
                Some(k) => k,
                None => return,
            }
        } else {
            key
        };
        self.status = None;
        let regions = self.regions(tree, editor, path, &key);
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return;
        };
        let rope = e.buffer.rope().clone();
        match search(&rope, &key, regions.as_deref()) {
            Ok(m) => self.matches = m,
            Err(err) => {
                self.matches.clear();
                self.status = Some(err);
            }
        }
        let mut damage = e.set_search(self.matches.clone());
        if query_changed {
            let from = e.buffer.sel.range().start;
            let from = key.scope.as_ref().map_or(from, |s| s.start);
            self.current = self
                .matches
                .iter()
                .position(|r| r.start >= from)
                .or((!self.matches.is_empty()).then_some(0));
            // In Selection keeps the selection (the range searched).
            if key.scope.is_none()
                && let Some(i) = self.current
            {
                damage.extend(e.select_range(self.matches[i].clone()));
            }
        } else {
            let sel = e.buffer.sel.range();
            self.current = self.matches.iter().position(|r| *r == sel);
        }
        for r in damage {
            tree.invalidate(r);
        }
        self.searched = Some(key);
    }

    /// The editor's comments and strings, when the search context needs
    /// them: classified once per text version.
    fn regions(
        &mut self,
        tree: &mut WidgetTree,
        editor: WidgetId,
        path: &Path,
        key: &Searched,
    ) -> Option<Rc<Regions>> {
        if key.context == Context::Anywhere {
            return None;
        }
        if let Some((e, v, r)) = &self.regions
            && *e == editor
            && *v == key.version
        {
            return Some(r.clone());
        }
        let classify = self.classify.clone()?;
        let text = tree.get_mut_quiet::<EditorView>(editor)?.buffer.text();
        let r = Rc::new(classify(path, &text));
        self.regions = Some((editor, key.version, r.clone()));
        Some(r)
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

    /// What replaces `found`: `$1` expanded in regex mode, shaped like it
    /// with Preserve Case.
    fn replacement(&self, found: &str) -> String {
        let s = self.shared.borrow();
        let with = s.query.replacement(found, &s.replace);
        if s.preserve_case {
            crate::find_in_files::preserve_case(found, &with)
        } else {
            with
        }
    }

    /// Replace the current match (the selection) and go to the next.
    fn replace_one(&mut self, tree: &mut WidgetTree, editor: WidgetId, path: &Path) {
        let Some(i) = self.current else {
            self.go(tree, editor, true);
            return;
        };
        let r = self.matches[i].clone();
        let Some(found) = tree
            .get_mut_quiet::<EditorView>(editor)
            .map(|e| e.buffer.rope().slice(r.clone()).to_string())
        else {
            return;
        };
        let new = self.replacement(&found);
        let after = r.start + new.chars().count();
        if let Some(e) = tree.get_mut_quiet::<EditorView>(editor) {
            e.buffer.apply_edits(vec![(r, new)], after);
        }
        let f = tree.frame(editor);
        tree.invalidate(f);
        // Search the new text, then go on from the replacement.
        self.refresh(tree, editor, path);
        self.go(tree, editor, true);
    }

    /// Replace every match (not the excluded ones), as one undo step.
    /// Returns how many.
    fn replace_all(&mut self, tree: &mut WidgetTree, editor: WidgetId, path: &Path) -> usize {
        let Some(rope) = tree
            .get_mut_quiet::<EditorView>(editor)
            .map(|e| e.buffer.rope().clone())
        else {
            return 0;
        };
        let edits: Vec<(Range<usize>, String)> = self
            .matches
            .iter()
            .map(|r| {
                let found = rope.slice(r.clone()).to_string();
                (r.clone(), self.replacement(&found))
            })
            .collect();
        let n = edits.len();
        if let Some(e) = tree.get_mut_quiet::<EditorView>(editor) {
            let caret = e.buffer.caret();
            e.buffer.apply_edits(edits, caret);
        }
        let f = tree.frame(editor);
        tree.invalidate(f);
        self.refresh(tree, editor, path);
        n
    }

    /// Leave the current match out (of the count and of replacing) and go
    /// to the next, as IntelliJ's Exclude.
    fn exclude(&mut self, tree: &mut WidgetTree, editor: WidgetId, path: &Path) {
        let Some(i) = self.current else {
            self.go(tree, editor, true);
            return;
        };
        let r = self.matches[i].clone();
        if let Some(e) = tree.get_mut_quiet::<EditorView>(editor) {
            self.excluded.push(e.buffer.add_marker(r.clone()));
            // On from where it was.
            e.buffer.set_caret(r.end, false);
        }
        self.refresh(tree, editor, path);
        self.go(tree, editor, true);
    }

    /// Every match a selection, and the editor focused to type over them
    /// (IntelliJ's).
    fn select_all(&mut self, tree: &mut WidgetTree, editor: WidgetId) {
        if self.matches.is_empty() {
            return;
        }
        let all: Vec<Selection> = self.matches.iter().map(sel_of).collect();
        if let Some(e) = tree.get_mut::<EditorView>(editor) {
            e.set_selections(&all);
            tree.set_focus(Some(editor));
        }
    }

    /// ⌃G: the next match after the last selected one selected too (the
    /// first, if nothing's selected yet); it becomes the primary.
    fn add_occurrence(&mut self, tree: &mut WidgetTree, editor: WidgetId) {
        if self.matches.is_empty() {
            return;
        }
        let Some(e) = tree.get_mut::<EditorView>(editor) else {
            return;
        };
        let sels: Vec<Selection> = e
            .buffer
            .selections()
            .into_iter()
            .filter(|s| !s.range().is_empty())
            .collect();
        let taken = |r: &Range<usize>| sels.iter().any(|s| s.range() == *r);
        let after = sels.first().map_or(0, |s| s.range().end);
        let Some(next) = self
            .matches
            .iter()
            .find(|r| r.start >= after && !taken(r))
            .or_else(|| self.matches.iter().find(|r| !taken(r)))
        else {
            return;
        };
        let all: Vec<Selection> = std::iter::once(sel_of(next))
            .chain(sels.iter().copied())
            .collect();
        self.current = self.matches.iter().position(|r| r == next);
        e.set_selections(&all);
    }

    /// The occurrences in the Find window (IntelliJ's Find All).
    fn find_window(&self, tree: &mut WidgetTree, editor: WidgetId, path: &Path) -> Option<Outcome> {
        let e = tree.get_mut_quiet::<EditorView>(editor)?;
        let rope = e.buffer.rope();
        let usages = self
            .matches
            .iter()
            .map(|m| {
                let line = rope.char_to_line(m.start);
                let base = rope.char_to_utf16_cu(rope.line_to_char(line));
                let line_end = rope.line_to_char(line) + rope.line(line).len_chars();
                Usage {
                    path: path.to_path_buf(),
                    line: line as u32,
                    start: (rope.char_to_utf16_cu(m.start) - base) as u32,
                    end: (rope.char_to_utf16_cu(m.end.min(line_end)) - base) as u32,
                }
            })
            .collect();
        let s = self.shared.borrow();
        let search = Search {
            query: s.query.clone(),
            context: s.context,
            mask: None,
            scope: Scope::CurrentFile,
        };
        Some(Outcome::FindWindow(s.query.text.clone(), usages, search))
    }

    /// Act on a menu's choice, or forget a menu that closed.
    fn run_menu(&mut self, tree: &mut WidgetTree) {
        let Some(bar) = &mut self.bar else { return };
        let Some((id, menu, chosen)) = &bar.menu else {
            return;
        };
        let (id, menu) = (*id, *menu);
        let Some(i) = chosen.get() else {
            if !tree.is_overlay(id) {
                bar.menu = None;
            }
            return;
        };
        bar.menu = None;
        tree.close_overlay(id);
        let (mut field, replace_field) = (bar.field, bar.replace_field);
        match menu {
            Menu::History => {
                if let Some(text) = self.history.get(i) {
                    self.shared.borrow_mut().query.text = text.clone();
                    if let Some(f) = tree.get_mut::<SearchField>(field) {
                        f.set_text(text);
                    }
                }
            }
            Menu::ReplaceHistory => {
                field = replace_field;
                if let Some(text) = self.replaced.get(i) {
                    self.shared.borrow_mut().replace = text.clone();
                    if let Some(f) = tree.get_mut::<SearchField>(field) {
                        f.set_text(text);
                    }
                }
            }
            Menu::Filter => {
                if let Some((c, _)) = CONTEXTS.get(i) {
                    self.shared.borrow_mut().context = *c;
                }
            }
            Menu::More => {
                let r = match i {
                    MORE_FIND_WINDOW => Request::FindWindow,
                    MORE_ADD => Request::AddOccurrence,
                    MORE_REMOVE => Request::RemoveOccurrence,
                    MORE_SELECT_ALL => Request::SelectAll,
                    _ => Request::InSelection,
                };
                self.shared.borrow_mut().requests.push(r);
            }
        }
        tree.set_focus(Some(field));
    }

    /// Open `menu` (closing one that's open; the same one just closes).
    fn open_menu(
        &mut self,
        tree: &mut WidgetTree,
        menu: Menu,
        show: impl FnOnce(&mut WidgetTree, Chosen) -> Option<WidgetId>,
    ) {
        let Some(bar) = &mut self.bar else { return };
        if let Some((id, open, _)) = bar.menu.take() {
            tree.close_overlay(id);
            if open == menu {
                return;
            }
        }
        let chosen: Chosen = Rc::default();
        if let Some(id) = show(tree, chosen.clone())
            && let Some(bar) = &mut self.bar
        {
            bar.menu = Some((id, menu, chosen));
        }
    }

    /// The recent searches (or replacements: `menu`), under the field's
    /// history icon.
    fn show_history(&mut self, tree: &mut WidgetTree, at: Rect, menu: Menu) {
        let history = if menu == Menu::History {
            &self.history
        } else {
            &self.replaced
        };
        let items: Vec<PopupItem> = history
            .items()
            .into_iter()
            .map(|t| PopupItem {
                label: t.replace('\n', " ⏎ "),
                ..Default::default()
            })
            .collect();
        self.open_menu(tree, menu, |tree, chosen| {
            if items.is_empty() {
                return None;
            }
            let popup = tree.show_overlay(
                Popup::default(),
                at,
                OverlayOptions {
                    placement: Placement::Below,
                    takes_keys_first: true,
                    ..Default::default()
                },
            );
            let mut list = PopupList::new(items, 0)
                .ui_font()
                .max_rows(10)
                .on_accept(move |_, i| chosen.set(Some(i)));
            list.overlay = Some(popup);
            tree.add_child(popup, list);
            Some(popup)
        });
    }

    /// Under nav button `i`, for its menu.
    fn under(&self, tree: &mut WidgetTree, i: usize) -> (f32, f32) {
        let r = self
            .bar
            .as_ref()
            .and_then(|b| tree.get_mut_quiet::<IconBar>(b.nav))
            .map_or(Rect::default(), |n| n.button_rect(i));
        (r.x, r.y + r.h + 2.0)
    }

    /// The search contexts, the current one ticked (IntelliJ's filter).
    fn show_filter(&mut self, tree: &mut WidgetTree) {
        let current = self.shared.borrow().context;
        let entries: Vec<MenuEntry> = CONTEXTS
            .iter()
            .enumerate()
            .map(|(i, (c, title))| checked(*c == current, MenuRow::new(*title, i)).into())
            .collect();
        let at = self.under(tree, NAV_FILTER);
        self.open_menu(tree, Menu::Filter, |tree, chosen| {
            Some(ContextMenu::show(tree, entries, at, chosen))
        });
    }

    /// ⋮: Open in Find Window, the occurrence selections, In Selection.
    fn show_more(&mut self, tree: &mut WidgetTree) {
        let any = !self.matches.is_empty();
        let keys = |k: &str| {
            oxide_ui::kit::Keystroke::parse(k)
                .map(|k| k.display_mac())
                .unwrap_or_default()
        };
        let entries: Vec<MenuEntry> = vec![
            MenuRow::new("Open in Find Window", MORE_FIND_WINDOW)
                .icon(oxide_ui::icons::tool_window_find())
                .enabled(any)
                .into(),
            MenuEntry::Separator,
            MenuRow::new("Add Selection for Next Occurrence", MORE_ADD)
                .keys(keys("ctrl+g"))
                .enabled(any)
                .into(),
            MenuRow::new("Unselect Occurrence", MORE_REMOVE)
                .keys(keys("ctrl+shift+g"))
                .enabled(any)
                .into(),
            MenuRow::new("Select All Occurrences", MORE_SELECT_ALL)
                .keys(keys("ctrl+cmd+g"))
                .enabled(any)
                .into(),
            MenuEntry::Separator,
            checked(
                self.scope.is_some(),
                MenuRow::new("In Selection", MORE_IN_SELECTION),
            )
            .into(),
        ];
        let at = self.under(tree, NAV_MORE);
        self.open_menu(tree, Menu::More, |tree, chosen| {
            Some(ContextMenu::show(tree, entries, at, chosen))
        });
    }
}

/// A menu row ticked when `on`.
fn checked(on: bool, row: MenuRow) -> MenuRow {
    if on {
        row.icon(oxide_ui::icons::actions_checked())
    } else {
        row
    }
}

fn sel_of(r: &Range<usize>) -> Selection {
    Selection {
        anchor: r.start,
        head: r.end,
    }
}

/// ⌃⇧G: the selection last added dropped; the one added before it
/// becomes the primary.
fn remove_occurrence(tree: &mut WidgetTree, editor: WidgetId) {
    let Some(e) = tree.get_mut::<EditorView>(editor) else {
        return;
    };
    let mut sels = e.buffer.selections();
    if sels.len() < 2 {
        return;
    }
    // Added ones go first (`add_occurrence`): the one after it is the
    // newest of the rest.
    sels.remove(0);
    e.set_selections(&sels);
}

/// The matches of `key` in `rope` (chars), in its scope and context, the
/// excluded ones left out; or why the pattern is bad.
fn search(
    rope: &ropey::Rope,
    key: &Searched,
    regions: Option<&Regions>,
) -> Result<Vec<Range<usize>>, String> {
    let mut m = key.query.find_all(&rope.to_string())?;
    if let Some(s) = &key.scope {
        m.retain(|r| r.start >= s.start && r.end <= s.end);
    }
    m.retain(|r| !key.excluded.contains(r));
    if let Some(regions) = regions {
        m.retain(|r| {
            let line = rope.char_to_line(r.start);
            let byte = rope.char_to_byte(r.start) - rope.line_to_byte(line);
            let region = regions
                .get(line)
                .and_then(|spans| spans.iter().find(|(rg, _)| rg.contains(&byte)))
                .map_or(Region::Code, |(_, k)| *k);
            key.context.allows(region)
        });
    }
    Ok(m)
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

    fn at(editor: WidgetId) -> Option<(WidgetId, PathBuf)> {
        Some((editor, PathBuf::from("/p/a.rs")))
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
        find.open(&mut tree, group, Some(editor), Some("foo".into()), false);
        assert_eq!(
            tree.children(group).len(),
            3,
            "the bar sits after the tab bar"
        );
        find.sync(&mut tree, at(editor));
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
        find.sync(&mut tree, at(editor));
        assert_eq!(sel(&mut tree), 2..5, "wraps to the first");
        find.step(false);
        find.sync(&mut tree, at(editor));
        assert_eq!(sel(&mut tree), 14..17, "back to the last");
        // ⌃⌘G in the bar: all three selected, the editor focused.
        find.shared.borrow_mut().requests.push(Request::SelectAll);
        find.sync(&mut tree, at(editor));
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
        assert_eq!(find.sync(&mut tree, at(editor)), Outcome::Closed);
        assert!(!find.is_open());
        assert_eq!(tree.children(group).len(), 2);
    }

    #[test]
    fn replace_one_then_all_in_one_undo_step() {
        let (mut tree, mut find, group, editor) = bar("x1 x2 x3\n");
        find.open(&mut tree, group, Some(editor), None, true);
        {
            let mut sh = find.shared.borrow_mut();
            sh.query = Query {
                text: r"x(\d)".into(),
                regex: true,
                ..Default::default()
            };
            sh.replace = "y$1".into();
        }
        find.sync(&mut tree, at(editor));
        let text =
            |t: &mut WidgetTree| t.get_mut_quiet::<EditorView>(editor).unwrap().buffer.text();
        find.shared.borrow_mut().requests.push(Request::ReplaceOne);
        find.sync(&mut tree, at(editor));
        assert_eq!(text(&mut tree), "y1 x2 x3\n");
        assert_eq!(find.matches.len(), 2);
        find.shared.borrow_mut().requests.push(Request::ReplaceAll);
        find.sync(&mut tree, at(editor));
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

    fn push(find: &Find, r: Request) {
        find.shared.borrow_mut().requests.push(r);
    }

    fn sel(tree: &mut WidgetTree, editor: WidgetId) -> Vec<Range<usize>> {
        tree.get_mut_quiet::<EditorView>(editor)
            .unwrap()
            .buffer
            .selections()
            .iter()
            .map(|s| s.range())
            .collect()
    }

    fn text(tree: &mut WidgetTree, editor: WidgetId) -> String {
        tree.get_mut_quiet::<EditorView>(editor)
            .unwrap()
            .buffer
            .text()
    }

    /// The disclosure shows and hides the replace row; ⌘R shows it, ⌘F
    /// hides it (IntelliJ's).
    #[test]
    fn the_disclosure_toggles_the_replace_row() {
        let (mut tree, mut find, group, editor) = bar("foo\n");
        find.open(&mut tree, group, Some(editor), None, false);
        assert!(!find.replacing(&tree));
        push(&find, Request::ToggleReplace);
        find.sync(&mut tree, at(editor));
        assert!(find.replacing(&tree));
        let chevron = find.bar.as_ref().unwrap().chevron;
        assert_eq!(
            tree.get_mut_quiet::<IconBar>(chevron)
                .unwrap()
                .tooltip_of(0),
            "Hide Replace Field"
        );
        find.open(&mut tree, group, Some(editor), None, false);
        assert!(!find.replacing(&tree), "⌘F: find only");
        find.open(&mut tree, group, Some(editor), None, true);
        assert!(find.replacing(&tree), "⌘R: replace too");
    }

    /// The filter keeps matches in (or out of) comments and strings, as
    /// the classifier marks them.
    #[test]
    fn the_filter_searches_in_or_except_comments() {
        let (mut tree, mut find, group, editor) = bar("foo // foo\nfoo\n");
        find.set_classifier(std::sync::Arc::new(|_: &Path, _: &str| {
            vec![vec![(4..10, Region::Comment)], Vec::new()]
        }));
        find.open(&mut tree, group, Some(editor), Some("foo".into()), false);
        find.sync(&mut tree, at(editor));
        assert_eq!(find.matches.len(), 3);
        find.shared.borrow_mut().context = Context::InComments;
        find.sync(&mut tree, at(editor));
        assert_eq!(find.matches, vec![7..10]);
        find.shared.borrow_mut().context = Context::ExceptComments;
        find.sync(&mut tree, at(editor));
        assert_eq!(find.matches, [0..3, 11..14]);
    }

    /// A selection over several lines opens the bar In Selection: only its
    /// matches count, and Replace All replaces only those; ⋮ turns it off.
    #[test]
    fn in_selection_searches_and_replaces_only_there() {
        let (mut tree, mut find, group, editor) = bar("x\nx\nx\nx\n");
        tree.get_mut_quiet::<EditorView>(editor)
            .unwrap()
            .select_range(2..6);
        find.open(&mut tree, group, Some(editor), Some("x\nx".into()), true);
        assert!(find.scope.is_some(), "In Selection");
        find.shared.borrow_mut().query.text = "x".into();
        find.sync(&mut tree, at(editor));
        assert_eq!(find.matches, [2..3, 4..5]);
        find.shared.borrow_mut().replace = "y".into();
        push(&find, Request::ReplaceAll);
        find.sync(&mut tree, at(editor));
        assert_eq!(text(&mut tree, editor), "x\ny\ny\nx\n");
        push(&find, Request::InSelection);
        find.sync(&mut tree, at(editor));
        assert!(find.scope.is_none());
        assert_eq!(find.matches, [0..1, 6..7], "everywhere again");
    }

    /// Exclude leaves the current match out of the count and of Replace
    /// All, and goes to the next; a new query forgets it.
    #[test]
    fn exclude_skips_a_match_when_replacing() {
        let (mut tree, mut find, group, editor) = bar("a a a\n");
        find.open(&mut tree, group, Some(editor), Some("a".into()), true);
        find.sync(&mut tree, at(editor));
        assert_eq!(find.current, Some(0));
        push(&find, Request::Exclude);
        find.sync(&mut tree, at(editor));
        assert_eq!(find.matches, [2..3, 4..5]);
        assert_eq!(sel(&mut tree, editor), vec![2..3], "on to the next");
        find.shared.borrow_mut().replace = "b".into();
        push(&find, Request::ReplaceAll);
        find.sync(&mut tree, at(editor));
        assert_eq!(text(&mut tree, editor), "a b b\n");
        assert_eq!(find.status.as_deref(), Some("Replaced 2"));
        find.shared.borrow_mut().query.text = "b".into();
        find.sync(&mut tree, at(editor));
        assert!(find.excluded.is_empty());
    }

    /// ⌃G adds the next match as a selection (the new primary), ⌃⇧G takes
    /// the last one added back off.
    #[test]
    fn occurrences_are_added_and_removed() {
        let (mut tree, mut find, group, editor) = bar("ab ab ab\n");
        find.open(&mut tree, group, Some(editor), Some("ab".into()), false);
        find.sync(&mut tree, at(editor));
        assert_eq!(sel(&mut tree, editor), vec![0..2]);
        push(&find, Request::AddOccurrence);
        find.sync(&mut tree, at(editor));
        assert_eq!(sel(&mut tree, editor), [3..5, 0..2]);
        push(&find, Request::AddOccurrence);
        find.sync(&mut tree, at(editor));
        assert_eq!(sel(&mut tree, editor), [6..8, 3..5, 0..2]);
        push(&find, Request::RemoveOccurrence);
        find.sync(&mut tree, at(editor));
        assert_eq!(sel(&mut tree, editor), [3..5, 0..2]);
    }

    /// Open in Find Window gives the file's matches as usages (UTF-16
    /// columns), titled by the query; searching remembers the query, for
    /// Find in Files too.
    #[test]
    fn find_window_and_history() {
        let (mut tree, mut find, group, editor) = bar("é foo\nfoo\n");
        let shared = History::default();
        find.history = shared.clone();
        find.open(&mut tree, group, Some(editor), Some("foo".into()), false);
        find.sync(&mut tree, at(editor));
        push(&find, Request::FindWindow);
        let Outcome::FindWindow(title, usages, search) = find.sync(&mut tree, at(editor)) else {
            panic!("no Find window");
        };
        assert_eq!(title, "foo");
        assert_eq!(search.scope, Scope::CurrentFile);
        let at_ = |u: &Usage| (u.line, u.start, u.end);
        assert_eq!(
            usages.iter().map(at_).collect::<Vec<_>>(),
            [(0, 2, 5), (1, 0, 3)]
        );
        assert_eq!(shared.items(), ["foo"]);
    }

    /// Preserve Case shapes each replacement like what it replaces.
    #[test]
    fn preserve_case_follows_each_match() {
        let (mut tree, mut find, group, editor) = bar("get Get GET\n");
        find.open(&mut tree, group, Some(editor), Some("get".into()), true);
        {
            let mut s = find.shared.borrow_mut();
            s.replace = "fetch".into();
            s.preserve_case = true;
        }
        find.sync(&mut tree, at(editor));
        push(&find, Request::ReplaceAll);
        find.sync(&mut tree, at(editor));
        assert_eq!(text(&mut tree, editor), "fetch Fetch FETCH\n");
    }

    /// A query with a line break (New Line) finds text over two lines.
    #[test]
    fn a_query_over_lines_finds_across_them() {
        let (mut tree, mut find, group, editor) = bar("a\nb\na\nc\n");
        find.open(&mut tree, group, Some(editor), Some("a".into()), false);
        find.shared.borrow_mut().query.text = "a\nb".into();
        find.sync(&mut tree, at(editor));
        assert_eq!(find.matches, vec![0..3]);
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
