//! Git ▸ GitHub ▸ Share Project on GitHub… (S24, IntelliJ's): a new
//! repository on an account's GitHub (its name, private or not, a
//! description, the remote's name), then the project pushed to it. A
//! project not yet in Git gets a repository; one without commits is
//! asked which files go into the first ("Add Files for Initial Commit").
//! The push uses your own Git credentials, as every push does.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use oxide_ui::kit::taffy::{Dimension, Style};
use oxide_ui::kit::widgets::{
    Dialog, Label, ListView, Panel, PopUpButton, StyledRow, TextField, Toggle,
};
use oxide_ui::kit::{Action, WidgetId, WidgetTree};

use crate::{Workbench, git, github};

/// Share Project on GitHub…
pub const SHARE: Action = Action::new("git.shareOnGitHub");

/// What the dialog asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Share {
    pub account: github::Account,
    pub name: String,
    pub private: bool,
    pub remote: String,
    pub description: String,
}

/// A repository made, waiting on the first commit's files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Made {
    pub remote: String,
    pub clone: String,
    pub page: String,
}

/// The dialogs open.
pub(crate) enum Sharing {
    Form {
        overlay: WidgetId,
        choice: Rc<Cell<Option<usize>>>,
        accounts: Vec<github::Account>,
        account: Rc<Cell<usize>>,
        name: Rc<RefCell<String>>,
        private: Rc<Cell<bool>>,
        remote: Rc<RefCell<String>>,
        description: Rc<RefCell<String>>,
    },
    Files {
        overlay: WidgetId,
        choice: Rc<Cell<Option<usize>>>,
        files: Rc<RefCell<Vec<(String, bool)>>>,
        message: Rc<RefCell<String>>,
        made: Made,
    },
}

/// A text field filled with `text`, keeping what's typed in `into`.
fn field(text: &str, into: &Rc<RefCell<String>>, placeholder: &str) -> TextField {
    let into = into.clone();
    let mut f = TextField::new(placeholder)
        .width(360.0)
        .on_change(move |_, s| *into.borrow_mut() = s.to_string());
    f.set_text(text);
    f
}

/// Off the UI thread: the repository made, then (when it has commits) the
/// remote added and pushed; else its files, for the first commit.
pub(crate) fn create(root: &Path, s: &Share, token: &str) -> git::Done {
    use oxide_git::cli::git as run;
    let made = github::create_repo(&s.account.api(), token, &s.name, s.private, &s.description)
        .map_err(|e| format!("Can't create the repository: {e}"));
    let (clone, page) = match made {
        Ok(m) => m,
        Err(e) => return git::Done::GitHubShared(Err(e)),
    };
    if !root.join(".git").exists()
        && let Err(e) = run(root, &["init", "-q"])
    {
        return git::Done::GitHubShared(Err(e));
    }
    // An `origin` there already: the new remote is `github`.
    let remotes = run(root, &["remote"]).unwrap_or_default();
    let remote = if s.remote == "origin" && remotes.lines().any(|r| r.trim() == "origin") {
        "github".to_string()
    } else {
        s.remote.clone()
    };
    let made = Made {
        remote,
        clone,
        page,
    };
    if run(root, &["rev-parse", "--verify", "--quiet", "HEAD"]).is_err() {
        let files = run(
            root,
            &["ls-files", "--others", "--cached", "--exclude-standard"],
        )
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .filter(|l| !l.is_empty())
        .collect();
        return git::Done::ShareFiles(made, files);
    }
    git::Done::GitHubShared(push(root, &made))
}

/// The remote added and the current branch pushed to it; the page.
pub(crate) fn push(root: &Path, m: &Made) -> Result<String, String> {
    use oxide_git::cli::git as run;
    run(root, &["remote", "add", &m.remote, &m.clone])?;
    let branch = run(root, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    run(root, &["push", "--set-upstream", &m.remote, branch.trim()])?;
    Ok(m.page.clone())
}

/// The first commit of `files`, then the push.
pub(crate) fn first_commit(
    root: &Path,
    m: &Made,
    files: &[String],
    message: &str,
) -> Result<String, String> {
    use oxide_git::cli::git as run;
    let mut a = vec!["add", "--"];
    a.extend(files.iter().map(String::as_str));
    run(root, &a)?;
    run(root, &["commit", "-q", "-m", message])?;
    push(root, m)
}

impl Workbench {
    /// Share Project on GitHub…: logged in and not shared yet, the dialog.
    pub(crate) fn share_on_github(&mut self, tree: &mut WidgetTree) {
        if let Some(r) = &self.github_repo {
            self.notice = Some(format!("The project is on GitHub already: {}", r.web()));
            return;
        }
        if self.github_accounts.is_empty() {
            self.notice = Some("Log in to GitHub first".into());
            if self.accounts_dialog.is_none() {
                self.accounts_dialog = Some(crate::github_dialogs::AccountsDialog::show(
                    tree,
                    Vec::new(),
                ));
            }
            return;
        }
        if self.sharing.is_some() {
            return;
        }
        let name = self
            .root_dir
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let accounts = self.github_accounts.clone();
        let titles: Vec<String> = accounts.iter().map(|a| a.title()).collect();
        let (account, n, private, remote, description) = (
            Rc::new(Cell::new(0)),
            Rc::new(RefCell::new(name.clone())),
            Rc::new(Cell::new(false)),
            Rc::new(RefCell::new("origin".to_string())),
            Rc::new(RefCell::new(String::new())),
        );
        let (a2, n2, p2, r2, d2) = (
            account.clone(),
            n.clone(),
            private.clone(),
            remote.clone(),
            description.clone(),
        );
        let (overlay, choice) = Dialog::show_with(
            tree,
            "Share Project on GitHub",
            &[],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                tree.add_child(body, Label::new("Repository name:"));
                let first = tree.add_child(body, field(&name, &n2, "Repository name"));
                tree.add_child(
                    body,
                    Toggle::new("Private", false).on_change(move |_, on| p2.set(on)),
                );
                tree.add_child(body, Label::new("Remote:"));
                tree.add_child(body, field("origin", &r2, "origin"));
                tree.add_child(body, Label::new("Description:"));
                tree.add_child(body, field("", &d2, "Optional"));
                if titles.len() > 1 {
                    tree.add_child(body, Label::new("Share by:"));
                    tree.add_child(
                        body,
                        PopUpButton::new(titles.clone(), 0)
                            .width(360.0)
                            .on_change(move |_, i| a2.set(i)),
                    );
                }
                tree.set_focus(Some(first));
            })),
            &["Share", "Cancel"],
            0,
            1,
        );
        self.sharing = Some(Sharing::Form {
            overlay,
            choice,
            accounts,
            account,
            name: n,
            private,
            remote,
            description,
        });
    }

    /// Each frame: the dialogs' answers, the work off the UI thread.
    pub(crate) fn run_sharing(&mut self, tree: &mut WidgetTree) {
        let Some(s) = self.sharing.take() else {
            return;
        };
        match s {
            Sharing::Form {
                overlay,
                choice,
                accounts,
                account,
                name,
                private,
                remote,
                description,
            } => {
                let empty = name.borrow().trim().is_empty() || remote.borrow().trim().is_empty();
                Dialog::set_default_enabled(tree, overlay, !empty);
                match choice.take() {
                    None if tree.is_overlay(overlay) => {
                        self.sharing = Some(Sharing::Form {
                            overlay,
                            choice,
                            accounts,
                            account,
                            name,
                            private,
                            remote,
                            description,
                        });
                    }
                    None => {}
                    Some(0) if empty => {
                        self.sharing = Some(Sharing::Form {
                            overlay,
                            choice,
                            accounts,
                            account,
                            name,
                            private,
                            remote,
                            description,
                        });
                    }
                    Some(c) => {
                        tree.close_overlay(overlay);
                        if c != 0 {
                            return;
                        }
                        let Some(acc) = accounts.get(account.get()).cloned() else {
                            return;
                        };
                        let share = Share {
                            account: acc,
                            name: name.borrow().trim().to_string(),
                            private: private.get(),
                            remote: remote.borrow().trim().to_string(),
                            description: description.borrow().trim().to_string(),
                        };
                        self.start_share(share);
                    }
                }
            }
            Sharing::Files {
                overlay,
                choice,
                files,
                message,
                made,
            } => match choice.take() {
                None if tree.is_overlay(overlay) => {
                    self.sharing = Some(Sharing::Files {
                        overlay,
                        choice,
                        files,
                        message,
                        made,
                    });
                }
                None => {}
                Some(c) => {
                    tree.close_overlay(overlay);
                    if c != 0 {
                        self.notice = Some(format!(
                            "The repository is on GitHub ({}), with nothing pushed yet",
                            made.page
                        ));
                        return;
                    }
                    let chosen: Vec<String> = files
                        .borrow()
                        .iter()
                        .filter(|(_, on)| *on)
                        .map(|(f, _)| f.clone())
                        .collect();
                    let msg = message.borrow().trim().to_string();
                    let msg = if msg.is_empty() {
                        "Initial commit".to_string()
                    } else {
                        msg
                    };
                    let root = self.root_dir.clone();
                    self.git.spawn_free(move || {
                        git::Done::GitHubShared(first_commit(&root, &made, &chosen, &msg))
                    });
                }
            },
        }
    }

    /// The repository made (and pushed), off the UI thread.
    pub(crate) fn start_share(&mut self, share: Share) {
        let Some(token) = github::token(&share.account) else {
            self.notice = Some(format!(
                "No token for {}: log in again",
                share.account.title()
            ));
            return;
        };
        let root: PathBuf = self.root_dir.clone();
        self.notice = Some(format!("Sharing on GitHub as {}…", share.name));
        // The project may not be in Git yet: no repository to run in.
        self.git.spawn_free(move || create(&root, &share, &token));
    }

    /// No commits yet: which files go into the first.
    pub(crate) fn ask_share_files(
        &mut self,
        tree: &mut WidgetTree,
        made: Made,
        files: Vec<String>,
    ) {
        let files = Rc::new(RefCell::new(
            files.into_iter().map(|f| (f, true)).collect::<Vec<_>>(),
        ));
        let message = Rc::new(RefCell::new("Initial commit".to_string()));
        let (f2, m2) = (files.clone(), message.clone());
        let (overlay, choice) = Dialog::show_with(
            tree,
            "Add Files for Initial Commit",
            &[],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                let frame = tree.add_child(
                    body,
                    Panel::new(Style {
                        size: oxide_ui::kit::taffy::Size {
                            width: Dimension::length(420.0),
                            height: Dimension::length(240.0),
                        },
                        ..Default::default()
                    })
                    .focus_frame(),
                );
                let (a, b) = (f2.clone(), f2.clone());
                let n = f2.borrow().len();
                tree.add_child(
                    frame,
                    ListView::styled(n, move |i| {
                        a.borrow()
                            .get(i)
                            .map(|(f, on)| StyledRow {
                                text: f.clone(),
                                check: Some(*on),
                                ..Default::default()
                            })
                            .unwrap_or_default()
                    })
                    .labeled("Files")
                    .on_check(move |cx, i| {
                        if let Some(x) = b.borrow_mut().get_mut(i) {
                            x.1 = !x.1;
                        }
                        cx.set_needs_display();
                    }),
                );
                tree.add_child(body, Label::new("Commit message:"));
                let mut f = TextField::new("Initial commit")
                    .width(420.0)
                    .on_change(move |_, s| *m2.borrow_mut() = s.to_string());
                f.set_text("Initial commit");
                tree.add_child(body, f);
            })),
            &["Commit and Push", "Cancel"],
            0,
            1,
        );
        self.sharing = Some(Sharing::Files {
            overlay,
            choice,
            files,
            message,
            made,
        });
    }

    /// Answer the open dialog (tests): OK, with the files left ticked.
    #[cfg(test)]
    pub(crate) fn answer_share_for_tests(&self, untick: &[&str]) {
        match &self.sharing {
            Some(Sharing::Form { choice, .. }) => choice.set(Some(0)),
            Some(Sharing::Files { choice, files, .. }) => {
                for f in files.borrow_mut().iter_mut() {
                    if untick.contains(&f.0.as_str()) {
                        f.1 = false;
                    }
                }
                choice.set(Some(0));
            }
            None => {}
        }
    }
}
