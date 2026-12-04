//! Settings ▸ Editor ▸ Intentions (S23), IntelliJ's page: every intention
//! the languages describe, by language, each with a checkbox (a
//! language's turns all of its on or off), searchable; the selected one's
//! description and example beside the list. Actions turned off from
//! ⌥Enter that no language describes (a server's, by title) are listed
//! too, to turn on again. What's off is the setting `intentions.disabled`
//! (ids, or `title:` and a title), changed in the Settings window's draft
//! and applied with Apply or OK; ⌥Enter leaves those out.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use oxide_render::SpanStyle;
use oxide_ui::kit::taffy::{Dimension, FlexDirection, LengthPercentage, Size, Style};
use oxide_ui::kit::widgets::{DocPopup, ListView, Panel, SearchField, StyledRow};
use oxide_ui::kit::{WidgetId, WidgetTree};
use serde_json::Value;

use crate::language::IntentionInfo;
use crate::settings::Settings;

/// The page's place in Settings.
pub const PAGE: &str = "Editor/Intentions";

/// What's turned off: each `language:id`, or `language:title:` and a
/// server action's title.
pub const DISABLED_KEY: &str = "intentions.disabled";

/// What turns intention `id` of `language` (its name) off.
pub fn key(language: &str, id: &str) -> String {
    format!("{language}:{id}")
}

/// The group of actions turned off by title.
const BY_TITLE: &str = "Turned off from ⌥⏎";

/// What's turned off in `settings`.
pub fn disabled(settings: &Settings) -> BTreeSet<String> {
    settings
        .global_value(DISABLED_KEY)
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Write `off` to `settings`.
pub fn set_disabled(settings: &mut Settings, off: &BTreeSet<String>) {
    settings.set_global_value(
        DISABLED_KEY,
        (!off.is_empty()).then(|| Value::Array(off.iter().cloned().map(Value::from).collect())),
    );
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Req {
    Filter(String),
    Select(usize),
    Check(usize),
}

/// A row: a language (its name), or an intention (its index in `items`).
#[derive(Clone, Debug, PartialEq)]
enum Row {
    Group(String),
    Item(usize),
}

struct Shown {
    items: Vec<IntentionInfo>,
    /// What turns each item off.
    keys: Vec<String>,
    off: BTreeSet<String>,
    rows: Vec<Row>,
}

impl Shown {
    /// The rows for `query` (by title, id, language or description): each
    /// language with intentions matching, then those.
    fn rows_for(&mut self, query: &str) {
        let q = query.trim().to_lowercase();
        let hit = |i: &IntentionInfo| {
            q.is_empty()
                || [&i.title, &i.id, &i.language, &i.description]
                    .iter()
                    .any(|t| t.to_lowercase().contains(&q))
        };
        let mut rows = Vec::new();
        let mut last: Option<&str> = None;
        for (k, i) in self.items.iter().enumerate() {
            if !hit(i) {
                continue;
            }
            if last != Some(i.language.as_str()) {
                rows.push(Row::Group(i.language.clone()));
                last = Some(i.language.as_str());
            }
            rows.push(Row::Item(k));
        }
        self.rows = rows;
    }

    fn group_items(&self, language: &str) -> Vec<usize> {
        self.items
            .iter()
            .enumerate()
            .filter(|(_, i)| i.language == language)
            .map(|(k, _)| k)
            .collect()
    }

    fn row(&self, r: usize) -> StyledRow {
        match self.rows.get(r) {
            Some(Row::Group(language)) => {
                let items = self.group_items(language);
                let on = items
                    .iter()
                    .filter(|&&k| !self.off.contains(&self.keys[k]))
                    .count();
                let bold = SpanStyle {
                    bold: true,
                    color: oxide_ui::theme::TEXT.get(),
                    ..Default::default()
                };
                StyledRow {
                    text: language.clone(),
                    spans: vec![(0..language.len(), bold)],
                    indent: 0.0,
                    check: Some(on > 0),
                    mixed: on > 0 && on < items.len(),
                }
            }
            Some(Row::Item(k)) => {
                let i = &self.items[*k];
                StyledRow {
                    text: i.title.clone(),
                    spans: Vec::new(),
                    indent: 18.0,
                    check: Some(!self.off.contains(&self.keys[*k])),
                    mixed: false,
                }
            }
            None => StyledRow::default(),
        }
    }
}

pub struct IntentionsPage {
    draft: Rc<RefCell<Settings>>,
    reqs: Rc<RefCell<Vec<Req>>>,
    shown: Rc<RefCell<Shown>>,
    list: WidgetId,
    doc: WidgetId,
    selected: Option<usize>,
    /// Colours the examples' code.
    styler: Option<oxide_ui::kit::widgets::CodeStyler>,
}

impl IntentionsPage {
    /// The page in `parent`, for the languages' `catalogue`.
    pub fn build(
        tree: &mut WidgetTree,
        parent: WidgetId,
        draft: Rc<RefCell<Settings>>,
        mut catalogue: Vec<IntentionInfo>,
        styler: Option<oxide_ui::kit::widgets::CodeStyler>,
    ) -> Self {
        let off = disabled(&draft.borrow());
        // Those turned off that no language describes: by title.
        let described: BTreeSet<String> =
            catalogue.iter().map(|i| key(&i.language, &i.id)).collect();
        for k in &off {
            if !described.contains(k) {
                let (language, rest) = k.split_once(':').unwrap_or(("", k));
                let title = rest.strip_prefix("title:").unwrap_or(rest);
                catalogue.push(IntentionInfo {
                    // The whole key: what turns it on again.
                    id: k.clone(),
                    title: format!("{title} ({language})"),
                    description: "Turned off from Show Context Actions (⌥⏎). Its language doesn't describe it; it's left out by its title, or by its server's id for it.".into(),
                    language: BY_TITLE.into(),
                    ..Default::default()
                });
            }
        }
        // By language, then title; the by-title group last.
        catalogue.sort_by(|a, b| {
            (a.language == BY_TITLE, &a.language, &a.title).cmp(&(
                b.language == BY_TITLE,
                &b.language,
                &b.title,
            ))
        });
        let keys = catalogue
            .iter()
            .map(|i| {
                if i.language == BY_TITLE {
                    i.id.clone()
                } else {
                    key(&i.language, &i.id)
                }
            })
            .collect();
        let mut shown = Shown {
            items: catalogue,
            keys,
            off,
            rows: Vec::new(),
        };
        shown.rows_for("");
        let shown = Rc::new(RefCell::new(shown));
        let reqs: Rc<RefCell<Vec<Req>>> = Rc::default();
        let r = reqs.clone();
        tree.add_child(
            parent,
            SearchField::new("Search intentions")
                .small()
                .on_change(move |_, t| r.borrow_mut().push(Req::Filter(t.to_string()))),
        );
        let body = tree.add_child(
            parent,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                gap: Size {
                    width: LengthPercentage::length(12.0),
                    height: LengthPercentage::length(0.0),
                },
                size: Size {
                    width: Dimension::percent(1.0),
                    height: Dimension::length(470.0),
                },
                flex_shrink: 0.0,
                ..Default::default()
            }),
        );
        let host = tree.add_child(
            body,
            Panel::new(Style {
                flex_direction: FlexDirection::Column,
                size: Size {
                    width: Dimension::length(300.0),
                    height: Dimension::percent(1.0),
                },
                flex_shrink: 0.0,
                ..Default::default()
            }),
        );
        let n = shown.borrow().rows.len();
        let s = shown.clone();
        let (sel, chk) = (reqs.clone(), reqs.clone());
        let list = tree.add_child(
            host,
            ListView::styled(n, move |i| s.borrow().row(i))
                .labeled("Intentions")
                .on_select(move |_, i| sel.borrow_mut().push(Req::Select(i)))
                .on_check(move |_, i| chk.borrow_mut().push(Req::Check(i))),
        );
        let (scroll, page) = oxide_ui::kit::widgets::scroll_view(
            tree,
            body,
            Style {
                padding: oxide_ui::kit::taffy::Rect {
                    left: LengthPercentage::length(4.0),
                    right: LengthPercentage::length(4.0),
                    top: LengthPercentage::length(0.0),
                    bottom: LengthPercentage::length(0.0),
                },
                ..Default::default()
            },
        );
        let _ = scroll;
        let doc = tree.add_child(
            page,
            DocPopup::embedded("*Select an intention to see what it does.*", None),
        );
        Self {
            draft,
            reqs,
            shown,
            list,
            doc,
            selected: None,
            styler,
        }
    }

    /// Each frame while it shows: what its controls asked.
    pub fn sync(&mut self, tree: &mut WidgetTree) {
        let reqs: Vec<Req> = self.reqs.borrow_mut().drain(..).collect();
        for r in reqs {
            self.handle(tree, r);
        }
    }

    pub(crate) fn handle(&mut self, tree: &mut WidgetTree, r: Req) {
        match r {
            Req::Filter(q) => {
                self.shown.borrow_mut().rows_for(&q);
                self.selected = None;
                let n = self.shown.borrow().rows.len();
                if let Some(l) = tree.get_mut::<ListView>(self.list) {
                    l.set_rows(n);
                }
            }
            Req::Select(i) => {
                self.selected = Some(i);
                let md = self.description(i);
                if let Some(d) = tree.get_mut::<DocPopup>(self.doc) {
                    d.set_markdown(&md, self.styler.as_ref());
                }
                tree.set_needs_layout();
            }
            Req::Check(i) => {
                {
                    let mut s = self.shown.borrow_mut();
                    let ids: Vec<String> = match s.rows.get(i).cloned() {
                        Some(Row::Item(k)) => vec![s.keys[k].clone()],
                        Some(Row::Group(language)) => s
                            .group_items(&language)
                            .into_iter()
                            .map(|k| s.keys[k].clone())
                            .collect(),
                        None => return,
                    };
                    // A group: all on, unless all are on already.
                    let all_on = ids.iter().all(|id| !s.off.contains(id));
                    for id in ids {
                        if all_on {
                            s.off.insert(id);
                        } else {
                            s.off.remove(&id);
                        }
                    }
                    set_disabled(&mut self.draft.borrow_mut(), &s.off);
                }
                if let Some(l) = tree.get_mut::<ListView>(self.list) {
                    l.refresh();
                }
            }
        }
    }

    /// Row `i`'s description, as Markdown: an intention's title, what it
    /// does and its example; a language's count.
    fn description(&self, i: usize) -> String {
        let s = self.shown.borrow();
        match s.rows.get(i) {
            Some(Row::Group(language)) => {
                let n = s.group_items(language).len();
                format!("**{language}**\n\n{n} intentions. Its checkbox turns them all on or off.")
            }
            Some(Row::Item(k)) => {
                let it = &s.items[*k];
                let mut md = format!("**{}**\n\n{}", it.title, it.description);
                let fence = it.language.to_lowercase();
                if !it.before.is_empty() {
                    md.push_str(&format!("\n\nBefore:\n\n```{fence}\n{}\n```", it.before));
                }
                if !it.after.is_empty() {
                    md.push_str(&format!("\n\nAfter:\n\n```{fence}\n{}\n```", it.after));
                }
                md
            }
            None => String::new(),
        }
    }

    /// The rows as shown: text and checked (tests).
    #[cfg(test)]
    pub(crate) fn rows(&self) -> Vec<(String, Option<bool>, bool)> {
        let s = self.shown.borrow();
        (0..s.rows.len())
            .map(|i| {
                let r = s.row(i);
                (r.text, r.check, r.mixed)
            })
            .collect()
    }

    /// The description pane's text (tests).
    #[cfg(test)]
    pub(crate) fn shown_description(&self, tree: &mut WidgetTree) -> String {
        tree.get_mut_quiet::<DocPopup>(self.doc)
            .map(|d| d.plain_text())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(language: &str, id: &str, title: &str) -> IntentionInfo {
        IntentionInfo {
            id: id.into(),
            title: title.into(),
            description: format!("Does {title}."),
            before: "a".into(),
            after: "b".into(),
            language: language.into(),
        }
    }

    #[test]
    fn the_page_lists_describes_and_turns_off() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        let draft = Rc::new(RefCell::new(Settings::new(crate::settings::platform())));
        set_disabled(
            &mut draft.borrow_mut(),
            &["Rust:title:Import `x`".to_string()].into_iter().collect(),
        );
        let mut page = IntentionsPage::build(
            &mut tree,
            root,
            draft.clone(),
            vec![
                info("Rust", "add_explicit_type", "Add explicit type"),
                info("Python", "to-fstring", "Convert to f-string"),
                info("Rust", "flip_comma", "Flip comma"),
            ],
            None,
        );
        let rows =
            |p: &IntentionsPage| -> Vec<String> { p.rows().into_iter().map(|r| r.0).collect() };
        assert_eq!(
            rows(&page),
            [
                "Python",
                "Convert to f-string",
                "Rust",
                "Add explicit type",
                "Flip comma",
                BY_TITLE,
                "Import `x` (Rust)"
            ]
        );
        // Described.
        page.handle(&mut tree, Req::Select(3));
        let d = page.shown_description(&mut tree);
        assert!(
            d.contains("Does Add explicit type.") && d.contains("Before"),
            "{d}"
        );
        // One off: the group mixed; written to the draft.
        page.handle(&mut tree, Req::Check(4));
        assert_eq!(page.rows()[2], ("Rust".into(), Some(true), true));
        assert!(disabled(&draft.borrow()).contains("Rust:flip_comma"));
        // The group: all on (it was mixed), then all off.
        page.handle(&mut tree, Req::Check(2));
        assert_eq!(page.rows()[2], ("Rust".into(), Some(true), false));
        page.handle(&mut tree, Req::Check(2));
        assert_eq!(page.rows()[2], ("Rust".into(), Some(false), false));
        // The by-title one turned on again.
        page.handle(&mut tree, Req::Check(6));
        let off = disabled(&draft.borrow());
        assert!(!off.contains("Rust:title:Import `x`"));
        assert!(off.contains("Rust:add_explicit_type") && off.contains("Rust:flip_comma"));
        // Search.
        page.handle(&mut tree, Req::Filter("f-str".into()));
        assert_eq!(rows(&page), ["Python", "Convert to f-string"]);
    }
}
