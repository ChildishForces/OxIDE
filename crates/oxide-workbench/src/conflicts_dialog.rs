//! Git ▸ Resolve Conflicts… (S15), IntelliJ's Conflicts dialog: what
//! stopped ("Merging branch feature into branch main") and every file in
//! conflict with what each side did to it; Accept Yours, Accept Theirs
//! (for the ticked files, else the selected one) and Merge… (the merge
//! tool for the selected one, coming back here when it's applied);
//! Resolve simple conflicts for every file whose conflicts merge word by
//! word; Resolve with an agent hands them to a coding agent's chat. It
//! opens by itself when a pull, merge, rebase or update stops on
//! conflicts.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::rc::Rc;

use oxide_ui::icons;
use oxide_ui::kit::taffy::{Dimension, Size, Style};
use oxide_ui::kit::widgets::{
    Button, ButtonSize, Card, CardRow, Dialog, DialogHeader, Lead, ListView, Panel, Tag,
};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::theme;
use oxide_vcs::StatusKind;

use crate::mcp_pages::{column, row};
use crate::vcs_cards::{self, IconFor};

/// A file in conflict, as the dialog lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflicted {
    /// Absolute.
    pub path: PathBuf,
    /// Its repository (S16: several roots), and the path as shown: from
    /// that root, with its folder first when it isn't the project's.
    pub root: PathBuf,
    pub shown: String,
    pub ours: StatusKind,
    pub theirs: StatusKind,
    /// The change it's in, by its commit's id; `None`: the files on disk.
    pub kept: Option<String>,
    /// What the sides are called, where they aren't yours and theirs.
    pub names: Option<[String; 2]>,
}

/// What a side did to a file.
fn did(kind: StatusKind) -> &'static str {
    match kind {
        StatusKind::Added => "Added",
        StatusKind::Deleted => "Deleted",
        _ => "Modified",
    }
}

/// What the dialog asks of the workbench.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConflictsAsk {
    /// Settle these files with your version (`true`) or theirs.
    Accept(Vec<Conflicted>, bool),
    /// The merge tool for this file.
    Merge(Conflicted),
    /// Resolve every simple conflict.
    ResolveSimple,
    /// Hand these files' conflicts to a coding agent (the ticked files,
    /// else all of them).
    Agent(Vec<Conflicted>),
    Close,
}

#[derive(Default)]
struct Shared {
    files: Vec<Conflicted>,
    ticked: BTreeSet<usize>,
    selected: Option<usize>,
    simple: bool,
    agent: bool,
    merge: Option<usize>,
}

pub struct ConflictsDialog {
    pub overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    shared: Rc<RefCell<Shared>>,
    list: Rc<Cell<Option<WidgetId>>>,
}

/// The sides' colors, wherever the dialog shows them.
const SIDES: [theme::Token; 2] = [theme::GRAPH_1, theme::GRAPH_4];

fn card(f: &Conflicted, ticked: bool, icon_for: &IconFor) -> CardRow {
    let [ours, theirs] = match f.names {
        Some(_) => ["Left", "Right"],
        None => ["Yours", "Theirs"],
    };
    let tag = |side: &str, kind, color| Tag::new(format!("{side}: {}", did(kind)), color);
    let tags = vec![tag(ours, f.ours, SIDES[0]), tag(theirs, f.theirs, SIDES[1])];
    CardRow {
        check: Some(ticked),
        ..vcs_cards::file(&f.shown, icon_for, tags)
    }
}

const WIDE: f32 = 620.0;

/// What a change's two sides are, beside each other.
fn sides(tree: &mut WidgetTree, parent: WidgetId, names: &[String; 2]) {
    let both = tree.add_child(parent, Panel::new(row(10.0)));
    for (i, side) in ["Left", "Right"].into_iter().enumerate() {
        let half = Panel::new(Style {
            flex_grow: 1.0,
            size: Size {
                width: Dimension::length(0.0),
                height: Dimension::auto(),
            },
            ..Default::default()
        });
        let half = tree.add_child(both, half);
        let letter = side.chars().next().unwrap_or(' ');
        let card = CardRow {
            lead: Lead::Tile(letter, SIDES[i].into()),
            title: names[i].clone(),
            detail: side.to_string(),
            ..Default::default()
        };
        tree.add_child(half, Card::new(card));
    }
}

impl ConflictsDialog {
    pub(crate) fn show(
        tree: &mut WidgetTree,
        heading: &str,
        files: Vec<Conflicted>,
        icon_for: IconFor,
    ) -> Self {
        // One change's files are all between the same two.
        let names = files.iter().find_map(|f| f.names.clone());
        let named = names.is_some();
        let accept = match &names {
            Some(_) => ["Accept Left", "Accept Right"],
            None => ["Accept Yours", "Accept Theirs"],
        };
        let shared = Rc::new(RefCell::new(Shared {
            selected: (!files.is_empty()).then_some(0),
            files,
            ..Default::default()
        }));
        let list: Rc<Cell<Option<WidgetId>>> = Rc::default();
        let (sh, l) = (shared.clone(), list.clone());
        let tab: Rc<Cell<Vec<WidgetId>>> = Rc::default();
        let stops = tab.clone();
        let content = move |tree: &mut WidgetTree, body: WidgetId| {
            let all = tree.add_child(body, Panel::new(column(12.0)));
            if let Some(names) = &names {
                sides(tree, all, names);
            }
            let size = (Dimension::length(WIDE), Dimension::length(238.0));
            let frame = tree.add_child(all, vcs_cards::frame(size.0, size.1));
            let (s1, s2, s3, s4) = (sh.clone(), sh.clone(), sh.clone(), sh.clone());
            let n = sh.borrow().files.len();
            let file = move |i: usize| {
                let s = s1.borrow();
                let of = s.files.get(i);
                of.map(|f| card(f, s.ticked.contains(&i), &icon_for))
                    .unwrap_or_default()
            };
            let mut view = ListView::cards(n, file)
                .labeled("Conflicted files")
                .on_select(move |_, i| s2.borrow_mut().selected = Some(i))
                .on_check(move |cx, i| {
                    let mut s = s3.borrow_mut();
                    if !s.ticked.remove(&i) {
                        s.ticked.insert(i);
                    }
                    cx.set_needs_display();
                })
                // Double-click or Enter: the merge tool, as Merge….
                .on_activate(move |_, i| s4.borrow_mut().merge = Some(i));
            view.selected = (n > 0).then_some(0);
            let id = tree.add_child(frame, view);
            tree.set_focus(Some(id));
            l.set(Some(id));
            let tools = tree.add_child(all, Panel::new(row(8.0)));
            let s5 = sh.clone();
            let simple = Button::new("Resolve simple conflicts")
                .size(ButtonSize::Compact)
                .icon(icons::magic_resolve().clone())
                .on_click(move |_| s5.borrow_mut().simple = true);
            let agent = Button::new("Resolve with an agent")
                .size(ButtonSize::Compact)
                .icon(icons::tool_window_agents().clone())
                .on_click(move |_| sh.borrow_mut().agent = true);
            stops.set(vec![
                id,
                tree.add_child(tools, simple),
                tree.add_child(tools, agent),
            ]);
        };
        // A change's heading says it's about conflicts itself.
        let (title, about) = match named {
            true => (heading, "Accept a side for each file, or merge the two."),
            false => ("Conflicts", heading),
        };
        let header = DialogHeader {
            icon: icons::problem_warning(),
            color: theme::WARNING.into(),
            title,
            about,
        };
        let buttons = [accept[0], accept[1], "Merge\u{2026}", "Close"];
        let (overlay, choice) =
            Dialog::show_headed(tree, header, Box::new(content), &buttons, 2, 3);
        Dialog::set_stops(tree, overlay, tab.take());
        Self {
            overlay,
            choice,
            shared,
            list,
        }
    }

    /// The files again (after some were settled): ticks cleared, the
    /// selection kept in range.
    pub fn set_files(&mut self, tree: &mut WidgetTree, files: Vec<Conflicted>) {
        let (n, sel) = {
            let mut s = self.shared.borrow_mut();
            s.files = files;
            s.ticked.clear();
            let n = s.files.len();
            s.selected = s
                .selected
                .map(|i| i.min(n.saturating_sub(1)))
                .filter(|_| n > 0);
            (n, s.selected)
        };
        if let Some(id) = self.list.get()
            && let Some(v) = tree.get_mut::<ListView>(id)
        {
            v.set_rows(n);
            v.selected = sel;
            v.refresh();
        }
    }

    /// The ticked files, else the selected one.
    fn targets(&self) -> Vec<Conflicted> {
        let s = self.shared.borrow();
        if s.ticked.is_empty() {
            s.selected
                .and_then(|i| s.files.get(i).cloned())
                .into_iter()
                .collect()
        } else {
            s.ticked
                .iter()
                .filter_map(|&i| s.files.get(i).cloned())
                .collect()
        }
    }

    /// Each frame: what's asked.
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Vec<ConflictsAsk> {
        let mut out = Vec::new();
        let (simple, merge) = {
            let mut s = self.shared.borrow_mut();
            (std::mem::take(&mut s.simple), s.merge.take())
        };
        if simple {
            out.push(ConflictsAsk::ResolveSimple);
        }
        if std::mem::take(&mut self.shared.borrow_mut().agent) {
            let files = {
                let s = self.shared.borrow();
                if s.ticked.is_empty() {
                    s.files.clone()
                } else {
                    s.ticked
                        .iter()
                        .filter_map(|&i| s.files.get(i).cloned())
                        .collect()
                }
            };
            if !files.is_empty() {
                tree.close_overlay(self.overlay);
                out.push(ConflictsAsk::Agent(files));
                return out;
            }
        }
        if let Some(i) = merge {
            let f = self.shared.borrow().files.get(i).cloned();
            if let Some(f) = f {
                tree.close_overlay(self.overlay);
                out.push(ConflictsAsk::Merge(f));
                return out;
            }
        }
        let Some(c) = self.choice.take() else {
            return out;
        };
        match c {
            0 | 1 => {
                let t = self.targets();
                if !t.is_empty() {
                    out.push(ConflictsAsk::Accept(t, c == 0));
                }
            }
            2 => {
                if let Some(f) = self.targets().into_iter().next() {
                    tree.close_overlay(self.overlay);
                    out.push(ConflictsAsk::Merge(f));
                }
            }
            _ => {
                tree.close_overlay(self.overlay);
                out.push(ConflictsAsk::Close);
            }
        }
        out
    }

    #[cfg(test)]
    pub fn press_for_tests(&self, button: usize) {
        self.choice.set(Some(button));
    }

    #[cfg(test)]
    pub fn tick_for_tests(&self, i: usize) {
        self.shared.borrow_mut().ticked.insert(i);
    }

    #[cfg(test)]
    pub fn agent_for_tests(&self) {
        self.shared.borrow_mut().agent = true;
    }

    #[cfg(test)]
    pub fn simple_for_tests(&self) {
        self.shared.borrow_mut().simple = true;
    }

    #[cfg(test)]
    pub fn files_for_tests(&self) -> Vec<String> {
        self.shared
            .borrow()
            .files
            .iter()
            .map(|f| f.shown.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxide_ui::kit::widgets::Panel;

    fn file(p: &str) -> Conflicted {
        Conflicted {
            path: p.into(),
            root: "/r".into(),
            shown: p.into(),
            ours: StatusKind::Modified,
            theirs: StatusKind::Modified,
            kept: None,
            names: None,
        }
    }

    fn icon() -> IconFor {
        Rc::new(|_: &str| icons::text().clone())
    }

    /// Resolve with an agent: every file, or the ticked ones; the dialog
    /// closes.
    #[test]
    fn resolve_with_an_agent_hands_over_the_files() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let mut d = ConflictsDialog::show(&mut tree, "Merging", vec![file("a"), file("b")], icon());
        d.agent_for_tests();
        assert_eq!(
            d.sync(&mut tree),
            [ConflictsAsk::Agent(vec![file("a"), file("b")])]
        );
        let mut d = ConflictsDialog::show(&mut tree, "Merging", vec![file("a"), file("b")], icon());
        d.tick_for_tests(1);
        d.agent_for_tests();
        assert_eq!(d.sync(&mut tree), [ConflictsAsk::Agent(vec![file("b")])]);
        assert!(d.sync(&mut tree).is_empty());
    }
}
