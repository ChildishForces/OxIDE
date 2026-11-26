//! The welcome screen (D-376), as IntelliJ's: the window OxIDE shows with
//! no project open. It shows the recent projects, searchable, and offers
//! New Project…, Open… and Clone Repository…. Opening a project starts a
//! window for it (another instance, D-375) and closes this one.
//!
//! It shows when the app opens with no project to reopen (none on disk,
//! or "Reopen last project on startup" off), and after File ▸ Close
//! Project.

pub mod dialogs;
pub mod recent;

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, LengthPercentage, LengthPercentageAuto, Rect, Size, Style,
};
use oxide_ui::kit::widgets::{Button, ContextMenu, Label, MenuEntry, MenuRow, Panel, SearchField};
use oxide_ui::kit::{
    Action, ActionRegistry, Keymap, MenuBar, MenuItem, WidgetId, WidgetTree, WindowDelegate,
    actions,
};
use oxide_ui::{Cx, theme};

pub use dialogs::{CloneDialog, NewProjectDialog};
use recent::{Entry, RecentList, Requests, RowRequest};

use crate::language::ProjectTemplate;
use crate::workbench_actions::{CLONE_REPOSITORY, NEW_PROJECT, OPEN_PROJECT};

/// Opens a project that's ready (or says why it can't).
pub type Opener = Box<dyn FnMut(&std::path::Path) -> Result<(), String>>;

/// The welcome window's delegate.
pub struct Welcome {
    list: WidgetId,
    status: WidgetId,
    requests: Requests,
    query: Rc<RefCell<Option<String>>>,
    /// A row's menu: its project, and the choice.
    menu: Option<(PathBuf, Rc<Cell<Option<usize>>>)>,
    templates: Vec<ProjectTemplate>,
    new: Option<NewProjectDialog>,
    clone: Option<CloneDialog>,
    open_asked: bool,
    open_chosen: Rc<RefCell<Option<Option<PathBuf>>>>,
    search: WidgetId,
    /// What to do once a project is ready: by default, open it in another
    /// instance and quit (tests swap it out).
    pub opener: Opener,
}

fn px(v: f32) -> LengthPercentage {
    LengthPercentage::length(v)
}

/// The menu bar's titles for the welcome screen's actions.
const TITLES: &[(Action, &str)] = &[
    (NEW_PROJECT, "New Project…"),
    (OPEN_PROJECT, "Open…"),
    (CLONE_REPOSITORY, "Clone Repository…"),
];

impl Welcome {
    /// Build the welcome screen in `tree` (its root): `version` under the
    /// app's name, `templates` for New Project.
    pub fn build(tree: &mut WidgetTree, version: &str, templates: Vec<ProjectTemplate>) -> Self {
        let root = tree.add(
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                size: Size {
                    width: Dimension::percent(1.0),
                    height: Dimension::percent(1.0),
                },
                ..Default::default()
            })
            .background(theme::BG),
        );
        tree.set_root(root);

        // The side: the app and its version.
        let side = tree.add_child(
            root,
            Panel::new(Style {
                flex_direction: FlexDirection::Column,
                flex_shrink: 0.0,
                gap: Size {
                    width: px(0.0),
                    height: px(4.0),
                },
                size: Size {
                    width: Dimension::length(210.0),
                    height: Dimension::percent(1.0),
                },
                padding: Rect {
                    left: px(22.0),
                    right: px(16.0),
                    top: px(56.0),
                    bottom: px(16.0),
                },
                ..Default::default()
            })
            .background(theme::SHELL),
        );
        tree.add_child(side, Label::new("OxIDE").size(18.0).bold());
        tree.add_child(
            side,
            Label::new(version.to_string())
                .size(12.0)
                .color(theme::UI_TEXT_SECONDARY),
        );

        // The main column: search and actions, the projects, a status.
        let main = tree.add_child(
            root,
            Panel::new(Style {
                flex_direction: FlexDirection::Column,
                flex_grow: 1.0,
                gap: Size {
                    width: px(0.0),
                    height: px(12.0),
                },
                min_size: Size {
                    width: LengthPercentageAuto::length(0.0),
                    height: LengthPercentageAuto::length(0.0),
                },
                padding: Rect {
                    left: px(20.0),
                    right: px(20.0),
                    top: px(44.0),
                    bottom: px(14.0),
                },
                ..Default::default()
            }),
        );
        let head = tree.add_child(
            main,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                flex_shrink: 0.0,
                align_items: AlignItems::CENTER,
                gap: Size {
                    width: px(8.0),
                    height: px(0.0),
                },
                ..Default::default()
            }),
        );
        let search_box = tree.add_child(
            head,
            Panel::new(Style {
                flex_grow: 1.0,
                min_size: Size {
                    width: LengthPercentageAuto::length(0.0),
                    height: LengthPercentageAuto::length(0.0),
                },
                ..Default::default()
            }),
        );
        let query: Rc<RefCell<Option<String>>> = Rc::default();
        let q = query.clone();
        let search = tree.add_child(
            search_box,
            SearchField::new("Search projects")
                .on_change(move |_, text| *q.borrow_mut() = Some(text.to_string()))
                // ↑, ↓ and Enter work the list below.
                .pass_through(|a, _| {
                    *a == actions::MOVE_UP
                        || *a == actions::MOVE_DOWN
                        || *a == actions::INSERT_NEWLINE
                }),
        );
        for (action, title) in [
            (NEW_PROJECT, "New Project"),
            (OPEN_PROJECT, "Open"),
            (CLONE_REPOSITORY, "Clone Repository"),
        ] {
            tree.add_child(
                head,
                Button::new(title).on_click(move |cx| cx.dispatch_action(action.clone())),
            );
        }
        let requests: Requests = Rc::default();
        let entries: Vec<Entry> = crate::state::recent().into_iter().map(Entry::new).collect();
        let list = tree.add_child(main, RecentList::new(entries, requests.clone()));
        let status = tree.add_child(
            main,
            Label::new("")
                .size(12.0)
                .color(theme::UI_TEXT_SECONDARY)
                .elide(),
        );
        tree.set_focus(Some(search));
        Self {
            list,
            status,
            requests,
            query,
            menu: None,
            templates,
            new: None,
            clone: None,
            open_asked: false,
            open_chosen: Rc::default(),
            search,
            opener: Box::new(|path| {
                oxide_ui::open_instance(path).map_err(|e| e.to_string())?;
                std::process::exit(0);
            }),
        }
    }

    /// The menu bar's File menu and the actions' titles.
    pub fn install(&self, registry: &mut ActionRegistry, menu: &mut Option<MenuBar>) {
        for (action, title) in TITLES {
            if registry.title(action).is_none() {
                registry.register_owned(action.clone(), title.to_string());
            }
        }
        if let Some(bar) = menu
            && let Some(file) = bar.menus.iter_mut().find(|m| m.title == "File")
        {
            file.items = TITLES
                .iter()
                .map(|(a, _)| MenuItem::Action(a.clone()))
                .collect();
        }
    }

    fn say(&self, tree: &mut WidgetTree, text: impl Into<String>) {
        if let Some(l) = tree.get_mut::<Label>(self.status) {
            l.set_text(text.into());
        }
    }

    /// Open `path`'s project (in its own window).
    fn open(&mut self, tree: &mut WidgetTree, path: PathBuf) {
        if !path.is_dir() {
            self.say(
                tree,
                format!(
                    "{} isn't there any more. Right-click it to remove it from the list.",
                    recent::tilde(&path)
                ),
            );
            return;
        }
        if let Err(e) = (self.opener)(&path) {
            self.say(tree, format!("Can't open {}: {e}", recent::tilde(&path)));
        }
    }

    fn row_menu(&mut self, tree: &mut WidgetTree, path: PathBuf, at: (f32, f32)) {
        let reveal = if cfg!(target_os = "macos") {
            "Show in Finder"
        } else {
            "Show in Files"
        };
        let exists = path.is_dir();
        let entries = vec![
            MenuEntry::Item(MenuRow::new("Open", 0).enabled(exists)),
            MenuEntry::Item(MenuRow::new(reveal, 1).enabled(exists)),
            MenuEntry::Item(MenuRow::new("Copy Path", 2)),
            MenuEntry::Separator,
            MenuEntry::Item(MenuRow::new("Remove from Recent Projects", 3)),
        ];
        let chosen: Rc<Cell<Option<usize>>> = Rc::default();
        ContextMenu::show(tree, entries, at, chosen.clone());
        self.menu = Some((path, chosen));
    }

    fn menu_chosen(&mut self, tree: &mut WidgetTree, path: PathBuf, choice: usize) {
        match choice {
            0 => self.open(tree, path),
            1 => {
                oxide_ui::reveal_in_file_manager(&path);
            }
            2 => oxide_ui::clipboard::set(&path.to_string_lossy()),
            3 => {
                let _ = crate::state::forget(&path);
                if let Some(l) = tree.get_mut::<RecentList>(self.list) {
                    l.remove(&path);
                }
                self.say(tree, "");
            }
            _ => {}
        }
    }

    fn list_height(&self, tree: &WidgetTree) -> f32 {
        tree.frame(self.list).h
    }
}

impl WindowDelegate for Welcome {
    fn perform_action(&mut self, tree: &mut WidgetTree, _cx: &mut Cx, action: &Action) -> bool {
        if *action == NEW_PROJECT {
            if self.new.is_none() && self.clone.is_none() {
                self.new = Some(NewProjectDialog::show(tree, self.templates.clone()));
            }
            return true;
        }
        if *action == CLONE_REPOSITORY {
            if self.new.is_none() && self.clone.is_none() {
                self.clone = Some(CloneDialog::show(tree));
            }
            return true;
        }
        if *action == OPEN_PROJECT {
            self.open_asked = true;
            return true;
        }
        // From the search field: the list's keys.
        let h = self.list_height(tree);
        if *action == actions::MOVE_UP || *action == actions::MOVE_DOWN {
            let delta = if *action == actions::MOVE_UP { -1 } else { 1 };
            if let Some(l) = tree.get_mut::<RecentList>(self.list) {
                l.move_selection(delta, h);
            }
            return true;
        }
        if *action == actions::INSERT_NEWLINE {
            return tree
                .get_mut_quiet::<RecentList>(self.list)
                .is_some_and(|l| l.open_selected());
        }
        false
    }

    fn validate_action(&self, action: &Action) -> bool {
        TITLES.iter().any(|(a, _)| a == action)
    }

    fn will_draw(&mut self, tree: &mut WidgetTree, cx: &Cx) {
        if let Some(q) = self.query.borrow_mut().take()
            && let Some(l) = tree.get_mut::<RecentList>(self.list)
        {
            l.set_query(&q);
        }
        let requests: Vec<RowRequest> = self.requests.borrow_mut().drain(..).collect();
        for r in requests {
            match r {
                RowRequest::Open(p) => self.open(tree, p),
                RowRequest::Menu(p, at) => self.row_menu(tree, p, at),
            }
        }
        if let Some((path, chosen)) = &self.menu
            && let Some(c) = chosen.take()
        {
            let path = path.clone();
            self.menu = None;
            self.menu_chosen(tree, path, c);
        }
        if std::mem::take(&mut self.open_asked) {
            let (chosen, waker) = (self.open_chosen.clone(), cx.waker());
            oxide_ui::choose_folder(&cx.window, "Open", move |p| {
                *chosen.borrow_mut() = Some(p);
                waker.wake();
            });
        }
        let chosen = self.open_chosen.borrow_mut().take();
        if let Some(Some(folder)) = chosen {
            self.open(tree, folder);
        }
        let mut done: Option<Option<PathBuf>> = None;
        if let Some(d) = &mut self.new {
            done = d.sync(tree, cx);
            if let Some(e) = d.take_error() {
                self.say(tree, e);
            }
            if done.is_some() {
                self.new = None;
            }
        }
        if let Some(d) = &mut self.clone
            && let Some(r) = d.sync(tree, cx)
        {
            done = Some(r);
            self.clone = None;
        }
        match done {
            Some(Some(folder)) => self.open(tree, folder),
            Some(None) => tree.set_focus(Some(self.search)),
            None => {}
        }
    }

    fn wake(&mut self, tree: &mut WidgetTree, _cx: &mut Cx) {
        // A sheet's answer or a clone's progress: the next frame reads it.
        let r = tree.frame(self.status);
        tree.invalidate(r);
    }

    fn keymap(&mut self, _keymap: &mut Keymap, _registry: &ActionRegistry) -> bool {
        false
    }
}
