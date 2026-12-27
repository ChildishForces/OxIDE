//! The Branches popup's dialogs (D-319), as OpenIDEA's: Create New Branch
//! (from `HEAD` or a ref), Rename Branch, and Checkout Tag or Revision. A
//! declarative form (ADR 0003) in the kit's modal `Dialog`: a label, the
//! name (cleaned as it's typed, checked as git would, OK disabled while
//! it's wrong), the error in red, the options as checkboxes.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use oxide_ui::kit::view::{Component, State, View, ViewCx, ViewExt, label, text_field, toggle};
use oxide_ui::kit::widgets::{Dialog, TextField};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::vstack;

use super::model;

/// Which dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NameKind {
    /// From `HEAD` (`None`) or a branch, tag or commit.
    New {
        from: Option<String>,
        remote: bool,
    },
    Rename {
        from: String,
        upstream: bool,
    },
    /// A new agent session's worktree, by its branch (the chat's tab).
    Worktree {
        chat: WidgetId,
        from: String,
    },
    Revision,
    /// New Tag on a commit (D-658).
    Tag {
        at: String,
    },
}

/// What was asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub kind: NameKind,
    pub name: String,
    pub checkout: bool,
    pub overwrite: bool,
    pub unset_upstream: bool,
}

/// The form's state, handed out so its owner can clean and read it.
#[derive(Default)]
struct Handles {
    name: Option<State<String>>,
    checkout: Option<State<bool>>,
    overwrite: Option<State<bool>>,
    unset: Option<State<bool>>,
}

#[derive(Clone)]
struct Form {
    kind: NameKind,
    initial: String,
    existing: Rc<Vec<String>>,
    prefixes: Rc<Vec<String>>,
    handles: Rc<RefCell<Handles>>,
}

impl PartialEq for Form {
    fn eq(&self, o: &Self) -> bool {
        self.kind == o.kind && self.initial == o.initial && Rc::ptr_eq(&self.handles, &o.handles)
    }
}

/// What's wrong with the input, for `kind`.
fn error(kind: &NameKind, name: &str, existing: &[String], overwrite: bool) -> Option<String> {
    match kind {
        NameKind::Revision => name.trim().is_empty().then(|| "Enter a revision".into()),
        NameKind::Tag { .. } if existing.iter().any(|e| e == name) => {
            Some(format!("Tag '{name}' already exists"))
        }
        NameKind::Rename { from, .. } | NameKind::Worktree { from, .. } if name == from => {
            Some("Enter a new name".into())
        }
        _ => model::name_error(name, existing, overwrite),
    }
}

impl Component for Form {
    fn body(&self, cx: &mut ViewCx) -> impl View {
        let name = cx.state(|| self.initial.clone());
        let checkout = cx.state(|| true);
        let overwrite = cx.state(|| false);
        let unset = cx.state(|| false);
        {
            let mut h = self.handles.borrow_mut();
            h.name = Some(name);
            h.checkout = Some(checkout);
            h.overwrite = Some(overwrite);
            h.unset = Some(unset);
        }
        let text = name.get();
        let exists = self.existing.contains(&text);
        let err =
            error(&self.kind, &text, &self.existing, overwrite.get()).filter(|_| !text.is_empty());
        let prompt = match self.kind {
            NameKind::Revision => "Enter a tag, branch or commit hash:",
            NameKind::Tag { .. } => "Enter the name of the new tag:",
            _ => "New branch name:",
        };
        // The local branches' folders that start with what's typed.
        let hints: Vec<String> = match self.kind {
            NameKind::New { .. } | NameKind::Rename { .. } | NameKind::Worktree { .. } => self
                .prefixes
                .iter()
                .filter(|p| p.starts_with(&text) && p.len() > text.len())
                .take(8)
                .cloned()
                .collect(),
            NameKind::Revision | NameKind::Tag { .. } => Vec::new(),
        };
        let new = matches!(self.kind, NameKind::New { .. });
        let has_upstream = matches!(self.kind, NameKind::Rename { upstream: true, .. });
        vstack![
            label(prompt).size(12.0).secondary(),
            text_field("", name).width(392.0),
            err.map(|e| label(e)
                .size(12.0)
                .color(oxide_ui::theme::ERROR_TEXT)
                .wrap()),
            (!hints.is_empty()).then(|| label(format!("Folders: {}", hints.join("  ")))
                .size(12.0)
                .secondary()
                .wrap()),
            new.then(|| toggle("Checkout branch", checkout)),
            (new && exists).then(|| toggle("Overwrite existing branch", overwrite)),
            has_upstream.then(|| toggle("Unset upstream branch", unset)),
        ]
        .spacing(8.0)
        .padding(4.0)
        .frame(Some(400.0), None)
    }
}

/// An open name dialog.
pub struct NameDialog {
    pub overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    handles: Rc<RefCell<Handles>>,
    kind: NameKind,
    existing: Rc<Vec<String>>,
}

/// The first `T` under `id`, depth first.
fn find<T: oxide_ui::kit::Widget + 'static>(
    tree: &mut WidgetTree,
    id: WidgetId,
) -> Option<WidgetId> {
    if tree.get_mut_quiet::<T>(id).is_some() {
        return Some(id);
    }
    for c in tree.children(id).to_vec() {
        if let Some(f) = find::<T>(tree, c) {
            return Some(f);
        }
    }
    None
}

impl NameDialog {
    /// Show `kind`'s dialog; `b` gives the branches (names that exist,
    /// folders to suggest, the current branch).
    pub fn show(tree: &mut WidgetTree, kind: NameKind, b: &oxide_git::Branches) -> Self {
        let existing: Rc<Vec<String>> = Rc::new(match kind {
            NameKind::Tag { .. } => b.tags.clone(),
            _ => b
                .refs
                .iter()
                .filter(|r| !r.remote)
                .map(|r| r.name.clone())
                .collect(),
        });
        let (title, ok, initial) = match &kind {
            NameKind::New { from: None, .. } => (
                "Create New Branch".to_string(),
                "Create",
                b.current.clone().unwrap_or_default(),
            ),
            NameKind::New {
                from: Some(f),
                remote,
            } => (
                format!("Create New Branch from {f}"),
                "Create",
                if *remote {
                    oxide_git::branch_ops::local_name(f).to_string()
                } else {
                    format!("{f}-copy")
                },
            ),
            NameKind::Rename { from, .. } => {
                (format!("Rename Branch {from}"), "Rename", from.clone())
            }
            NameKind::Worktree { from, .. } => {
                ("Rename Worktree".to_string(), "Rename", from.clone())
            }
            NameKind::Revision => ("Checkout Tag or Revision".into(), "Checkout", String::new()),
            NameKind::Tag { at } => (
                format!("Create New Tag On {}", &at[..at.len().min(8)]),
                "Create",
                String::new(),
            ),
        };
        let handles: Rc<RefCell<Handles>> = Rc::default();
        let form = Form {
            kind: kind.clone(),
            initial,
            existing: existing.clone(),
            prefixes: Rc::new(model::prefixes(b)),
            handles: handles.clone(),
        };
        let (overlay, choice) = Dialog::show_with(
            tree,
            &title,
            &[],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                let host = oxide_ui::kit::view::hosting(tree, body, form);
                // The name selected, ready to type over.
                if let Some(f) = find::<TextField>(tree, host) {
                    if let Some(t) = tree.get_mut::<TextField>(f) {
                        t.input.select_all();
                    }
                    tree.set_focus(Some(f));
                }
            })),
            &[ok, "Cancel"],
            0,
            1,
        );
        let mut d = Self {
            overlay,
            choice,
            handles,
            kind,
            existing,
        };
        d.check(tree);
        d
    }

    /// The chat whose worktree it renames: its prompt gets the keys back.
    pub fn chat(&self) -> Option<WidgetId> {
        match self.kind {
            NameKind::Worktree { chat, .. } => Some(chat),
            _ => None,
        }
    }

    /// Clean the name as typed; OK only while it's right.
    fn check(&mut self, tree: &mut WidgetTree) {
        let h = self.handles.borrow();
        let Some(name) = h.name else { return };
        let text = name.get();
        if !matches!(self.kind, NameKind::Revision) {
            let clean = model::clean_name(&text);
            if clean != text {
                name.set(clean);
            }
        }
        let overwrite = h.overwrite.is_some_and(|o| o.get());
        let ok = error(&self.kind, &name.get(), &self.existing, overwrite).is_none();
        drop(h);
        Dialog::set_default_enabled(tree, self.overlay, ok);
    }

    /// `name` typed and the default button pressed (tests).
    #[cfg(test)]
    pub fn answer_for_tests(&self, name: &str) {
        if let Some(n) = self.handles.borrow().name {
            n.set(name.to_string());
        }
        self.choice.set(Some(0));
    }

    /// Each frame: the answer once given (`Some(None)`: cancelled).
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Option<Option<Answer>> {
        self.check(tree);
        let c = self.choice.take()?;
        tree.close_overlay(self.overlay);
        if c != 0 {
            return Some(None);
        }
        let h = self.handles.borrow();
        let get = |s: Option<State<bool>>| s.is_some_and(|s| s.get());
        Some(Some(Answer {
            kind: self.kind.clone(),
            name: h
                .name
                .map(|n| n.get().trim().to_string())
                .unwrap_or_default(),
            checkout: get(h.checkout),
            overwrite: get(h.overwrite),
            unset_upstream: get(h.unset),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxide_git::refs::BranchRef;
    use oxide_ui::kit::{actions, view};

    fn branches() -> oxide_git::Branches {
        oxide_git::Branches {
            current: Some("main".into()),
            refs: vec![
                BranchRef {
                    name: "main".into(),
                    ..Default::default()
                },
                BranchRef {
                    name: "feat/a".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        }
    }

    /// From `HEAD`: the current name, which exists, so Create is off; a
    /// new name typed (spaces cleaned) turns it on; Enter answers.
    #[test]
    fn new_branch_checks_cleans_and_answers() {
        let mut tree = WidgetTree::new();
        let root = tree.add(oxide_ui::kit::widgets::Panel::new(Default::default()));
        tree.set_root(root);
        let mut d = NameDialog::show(
            &mut tree,
            NameKind::New {
                from: None,
                remote: false,
            },
            &branches(),
        );
        view::flush(&mut tree);
        assert!(d.sync(&mut tree).is_none());
        tree.perform_action(&actions::INSERT_NEWLINE);
        assert!(d.sync(&mut tree).is_none(), "'main' exists: Create is off");
        let name = d.handles.borrow().name.unwrap();
        name.set("my new  thing".into());
        view::flush(&mut tree);
        d.sync(&mut tree);
        view::flush(&mut tree);
        assert_eq!(name.get(), "my-new-thing");
        tree.perform_action(&actions::INSERT_NEWLINE);
        let a = d.sync(&mut tree).expect("answered").expect("not cancelled");
        assert_eq!((a.name.as_str(), a.checkout), ("my-new-thing", true));
        assert!(!tree.contains(d.overlay));
    }

    /// Rename: unchanged isn't allowed; Escape cancels.
    #[test]
    fn rename_needs_a_new_name() {
        let mut tree = WidgetTree::new();
        let root = tree.add(oxide_ui::kit::widgets::Panel::new(Default::default()));
        tree.set_root(root);
        let mut d = NameDialog::show(
            &mut tree,
            NameKind::Rename {
                from: "feat/a".into(),
                upstream: true,
            },
            &branches(),
        );
        view::flush(&mut tree);
        d.sync(&mut tree);
        tree.perform_action(&actions::INSERT_NEWLINE);
        assert!(d.sync(&mut tree).is_none());
        tree.perform_action(&actions::CANCEL);
        assert_eq!(d.sync(&mut tree), Some(None));
    }
}
