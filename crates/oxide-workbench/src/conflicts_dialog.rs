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

use oxide_ui::kit::taffy::{Dimension, Style};
use oxide_ui::kit::widgets::{Dialog, Label, Link, ListView, Panel, StyledRow};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_vcs::StatusKind;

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

fn row(f: &Conflicted, ticked: bool) -> StyledRow {
    let [ours, theirs] = match f.names {
        Some(_) => ["Left", "Right"],
        None => ["Yours", "Theirs"],
    };
    let detail = format!(
        "    {ours}: {}  \u{b7}  {theirs}: {}",
        did(f.ours),
        did(f.theirs)
    );
    let text = format!("{}{detail}", f.shown);
    StyledRow {
        spans: vec![(
            f.shown.len()..text.len(),
            oxide_ui::theme::UI_TEXT_SECONDARY.get().into(),
        )],
        text,
        check: Some(ticked),
        ..Default::default()
    }
}

impl ConflictsDialog {
    pub fn show(tree: &mut WidgetTree, heading: &str, files: Vec<Conflicted>) -> Self {
        // One change's files are all between the same two.
        let names = files.iter().find_map(|f| f.names.clone());
        let mut said = vec![heading.to_string()];
        if let Some([left, right]) = &names {
            said.extend([format!("Left: {left}"), format!("Right: {right}")]);
        }
        let accept = match names {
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
        let (overlay, choice) = Dialog::show_with(
            tree,
            "Conflicts",
            &[],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                for line in &said {
                    tree.add_child(
                        body,
                        Label::new(line.clone())
                            .color(oxide_ui::theme::UI_TEXT_SECONDARY)
                            .wrap(620.0),
                    );
                }
                let frame = tree.add_child(
                    body,
                    Panel::new(Style {
                        size: oxide_ui::kit::taffy::Size {
                            width: Dimension::length(620.0),
                            height: Dimension::length(220.0),
                        },
                        ..Default::default()
                    })
                    .focus_frame(),
                );
                let (s1, s2, s3, s4) = (sh.clone(), sh.clone(), sh.clone(), sh.clone());
                let n = sh.borrow().files.len();
                let id = tree.add_child(
                    frame,
                    ListView::styled(n, move |i| {
                        let s = s1.borrow();
                        s.files
                            .get(i)
                            .map(|f| row(f, s.ticked.contains(&i)))
                            .unwrap_or_default()
                    })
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
                    .on_activate(move |_, i| s4.borrow_mut().merge = Some(i)),
                );
                if let Some(v) = tree.get_mut::<ListView>(id) {
                    v.selected = (n > 0).then_some(0);
                }
                tree.set_focus(Some(id));
                l.set(Some(id));
                let s5 = sh.clone();
                tree.add_child(
                    body,
                    Link::new("Resolve simple conflicts")
                        .on_click(move |_| s5.borrow_mut().simple = true),
                );
                let s6 = sh.clone();
                tree.add_child(
                    body,
                    Link::new("Resolve with an agent")
                        .on_click(move |_| s6.borrow_mut().agent = true),
                );
            })),
            &[accept[0], accept[1], "Merge…", "Close"],
            2,
            3,
        );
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

    /// Resolve with an agent: every file, or the ticked ones; the dialog
    /// closes.
    #[test]
    fn resolve_with_an_agent_hands_over_the_files() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let mut d = ConflictsDialog::show(&mut tree, "Merging", vec![file("a"), file("b")]);
        d.agent_for_tests();
        assert_eq!(
            d.sync(&mut tree),
            [ConflictsAsk::Agent(vec![file("a"), file("b")])]
        );
        let mut d = ConflictsDialog::show(&mut tree, "Merging", vec![file("a"), file("b")]);
        d.tick_for_tests(1);
        d.agent_for_tests();
        assert_eq!(d.sync(&mut tree), [ConflictsAsk::Agent(vec![file("b")])]);
        assert!(d.sync(&mut tree).is_empty());
    }
}
