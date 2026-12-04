//! Create Gist… (S24, IntelliJ's): the editor's selection (or its whole
//! file) or the files selected in the Project view, as a gist on a GitHub
//! account: its file name (for a selection), a description, secret or
//! public, then its page opened in the browser and/or its address
//! copied.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use oxide_editor::EditorView;
use oxide_ui::kit::widgets::{Dialog, Label, PopUpButton, TextField, Toggle};
use oxide_ui::kit::{Action, WidgetId, WidgetTree};

use crate::{Workbench, git, github};

/// Create Gist…
pub const GIST: Action = Action::new("git.createGist");

/// Files larger than this aren't put in a gist.
const MAX: u64 = 1 << 20;

/// What the gist will hold: (file name, text).
pub type Files = Vec<(String, String)>;

/// The dialog open.
pub(crate) struct GistAsk {
    overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    files: Files,
    host: crate::github_share::Host,
    accounts: Vec<github::Account>,
    account: Rc<Cell<usize>>,
    name: Rc<RefCell<String>>,
    description: Rc<RefCell<String>>,
    secret: Rc<Cell<bool>>,
    open: Rc<Cell<bool>>,
    copy: Rc<Cell<bool>>,
}

/// What to do with the gist once made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct After {
    pub open: bool,
    pub copy: bool,
    /// A gist (GitHub's), else a snippet (GitLab's, S24).
    pub gist: bool,
}

/// `POST /gists`: its page.
pub fn create(
    api: &str,
    token: &str,
    files: &Files,
    description: &str,
    public: bool,
) -> Result<String, String> {
    let mut map = serde_json::Map::new();
    for (name, text) in files {
        map.insert(name.clone(), serde_json::json!({ "content": text }));
    }
    let body = serde_json::json!({
        "description": description,
        "public": public,
        "files": map,
    });
    let v = github::call(api, token, "POST", "gists", Some(&body))?;
    v["html_url"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| "GitHub didn't give the gist's address".into())
}

impl Workbench {
    /// What Create Gist would take: the Project view's selected files when
    /// it has the focus, else the editor's selection or its file.
    fn gist_files(&self, tree: &mut WidgetTree) -> Files {
        let editor = self.editors.active().map(|d| (d.editor, d.path.clone()));
        let editor_focused = editor
            .as_ref()
            .is_some_and(|(e, _)| tree.focused() == Some(*e));
        if !editor_focused && let Some((path, selected)) = self.project_tree_selection(tree) {
            let paths: Vec<PathBuf> = if selected.contains(&path) {
                selected
            } else {
                vec![path]
            };
            return paths
                .into_iter()
                .filter(|p| std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() <= MAX))
                .filter_map(|p| {
                    let text = std::fs::read_to_string(&p).ok()?;
                    let name = p.file_name()?.to_string_lossy().into_owned();
                    Some((name, text))
                })
                .collect();
        }
        let Some((id, path)) = editor else {
            return Vec::new();
        };
        let Some(e) = tree.get_mut_quiet::<EditorView>(id) else {
            return Vec::new();
        };
        let name = path.file_name().map_or_else(
            || "snippet.txt".into(),
            |n| n.to_string_lossy().into_owned(),
        );
        let selected = e.buffer.selected_text();
        let text = if selected.is_empty() {
            e.buffer.text()
        } else {
            selected
        };
        vec![(name, text)]
    }

    /// Create Gist…: logged in, the dialog.
    pub(crate) fn create_gist(&mut self, tree: &mut WidgetTree) {
        self.create_shared_snippet(tree, crate::github_share::Host::GitHub);
    }

    /// Create Gist (GitHub) or Create Snippet (GitLab, S24).
    pub(crate) fn create_shared_snippet(
        &mut self,
        tree: &mut WidgetTree,
        host: crate::github_share::Host,
    ) {
        if self.host_accounts(host).is_empty() {
            self.notice = Some(format!("Log in to {} first", host.name()));
            self.show_host_accounts(tree, host);
            return;
        }
        let files = self.gist_files(tree);
        if files.is_empty() || files.iter().all(|(_, t)| t.trim().is_empty()) {
            self.notice = Some("Nothing to put in a gist: select some text or files".into());
            return;
        }
        let accounts = self.host_accounts(host);
        let titles: Vec<String> = accounts.iter().map(|a| a.title()).collect();
        let one = (files.len() == 1).then(|| files[0].0.clone());
        let gist = host == crate::github_share::Host::GitHub;
        let (account, name, description, secret, open, copy) = (
            Rc::new(Cell::new(0)),
            Rc::new(RefCell::new(one.clone().unwrap_or_default())),
            Rc::new(RefCell::new(String::new())),
            Rc::new(Cell::new(true)),
            Rc::new(Cell::new(true)),
            Rc::new(Cell::new(false)),
        );
        let (a2, n2, d2, s2, o2, c2) = (
            account.clone(),
            name.clone(),
            description.clone(),
            secret.clone(),
            open.clone(),
            copy.clone(),
        );
        let count = files.len();
        let (overlay, choice) = Dialog::show_with(
            tree,
            if gist {
                "Create Gist"
            } else {
                "Create Snippet"
            },
            &[],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                if let Some(n) = &one {
                    tree.add_child(body, Label::new("Filename:"));
                    let mut f = TextField::new("Filename")
                        .width(360.0)
                        .on_change(move |_, s| *n2.borrow_mut() = s.to_string());
                    f.set_text(n);
                    tree.add_child(body, f);
                } else {
                    tree.add_child(body, Label::new(format!("{count} files")));
                }
                tree.add_child(
                    body,
                    Label::new(if gist { "Description:" } else { "Title:" }),
                );
                let d = tree.add_child(
                    body,
                    TextField::new("Optional")
                        .width(360.0)
                        .on_change(move |_, s| *d2.borrow_mut() = s.to_string()),
                );
                tree.add_child(
                    body,
                    Toggle::new(if gist { "Secret" } else { "Private" }, true)
                        .on_change(move |_, on| s2.set(on)),
                );
                tree.add_child(
                    body,
                    Toggle::new("Open in browser", true).on_change(move |_, on| o2.set(on)),
                );
                tree.add_child(
                    body,
                    Toggle::new("Copy URL", false).on_change(move |_, on| c2.set(on)),
                );
                if titles.len() > 1 {
                    tree.add_child(body, Label::new("Share by:"));
                    tree.add_child(
                        body,
                        PopUpButton::new(titles.clone(), 0)
                            .width(360.0)
                            .on_change(move |_, i| a2.set(i)),
                    );
                }
                tree.set_focus(Some(d));
            })),
            &[
                if gist {
                    "Create Gist"
                } else {
                    "Create Snippet"
                },
                "Cancel",
            ],
            0,
            1,
        );
        self.gist_ask = Some(GistAsk {
            overlay,
            choice,
            files,
            host,
            accounts,
            account,
            name,
            description,
            secret,
            open,
            copy,
        });
    }

    /// Each frame: the dialog's answer, the gist made off the UI thread.
    pub(crate) fn run_gist(&mut self, tree: &mut WidgetTree) {
        let Some(g) = self.gist_ask.take() else {
            return;
        };
        let Some(c) = g.choice.take() else {
            if tree.is_overlay(g.overlay) {
                self.gist_ask = Some(g);
            }
            return;
        };
        tree.close_overlay(g.overlay);
        if c != 0 {
            return;
        }
        let Some(account) = g.accounts.get(g.account.get()).cloned() else {
            return;
        };
        let host = g.host;
        let Some(token) = host.token(&account) else {
            self.notice = Some(format!("No token for {}: log in again", account.title()));
            return;
        };
        let mut files = g.files;
        if files.len() == 1 {
            let n = g.name.borrow().trim().to_string();
            if !n.is_empty() {
                files[0].0 = n;
            }
        }
        let (description, public) = (g.description.borrow().trim().to_string(), !g.secret.get());
        let gist = host == crate::github_share::Host::GitHub;
        let after = After {
            open: g.open.get(),
            copy: g.copy.get(),
            gist,
        };
        // Without a repository too: a gist needs none.
        self.git.spawn_free(move || {
            let made = if gist {
                create(&account.api(), &token, &files, &description, public)
            } else {
                crate::gitlab::create_snippet(
                    &crate::gitlab::api(&account),
                    &token,
                    &files,
                    &description,
                    !public,
                )
            };
            git::Done::Gist(made, after)
        });
    }

    /// The gist made: opened, copied, said.
    pub(crate) fn gist_made(&mut self, result: Result<String, String>, after: After) {
        match result {
            Ok(url) => {
                if after.copy {
                    oxide_ui::clipboard::set(&url);
                }
                if after.open {
                    oxide_ui::open_url(&url);
                }
                let what = if after.gist { "Gist" } else { "Snippet" };
                self.notice = Some(format!("{what} created: {url}"));
            }
            Err(e) => {
                let what = if after.gist { "gist" } else { "snippet" };
                self.notice = Some(format!("Can't create the {what}: {e}"));
            }
        }
    }

    /// Answer the dialog (tests): Create Gist, public or secret, copied.
    #[cfg(test)]
    pub(crate) fn answer_gist_for_tests(&self, name: &str, secret: bool) {
        if let Some(g) = &self.gist_ask {
            *g.name.borrow_mut() = name.to_string();
            *g.description.borrow_mut() = "A note".into();
            g.secret.set(secret);
            g.open.set(false);
            g.copy.set(true);
            g.choice.set(Some(0));
        }
    }
}
