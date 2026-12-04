//! Settings ▸ Version Control ▸ Issue Navigation (S24, IntelliJ's page):
//! the project's rules in a list, the one selected edited beside it (its
//! issue id's pattern and its link), Add and Remove, IntelliJ's presets
//! for Jira and YouTrack, and a line to try them on. Changes go to the
//! Settings window's draft (the project's), applied with Apply or OK.

use std::cell::RefCell;
use std::rc::Rc;

use oxide_ui::kit::taffy::{AlignItems, Dimension, FlexDirection, LengthPercentage, Size, Style};
use oxide_ui::kit::widgets::{Button, Label, ListView, Panel, TextField};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::theme;

use crate::issue_links::{self, Rule};
use crate::settings::{Scope, Settings};

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Req {
    Select(usize),
    Add(Rule),
    Remove,
    Pattern(String),
    Link(String),
    Try(String),
}

pub struct IssueLinksPage {
    draft: Rc<RefCell<Settings>>,
    reqs: Rc<RefCell<Vec<Req>>>,
    rules: Rc<RefCell<Vec<Rule>>>,
    selected: Option<usize>,
    list: WidgetId,
    pattern: WidgetId,
    link: WidgetId,
    tried: WidgetId,
    sample: String,
}

fn row(gap: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Row,
        align_items: AlignItems::CENTER,
        gap: Size {
            width: LengthPercentage::length(gap),
            height: LengthPercentage::length(0.0),
        },
        ..Default::default()
    }
}

fn column(gap: f32, width: Option<f32>, height: Option<f32>) -> Style {
    Style {
        flex_direction: FlexDirection::Column,
        gap: Size {
            width: LengthPercentage::length(0.0),
            height: LengthPercentage::length(gap),
        },
        size: Size {
            width: width.map_or(Dimension::auto(), Dimension::length),
            height: height.map_or(Dimension::auto(), Dimension::length),
        },
        flex_shrink: 0.0,
        ..Default::default()
    }
}

/// A rule as its list row shows it.
fn title(r: &Rule) -> String {
    if r.pattern.is_empty() {
        "(new rule)".into()
    } else {
        format!("{}  →  {}", r.pattern, r.link)
    }
}

impl IssueLinksPage {
    pub fn build(tree: &mut WidgetTree, parent: WidgetId, draft: Rc<RefCell<Settings>>) -> Self {
        let reqs: Rc<RefCell<Vec<Req>>> = Rc::default();
        let push = |r: &Rc<RefCell<Vec<Req>>>| {
            let r = r.clone();
            move |q: Req| r.borrow_mut().push(q)
        };
        let rules = Rc::new(RefCell::new(issue_links::rules(&draft.borrow())));
        tree.add_child(
            parent,
            Label::new("Issue ids in commit messages that match a rule's pattern link to its address: $0 is the whole id, $1… its groups. Web addresses always link, and #123 does with a GitHub remote.")
                .color(theme::UI_TEXT_MUTED),
        );
        let body = tree.add_child(parent, Panel::new(row(16.0)));
        let left = tree.add_child(body, Panel::new(column(6.0, Some(300.0), None)));
        let host = tree.add_child(left, Panel::new(column(0.0, Some(300.0), Some(220.0))));
        let s = rules.clone();
        let p = push(&reqs);
        let n = rules.borrow().len();
        let list = tree.add_child(
            host,
            ListView::new(n, move |i| s.borrow().get(i).map(title).unwrap_or_default())
                .labeled("Issue navigation rules")
                .on_select(move |_, i| p(Req::Select(i))),
        );
        let buttons = tree.add_child(left, Panel::new(row(8.0)));
        for (t, req) in [
            ("Add", Req::Add(Rule::default())),
            ("Remove", Req::Remove),
            (
                "Add Jira Pattern",
                Req::Add(issue_links::jira("your-company.atlassian.net")),
            ),
            (
                "Add YouTrack Pattern",
                Req::Add(issue_links::youtrack("youtrack.your-company.com")),
            ),
        ] {
            let p = push(&reqs);
            tree.add_child(buttons, Button::new(t).on_click(move |_| p(req.clone())));
        }
        let right = tree.add_child(body, Panel::new(column(6.0, Some(420.0), None)));
        tree.add_child(
            right,
            Label::new("Issue ID (a regular expression)").color(theme::UI_TEXT_MUTED),
        );
        let p = push(&reqs);
        let pattern = tree.add_child(
            right,
            TextField::new(r"[A-Z]+-\d+")
                .width(420.0)
                .on_change(move |_, t| p(Req::Pattern(t.to_string()))),
        );
        tree.add_child(right, Label::new("Issue link").color(theme::UI_TEXT_MUTED));
        let p = push(&reqs);
        let link = tree.add_child(
            right,
            TextField::new("https://tracker.example.com/issue/$0")
                .width(420.0)
                .on_change(move |_, t| p(Req::Link(t.to_string()))),
        );
        tree.add_child(
            right,
            Label::new("Try it on a commit message").color(theme::UI_TEXT_MUTED),
        );
        let p = push(&reqs);
        tree.add_child(
            right,
            TextField::new("Fix ABC-123: the crash")
                .width(420.0)
                .on_change(move |_, t| p(Req::Try(t.to_string()))),
        );
        let tried = tree.add_child(right, Label::new("").color(theme::UI_TEXT_SECONDARY));
        let mut page = Self {
            draft,
            reqs,
            rules,
            selected: None,
            list,
            pattern,
            link,
            tried,
            sample: String::new(),
        };
        if n > 0 {
            page.handle(tree, Req::Select(0));
        }
        page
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
            Req::Select(i) => {
                let Some(rule) = self.rules.borrow().get(i).cloned() else {
                    return;
                };
                self.selected = Some(i);
                for (f, t) in [(self.pattern, rule.pattern), (self.link, rule.link)] {
                    if let Some(f) = tree.get_mut::<TextField>(f) {
                        f.set_text(t);
                    }
                }
                if let Some(l) = tree.get_mut::<ListView>(self.list) {
                    l.selected = Some(i);
                    l.refresh();
                }
            }
            Req::Add(rule) => {
                self.rules.borrow_mut().push(rule);
                let i = self.rules.borrow().len() - 1;
                self.save(tree);
                self.handle(tree, Req::Select(i));
            }
            Req::Remove => {
                let Some(i) = self.selected.take() else {
                    return;
                };
                if i < self.rules.borrow().len() {
                    self.rules.borrow_mut().remove(i);
                }
                self.save(tree);
                for f in [self.pattern, self.link] {
                    if let Some(f) = tree.get_mut::<TextField>(f) {
                        f.set_text("");
                    }
                }
            }
            Req::Pattern(t) => {
                let Some(i) = self.selected else { return };
                self.rules.borrow_mut()[i].pattern = t;
                self.save(tree);
            }
            Req::Link(t) => {
                let Some(i) = self.selected else { return };
                self.rules.borrow_mut()[i].link = t;
                self.save(tree);
            }
            Req::Try(t) => {
                self.sample = t;
                self.show_tried(tree);
            }
        }
    }

    /// The sample's links, as the rules find them.
    fn show_tried(&self, tree: &mut WidgetTree) {
        let rules = self.rules.borrow();
        let bad: Vec<&str> = rules
            .iter()
            .filter(|r| !r.pattern.is_empty() && regex::Regex::new(&r.pattern).is_err())
            .map(|r| r.pattern.as_str())
            .collect();
        let linker = issue_links::Linker::new(&rules, None);
        let found: Vec<String> = linker
            .links(&self.sample)
            .into_iter()
            .map(|(r, url)| format!("{} → {url}", &self.sample[r]))
            .collect();
        let mut text = if self.sample.is_empty() {
            String::new()
        } else if found.is_empty() {
            "No links".to_string()
        } else {
            found.join("\n")
        };
        if !bad.is_empty() {
            text.push_str(&format!("\nNot a regular expression: {}", bad.join(", ")));
        }
        if let Some(l) = tree.get_mut::<Label>(self.tried) {
            l.set_text(text.trim().to_string());
        }
    }

    /// The draft gets the rules (the project's); the list shows them.
    fn save(&self, tree: &mut WidgetTree) {
        let list = self.rules.borrow().clone();
        self.draft.borrow_mut().set(
            issue_links::KEY,
            (!list.is_empty()).then(|| issue_links::stored(&list)),
            Scope::Project,
        );
        if let Some(l) = tree.get_mut::<ListView>(self.list) {
            l.set_rows(list.len());
            l.refresh();
        }
        self.show_tried(tree);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_edits_rules() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        let mut defs = crate::settings::platform();
        defs.extend(issue_links::settings());
        let draft = Rc::new(RefCell::new(Settings::new(defs)));
        let mut page = IssueLinksPage::build(&mut tree, root, draft.clone());
        page.handle(&mut tree, Req::Add(Rule::default()));
        page.handle(&mut tree, Req::Pattern(r"OX-(\d+)".into()));
        page.handle(&mut tree, Req::Link("https://t.example.com/$1".into()));
        page.handle(&mut tree, Req::Add(issue_links::jira("acme.atlassian.net")));
        assert_eq!(
            issue_links::rules(&draft.borrow()),
            [
                Rule {
                    pattern: r"OX-(\d+)".into(),
                    link: "https://t.example.com/$1".into()
                },
                issue_links::jira("acme.atlassian.net"),
            ]
        );
        page.handle(&mut tree, Req::Try("Fix OX-9".into()));
        let tried = tree
            .get_mut_quiet::<Label>(page.tried)
            .unwrap()
            .text()
            .to_string();
        assert_eq!(tried, "OX-9 → https://t.example.com/9");
        page.handle(&mut tree, Req::Remove);
        assert_eq!(issue_links::rules(&draft.borrow()).len(), 1);
    }
}
