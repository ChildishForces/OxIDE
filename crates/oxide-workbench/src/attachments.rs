//! More context for an agent's prompt (S11, D-696), as Air's + menu: a
//! folder (a link to it and its files, three levels down, listed on a
//! worker), a commit (its
//! message and changes, from `git show`), a picture of the IDE's window
//! (taken offscreen, saved where the agent can read it, attached as an
//! image is), and one of the agent's skills (from its own skills
//! folders: the user's and the project's).

use std::path::PathBuf;

use oxide_ui::kit::WidgetTree;

use crate::agents::Attachment;
use crate::{CtxAct, Workbench};

/// A worker's answer for an attachment.
pub(crate) enum AttachJob {
    /// The recent commits, for a chat's menu at a point.
    Commits(usize, (f32, f32), Result<Vec<oxide_git::Commit>, String>),
    /// A commit's text, for a chat.
    Commit(usize, String, String, Result<String, String>),
    /// A folder and its listing, for a chat (D-709).
    Folder(usize, PathBuf, String),
}

/// The most of a commit's text attached (its diff beyond is cut).
const COMMIT_MAX: usize = 60_000;

/// A folder as context: its files, three levels down, as a tree.
pub fn folder_listing(
    dir: &std::path::Path,
    root: &std::path::Path,
    excluded: &[String],
) -> String {
    crate::ide_tools::dir_tree(
        dir,
        root,
        3,
        &|rel| oxide_index::is_excluded(rel, excluded),
        400,
    )
}

impl Workbench {
    /// + ▸ Commit…: the recent commits listed on a worker.
    pub(crate) fn list_commits_for(&mut self, chat: usize, at: (f32, f32)) {
        let Some(repo) = &self.git.repo else {
            self.notice = Some("The project isn't under version control".into());
            return;
        };
        let root = repo.root().to_path_buf();
        let tx = self.attach_jobs.0.clone();
        let wake = self.waker.clone();
        std::thread::spawn(move || {
            let r = oxide_git::cli::log_range(&root, "HEAD", 50);
            let _ = tx.send(AttachJob::Commits(chat, at, r));
            if let Some(w) = wake {
                w.wake();
            }
        });
    }

    /// A commit chosen: its text fetched on a worker, then attached.
    pub(crate) fn attach_commit(&mut self, chat: usize, id: String, summary: String) {
        let Some(repo) = &self.git.repo else { return };
        let root = repo.root().to_path_buf();
        let tx = self.attach_jobs.0.clone();
        let wake = self.waker.clone();
        std::thread::spawn(move || {
            let r = oxide_git::cli::git(
                &root,
                &["show", "--stat", "--patch", "--format=fuller", &id],
            );
            let _ = tx.send(AttachJob::Commit(chat, id, summary, r));
            if let Some(w) = wake {
                w.wake();
            }
        });
    }

    /// + ▸ Skills…: the chat's agent's skills, to pick one.
    pub(crate) fn show_skills_menu(&mut self, tree: &mut WidgetTree, chat: usize, at: (f32, f32)) {
        use oxide_ui::kit::widgets::{MenuEntry, MenuRow};
        let home = self
            .client_home
            .clone()
            .or_else(crate::agent_pages::home)
            .unwrap_or_default();
        let skills = self.agents.skills_of(chat, &home);
        let agent = self
            .agents
            .agent_name_of(chat)
            .unwrap_or_else(|| "This agent".into());
        let mut acts = Vec::new();
        let mut entries: Vec<MenuEntry> = Vec::new();
        for s in skills {
            acts.push(CtxAct::AgentAttach(
                chat,
                Attachment::Skill {
                    name: s.name.clone(),
                    path: s.path.clone(),
                },
            ));
            let title = if s.description.is_empty() {
                s.name.clone()
            } else {
                format!(
                    "{} \u{2014} {}",
                    s.name,
                    crate::agents::one_line_pub(&s.description, 60)
                )
            };
            entries.push(MenuRow::new(title, acts.len() - 1).into());
        }
        if entries.is_empty() {
            entries.push(
                MenuRow::new(format!("{agent} has no skills here"), 0)
                    .enabled(false)
                    .into(),
            );
            acts.push(CtxAct::AgentMcpServers);
        }
        self.show_ctx_menu(tree, entries, acts, at);
    }

    /// The + menu's Screenshot of the IDE: the window drawn to a picture after the
    /// next frame, then attached.
    pub(crate) fn capture_for(&mut self, tree: &mut WidgetTree, chat: usize) {
        let dir = std::env::temp_dir().join("oxide-agent-images");
        let _ = std::fs::create_dir_all(&dir);
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        let path = dir.join(format!("oxide-screen-{stamp}.png"));
        self.attach_capture = Some((chat, path, std::time::Instant::now(), false));
        tree.set_needs_layout();
    }

    /// Each frame (with the window at hand): the folder picker opened,
    /// the picture asked for and attached once written, folders chosen
    /// and workers' answers.
    pub(crate) fn run_attachments(&mut self, tree: &mut WidgetTree, cx: &oxide_ui::Cx) {
        if let Some(chat) = self.attach_folder.take() {
            let (chosen, waker) = (self.chosen_folders.clone(), cx.waker());
            oxide_ui::choose_folder(&cx.window, "Attach", move |folder| {
                if let Some(f) = folder {
                    chosen.borrow_mut().push((chat, f));
                }
                waker.wake();
            });
        }
        // Listed on a worker (a big folder takes a while; D-709).
        let folders: Vec<(usize, PathBuf)> = self.chosen_folders.borrow_mut().drain(..).collect();
        for (chat, path) in folders {
            let (root, excluded) = (self.root_dir.clone(), self.excluded.clone());
            let tx = self.attach_jobs.0.clone();
            let wake = self.waker.clone();
            std::thread::spawn(move || {
                let listing = folder_listing(&path, &root, &excluded);
                let _ = tx.send(AttachJob::Folder(chat, path, listing));
                if let Some(w) = wake {
                    w.wake();
                }
            });
        }
        if let Some((chat, path, since, asked)) = self.attach_capture.take() {
            if !asked {
                cx.capture_to(path.clone());
                self.attach_capture = Some((chat, path, since, true));
            } else if path.is_file() {
                self.agents.attach(chat, Attachment::File(path));
            } else if since.elapsed() >= std::time::Duration::from_secs(5) {
                self.notice = Some("Couldn't take a picture of the window".into());
            } else {
                self.attach_capture = Some((chat, path, since, true));
                tree.invalidate_at(
                    oxide_render::Rect::new(0.0, 0.0, 1.0, 1.0),
                    std::time::Instant::now() + std::time::Duration::from_millis(100),
                );
            }
        }
        self.run_attach_jobs(tree);
    }

    /// Workers' answers: the commits' menu, a commit attached.
    pub(crate) fn run_attach_jobs(&mut self, tree: &mut WidgetTree) {
        use oxide_ui::kit::widgets::{MenuEntry, MenuRow};
        let jobs: Vec<AttachJob> = self.attach_jobs.1.try_iter().collect();
        for j in jobs {
            match j {
                AttachJob::Commits(chat, at, Ok(commits)) => {
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| d.as_secs() as i64);
                    let mut acts = Vec::new();
                    let mut entries: Vec<MenuEntry> = Vec::new();
                    for c in commits {
                        acts.push(CtxAct::AgentCommit(chat, c.id.clone(), c.summary.clone()));
                        entries.push(
                            MenuRow::new(
                                format!(
                                    "{}  {}",
                                    c.short(),
                                    crate::agents::one_line_pub(&c.summary, 60)
                                ),
                                acts.len() - 1,
                            )
                            .keys(c.when(now))
                            .into(),
                        );
                    }
                    if entries.is_empty() {
                        self.notice = Some("No commits yet".into());
                        continue;
                    }
                    self.show_ctx_menu(tree, entries, acts, at);
                }
                AttachJob::Commits(_, _, Err(e)) | AttachJob::Commit(_, _, _, Err(e)) => {
                    self.notice = Some(format!("Can't read the commits: {e}"));
                }
                AttachJob::Folder(chat, path, listing) => {
                    self.agents
                        .attach(chat, Attachment::Folder { path, listing });
                }
                AttachJob::Commit(chat, id, summary, Ok(mut text)) => {
                    if text.len() > COMMIT_MAX {
                        let mut cut = COMMIT_MAX;
                        while !text.is_char_boundary(cut) {
                            cut -= 1;
                        }
                        text.truncate(cut);
                        text.push_str("\n[the rest of the changes left out]");
                    }
                    self.agents
                        .attach(chat, Attachment::Commit { id, summary, text });
                }
            }
        }
    }
}
