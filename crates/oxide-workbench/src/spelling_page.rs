//! Settings ▸ Editor ▸ Natural Languages ▸ Spelling (D-726), IntelliJ's
//! page: the accepted words (the application's and the project's, which
//! is shared in `.oxide/dictionary.txt`), the custom dictionaries (plain
//! word lists, or Hunspell `.dic` files with their `.aff` beside them),
//! and the Typo inspection's options. Changes go to the Settings window's
//! draft, applied with Apply or OK.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use oxide_ui::kit::taffy::{AlignItems, Dimension, FlexDirection, LengthPercentage, Size, Style};
use oxide_ui::kit::widgets::{Button, Label, ListView, Panel, TextField, Toggle};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::theme;
use serde_json::Value;

use crate::settings::{Scope, Settings};
use crate::spell;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Req {
    Word(String),
    Add(bool),
    Select(bool, usize),
    Remove(bool),
    SelectDictionary(usize),
    AddDictionary,
    RemoveDictionary,
    Option(&'static str, bool),
}

#[derive(Default)]
struct Shown {
    application: Vec<String>,
    project: Vec<String>,
    dictionaries: Vec<String>,
}

pub struct SpellingPage {
    draft: Rc<RefCell<Settings>>,
    reqs: Rc<RefCell<Vec<Req>>>,
    shown: Rc<RefCell<Shown>>,
    word: String,
    field: WidgetId,
    lists: [WidgetId; 2],
    dictionaries: WidgetId,
    selected: [Option<usize>; 2],
    selected_dictionary: Option<usize>,
    chosen: Rc<RefCell<Vec<PathBuf>>>,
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

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

impl SpellingPage {
    pub fn build(tree: &mut WidgetTree, parent: WidgetId, draft: Rc<RefCell<Settings>>) -> Self {
        let reqs: Rc<RefCell<Vec<Req>>> = Rc::default();
        let push = |r: &Rc<RefCell<Vec<Req>>>| {
            let r = r.clone();
            move |q: Req| r.borrow_mut().push(q)
        };
        let shown = {
            let d = draft.borrow();
            Shown {
                application: strings(&d.global_value(spell::WORDS_KEY)),
                project: spell::project_words(&d.text(spell::PROJECT_KEY)).collect(),
                dictionaries: strings(&d.global_value(spell::DICTIONARIES_KEY)),
            }
        };
        let shown = Rc::new(RefCell::new(shown));
        tree.add_child(parent, Label::new("Accepted words").bold());
        let add = tree.add_child(parent, Panel::new(row(8.0)));
        let p = push(&reqs);
        let field = tree.add_child(
            add,
            TextField::new("Word").on_change(move |_, t| p(Req::Word(t.to_string()))),
        );
        for (title, project) in [("Add to Application", false), ("Add to Project", true)] {
            let p = push(&reqs);
            tree.add_child(
                add,
                Button::new(title).on_click(move |_| p(Req::Add(project))),
            );
        }
        let lists_row = tree.add_child(parent, Panel::new(row(16.0)));
        let mut lists = [field; 2];
        for (k, (title, project)) in [
            ("Application-level", false),
            ("Project-level (shared)", true),
        ]
        .into_iter()
        .enumerate()
        {
            let col = tree.add_child(lists_row, Panel::new(column(6.0, Some(260.0), None)));
            tree.add_child(col, Label::new(title).color(theme::UI_TEXT_MUTED));
            let host = tree.add_child(col, Panel::new(column(0.0, Some(260.0), Some(160.0))));
            let s = shown.clone();
            let p = push(&reqs);
            let n = if project {
                s.borrow().project.len()
            } else {
                s.borrow().application.len()
            };
            lists[k] = tree.add_child(
                host,
                ListView::new(n, move |i| {
                    let s = s.borrow();
                    let l = if project { &s.project } else { &s.application };
                    l.get(i).cloned().unwrap_or_default()
                })
                .labeled(title)
                .on_select(move |_, i| p(Req::Select(project, i))),
            );
            let p = push(&reqs);
            tree.add_child(
                col,
                Button::new("Remove").on_click(move |_| p(Req::Remove(project))),
            );
        }
        tree.add_child(parent, Label::new("Custom dictionaries").bold());
        tree.add_child(
            parent,
            Label::new("Plain word lists (one word a line), or Hunspell .dic files with their .aff beside them.")
                .color(theme::UI_TEXT_MUTED),
        );
        let host = tree.add_child(parent, Panel::new(column(0.0, Some(536.0), Some(110.0))));
        let s = shown.clone();
        let p = push(&reqs);
        let n = s.borrow().dictionaries.len();
        let dictionaries = tree.add_child(
            host,
            ListView::new(n, move |i| {
                s.borrow().dictionaries.get(i).cloned().unwrap_or_default()
            })
            .labeled("Custom dictionaries")
            .on_select(move |_, i| p(Req::SelectDictionary(i))),
        );
        let buttons = tree.add_child(parent, Panel::new(row(8.0)));
        for (title, req) in [
            ("Add…", Req::AddDictionary),
            ("Remove", Req::RemoveDictionary),
        ] {
            let p = push(&reqs);
            tree.add_child(
                buttons,
                Button::new(title).on_click(move |_| p(req.clone())),
            );
        }
        tree.add_child(parent, Label::new("Typo inspection").bold());
        for (key, title) in [
            (spell::CODE_KEY, "Process code (declared names)"),
            (spell::LITERALS_KEY, "Process literals"),
            (spell::COMMENTS_KEY, "Process comments"),
        ] {
            let on = draft.borrow().bool(key);
            let p = push(&reqs);
            tree.add_child(
                parent,
                Toggle::new(title, on).on_change(move |_, v| p(Req::Option(key, v))),
            );
        }
        Self {
            draft,
            reqs,
            shown,
            word: String::new(),
            field,
            lists,
            dictionaries,
            selected: [None, None],
            selected_dictionary: None,
            chosen: Rc::default(),
        }
    }

    /// Each frame while it shows: what its controls asked.
    pub fn sync(&mut self, tree: &mut WidgetTree) {
        let chosen: Vec<PathBuf> = self.chosen.borrow_mut().drain(..).collect();
        for p in chosen {
            let p = p.display().to_string();
            if !self.shown.borrow().dictionaries.contains(&p) {
                self.shown.borrow_mut().dictionaries.push(p);
            }
            self.save(tree);
        }
        let reqs: Vec<Req> = self.reqs.borrow_mut().drain(..).collect();
        for r in reqs {
            self.handle(tree, r);
        }
    }

    pub(crate) fn handle(&mut self, tree: &mut WidgetTree, r: Req) {
        match r {
            Req::Word(w) => self.word = w,
            Req::Add(project) => {
                let w = self.word.trim().to_lowercase();
                if w.is_empty() || w.contains(char::is_whitespace) {
                    return;
                }
                {
                    let mut s = self.shown.borrow_mut();
                    let list = if project {
                        &mut s.project
                    } else {
                        &mut s.application
                    };
                    if !list.contains(&w) {
                        list.push(w);
                        list.sort();
                    }
                }
                self.word.clear();
                if let Some(f) = tree.get_mut::<TextField>(self.field) {
                    f.set_text("");
                }
                self.save(tree);
            }
            Req::Select(project, i) => self.selected[usize::from(project)] = Some(i),
            Req::Remove(project) => {
                let Some(i) = self.selected[usize::from(project)].take() else {
                    return;
                };
                {
                    let mut s = self.shown.borrow_mut();
                    let list = if project {
                        &mut s.project
                    } else {
                        &mut s.application
                    };
                    if i < list.len() {
                        list.remove(i);
                    }
                }
                self.save(tree);
            }
            Req::SelectDictionary(i) => self.selected_dictionary = Some(i),
            Req::AddDictionary => {
                if let Some(w) = tree.native_window() {
                    let chosen = self.chosen.clone();
                    oxide_ui::choose_files(w, "Add", &["dic", "txt"], move |files| {
                        chosen.borrow_mut().extend(files);
                    });
                }
            }
            Req::RemoveDictionary => {
                let Some(i) = self.selected_dictionary.take() else {
                    return;
                };
                {
                    let mut s = self.shown.borrow_mut();
                    if i < s.dictionaries.len() {
                        s.dictionaries.remove(i);
                    }
                }
                self.save(tree);
            }
            Req::Option(key, on) => {
                self.draft
                    .borrow_mut()
                    .set(key, Some(Value::Bool(on)), Scope::Global);
            }
        }
    }

    /// The draft gets the lists, and the lists show them.
    fn save(&self, tree: &mut WidgetTree) {
        let s = self.shown.borrow();
        let mut d = self.draft.borrow_mut();
        let arr = |l: &[String]| {
            (!l.is_empty()).then(|| Value::Array(l.iter().cloned().map(Value::from).collect()))
        };
        d.set_global_value(spell::WORDS_KEY, arr(&s.application));
        d.set_global_value(spell::DICTIONARIES_KEY, arr(&s.dictionaries));
        d.set(
            spell::PROJECT_KEY,
            (!s.project.is_empty()).then(|| Value::from(s.project.join("\n"))),
            Scope::Project,
        );
        let counts = [s.application.len(), s.project.len()];
        let n = s.dictionaries.len();
        drop(d);
        drop(s);
        for (k, list) in self.lists.into_iter().enumerate() {
            if let Some(l) = tree.get_mut::<ListView>(list) {
                l.set_rows(counts[k]);
            }
        }
        if let Some(l) = tree.get_mut::<ListView>(self.dictionaries) {
            l.set_rows(n);
        }
    }

    /// The lists as shown (tests).
    #[cfg(test)]
    pub(crate) fn lists(&self) -> (Vec<String>, Vec<String>, Vec<String>) {
        let s = self.shown.borrow();
        (
            s.application.clone(),
            s.project.clone(),
            s.dictionaries.clone(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_edits_the_drafts_words_and_options() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        let draft = Rc::new(RefCell::new(Settings::new(crate::settings::platform())));
        let mut page = SpellingPage::build(&mut tree, root, draft.clone());
        page.handle(&mut tree, Req::Word("Frobnicate".into()));
        page.handle(&mut tree, Req::Add(false));
        page.handle(&mut tree, Req::Word("quux".into()));
        page.handle(&mut tree, Req::Add(true));
        page.handle(&mut tree, Req::Word("zorb".into()));
        page.handle(&mut tree, Req::Add(true));
        assert_eq!(
            page.lists(),
            (
                vec!["frobnicate".into()],
                vec!["quux".into(), "zorb".into()],
                vec![]
            )
        );
        page.handle(&mut tree, Req::Select(true, 0));
        page.handle(&mut tree, Req::Remove(true));
        page.handle(&mut tree, Req::Option(spell::COMMENTS_KEY, false));
        let d = draft.borrow();
        assert_eq!(
            d.global_value(spell::WORDS_KEY),
            serde_json::json!(["frobnicate"])
        );
        assert_eq!(d.text(spell::PROJECT_KEY), "zorb");
        assert!(!d.bool(spell::COMMENTS_KEY));
    }
}
