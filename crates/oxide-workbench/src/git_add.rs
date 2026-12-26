//! Adding files to Git (S24, IntelliJ's Add to VCS): **Git ▸ Add** (⌥⌘A)
//! on the Project view's selection or the open file, ignored files only
//! after asking (`git add -f`); and new files: added, asked about, or
//! left, as **When files are created** says (Settings ▸ Version Control
//! ▸ Confirmation).

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use oxide_ui::kit::view::{Component, State, View, ViewCx, ViewExt, label, toggle};
use oxide_ui::kit::widgets::Dialog;
use oxide_ui::kit::{Action, WidgetId, WidgetTree};
use oxide_ui::vstack;

use crate::Workbench;
use crate::settings::{Scope, SettingDef};

/// Git ▸ Add.
pub const ADD: Action = Action::new("git.add");

/// What happens to a file made in the project.
pub const NEW_FILES_KEY: &str = "git.add_new_files";

pub fn settings() -> Vec<SettingDef> {
    vec![
        SettingDef::choice(
            NEW_FILES_KEY,
            "When files are created",
            "Version Control/Confirmation",
            &[("ask", "Ask"), ("silently", "Add silently"), ("never", "Do not add")],
            "ask",
        )
        .help("Files made in the project (New, paste, a language's items): added to Git, asked about first, or left unversioned.")
        .per_project(),
    ]
}

/// The new-file question's form: its message and "Don't ask again".
#[derive(Clone)]
struct Form {
    message: String,
    again: Rc<Cell<Option<State<bool>>>>,
}

impl PartialEq for Form {
    fn eq(&self, o: &Self) -> bool {
        Rc::ptr_eq(&self.again, &o.again)
    }
}

impl Component for Form {
    fn body(&self, cx: &mut ViewCx) -> impl View {
        let again = cx.state(|| false);
        self.again.set(Some(again));
        vstack![
            label(self.message.clone()).size(12.0).wrap(),
            toggle("Don't ask again", again),
        ]
        .spacing(10.0)
        .padding(4.0)
        .frame(Some(420.0), None)
    }
}

/// An open question: its dialog, its answer, "Don't ask again", and the
/// files; or the ignored files' confirmation.
pub(crate) enum Asking {
    NewFiles {
        overlay: WidgetId,
        choice: Rc<Cell<Option<usize>>>,
        again: Rc<Cell<Option<State<bool>>>>,
        paths: Vec<PathBuf>,
    },
    Ignored {
        overlay: WidgetId,
        choice: Rc<Cell<Option<usize>>>,
        paths: Vec<PathBuf>,
    },
}

fn names(root: &Path, paths: &[PathBuf]) -> String {
    let shown: Vec<String> = paths
        .iter()
        .take(5)
        .map(|p| p.strip_prefix(root).unwrap_or(p).display().to_string())
        .collect();
    let more = paths.len().saturating_sub(5);
    if more > 0 {
        format!("{} and {more} more", shown.join(", "))
    } else {
        shown.join(", ")
    }
}

impl Workbench {
    /// Whether `path` is ignored by Git (it or a folder it's in).
    pub(crate) fn git_ignored(&self, path: &Path) -> bool {
        path.ancestors()
            .any(|p| matches!(self.git.status.get(p), Some(oxide_git::StatusKind::Ignored)))
    }

    /// Whether `path` is in a repository and not yet in Git.
    fn unversioned(&self, path: &Path) -> bool {
        self.git.root_of(path).is_some()
            && (path.is_dir()
                || matches!(
                    self.git.status.get(path),
                    Some(oxide_git::StatusKind::Untracked)
                )
                || self.git_ignored(path))
    }

    /// Git ▸ Add (⌥⌘A): the Project view's selection, else the open file.
    pub(crate) fn git_add_action(&mut self, tree: &mut WidgetTree) {
        let targets: Vec<PathBuf> = match self.project_tree_selection(tree) {
            Some((path, selected)) if selected.contains(&path) => selected,
            Some((path, _)) => vec![path],
            None => self
                .editors
                .active()
                .map(|d| vec![d.path.clone()])
                .unwrap_or_default(),
        };
        let targets: Vec<PathBuf> = targets
            .into_iter()
            .filter(|p| self.unversioned(p))
            .collect();
        if targets.is_empty() {
            self.notice = Some("Nothing to add: the files are in Git already".into());
            return;
        }
        self.git_add(tree, targets);
    }

    /// Add `paths`; ignored ones only once confirmed.
    pub(crate) fn git_add(&mut self, tree: &mut WidgetTree, paths: Vec<PathBuf>) {
        let (ignored, plain): (Vec<PathBuf>, Vec<PathBuf>) =
            paths.into_iter().partition(|p| self.git_ignored(p));
        if !plain.is_empty() {
            self.git_file_act(tree, crate::GitFileAct::Add(plain));
        }
        if ignored.is_empty() {
            return;
        }
        let root = self.root_dir.clone();
        let message = format!(
            "{} {} ignored by Git. Add {} anyway?",
            names(&root, &ignored),
            if ignored.len() == 1 { "is" } else { "are" },
            if ignored.len() == 1 { "it" } else { "them" }
        );
        let (overlay, choice) = Dialog::show(
            tree,
            "Add Ignored Files",
            &[&message],
            &["Add", "Cancel"],
            0,
            1,
        );
        self.git_asking = Some(Asking::Ignored {
            overlay,
            choice,
            paths: ignored,
        });
    }

    /// Files just made in the project: added, asked about, or left.
    pub(crate) fn git_files_created(&mut self, tree: &mut WidgetTree, paths: Vec<PathBuf>) {
        let paths: Vec<PathBuf> = paths
            .into_iter()
            .filter(|p| self.git.root_of(p).is_some() && !self.git_ignored(p))
            .collect();
        if paths.is_empty() || self.git_asking.is_some() {
            return;
        }
        match self.settings.text(NEW_FILES_KEY).as_str() {
            "never" => {}
            "silently" => self.git_file_act(tree, crate::GitFileAct::Add(paths)),
            _ => {
                let root = self.root_dir.clone();
                let form = Form {
                    message: format!("Do you want to add {} to Git?", names(&root, &paths)),
                    again: Rc::default(),
                };
                let again = form.again.clone();
                let (overlay, choice) = Dialog::show_with(
                    tree,
                    if paths.len() == 1 {
                        "Add File to Git"
                    } else {
                        "Add Files to Git"
                    },
                    &[],
                    Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                        oxide_ui::kit::view::hosting(tree, body, form);
                    })),
                    &["Add", "Cancel"],
                    0,
                    1,
                );
                self.git_asking = Some(Asking::NewFiles {
                    overlay,
                    choice,
                    again,
                    paths,
                });
            }
        }
    }

    /// Each frame: the questions' answers.
    pub(crate) fn run_git_add(&mut self, tree: &mut WidgetTree) {
        let Some(asking) = self.git_asking.take() else {
            return;
        };
        match asking {
            Asking::Ignored {
                overlay,
                choice,
                paths,
            } => match choice.get() {
                Some(c) => {
                    tree.close_overlay(overlay);
                    if c == 0 {
                        self.git_force_add(paths);
                    }
                }
                None if tree.is_overlay(overlay) => {
                    self.git_asking = Some(Asking::Ignored {
                        overlay,
                        choice,
                        paths,
                    });
                }
                None => {}
            },
            Asking::NewFiles {
                overlay,
                choice,
                again,
                paths,
            } => match choice.get() {
                Some(c) => {
                    tree.close_overlay(overlay);
                    let add = c == 0;
                    // Don't ask again: the answer becomes the setting.
                    if again.get().is_some_and(|s| s.get()) {
                        let v = if add { "silently" } else { "never" };
                        self.settings.set(
                            NEW_FILES_KEY,
                            Some(serde_json::Value::from(v)),
                            Scope::Project,
                        );
                        self.save_settings();
                    }
                    if add {
                        self.git_file_act(tree, crate::GitFileAct::Add(paths));
                    }
                }
                None if tree.is_overlay(overlay) => {
                    self.git_asking = Some(Asking::NewFiles {
                        overlay,
                        choice,
                        again,
                        paths,
                    });
                }
                None => {}
            },
        }
    }

    /// `git add -f` (ignored files), each in its repository.
    fn git_force_add(&mut self, paths: Vec<PathBuf>) {
        let mut by_root: Vec<(PathBuf, Vec<String>)> = Vec::new();
        for p in &paths {
            let Some((root, rel)) = self.root_rel(p) else {
                continue;
            };
            match by_root.iter_mut().find(|(r, _)| *r == root) {
                Some((_, v)) => v.push(rel),
                None => by_root.push((root, vec![rel])),
            }
        }
        for (root, rels) in by_root {
            self.git.run_at(&root, "Add to Git", move |root| {
                let mut args = vec!["add", "-f", "--"];
                args.extend(rels.iter().map(String::as_str));
                oxide_git::cli::git(root, &args).map(|_| String::new())
            });
        }
    }

    /// Answer the open question (tests): its button, and Don't ask again.
    #[cfg(test)]
    pub(crate) fn answer_git_add_for_tests(&self, button: usize, again: bool) {
        match &self.git_asking {
            Some(Asking::NewFiles {
                choice, again: a, ..
            }) => {
                if let Some(s) = a.get() {
                    s.set(again);
                }
                choice.set(Some(button));
            }
            Some(Asking::Ignored { choice, .. }) => choice.set(Some(button)),
            None => {}
        }
    }
}
