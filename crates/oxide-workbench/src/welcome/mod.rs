//! The welcome screen (D-376), as IntelliJ's: the window OxIDE shows with
//! no project open. It shows the recent projects, searchable, and offers
//! New Project…, Open… and Clone Repository…. Opening a project starts a
//! window for it (another instance, D-375) and closes this one.
//!
//! It shows when the app opens with no project to reopen (none on disk,
//! or "Reopen projects on startup" off), and after File ▸ Close
//! Project.

pub mod customize;
pub mod dialogs;
pub mod recent;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, LengthPercentage, LengthPercentageAuto, Rect, Size, Style,
};
use oxide_ui::kit::widgets::{Button, Label, Panel, SearchField};
use oxide_ui::kit::{
    Action, ActionRegistry, Keymap, MenuBar, MenuItem, WidgetId, WidgetTree, WindowDelegate,
    actions,
};
use oxide_ui::{Cx, theme};

pub use dialogs::{CloneDialog, NewProjectDialog};
use recent::{Entry, RecentList, Requests, RowChoice, RowMenu, RowRequest};

use crate::language::ProjectTemplate;
use crate::workbench_actions::{CLONE_REPOSITORY, IMPORT_SETTINGS, NEW_PROJECT, OPEN_PROJECT};

/// Opens a project that's ready (or says why it can't).
pub type Opener = Box<dyn FnMut(&std::path::Path, &Cx) -> Result<(), String>>;

/// The welcome window's delegate.
pub struct Welcome {
    list: WidgetId,
    status: WidgetId,
    requests: Requests,
    query: Rc<RefCell<Option<String>>>,
    /// A row's menu.
    menu: Option<RowMenu>,
    templates: Vec<ProjectTemplate>,
    new: Option<NewProjectDialog>,
    clone: Option<CloneDialog>,
    open_asked: bool,
    /// File ▸ Recent Projects (D-1072).
    recent_menu: crate::recent_menu::RecentMenu,
    open_chosen: Rc<RefCell<Option<Option<PathBuf>>>>,
    /// Import Settings (D-903), while open.
    import: Option<crate::settings_import::ImportSettingsDialog>,
    search: WidgetId,
    /// The Customize pane (S21), the Projects pane's parts, and the tab
    /// asked for (`true`: Customize).
    customize: customize::Customize,
    projects: Vec<WidgetId>,
    tab: Rc<std::cell::Cell<Option<bool>>>,
    /// The global settings, as Customize and All settings… change them.
    settings: crate::settings::Settings,
    settings_dialog: crate::settings_dialog::SettingsDialog,
    /// What to do once a project is ready: by default, open it in another
    /// instance and quit (tests swap it out).
    pub opener: Opener,
    /// A recent project's Git (S24): a name asked for (what it's for), and
    /// the workers' answers (the project, what was done, the result).
    git_prompt: Option<(crate::history_dialogs::TextDialog, PathBuf, recent::GitAsk)>,
    git_done: (
        std::sync::mpsc::Sender<GitDone>,
        std::sync::mpsc::Receiver<GitDone>,
    ),
}

/// A recent project's Git work done (S24): the project, what it was, and
/// git's answer; a worktree made, to open.
type GitDone = (PathBuf, String, Result<String, String>, Option<PathBuf>);

/// Import Settings answered on the welcome screen (D-903): what `source`
/// has, written to the global settings (project windows read them again),
/// and the theme shown here at once. What it says.
fn import_settings(
    source: &crate::settings_import::Source,
    parts: &[crate::settings_import::Part],
) -> String {
    let imported = match (source.read)() {
        Ok(i) => i,
        Err(e) => return format!("Can't import from {}: {e}", source.name),
    };
    let Some(dir) = crate::state::data_dir() else {
        return "Can't import: no settings folder".into();
    };
    let mut settings = crate::settings::Settings::new(crate::settings::platform());
    settings.load(&dir.join("settings.toml"));
    let (n, keymap) = crate::settings_import::apply(&imported, parts, &mut settings);
    if let Err(e) = settings.save() {
        return format!("Can't save settings: {e}");
    }
    theme::set_current(crate::themes::find(&settings.text("appearance.theme")));
    crate::settings_import::summary(&source.name, n, keymap, &imported.skipped)
}

/// The global settings, from the data folder's file.
fn global_settings() -> crate::settings::Settings {
    let mut settings = crate::settings::Settings::new(crate::settings::platform());
    if let Some(dir) = crate::state::data_dir() {
        settings.load(&dir.join("settings.toml"));
    }
    settings
}

fn px(v: f32) -> LengthPercentage {
    LengthPercentage::length(v)
}

/// The menu bar's titles for the welcome screen's actions.
const TITLES: &[(Action, &str)] = &[
    (NEW_PROJECT, "New Project…"),
    (OPEN_PROJECT, "Open…"),
    (CLONE_REPOSITORY, "Clone Repository…"),
    (IMPORT_SETTINGS, "Import Settings…"),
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
        // Its tabs (S21): Projects and Customize.
        tree.add_child(
            side,
            Panel::new(Style {
                size: Size {
                    width: Dimension::auto(),
                    height: Dimension::length(18.0),
                },
                ..Default::default()
            }),
        );
        let tab: Rc<std::cell::Cell<Option<bool>>> = Rc::default();
        for (title, customize) in [("Projects", false), ("Customize", true)] {
            let t = tab.clone();
            tree.add_child(
                side,
                oxide_ui::kit::widgets::Link::new(title).on_click(move |_| t.set(Some(customize))),
            );
        }
        // At the foot: Import Settings… (D-903), as IntelliJ's welcome
        // screen offers it.
        tree.add_child(
            side,
            Panel::new(Style {
                flex_grow: 1.0,
                ..Default::default()
            }),
        );
        tree.add_child(
            side,
            oxide_ui::kit::widgets::Link::new("Import Settings…")
                .on_click(|cx| cx.dispatch_action(IMPORT_SETTINGS)),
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
        let settings = global_settings();
        let customize = customize::Customize::build(tree, main, &settings);
        tree.set_focus(Some(search));
        Self {
            customize,
            projects: vec![head, list, status],
            tab,
            settings,
            settings_dialog: Default::default(),
            list,
            status,
            requests,
            query,
            menu: None,
            templates,
            new: None,
            clone: None,
            open_asked: false,
            recent_menu: Default::default(),
            open_chosen: Rc::default(),
            import: None,
            search,
            // A window for it, and the welcome screen closes (ADR 0022).
            git_prompt: None,
            git_done: std::sync::mpsc::channel(),
            opener: Box::new(|path, cx| {
                cx.open_window(vec![path.to_string_lossy().into_owned()]);
                cx.close_window();
                Ok(())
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
    fn open(&mut self, tree: &mut WidgetTree, cx: &Cx, path: PathBuf) {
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
        if let Err(e) = (self.opener)(&path, cx) {
            self.say(tree, format!("Can't open {}: {e}", recent::tilde(&path)));
        }
    }

    /// The global settings changed here (S21): saved, the theme applied.
    fn settings_changed(&mut self, tree: &mut WidgetTree) {
        if let Err(e) = self.settings.save() {
            self.say(tree, format!("Can't save settings: {e}"));
        }
        customize::apply_theme(&self.settings);
        tree.theme_changed();
        tree.invalidate_all();
    }

    /// A recent project's Git action (S24): Update and Checkout at once,
    /// a new branch's or worktree's name asked for first.
    fn git_ask(&mut self, tree: &mut WidgetTree, cx: &Cx, path: PathBuf, ask: recent::GitAsk) {
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        match ask {
            recent::GitAsk::Update => {
                self.say(tree, format!("Updating {name}…"));
                self.git_run(cx, path, format!("Updated {name}"), |p| {
                    let repo = crate::git::find(p).ok_or("Not in a repository")?;
                    crate::git::remote(&*repo)?.pull()
                });
            }
            recent::GitAsk::Checkout(b) => {
                self.say(tree, format!("Checking out {b}…"));
                let what = format!("Checked out {b} in {name}");
                self.git_run(cx, path, what, move |p| {
                    crate::git::with_branches(p, |branches| {
                        let target = oxide_vcs::Target::Local(&b);
                        branches.checkout(target, Default::default())?.done()?;
                        Ok(String::new())
                    })
                });
            }
            recent::GitAsk::NewBranch | recent::GitAsk::NewWorktree => {
                let title = if ask == recent::GitAsk::NewBranch {
                    "New Branch"
                } else {
                    "New Worktree"
                };
                let d = crate::history_dialogs::TextDialog::show(
                    tree,
                    title,
                    "Branch name:",
                    "",
                    None,
                    "Create",
                );
                self.git_prompt = Some((d, path, ask));
            }
        }
    }

    /// Run `work` on `path` on a worker; its answer comes back through
    /// `git_done` as `what`.
    fn git_run(
        &self,
        cx: &Cx,
        path: PathBuf,
        what: String,
        work: impl FnOnce(&std::path::Path) -> Result<String, String> + Send + 'static,
    ) {
        let (tx, waker) = (self.git_done.0.clone(), cx.waker());
        std::thread::spawn(move || {
            let r = work(&path);
            let _ = tx.send((path, what, r, None));
            waker.wake();
        });
    }

    /// Each frame: a branch's name answered; the workers' results.
    fn run_git(&mut self, tree: &mut WidgetTree, cx: &Cx) {
        if let Some((d, path, ask)) = self.git_prompt.as_mut()
            && let Some(answer) = d.sync(tree)
        {
            let (path, ask) = (path.clone(), ask.clone());
            self.git_prompt = None;
            if let Some((branch, _)) = answer {
                let name = path
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                if ask == recent::GitAsk::NewBranch {
                    let what = format!("Made {branch} in {name}");
                    self.git_run(cx, path, what, move |p| {
                        crate::git::with_branches(p, |branches| {
                            branches.create(&oxide_vcs::NewBranch {
                                name: branch,
                                checkout: true,
                                ..Default::default()
                            })
                        })
                    });
                } else {
                    // Beside the project: `<project>-<branch>`.
                    let at =
                        path.with_file_name(format!("{name}-{}", branch.replace(['/', '\\'], "-")));
                    let (tx, waker) = (self.git_done.0.clone(), cx.waker());
                    std::thread::spawn(move || {
                        let r =
                            oxide_git::worktree::add(&path, &at, &branch).map(|_| String::new());
                        let made = r.is_ok().then(|| at.clone());
                        let _ =
                            tx.send((path, format!("Made the worktree {}", at.display()), r, made));
                        waker.wake();
                    });
                }
            }
        }
        while let Ok((path, what, result, made)) = self.git_done.1.try_recv() {
            match result {
                Ok(_) => self.say(tree, what),
                Err(e) => self.say(tree, e.lines().next().unwrap_or("Git failed").to_string()),
            }
            if let Some(l) = tree.get_mut::<RecentList>(self.list) {
                l.refresh_branch(&path);
            }
            let f = tree.frame(self.list);
            tree.invalidate(f);
            // A new worktree opens, as IntelliJ offers.
            if let Some(w) = made {
                self.open(tree, cx, w);
            }
        }
    }

    fn row_menu(&mut self, tree: &mut WidgetTree, path: PathBuf, at: (f32, f32)) {
        self.menu = Some(RowMenu::show_git(tree, path, at));
    }

    fn list_height(&self, tree: &WidgetTree) -> f32 {
        tree.frame(self.list).h
    }
}

impl WindowDelegate for Welcome {
    /// File ▸ Recent Projects (D-1072), as the list changes.
    fn actions(&mut self, registry: &mut ActionRegistry, menu: &mut Option<MenuBar>) -> bool {
        self.recent_menu.install(registry, menu, None)
    }

    fn perform_action(&mut self, tree: &mut WidgetTree, cx: &mut Cx, action: &Action) -> bool {
        // File ▸ Recent Projects (D-1072): opened as the list's are.
        if let Some(p) = self.recent_menu.project(action) {
            self.open(tree, cx, p);
            return true;
        }
        if *action == crate::recent_menu::CLEAR {
            for p in self.recent_menu.clear() {
                if let Some(l) = tree.get_mut::<RecentList>(self.list) {
                    l.remove(&p);
                }
            }
            return true;
        }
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
        if *action == customize::ALL_SETTINGS {
            self.settings_dialog.show(tree, &self.settings, false);
            return true;
        }
        if *action == IMPORT_SETTINGS {
            let found = crate::settings_import::sources();
            if found.is_empty() {
                self.say(tree, "No other editor's settings found on this computer.");
            } else if self.import.is_none() {
                self.import = Some(crate::settings_import::ImportSettingsDialog::show(
                    tree, found,
                ));
            }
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
        if let Some(ok) = self.recent_menu.validate(action) {
            return ok;
        }
        TITLES.iter().any(|(a, _)| a == action) || *action == customize::ALL_SETTINGS
    }

    fn will_draw(&mut self, tree: &mut WidgetTree, cx: &Cx) {
        // Projects or Customize (S21).
        if let Some(c) = self.tab.take() {
            for w in &self.projects {
                tree.set_hidden(*w, c);
            }
            tree.set_hidden(self.customize.pane, !c);
            tree.set_needs_layout();
        }
        if self.customize.sync(&mut self.settings) {
            self.settings_changed(tree);
        }
        // All settings… (S21): its answer adopted and saved.
        let (outcome, _) = self.settings_dialog.poll(tree);
        if let Some(o) = outcome
            && o != crate::settings_dialog::Outcome::Cancel
            && let Some(draft) = self.settings_dialog.draft()
        {
            let draft = draft.borrow().clone();
            if self.settings.adopt(&draft) {
                self.settings_changed(tree);
            }
        }
        if let Some(q) = self.query.borrow_mut().take()
            && let Some(l) = tree.get_mut::<RecentList>(self.list)
        {
            l.set_query(&q);
        }
        let requests: Vec<RowRequest> = self.requests.borrow_mut().drain(..).collect();
        for r in requests {
            match r {
                RowRequest::Open(p) => self.open(tree, cx, p),
                RowRequest::Menu(p, at) => self.row_menu(tree, p, at),
            }
        }
        if let Some(choice) = self.menu.as_ref().and_then(RowMenu::take) {
            // Closed (a submenu's choice leaves it up otherwise).
            if let Some(m) = self.menu.take() {
                m.close(tree);
            }
            match choice {
                RowChoice::Open(p) => self.open(tree, cx, p),
                RowChoice::Removed(p) => {
                    if let Some(l) = tree.get_mut::<RecentList>(self.list) {
                        l.remove(&p);
                    }
                    self.say(tree, "");
                }
                RowChoice::Git(p, ask) => self.git_ask(tree, cx, p, ask),
                RowChoice::Done => {}
            }
        }
        self.run_git(tree, cx);
        if std::mem::take(&mut self.open_asked) {
            let (chosen, waker) = (self.open_chosen.clone(), cx.waker());
            oxide_ui::choose_folder(&cx.window, "Open", move |p| {
                *chosen.borrow_mut() = Some(p);
                waker.wake();
            });
        }
        let chosen = self.open_chosen.borrow_mut().take();
        if let Some(Some(folder)) = chosen {
            self.open(tree, cx, folder);
        }
        if let Some(answer) = self.import.as_mut().and_then(|d| d.sync(tree)) {
            self.import = None;
            if let Some((source, parts)) = answer {
                let said = import_settings(&source, &parts);
                tree.invalidate_all();
                self.say(tree, said);
            }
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
            Some(Some(folder)) => self.open(tree, cx, folder),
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
