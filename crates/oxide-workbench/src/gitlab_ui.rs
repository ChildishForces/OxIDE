//! Git ▸ GitLab (S24, IntelliJ's GitLab plugin's): **Manage Accounts…**
//! (log in with a token, log out, the default), **Share Project on
//! GitLab…**, **Open on GitLab** (the file and lines, at the newest commit
//! that's on the remote), **Create Snippet…**; and your projects in Clone.

use std::path::PathBuf;

use oxide_ui::kit::{Action, WidgetTree};

use crate::github::Account;
use crate::github_dialogs::AccountsAsk;
use crate::github_share::Host;
use crate::{Workbench, git, gitlab, state};

pub const ACCOUNTS: Action = Action::new("git.gitlabAccounts");
pub const SHARE: Action = Action::new("git.shareOnGitLab");
pub const OPEN: Action = Action::new("git.openOnGitLab");
pub const SNIPPET: Action = Action::new("git.createSnippet");

const FILE: &str = "gitlab-accounts.json";

impl Workbench {
    /// The accounts, read with the workspace's state.
    pub(crate) fn load_gitlab_accounts(&mut self) {
        if let Some(dir) = state::data_dir() {
            self.gitlab_accounts = gitlab::load_accounts(&dir.join(FILE));
        }
    }

    fn save_gitlab_accounts(&mut self) {
        if let Some(dir) = state::data_dir()
            && let Err(e) = gitlab::save_accounts(&dir.join(FILE), &self.gitlab_accounts)
        {
            self.notice = Some(format!("Can't save the GitLab accounts: {e}"));
        }
    }

    /// The GitLab actions; whether `action` was one.
    pub(crate) fn gitlab_action(&mut self, tree: &mut WidgetTree, action: &Action) -> bool {
        if *action == ACCOUNTS {
            self.show_host_accounts(tree, Host::GitLab);
        } else if *action == SHARE {
            self.share_on(tree, Host::GitLab);
        } else if *action == SNIPPET {
            self.create_shared_snippet(tree, Host::GitLab);
        } else if *action == OPEN {
            let (path, lines) = self.open_on_target(tree);
            self.gitlab_url(path, lines, None, false);
        } else {
            return false;
        }
        true
    }

    /// The active file and its selected lines (1-based), for Open on.
    fn open_on_target(&self, tree: &mut WidgetTree) -> (Option<PathBuf>, Option<(usize, usize)>) {
        let Some(d) = self.editors.active() else {
            return (None, None);
        };
        let lines =
            Self::selected_rows(tree, d.editor).map(|r| (r.start + 1, r.end.max(r.start + 1)));
        (Some(d.path.clone()), lines)
    }

    /// Open on GitLab: the page opened, or (`copy`) its address copied.
    pub(crate) fn gitlab_url(
        &mut self,
        path: Option<PathBuf>,
        lines: Option<(usize, usize)>,
        commit: Option<String>,
        copy: bool,
    ) {
        let Some(project) = self.gitlab_project.clone() else {
            self.notice = Some("The repository has no GitLab remote".into());
            return;
        };
        self.git.spawn(move |root| {
            let g = |a: &[&str]| oxide_git::cli::git(root, a).ok();
            let commit = commit.or_else(|| {
                let head = g(&["rev-parse", "HEAD"])?;
                let pushed =
                    g(&["branch", "-r", "--contains", &head]).is_some_and(|b| !b.trim().is_empty());
                if pushed {
                    Some(head)
                } else {
                    g(&["merge-base", "HEAD", "@{upstream}"]).or(Some(head))
                }
            });
            let done = move |r: Result<String, String>| {
                if copy {
                    git::Done::CopyUrl(r)
                } else {
                    git::Done::OpenUrl(r)
                }
            };
            let Some(commit) = commit else {
                return done(Err("No commits yet".into()));
            };
            let url = match path {
                Some(p) => {
                    let rel = p
                        .strip_prefix(root)
                        .unwrap_or(&p)
                        .components()
                        .map(|c| c.as_os_str().to_string_lossy())
                        .collect::<Vec<_>>()
                        .join("/");
                    gitlab::blob_url(&project, commit.trim(), &rel, p.is_dir(), lines)
                }
                None => project.web(),
            };
            done(Ok(url))
        });
    }

    /// The project's GitLab remote (its upstream's, `origin`, else the
    /// first on a GitLab server), read off the UI thread.
    pub(crate) fn lookup_gitlab_project(&mut self) {
        let servers: Vec<String> = self
            .gitlab_accounts
            .iter()
            .map(|a| a.server.clone())
            .collect();
        self.git.spawn(move |root| {
            let remotes = oxide_git::remotes::list(root).unwrap_or_default();
            let mut order: Vec<&oxide_git::remotes::Remote> =
                remotes.iter().filter(|r| r.name == "origin").collect();
            order.extend(remotes.iter());
            let project = order.into_iter().find_map(|r| {
                let mut p = gitlab::project_of(&r.url)?;
                p.remote = r.name.clone();
                (p.server == "gitlab.com"
                    || p.server.contains("gitlab")
                    || servers.contains(&p.server))
                .then_some(p)
            });
            git::Done::GitLabProject(project)
        });
    }

    /// Each frame: the accounts dialog's asks.
    pub(crate) fn run_gitlab_dialog(&mut self, tree: &mut WidgetTree) {
        let Some(d) = self.gitlab_dialog.as_mut() else {
            return;
        };
        for ask in d.sync(tree) {
            match ask {
                AccountsAsk::Token { server, token } => self.git.spawn_free(move || {
                    git::Done::GitLabLogin(gitlab::whoami(&server, &token).and_then(|a| {
                        gitlab::store_token(&a, &token)?;
                        Ok(a)
                    }))
                }),
                AccountsAsk::Cli { .. } => {}
                AccountsAsk::Remove(a) => {
                    self.gitlab_accounts.retain(|x| *x != a);
                    self.git.spawn_free(move || {
                        gitlab::forget_token(&a);
                        git::Done::GitLabLogin(Err(String::new()))
                    });
                    self.save_gitlab_accounts();
                    let list = self.gitlab_accounts.clone();
                    if let Some(d) = self.gitlab_dialog.as_mut() {
                        d.set_accounts(tree, list, None);
                    }
                }
                AccountsAsk::SetDefault(a) => {
                    self.gitlab_accounts.retain(|x| *x != a);
                    self.gitlab_accounts.insert(0, a.clone());
                    self.save_gitlab_accounts();
                    let list = self.gitlab_accounts.clone();
                    if let Some(d) = self.gitlab_dialog.as_mut() {
                        d.set_accounts(tree, list, Some(&a));
                    }
                }
                AccountsAsk::Open(url) => {
                    oxide_ui::open_url(&url);
                }
                AccountsAsk::Close => self.gitlab_dialog = None,
            }
        }
    }

    /// A login checked: the account kept, or the form again with why not.
    pub(crate) fn gitlab_logged_in(
        &mut self,
        tree: &mut WidgetTree,
        result: Result<Account, String>,
    ) {
        if result.as_ref().is_err_and(|e| e.is_empty()) {
            return;
        }
        if let Ok(a) = &result {
            if !self.gitlab_accounts.contains(a) {
                self.gitlab_accounts.push(a.clone());
            }
            self.save_gitlab_accounts();
            self.notice = Some(format!("Logged in to GitLab as {}", a.title()));
            self.lookup_gitlab_project();
        }
        let list = self.gitlab_accounts.clone();
        match self.gitlab_dialog.as_mut() {
            Some(d) => {
                let sel = result.as_ref().ok().cloned();
                d.set_accounts(tree, list, sel.as_ref());
                d.logged_in(tree, result.map(|_| ()));
            }
            None => {
                if let Err(e) = result {
                    self.notice = Some(format!("GitLab: {e}"));
                }
            }
        }
    }
}
