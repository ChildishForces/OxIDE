//! Settings ▸ Editor ▸ Natural Languages (S23), IntelliJ's page: the
//! languages spelling knows, English (built in) first, then those added.
//! **Add…** lists LibreOffice's dictionaries; the one chosen has its
//! licence fetched and shown, and **Download** fetches it into the data
//! folder (on a worker). **Remove** deletes one. The list of languages
//! goes to the Settings window's draft, applied with Apply or OK; the
//! files are written (or deleted) at once.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};

use oxide_ui::kit::taffy::{AlignItems, Dimension, FlexDirection, LengthPercentage, Size, Style};
use oxide_ui::kit::widgets::{
    Button, ContextMenu, Dialog, DocPopup, Label, ListView, MenuEntry, MenuRow, Panel,
};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::{Waker, theme};

use crate::settings::Settings;
use crate::spell::languages::{self, Lang};

/// The page's place in Settings.
pub const PAGE: &str = "Editor/Natural Languages";

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Req {
    Select(usize),
    Add,
    Remove,
}

/// A worker's answer: a language's licence, or its download.
enum Done {
    Licence(&'static Lang, Result<String, String>),
    Downloaded(&'static Lang, Result<(), String>),
}

/// A menu's or dialog's row chosen.
type Choice = Rc<Cell<Option<usize>>>;

pub struct LanguagesPage {
    draft: Rc<RefCell<Settings>>,
    reqs: Rc<RefCell<Vec<Req>>>,
    /// The installed languages' ids.
    ids: Rc<RefCell<Vec<String>>>,
    list: WidgetId,
    status: WidgetId,
    selected: Option<usize>,
    data: Option<PathBuf>,
    waker: Option<Waker>,
    done: (Sender<Done>, Receiver<Done>),
    /// Add…'s menu and the languages it lists; the licence dialog.
    menu: Option<(WidgetId, Choice, Vec<&'static Lang>)>,
    dialog: Option<(WidgetId, Choice, &'static Lang)>,
    busy: bool,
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

/// A row's text: English, then each language added.
fn row_text(ids: &[String], i: usize) -> String {
    if i == 0 {
        return "English (United States) — built in".into();
    }
    ids.get(i - 1)
        .map(|id| languages::by_id(id).map_or_else(|| id.clone(), |l| l.name.to_string()))
        .unwrap_or_default()
}

impl LanguagesPage {
    pub fn build(
        tree: &mut WidgetTree,
        parent: WidgetId,
        draft: Rc<RefCell<Settings>>,
        data: Option<PathBuf>,
        waker: Option<Waker>,
    ) -> Self {
        let reqs: Rc<RefCell<Vec<Req>>> = Rc::default();
        let ids = Rc::new(RefCell::new(languages::installed(&draft.borrow())));
        tree.add_child(
            parent,
            Label::new("Spelling checks words against these languages' dictionaries.")
                .color(theme::UI_TEXT_MUTED),
        );
        tree.add_child(
            parent,
            Label::new("Added ones are LibreOffice's, downloaded under their own licences.")
                .color(theme::UI_TEXT_MUTED),
        );
        let host = tree.add_child(
            parent,
            Panel::new(Style {
                size: Size {
                    width: Dimension::length(420.0),
                    height: Dimension::length(220.0),
                },
                flex_shrink: 0.0,
                ..Default::default()
            }),
        );
        let (s, r) = (ids.clone(), reqs.clone());
        let n = ids.borrow().len() + 1;
        let list = tree.add_child(
            host,
            ListView::new(n, move |i| row_text(&s.borrow(), i))
                .labeled("Natural languages")
                .on_select(move |_, i| r.borrow_mut().push(Req::Select(i))),
        );
        let buttons = tree.add_child(parent, Panel::new(row(8.0)));
        for (title, req) in [("Add…", Req::Add), ("Remove", Req::Remove)] {
            let r = reqs.clone();
            tree.add_child(
                buttons,
                Button::new(title).on_click(move |_| r.borrow_mut().push(req.clone())),
            );
        }
        let status = tree.add_child(parent, Label::new("").color(theme::UI_TEXT_MUTED));
        Self {
            draft,
            reqs,
            ids,
            list,
            status,
            selected: None,
            data,
            waker,
            done: channel(),
            menu: None,
            dialog: None,
            busy: false,
        }
    }

    fn say(&self, tree: &mut WidgetTree, text: &str) {
        if let Some(l) = tree.get_mut::<Label>(self.status) {
            l.set_text(text.to_string());
        }
    }

    /// Run `work` on a worker, its answer back through `done`.
    fn spawn(&self, work: impl FnOnce() -> Done + Send + 'static) {
        let (tx, wake) = (self.done.0.clone(), self.waker.clone());
        let run = move || {
            let _ = tx.send(work());
            if let Some(w) = wake {
                w.wake();
            }
        };
        if self.waker.is_some() {
            std::thread::spawn(run);
        } else {
            run();
        }
    }

    /// Each frame while it shows.
    pub fn sync(&mut self, tree: &mut WidgetTree) {
        let reqs: Vec<Req> = self.reqs.borrow_mut().drain(..).collect();
        for r in reqs {
            self.handle(tree, r);
        }
        // Add…'s choice: its licence fetched.
        if let Some((m, chosen, langs)) = self.menu.take() {
            match chosen.get() {
                Some(i) => {
                    tree.close_overlay(m);
                    if let Some(&l) = langs.get(i) {
                        self.busy = true;
                        self.say(tree, &format!("Getting {}'s licence…", l.name));
                        self.spawn(move || Done::Licence(l, languages::licence(l)));
                    }
                }
                None if tree.is_overlay(m) => self.menu = Some((m, chosen, langs)),
                None => {}
            }
        }
        // The licence agreed to: downloaded.
        if let Some((d, choice, l)) = self.dialog.take() {
            match choice.get() {
                Some(0) => {
                    tree.close_overlay(d);
                    self.download(tree, l);
                }
                Some(_) => {
                    tree.close_overlay(d);
                    self.say(tree, "");
                }
                None if tree.is_overlay(d) => self.dialog = Some((d, choice, l)),
                None => self.say(tree, ""),
            }
        }
        while let Ok(done) = self.done.1.try_recv() {
            self.busy = false;
            match done {
                Done::Licence(l, Ok(text)) => {
                    self.say(tree, "");
                    self.show_licence(tree, l, &text);
                }
                Done::Licence(l, Err(e)) | Done::Downloaded(l, Err(e)) => {
                    self.say(tree, &format!("Couldn't get {}: {e}", l.name));
                }
                Done::Downloaded(l, Ok(())) => {
                    {
                        let mut ids = self.ids.borrow_mut();
                        if !ids.iter().any(|i| i == l.id) {
                            ids.push(l.id.to_string());
                        }
                    }
                    self.save(tree);
                    self.say(tree, &format!("{} added. Apply or OK to use it.", l.name));
                }
            }
        }
    }

    fn show_licence(&mut self, tree: &mut WidgetTree, l: &'static Lang, text: &str) {
        let md = text.to_string();
        let (overlay, choice) = Dialog::show_with(
            tree,
            &format!("Add {}", l.name),
            &[&format!(
                "{}'s dictionary is LibreOffice's, under this licence. Download it?",
                l.name
            )],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                let frame = tree.add_child(
                    body,
                    Panel::new(Style {
                        flex_direction: FlexDirection::Column,
                        size: Size {
                            width: Dimension::length(560.0),
                            height: Dimension::length(300.0),
                        },
                        flex_shrink: 0.0,
                        ..Default::default()
                    }),
                );
                let (_, doc) = oxide_ui::kit::widgets::scroll_view(tree, frame, Style::default());
                tree.add_child(
                    doc,
                    DocPopup::embedded(&format!("```text\n{md}\n```"), None),
                );
            })),
            &["Download", "Cancel"],
            0,
            1,
        );
        self.dialog = Some((overlay, choice, l));
    }

    fn download(&mut self, tree: &mut WidgetTree, l: &'static Lang) {
        let Some(data) = self.data.clone() else {
            self.say(tree, "No data folder to keep dictionaries in");
            return;
        };
        self.busy = true;
        self.say(tree, &format!("Downloading {}…", l.name));
        self.spawn(move || Done::Downloaded(l, languages::download(l, &data)));
    }

    pub(crate) fn handle(&mut self, tree: &mut WidgetTree, r: Req) {
        match r {
            Req::Select(i) => self.selected = Some(i),
            Req::Add => {
                if self.busy {
                    return;
                }
                let ids = self.ids.borrow().clone();
                let langs: Vec<&'static Lang> = languages::CATALOGUE
                    .iter()
                    .filter(|l| !ids.iter().any(|i| i == l.id))
                    .collect();
                let entries: Vec<MenuEntry> = langs
                    .iter()
                    .enumerate()
                    .map(|(i, l)| MenuEntry::Item(MenuRow::new(l.name, i)))
                    .collect();
                let f = tree.frame(self.list);
                let chosen: Rc<Cell<Option<usize>>> = Rc::default();
                let m = ContextMenu::show(tree, entries, (f.x, f.y + f.h), chosen.clone());
                self.menu = Some((m, chosen, langs));
            }
            Req::Remove => {
                // English is built in.
                let Some(i) = self.selected.filter(|i| *i > 0) else {
                    return;
                };
                let id = {
                    let mut ids = self.ids.borrow_mut();
                    if i > ids.len() {
                        return;
                    }
                    ids.remove(i - 1)
                };
                if let Some(data) = &self.data {
                    languages::remove(data, &id);
                }
                self.selected = None;
                self.save(tree);
                self.say(tree, "");
            }
        }
    }

    /// The draft gets the list, and the list shows it.
    fn save(&self, tree: &mut WidgetTree) {
        let ids = self.ids.borrow().clone();
        languages::set_installed(&mut self.draft.borrow_mut(), &ids);
        if let Some(l) = tree.get_mut::<ListView>(self.list) {
            l.set_rows(ids.len() + 1);
            l.refresh();
        }
    }

    /// Install `l` from files already there, as a download would (tests).
    #[cfg(test)]
    pub(crate) fn installed_for_tests(&mut self, tree: &mut WidgetTree, l: &'static Lang) {
        let _ = self.done.0.send(Done::Downloaded(l, Ok(())));
        self.sync(tree);
    }

    /// The rows (tests).
    #[cfg(test)]
    pub(crate) fn rows(&self) -> Vec<String> {
        let ids = self.ids.borrow();
        (0..=ids.len()).map(|i| row_text(&ids, i)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_added_and_removed() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        let draft = Rc::new(RefCell::new(Settings::new(crate::settings::platform())));
        let data = std::env::temp_dir().join(format!("oxide-langs-{}", std::process::id()));
        let mut page =
            LanguagesPage::build(&mut tree, root, draft.clone(), Some(data.clone()), None);
        assert_eq!(page.rows(), ["English (United States) — built in"]);
        let fr = languages::by_id("fr_FR").unwrap();
        std::fs::create_dir_all(languages::folder(&data, "fr_FR")).unwrap();
        page.installed_for_tests(&mut tree, fr);
        assert_eq!(page.rows()[1], "French");
        assert_eq!(languages::installed(&draft.borrow()), ["fr_FR"]);
        // English can't be removed; French can, its files with it.
        page.handle(&mut tree, Req::Select(0));
        page.handle(&mut tree, Req::Remove);
        assert_eq!(page.rows().len(), 2);
        page.handle(&mut tree, Req::Select(1));
        page.handle(&mut tree, Req::Remove);
        assert_eq!(page.rows().len(), 1);
        assert!(languages::installed(&draft.borrow()).is_empty());
        assert!(!languages::folder(&data, "fr_FR").exists());
        let _ = std::fs::remove_dir_all(&data);
    }
}
