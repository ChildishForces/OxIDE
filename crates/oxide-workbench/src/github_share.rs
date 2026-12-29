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

/// Where to share (S24): GitHub or GitLab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Host {
    GitHub,
    GitLab,
}

impl Host {
    pub fn name(self) -> &'static str {
        match self {
            Host::GitHub => "GitHub",
            Host::GitLab => "GitLab",
        }
    }

    pub fn api(self, a: &github::Account) -> String {
        match self {
            Host::GitHub => a.api(),
            Host::GitLab => crate::gitlab::api(a),
        }
    }

    pub fn token(self, a: &github::Account) -> Option<String> {
        match self {
            Host::GitHub => github::token(a),
            Host::GitLab => crate::gitlab::token(a),
        }
    }

    /// A new repository (GitHub) or project (GitLab): its clone URL and
    /// page.
    fn create(
        self,
        api: &str,
        token: &str,
        name: &str,
        private: bool,
        description: &str,
    ) -> Result<(String, String), String> {
        match self {
            Host::GitHub => github::create_repo(api, token, name, private, description),
            Host::GitLab => crate::gitlab::create_project(api, token, name, private, description),
        }
    }
}

/// What the dialog asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Share {
    pub host: Host,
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
        host: Host,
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

/// Whether they're the same folder, links followed.
fn same(a: &Path, b: &Path) -> bool {
    a == b
        || a.canonicalize()
            .is_ok_and(|a| b.canonicalize().is_ok_and(|b| a == b))
}

/// Off the UI thread: the repository made, then (when it has commits) the
/// remote added and pushed; else its files, for the first commit.
pub(crate) fn create(root: &Path, s: &Share, token: &str) -> git::Done {
    let made = s
        .host
        .create(
            &s.host.api(&s.account),
            token,
            &s.name,
            s.private,
            &s.description,
        )
        .map_err(|e| format!("Can't create the repository: {e}"));
    let (clone, page) = match made {
        Ok(m) => m,
        Err(e) => return git::Done::GitHubShared(Err(e)),
    };
    let shared = || -> Result<git::Done, String> {
        let vcs = match git::find(root).filter(|r| same(r.root(), root)) {
            Some(vcs) => vcs,
            None => {
                oxide_git::cli::init(root)?;
                git::find(root).ok_or("The project's folder couldn't be made a repository")?
            }
        };
        let hosting = git::hosting(&*vcs)?;
        // An `origin` there already: the new remote is `github`.
        let taken = |name: &str| git::hosted_at(&*vcs).iter().any(|(n, _)| n == name);
        let remote = match s.remote == "origin" && taken("origin") {
            true => s.host.name().to_lowercase(),
            false => s.remote.clone(),
        };
        let made = Made {
            remote,
            clone,
            page,
        };
        Ok(match hosting.uncommitted() {
            Some(files) => git::Done::ShareFiles(made, files),
            None => git::Done::GitHubShared(push(root, &made)),
        })
    };
    shared().unwrap_or_else(|e| git::Done::GitHubShared(Err(e)))
}

/// The remote added and the current branch pushed to it; the page.
pub(crate) fn push(root: &Path, m: &Made) -> Result<String, String> {
    let vcs = git::find(root).ok_or("The project isn't in a repository")?;
    git::hosting(&*vcs)?.share(&m.remote, &m.clone)?;
    Ok(m.page.clone())
}

/// The first commit of `files`, then the push.
pub(crate) fn first_commit(
    root: &Path,
    m: &Made,
    files: &[String],
    message: &str,
) -> Result<String, String> {
    let vcs = git::find(root).ok_or("The project isn't in a repository")?;
    git::hosting(&*vcs)?.first_commit(files, message)?;
    push(root, m)
}

impl Workbench {
    /// Share Project on GitHub…: logged in and not shared yet, the dialog.
    pub(crate) fn share_on_github(&mut self, tree: &mut WidgetTree) {
        self.share_on(tree, Host::GitHub);
    }

    /// Share Project on GitHub or GitLab (S24).
    pub(crate) fn share_on(&mut self, tree: &mut WidgetTree, host: Host) {
        let on = match host {
            Host::GitHub => self.github_repo.as_ref().map(|r| r.web()),
            Host::GitLab => self.gitlab_project.as_ref().map(|p| p.web()),
        };
        if let Some(web) = on {
            self.notice = Some(format!("The project is on {} already: {web}", host.name()));
            return;
        }
        if self.host_accounts(host).is_empty() {
            self.notice = Some(format!("Log in to {} first", host.name()));
            self.show_host_accounts(tree, host);
            return;
        }
        if self.sharing.is_some() {
            return;
        }
        let name = self
            .root_dir
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let accounts = self.host_accounts(host);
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
            &format!("Share Project on {}", host.name()),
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
            host,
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
                host,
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
                            host,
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
                            host,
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
                            host,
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
                            "The repository is made ({}), with nothing pushed yet",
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
        let Some(token) = share.host.token(&share.account) else {
            self.notice = Some(format!(
                "No token for {}: log in again",
                share.account.title()
            ));
            return;
        };
        let root: PathBuf = self.root_dir.clone();
        self.notice = Some(format!(
            "Sharing on {} as {}…",
            share.host.name(),
            share.name
        ));
        // The project may not be in Git yet: no repository to run in.
        self.git.spawn_free(move || create(&root, &share, &token));
    }

    /// A host's accounts (S24).
    pub(crate) fn host_accounts(&self, host: Host) -> Vec<github::Account> {
        match host {
            Host::GitHub => self.github_accounts.clone(),
            Host::GitLab => self.gitlab_accounts.clone(),
        }
    }

    /// A host's accounts dialog, to log in (S24).
    pub(crate) fn show_host_accounts(&mut self, tree: &mut WidgetTree, host: Host) {
        match host {
            Host::GitHub if self.accounts_dialog.is_none() => {
                self.accounts_dialog = Some(crate::github_dialogs::AccountsDialog::show(
                    tree,
                    self.github_accounts.clone(),
                ));
            }
            Host::GitLab if self.gitlab_dialog.is_none() => {
                self.gitlab_dialog = Some(crate::github_dialogs::AccountsDialog::show_for(
                    tree,
                    self.gitlab_accounts.clone(),
                    crate::gitlab::FORGE,
                ));
            }
            _ => {}
        }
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
