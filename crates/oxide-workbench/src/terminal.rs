//! The Terminal tool window (⌥F12, D-129), as IntelliJ's: a session per
//! tab ("Local", "Local (2)", …), each the user's login shell in the
//! project root. Opening the tool window with no session starts one; +
//! (or ⌘T in the terminal) adds a tab; ⌘W in the terminal or a tab's ×
//! closes one; a shell that exits closes its tab. When the last one
//! closes, the tool window hides, and showing it again starts a new one.
//! The ⌄ beside + (D-444) starts another shell installed, an SSH session,
//! or opens the Terminal's settings (the shell new tabs start).

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use oxide_render::Rect;
use oxide_terminal::{Session, TerminalView};
use oxide_ui::Waker;
use oxide_ui::kit::taffy::{Dimension, FlexDirection, LengthPercentageAuto, Style};
use oxide_ui::kit::widgets::{ContextMenu, IconBar, MenuEntry, MenuRow, Panel, TabBar, TabItem};
use oxide_ui::kit::{Action, WidgetId, WidgetTree};

use crate::editors::TabRequest;
use crate::{Anchor, ToolWindow};

/// ⌘T in the terminal: a new session (IntelliJ's Terminal "New Session").
pub const NEW_SESSION: Action = Action::new("terminal.newSession");

/// The header's buttons after the tabs (D-444): + and ⌄.
const NEW_SESSION_BUTTON: usize = 0;
const OPTIONS_BUTTON: usize = 1;

/// What a new session runs.
#[derive(Clone, Debug, PartialEq)]
enum Launch {
    /// The shell in the settings (the user's own if none): "Local".
    Default,
    /// A shell from the ⌄ menu (its path): titled by its name.
    Shell(String),
    /// `ssh` to a host (`user@host`): titled by it.
    Ssh(String),
}

/// A session's tab: its view, its title's base ("Local", "zsh", a host)
/// and its number among those ("Local (2)").
struct Tab {
    view: WidgetId,
    base: String,
    n: usize,
}

impl Tab {
    fn title(&self) -> String {
        tab_title(&self.base, self.n)
    }
}

/// A tab's title: its base, numbered from the second ("Local (2)").
fn tab_title(base: &str, n: usize) -> String {
    if n == 1 {
        base.to_string()
    } else {
        format!("{base} ({n})")
    }
}

/// ⌄'s menu while it's open: its overlay, the row chosen, and the shells
/// it offered (rows 0..).
type OpenMenu = (WidgetId, Rc<Cell<Option<usize>>>, Vec<String>);

/// What `sync` asks of the workbench.
#[derive(Default)]
pub struct Outcome {
    /// Hide the tool window (its last session closed).
    pub hide: bool,
    /// Something to say (a shell that couldn't start).
    pub notice: Option<String>,
    /// New SSH Session… was chosen: ask for the host, under this rect
    /// (window px).
    pub ssh: Option<Rect>,
    /// Settings was chosen: show the Terminal's page.
    pub settings: bool,
}

#[derive(Default)]
pub struct Terminal {
    /// The tab bar and the deck of sessions, once built.
    ids: Rc<Cell<Option<(WidgetId, WidgetId)>>>,
    requests: Rc<RefCell<Vec<TabRequest>>>,
    /// The + and ⌄ buttons, once built.
    buttons: Rc<Cell<Option<WidgetId>>>,
    /// The header button clicked since the last `sync`.
    clicked: Rc<Cell<Option<usize>>>,
    /// The ⌄ menu while it's open.
    menu: Option<OpenMenu>,
    /// Each tab's session.
    sessions: Vec<Tab>,
    /// Which tabs show a spinner (a command running in them, D-131).
    shown_busy: Vec<bool>,
    /// When the shells were last asked whether they run a command.
    busy_checked: Option<std::time::Instant>,
    selected: Option<usize>,
    /// The tool window was shown last time (to start a session on showing).
    was_shown: bool,
    /// Asked for (⌘T, a click on +, the ⌄ menu).
    new_requested: Option<Launch>,
    /// The shell new tabs start (the `terminal.shell` setting; empty: the
    /// user's own).
    pub shell: String,
    /// The next new session's folder (Open in Terminal, D-244).
    new_in: Option<std::path::PathBuf>,
    /// Opens files (the terminal's file links), once the tool window's
    /// content is built.
    handle: Rc<RefCell<Option<crate::WorkbenchHandle>>>,
}

impl Terminal {
    /// The Terminal tool window (bottom, ⌥F12).
    pub fn tool_window(&self) -> ToolWindow {
        let (ids, requests) = (self.ids.clone(), self.requests.clone());
        let (buttons, clicked) = (self.buttons.clone(), self.clicked.clone());
        let bar_cell: Rc<Cell<Option<WidgetId>>> = Rc::default();
        let handle = self.handle.clone();
        let bar_for_content = bar_cell.clone();
        ToolWindow {
            controls: crate::Controls::default(),
            id: "terminal".into(),
            title: "Terminal".into(),
            anchor: Anchor::Bottom,
            icon: Some(oxide_ui::icons::tool_window_terminal().clone()),
            stripe_label: ">_".into(),
            keys: Some("alt+f12".into()),
            open: false,
            // The session tabs and + sit in the header, after the title,
            // as in IntelliJ (D-130).
            title_widget: None,
            title_accessory: Some(Box::new(move |tree: &mut WidgetTree, _| {
                let row = tree.add(Panel::new(Style {
                    flex_direction: FlexDirection::Row,
                    align_items: oxide_ui::kit::taffy::AlignItems::CENTER,
                    flex_grow: 1.0,
                    min_size: oxide_ui::kit::taffy::Size {
                        width: LengthPercentageAuto::length(0.0),
                        height: LengthPercentageAuto::auto(),
                    },
                    size: oxide_ui::kit::taffy::Size {
                        width: Dimension::auto(),
                        height: Dimension::percent(1.0),
                    },
                    ..Default::default()
                }));
                let (sel, close, moved) = (requests.clone(), requests.clone(), requests.clone());
                let bar = tree.add_child(
                    row,
                    TabBar::new()
                        .inline()
                        .small()
                        // Grey with the focus in a session (D-146, D-451).
                        .stays_grey()
                        .on_select(move |_, i| sel.borrow_mut().push(TabRequest::Select(i)))
                        .on_close(move |_, i| close.borrow_mut().push(TabRequest::Close(i)))
                        .on_reorder(move |_, a, b| {
                            moved.borrow_mut().push(TabRequest::Reorder(a, b))
                        }),
                );
                // + and ⌄ (D-444): a new session, and the menu of others.
                let clicked = clicked.clone();
                let icons = tree.add_child(
                    row,
                    IconBar::new(vec![
                        (oxide_ui::icons::general_add().clone(), "New Session".into()),
                        (
                            oxide_ui::icons::chevron_down().clone(),
                            "New Session Options".into(),
                        ),
                    ])
                    .small_hover()
                    .on_click(move |_, i| clicked.set(Some(i))),
                );
                buttons.set(Some(icons));
                bar_cell.set(Some(bar));
                row
            })),
            content: Box::new(move |tree: &mut WidgetTree, wb| {
                *handle.borrow_mut() = Some(wb.clone());
                // A hairline under the title, as the Run window's (D-186).
                let column = tree.add(Panel::new(Style {
                    flex_direction: FlexDirection::Column,
                    flex_grow: 1.0,
                    min_size: oxide_ui::kit::taffy::Size {
                        width: LengthPercentageAuto::length(0.0),
                        height: LengthPercentageAuto::length(0.0),
                    },
                    size: oxide_ui::kit::taffy::Size {
                        width: oxide_ui::kit::taffy::Dimension::percent(1.0),
                        height: oxide_ui::kit::taffy::Dimension::auto(),
                    },
                    ..Default::default()
                }));
                tree.add_child(
                    column,
                    Panel::new(Style {
                        flex_shrink: 0.0,
                        size: oxide_ui::kit::taffy::Size {
                            width: oxide_ui::kit::taffy::Dimension::percent(1.0),
                            height: oxide_ui::kit::taffy::Dimension::length(1.0),
                        },
                        ..Default::default()
                    })
                    .background(oxide_ui::theme::SHELL),
                );
                let deck = tree.add_child(
                    column,
                    Panel::new(Style {
                        flex_direction: FlexDirection::Column,
                        flex_grow: 1.0,
                        min_size: oxide_ui::kit::taffy::Size {
                            width: LengthPercentageAuto::length(0.0),
                            height: LengthPercentageAuto::length(0.0),
                        },
                        ..Default::default()
                    }),
                );
                if let Some(bar) = bar_for_content.get() {
                    ids.set(Some((bar, deck)));
                }
                column
            }),
        }
    }

    /// Is `id` in a session (the focus is in the terminal)?
    pub fn contains(&self, tree: &WidgetTree, id: WidgetId) -> bool {
        self.ids
            .get()
            .is_some_and(|(_, deck)| tree.is_descendant_or_self(id, deck))
    }

    /// A new session in `dir` on the next `sync` (Open in Terminal,
    /// D-244).
    pub fn request_new_in(&mut self, dir: std::path::PathBuf) {
        self.new_requested = Some(Launch::Default);
        self.new_in = Some(dir);
    }

    /// ⌘T: a new session on the next `sync`.
    pub fn request_new(&mut self) {
        self.new_requested = Some(Launch::Default);
    }

    /// New SSH Session…'s host given (`user@host`, D-444): a session
    /// running `ssh` to it on the next `sync`.
    pub fn request_ssh(&mut self, target: &str) {
        let target = target.trim();
        if !target.is_empty() {
            self.new_requested = Some(Launch::Ssh(target.to_string()));
        }
    }

    /// ⌘W in the terminal: close the shown session.
    pub fn close_current(&mut self) {
        if let Some(i) = self.selected {
            self.requests.borrow_mut().push(TabRequest::Close(i));
        }
    }

    /// Each frame and wake: start a session when the tool window opens
    /// empty, handle tab clicks, take the shells' output (repainting only
    /// the rows that changed), and close the tabs of shells that exited.
    pub fn sync(
        &mut self,
        tree: &mut WidgetTree,
        shown: bool,
        cwd: &std::path::Path,
        waker: Option<&Waker>,
    ) -> Outcome {
        let mut out = Outcome::default();
        let Some((bar, deck)) = self.ids.get() else {
            return out;
        };
        let opened = shown && !self.was_shown;
        self.was_shown = shown;
        match self.clicked.take() {
            Some(NEW_SESSION_BUTTON) => self.new_requested = Some(Launch::Default),
            Some(OPTIONS_BUTTON) => self.show_menu(tree),
            _ => {}
        }
        self.menu_chosen(tree, &mut out);
        if opened && self.sessions.is_empty() && self.new_requested.is_none() {
            self.new_requested = Some(Launch::Default);
        }
        if let Some(w) = waker
            && let Some(launch) = self.new_requested.take()
        {
            let w = w.clone();
            let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || w.wake());
            let dir = self.new_in.take();
            let dir = dir.as_deref().unwrap_or(cwd);
            let (base, spawned) = match &launch {
                Launch::Default => (
                    "Local".to_string(),
                    Session::spawn_shell(dir, Some(&self.shell), wake),
                ),
                Launch::Shell(path) => (
                    oxide_terminal::shell_name(path),
                    Session::spawn_shell(dir, Some(path), wake),
                ),
                Launch::Ssh(target) => (
                    target.clone(),
                    Session::spawn_program(
                        dir,
                        "ssh",
                        std::slice::from_ref(target),
                        &[],
                        target,
                        None,
                        wake,
                    ),
                ),
            };
            match spawned {
                Ok(s) => {
                    // File links open in the editor (1-based positions).
                    let h = self.handle.borrow().clone();
                    let view = TerminalView::new(s).on_open_file(move |path, at| {
                        if let Some(h) = &h {
                            match at {
                                Some((l, c)) => {
                                    h.open_at(path, (l.saturating_sub(1), c.saturating_sub(1)))
                                }
                                None => h.open(path),
                            }
                        }
                    });
                    let view = tree.add_child(deck, view);
                    let n = (1..)
                        .find(|n| self.sessions.iter().all(|t| t.base != base || t.n != *n))
                        .unwrap_or(1);
                    self.sessions.push(Tab { view, base, n });
                    self.select(tree, bar, self.sessions.len() - 1);
                    self.refresh(tree, bar);
                }
                Err(e) => out.notice = Some(format!("Can't start a terminal: {e}")),
            }
        }
        let requests: Vec<TabRequest> = self.requests.borrow_mut().drain(..).collect();
        let mut closing: Vec<usize> = Vec::new();
        for r in requests {
            match r {
                TabRequest::Select(i) => self.select(tree, bar, i),
                TabRequest::Close(i) => closing.push(i),
                TabRequest::Reorder(from, to) => {
                    self.selected =
                        crate::editors::move_tab(&mut self.sessions, self.selected, from, to);
                    self.refresh(tree, bar);
                }
                TabRequest::Menu(..) | TabRequest::CloseAll | TabRequest::Drag(_) => {}
            }
        }
        // Output, and shells that exited.
        let mut output = opened;
        for (i, tab) in self.sessions.iter().enumerate() {
            if let Some(v) = tree.get_mut_quiet::<TerminalView>(tab.view) {
                let rects = v.poll();
                output |= !rects.is_empty() || v.session.exited;
                if v.session.exited {
                    closing.push(i);
                }
                for r in rects {
                    tree.invalidate(r);
                }
            }
        }
        // A command started or finished: spinners on or off. Checked when
        // a shell says something, and at most every 250 ms otherwise (a
        // command that prints nothing as it starts), not on every frame:
        // it asks the system about each shell's processes (D-367).
        let now = std::time::Instant::now();
        let due = self
            .busy_checked
            .is_none_or(|t| now.duration_since(t) >= std::time::Duration::from_millis(250));
        if (output || due || self.sessions.len() != self.shown_busy.len())
            && !self.sessions.is_empty()
        {
            self.busy_checked = Some(now);
            if self.busy(tree) != self.shown_busy {
                self.refresh(tree, bar);
            }
        }
        closing.sort_unstable();
        closing.dedup();
        for i in closing.into_iter().rev() {
            if i >= self.sessions.len() {
                continue;
            }
            let tab = self.sessions.remove(i);
            tree.remove(tab.view);
            let next = match self.selected {
                Some(s) if s > i => Some(s - 1),
                Some(s) if s == i => {
                    (!self.sessions.is_empty()).then(|| i.min(self.sessions.len() - 1))
                }
                s => s,
            };
            self.selected = None;
            self.refresh(tree, bar);
            match next {
                Some(n) => self.select(tree, bar, n),
                None => out.hide = true,
            }
        }
        out
    }

    /// ⌄'s menu (D-444), as IntelliJ's: the shells installed, New SSH
    /// Session…, then Settings. Under the button; a second click closes
    /// it.
    fn show_menu(&mut self, tree: &mut WidgetTree) {
        if let Some((m, ..)) = self.menu.take()
            && tree.is_overlay(m)
        {
            tree.close_overlay(m);
            return;
        }
        let Some(at) = self.options_rect(tree) else {
            return;
        };
        let shells = oxide_terminal::shells();
        let (entries, shells) = menu_entries(shells);
        let chosen: Rc<Cell<Option<usize>>> = Rc::default();
        let menu = ContextMenu::show(tree, entries, (at.x, at.y + at.h), chosen.clone());
        self.menu = Some((menu, chosen, shells));
    }

    /// ⌄'s rect (window px), once drawn.
    fn options_rect(&self, tree: &mut WidgetTree) -> Option<Rect> {
        let icons = self.buttons.get()?;
        let r = tree
            .get_mut_quiet::<IconBar>(icons)?
            .button_rect(OPTIONS_BUTTON);
        (r.w > 0.0).then_some(r)
    }

    /// A row of ⌄'s menu chosen: a shell's session, the SSH prompt or
    /// the settings.
    fn menu_chosen(&mut self, tree: &mut WidgetTree, out: &mut Outcome) {
        let Some((menu, chosen, shells)) = self.menu.take() else {
            return;
        };
        let Some(i) = chosen.get() else {
            if tree.is_overlay(menu) {
                self.menu = Some((menu, chosen, shells));
            }
            return;
        };
        tree.close_overlay(menu);
        match menu_choice(i, &shells) {
            MenuChoice::Shell(path) => self.new_requested = Some(Launch::Shell(path)),
            MenuChoice::Ssh => out.ssh = self.options_rect(tree),
            MenuChoice::Settings => out.settings = true,
        }
    }

    fn select(&mut self, tree: &mut WidgetTree, bar: WidgetId, i: usize) {
        if i >= self.sessions.len() {
            return;
        }
        for (j, t) in self.sessions.iter().enumerate() {
            tree.set_hidden(t.view, j != i);
        }
        self.selected = Some(i);
        if let Some(b) = tree.get_mut_quiet::<TabBar>(bar) {
            for r in b.set_selected(Some(i)) {
                tree.invalidate(r);
            }
        }
        tree.set_focus(Some(self.sessions[i].view));
    }

    /// Which sessions run a command (their tabs' spinners).
    fn busy(&self, tree: &mut WidgetTree) -> Vec<bool> {
        self.sessions
            .iter()
            .map(|t| {
                tree.get_mut_quiet::<TerminalView>(t.view)
                    .is_some_and(|t| t.session.busy())
            })
            .collect()
    }

    fn refresh(&mut self, tree: &mut WidgetTree, bar: WidgetId) {
        let busy = self.busy(tree);
        let items: Vec<TabItem> = self
            .sessions
            .iter()
            .zip(&busy)
            .map(|(t, working)| TabItem {
                title: t.title(),
                working: *working,
                ..Default::default()
            })
            .collect();
        self.shown_busy = busy;
        // Through `get_mut`: it's re-measured (as wide as its tabs).
        if let Some(b) = tree.get_mut::<TabBar>(bar) {
            b.set_tabs(items, self.selected);
        }
        tree.set_needs_layout();
    }
}

/// What a row of ⌄'s menu does.
#[derive(Debug, PartialEq)]
enum MenuChoice {
    Shell(String),
    Ssh,
    Settings,
}

/// ⌄'s rows for `shells` (each by its name; ids 0..), New SSH Session…
/// and Settings; and the shells, by row id.
fn menu_entries(shells: Vec<String>) -> (Vec<MenuEntry>, Vec<String>) {
    let n = shells.len();
    let mut entries: Vec<MenuEntry> = shells
        .iter()
        .enumerate()
        .map(|(i, p)| MenuRow::new(oxide_terminal::shell_name(p), i).into())
        .collect();
    entries.push(MenuRow::new("New SSH Session…", n).into());
    entries.push(MenuEntry::Separator);
    entries.push(
        MenuRow::new("Settings", n + 1)
            .icon(oxide_ui::icons::general_settings())
            .into(),
    );
    (entries, shells)
}

/// What row `id` of [`menu_entries`]' menu for `shells` does.
fn menu_choice(id: usize, shells: &[String]) -> MenuChoice {
    match shells.get(id) {
        Some(p) => MenuChoice::Shell(p.clone()),
        None if id == shells.len() => MenuChoice::Ssh,
        None => MenuChoice::Settings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_options_menu_lists_shells_then_ssh_then_settings() {
        let shells = vec!["/bin/bash".to_string(), "/bin/zsh".to_string()];
        let (entries, shells) = menu_entries(shells);
        let titles: Vec<String> = entries
            .iter()
            .map(|e| match e {
                MenuEntry::Item(r) => r.title.clone(),
                MenuEntry::Separator => "-".into(),
            })
            .collect();
        assert_eq!(titles, ["bash", "zsh", "New SSH Session…", "-", "Settings"]);
        assert_eq!(
            menu_choice(1, &shells),
            MenuChoice::Shell("/bin/zsh".into())
        );
        assert_eq!(menu_choice(2, &shells), MenuChoice::Ssh);
        assert_eq!(menu_choice(3, &shells), MenuChoice::Settings);
    }

    #[test]
    fn tabs_are_numbered_by_what_they_run() {
        assert_eq!(tab_title("Local", 1), "Local");
        assert_eq!(tab_title("Local", 2), "Local (2)");
        assert_eq!(tab_title("zsh", 1), "zsh");
    }
}
