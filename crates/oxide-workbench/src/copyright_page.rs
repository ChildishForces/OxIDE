//! Settings ▸ Editor ▸ Copyright (S23), IntelliJ's pages in one: the
//! project's default profile, whether new files get it, block or line
//! comments, and the profiles (every project's), each a name and a
//! notice. Changes go to the Settings window's draft, applied with Apply
//! or OK.

use std::cell::RefCell;
use std::rc::Rc;

use oxide_ui::kit::taffy::{AlignItems, Dimension, FlexDirection, LengthPercentage, Size, Style};
use oxide_ui::kit::widgets::{Button, Label, ListView, Panel, PopUpButton, TextField, Toggle};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::theme;
use serde_json::Value;

use crate::copyright::{self, Profile};
use crate::settings::{Scope, Settings};

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Req {
    Default(usize),
    Option(&'static str, bool),
    Select(usize),
    Add,
    Remove,
    Name(String),
    Notice(String),
}

pub struct CopyrightPage {
    draft: Rc<RefCell<Settings>>,
    reqs: Rc<RefCell<Vec<Req>>>,
    profiles: Rc<RefCell<Vec<Profile>>>,
    selected: Option<usize>,
    list: WidgetId,
    default: WidgetId,
    name: WidgetId,
    notice: WidgetId,
    new_files: WidgetId,
    /// Where the project's choices go: the page's Global / This project.
    scope: Scope,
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

/// The default profile's choices: none, then each profile.
fn choices(profiles: &[Profile]) -> Vec<String> {
    let mut v = vec!["No copyright".to_string()];
    v.extend(profiles.iter().map(|p| p.name.clone()));
    v
}

impl CopyrightPage {
    pub fn build(tree: &mut WidgetTree, parent: WidgetId, draft: Rc<RefCell<Settings>>) -> Self {
        let reqs: Rc<RefCell<Vec<Req>>> = Rc::default();
        let push = |r: &Rc<RefCell<Vec<Req>>>| {
            let r = r.clone();
            move |q: Req| r.borrow_mut().push(q)
        };
        let profiles = Rc::new(RefCell::new(copyright::profiles(&draft.borrow())));
        let (chosen, new_files, block) = {
            let d = draft.borrow();
            let name = d.text(copyright::DEFAULT_KEY);
            let i = profiles
                .borrow()
                .iter()
                .position(|p| p.name == name)
                .map_or(0, |i| i + 1);
            (
                i,
                d.bool(copyright::NEW_FILES_KEY),
                d.bool(copyright::BLOCK_KEY),
            )
        };
        let top = tree.add_child(parent, Panel::new(row(8.0)));
        tree.add_child(top, Label::new("Default project copyright:"));
        let p = push(&reqs);
        let default = tree.add_child(
            top,
            PopUpButton::new(choices(&profiles.borrow()), chosen)
                .width(240.0)
                .on_change(move |_, i| p(Req::Default(i))),
        );
        let mut toggles = Vec::new();
        for (key, title, on) in [
            (
                copyright::NEW_FILES_KEY,
                "Add the copyright notice to new files",
                new_files,
            ),
            (
                copyright::BLOCK_KEY,
                "Use block comments where the language has them",
                block,
            ),
        ] {
            let p = push(&reqs);
            toggles.push(tree.add_child(
                parent,
                Toggle::new(title, on).on_change(move |_, v| p(Req::Option(key, v))),
            ));
        }
        tree.add_child(
            parent,
            Label::new("The profiles are yours, for every project; the default above follows Global or This project.")
                .color(theme::UI_TEXT_MUTED),
        );
        tree.add_child(parent, Label::new("Copyright profiles").bold());
        let body = tree.add_child(parent, Panel::new(row(16.0)));
        let left = tree.add_child(body, Panel::new(column(6.0, Some(220.0), None)));
        let host = tree.add_child(left, Panel::new(column(0.0, Some(220.0), Some(240.0))));
        let s = profiles.clone();
        let p = push(&reqs);
        let n = profiles.borrow().len();
        let list = tree.add_child(
            host,
            ListView::new(n, move |i| {
                s.borrow()
                    .get(i)
                    .map(|p| p.name.clone())
                    .unwrap_or_default()
            })
            .labeled("Copyright profiles")
            .on_select(move |_, i| p(Req::Select(i))),
        );
        let buttons = tree.add_child(left, Panel::new(row(8.0)));
        for (title, req) in [("Add", Req::Add), ("Remove", Req::Remove)] {
            let p = push(&reqs);
            tree.add_child(
                buttons,
                Button::new(title).on_click(move |_| p(req.clone())),
            );
        }
        let right = tree.add_child(body, Panel::new(column(6.0, Some(420.0), None)));
        tree.add_child(right, Label::new("Name").color(theme::UI_TEXT_MUTED));
        let p = push(&reqs);
        let name = tree.add_child(
            right,
            TextField::new("Profile name")
                .width(420.0)
                .on_change(move |_, t| p(Req::Name(t.to_string()))),
        );
        tree.add_child(
            right,
            Label::new("Copyright notice").color(theme::UI_TEXT_MUTED),
        );
        let p = push(&reqs);
        let notice = tree.add_child(
            right,
            TextField::new("The notice")
                .width(420.0)
                .max_lines(10)
                .on_change(move |_, t| p(Req::Notice(t.to_string()))),
        );
        tree.add_child(
            right,
            Label::new(
                "Variables: $today.year, $today.month, $today.day, $today, $file.fileName, $project.name, $username",
            )
            .color(theme::UI_TEXT_MUTED),
        );
        let mut page = Self {
            draft,
            reqs,
            profiles,
            selected: None,
            list,
            default,
            name,
            notice,
            new_files: toggles[0],
            scope: Scope::Global,
        };
        if n > 0 {
            page.handle(tree, Req::Select(0));
        }
        page
    }

    /// The page's scope switch: the default and new files shown as that
    /// scope has them, and written there.
    pub fn set_scope(&mut self, tree: &mut WidgetTree, scope: Scope) {
        if scope == self.scope {
            return;
        }
        self.scope = scope;
        let (name, on) = {
            let d = self.draft.borrow();
            let get = |k: &str| d.get_in(k, scope).unwrap_or_else(|| d.get(k));
            (
                get(copyright::DEFAULT_KEY)
                    .as_str()
                    .unwrap_or("")
                    .to_string(),
                get(copyright::NEW_FILES_KEY).as_bool().unwrap_or(true),
            )
        };
        let at = self
            .profiles
            .borrow()
            .iter()
            .position(|p| p.name == name)
            .map_or(0, |i| i + 1);
        if let Some(b) = tree.get_mut::<PopUpButton>(self.default) {
            b.set_selected(at);
        }
        if let Some(t) = tree.get_mut::<Toggle>(self.new_files) {
            t.set_on(on);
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
            Req::Default(i) => {
                let name = if i == 0 {
                    None
                } else {
                    self.profiles
                        .borrow()
                        .get(i - 1)
                        .map(|p| Value::from(p.name.clone()))
                };
                self.draft
                    .borrow_mut()
                    .set(copyright::DEFAULT_KEY, name, self.scope);
            }
            Req::Option(key, on) => {
                let scope = if key == copyright::BLOCK_KEY {
                    Scope::Global
                } else {
                    self.scope
                };
                self.draft
                    .borrow_mut()
                    .set(key, Some(Value::Bool(on)), scope);
            }
            Req::Select(i) => {
                let Some(p) = self.profiles.borrow().get(i).cloned() else {
                    return;
                };
                self.selected = Some(i);
                if let Some(f) = tree.get_mut::<TextField>(self.name) {
                    f.set_text(p.name);
                }
                if let Some(f) = tree.get_mut::<TextField>(self.notice) {
                    f.set_text(p.notice);
                }
                if let Some(l) = tree.get_mut::<ListView>(self.list) {
                    l.selected = Some(i);
                    l.refresh();
                }
            }
            Req::Add => {
                let name = {
                    let list = self.profiles.borrow();
                    let mut n = 1;
                    loop {
                        let name = if n == 1 {
                            "Copyright".to_string()
                        } else {
                            format!("Copyright {n}")
                        };
                        if !list.iter().any(|p| p.name == name) {
                            break name;
                        }
                        n += 1;
                    }
                };
                self.profiles.borrow_mut().push(Profile {
                    name,
                    notice: copyright::SAMPLE.into(),
                });
                let i = self.profiles.borrow().len() - 1;
                self.save(tree);
                self.handle(tree, Req::Select(i));
                // The first: the project's default.
                if i == 0 {
                    self.handle(tree, Req::Default(1));
                    if let Some(b) = tree.get_mut::<PopUpButton>(self.default) {
                        b.set_selected(1);
                    }
                }
            }
            Req::Remove => {
                let Some(i) = self.selected.take() else {
                    return;
                };
                if i < self.profiles.borrow().len() {
                    let gone = self.profiles.borrow_mut().remove(i);
                    if self.draft.borrow().text(copyright::DEFAULT_KEY) == gone.name {
                        self.handle(tree, Req::Default(0));
                    }
                }
                self.save(tree);
                for f in [self.name, self.notice] {
                    if let Some(f) = tree.get_mut::<TextField>(f) {
                        f.set_text("");
                    }
                }
            }
            Req::Name(n) => {
                let Some(i) = self.selected else { return };
                let n = n.trim().to_string();
                if n.is_empty()
                    || self
                        .profiles
                        .borrow()
                        .iter()
                        .enumerate()
                        .any(|(k, p)| k != i && p.name == n)
                {
                    return;
                }
                let old = std::mem::replace(&mut self.profiles.borrow_mut()[i].name, n.clone());
                // The default follows the rename, in each scope it's set.
                for scope in [Scope::Global, Scope::Project] {
                    let was = self.draft.borrow().get_in(copyright::DEFAULT_KEY, scope);
                    if was.as_ref().and_then(|v| v.as_str()) == Some(old.as_str()) {
                        self.draft.borrow_mut().set(
                            copyright::DEFAULT_KEY,
                            Some(Value::from(n.clone())),
                            scope,
                        );
                    }
                }
                self.save(tree);
            }
            Req::Notice(t) => {
                let Some(i) = self.selected else { return };
                self.profiles.borrow_mut()[i].notice = t;
                self.save(tree);
            }
        }
    }

    /// The draft gets the profiles; the list and the default's choices
    /// show them.
    fn save(&self, tree: &mut WidgetTree) {
        let list = self.profiles.borrow().clone();
        copyright::set_profiles(&mut self.draft.borrow_mut(), &list);
        if let Some(l) = tree.get_mut::<ListView>(self.list) {
            l.set_rows(list.len());
            l.refresh();
        }
        let name = self.draft.borrow().text(copyright::DEFAULT_KEY);
        let at = list
            .iter()
            .position(|p| p.name == name)
            .map_or(0, |i| i + 1);
        if let Some(b) = tree.get_mut::<PopUpButton>(self.default) {
            b.set_options(choices(&list));
            b.set_selected(at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_edits_profiles_and_the_default() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        let mut defs = crate::settings::platform();
        defs.extend(copyright::settings());
        let draft = Rc::new(RefCell::new(Settings::new(defs)));
        let mut page = CopyrightPage::build(&mut tree, root, draft.clone());
        page.handle(&mut tree, Req::Add);
        page.handle(&mut tree, Req::Notice("(c) $today.year Acme".into()));
        page.handle(&mut tree, Req::Name("Acme".into()));
        page.handle(&mut tree, Req::Add);
        {
            let d = draft.borrow();
            let list = copyright::profiles(&d);
            assert_eq!(list.len(), 2);
            assert_eq!(list[0].notice, "(c) $today.year Acme");
            assert_eq!(
                d.text(copyright::DEFAULT_KEY),
                "Acme",
                "the first is the default"
            );
            assert_eq!(
                copyright::default_profile(&d).map(|p| p.name),
                Some("Acme".into())
            );
        }
        page.handle(&mut tree, Req::Default(2));
        assert_eq!(draft.borrow().text(copyright::DEFAULT_KEY), "Copyright");
        page.handle(&mut tree, Req::Select(1));
        page.handle(&mut tree, Req::Remove);
        assert_eq!(
            draft.borrow().text(copyright::DEFAULT_KEY),
            "",
            "its default gone"
        );
        page.handle(&mut tree, Req::Option(copyright::NEW_FILES_KEY, false));
        assert!(!draft.borrow().bool(copyright::NEW_FILES_KEY));
    }
}
