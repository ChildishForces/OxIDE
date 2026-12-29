//! Git ▸ Push… (⌘⇧K, D-650), IntelliJ's Push Commits dialog
//! (`VcsPushDialog`, `GitPushTargetPanel`, `GitPushOptionsPanel`): the
//! target ("main → origin : main", the remote chosen and the branch
//! edited; "New" when it doesn't exist there; Define remote without one),
//! a banner when the push would be rejected, the outgoing commits beside
//! the selected one's files (double-click: its diff), Push tags (All or
//! Current Branch) and Run Git hooks (when there's a pre-push hook), and
//! Push with Force Push under its ▾ (refused for a protected branch).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use oxide_ui::icons;
use oxide_ui::kit::taffy::{Dimension, FlexDirection, LengthPercentage, Size, Style};
use oxide_ui::kit::widgets::{
    Button, ContextMenu, Dialog, DialogHeader, Label, ListView, MenuEntry, MenuRow, Panel, Pill,
    PopUpButton, Tag, TextField, Toggle,
};
use oxide_ui::kit::{OverlayOptions, Placement, WidgetId, WidgetTree};
use oxide_ui::theme;
use oxide_vcs::{PushInfo, PushRequest, Repository, StatusKind, TagMode};

use crate::vcs_cards::{self, IconFor, count};

/// Each outgoing commit's files: (status letter, path in the repository).
pub type CommitFiles = HashMap<String, Vec<(char, String)>>;

/// What the dialog is shown with (read off the UI thread): the push, its
/// commits' files, and GitHub's protected branches (when asked for).
#[derive(Clone, Debug, PartialEq)]
pub struct Loaded {
    pub info: PushInfo,
    pub files: CommitFiles,
    pub github: Vec<String>,
}

/// Read what a push to `remote`'s `target` would send (`None`s: the
/// branch's own), its commits' files, and GitHub's rules if `github`.
pub fn load(
    repo: &dyn Repository,
    local: Option<&str>,
    remote: Option<&str>,
    target: Option<&str>,
    github: bool,
) -> Result<Loaded, String> {
    let info = crate::git::remote(repo)?.outgoing(local, remote, target)?;
    let mut files = CommitFiles::new();
    for c in &info.commits {
        let f = repo.commit_files(&c.id).unwrap_or_default();
        files.insert(
            c.id.clone(),
            f.into_iter()
                .map(|f| {
                    // From the repository's folder, as the dialog lists them.
                    let p = f.path.strip_prefix(repo.root()).unwrap_or(&f.path);
                    (f.kind.letter(), p.to_string_lossy().into_owned())
                })
                .collect(),
        );
    }
    let github = match (&info.remote, github) {
        (Some(r), true) => {
            let all = crate::git::hosted_at(repo).into_iter();
            let url = all.filter(|(name, _)| name == r).map(|(_, url)| url).next();
            url.map_or_else(Vec::new, |u| oxide_git::push::github_protected(&u))
        }
        _ => Vec::new(),
    };
    Ok(Loaded {
        info,
        files,
        github,
    })
}

/// Whether `branch` (a remote branch's name, without its remote) is
/// protected by `patterns` (IntelliJ's: each a whole-name regular
/// expression; an invalid one is skipped).
pub(crate) fn is_protected(branch: &str, patterns: &[String]) -> bool {
    patterns.iter().any(|p| {
        let p = p.trim();
        !p.is_empty()
            && regex::Regex::new(&format!("^(?:{p})$")).is_ok_and(|re| re.is_match(branch))
    })
}

/// The protected branch patterns a setting holds: comma- or
/// semicolon-separated, IntelliJ's field's way.
pub(crate) fn patterns(setting: &str) -> Vec<String> {
    setting
        .split([',', ';'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// What the dialog asks.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// Push (force: Force Push, with lease or not as the settings say).
    Push {
        request: PushRequest,
        force: bool,
    },
    Cancel,
    /// A file of a commit: its diff (commit, parent, path).
    Diff {
        commit: String,
        parent: Option<String>,
        path: String,
    },
    /// Define remote (no remote yet).
    DefineRemote,
    /// The remote or target changed: the commits again.
    Reload {
        remote: String,
        target: String,
    },
}

/// The Push ▾ menu's choice cell, while it's open.
type MenuChoice = Rc<RefCell<Option<Rc<Cell<Option<usize>>>>>>;

/// What the form holds as it's edited.
#[derive(Default)]
pub(crate) struct Form {
    pub(crate) remote: usize,
    pub(crate) target: String,
    pub(crate) tags: bool,
    pub(crate) tag_mode: usize,
    pub(crate) hooks: bool,
    pub(crate) selected: Option<usize>,
    asked: Vec<Outcome>,
}

pub struct PushDialog {
    pub overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    pub info: PushInfo,
    form: Rc<RefCell<Form>>,
    /// The Push ▾'s menu's choice, while it's open.
    menu_choice: MenuChoice,
    /// The target as the commits were found for.
    shown_for: (String, String),
}

const CANCEL: usize = 1;
const FORCE: usize = 2;

fn row(gap: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Row,
        align_items: oxide_ui::kit::taffy::AlignItems::CENTER,
        gap: Size {
            width: LengthPercentage::length(gap),
            height: LengthPercentage::length(0.0),
        },
        ..Default::default()
    }
}

/// IntelliJ's divergence banner (`push.divergence.banner.*`).
pub fn banner(info: &PushInfo, force: Force) -> Option<String> {
    let n = info.diverged;
    if n == 0 {
        return None;
    }
    let branch = info.branch.clone().unwrap_or_default();
    let (commits, it) = if n == 1 {
        ("1 remote commit is", "it")
    } else {
        ("", "them")
    };
    let count = if n == 1 {
        commits.to_string()
    } else {
        format!("{n} remote commits are")
    };
    Some(if force == Force::Never {
        format!(
            "Push will be rejected, branch \u{2018}{branch}\u{2019} has diverged from the server: {count} not in your local branch. Update the project first."
        )
    } else if force == Force::Protected {
        format!(
            "Push will be rejected, branch \u{2018}{branch}\u{2019} has diverged from the remote: {count} not in your local branch. The target branch is protected, so update the project first."
        )
    } else {
        format!(
            "Push will be rejected, branch \u{2018}{branch}\u{2019} has diverged from the remote: {count} not in your local branch. To keep {it}, update the project first. To replace {it}, use Force Push."
        )
    })
}

/// What Push would do, in a line.
fn about(info: &PushInfo) -> String {
    let Some(remote) = info.remote.as_ref().filter(|_| info.branch.is_some()) else {
        return String::new();
    };
    let n = info.commits.len();
    let commits = match info.more {
        true => format!("More than {}", count(n, "commit")),
        false => count(n, "commit"),
    };
    match (n, info.target_exists) {
        (0, true) => format!("{remote} has all of this branch's commits."),
        (0, false) => format!("A new branch at {remote}, with no new commits."),
        (_, true) => format!("{commits} for {remote}."),
        (_, false) => format!("{commits} for {remote}, on a new branch."),
    }
}

/// Whether the remote's commits can be replaced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Force {
    Allowed,
    /// The target branch is protected.
    Protected,
    /// The system isn't Git: it has neither that nor tags.
    Never,
}

impl PushDialog {
    /// Show it for what was read, the tags mode last
    /// chosen, whether Force Push is offered, the repository's name for the
    /// title, and what the last commit's checks say (D-652: "Commit
    /// contains problems: …").
    pub fn show(
        tree: &mut WidgetTree,
        repo: &str,
        Loaded { info, files, .. }: Loaded,
        icon_for: IconFor,
        tags: Option<TagMode>,
        force: Force,
        checks: Option<String>,
    ) -> Self {
        let git = force != Force::Never;
        let protected = force == Force::Protected;
        let form = Rc::new(RefCell::new(Form {
            remote: info
                .remote
                .as_ref()
                .and_then(|r| info.remotes.iter().position(|x| x == r))
                .unwrap_or(0),
            target: info.target.clone(),
            tags: git && tags.is_some(),
            tag_mode: usize::from(tags == Some(TagMode::Follow)),
            hooks: true,
            selected: (!info.commits.is_empty()).then_some(0),
            asked: Vec::new(),
        }));
        let files = Rc::new(files);
        let commits: Rc<Vec<oxide_vcs::Commit>> = Rc::new(info.commits.clone());
        let i2 = info.clone();
        let (f2, files2, commits2) = (form.clone(), files.clone(), commits.clone());
        let content: oxide_ui::kit::widgets::DialogContent = Box::new(move |tree, body| {
            build(
                tree,
                body,
                &i2,
                &f2,
                files2,
                icon_for,
                commits2,
                force,
                checks.as_deref(),
            );
        });
        let title = format!("Push Commits to {repo}");
        let about = about(&info);
        let header = DialogHeader {
            icon: icons::vcs_push(),
            color: theme::POSITIVE.into(),
            title: &title,
            about: &about,
        };
        let menu_choice: MenuChoice = Rc::default();
        let (overlay, choice) =
            Dialog::show_headed(tree, header, content, &["Push", "Cancel"], 0, 1);
        // Push ▾ Force Push (IntelliJ's ComplexPushAction).
        if let Some(b) = Dialog::button(tree, overlay, 0) {
            let can_push = info.remote.is_some() && info.branch.is_some();
            if let Some(btn) = tree.get_mut::<Button>(b) {
                btn.set_enabled(can_push && (!info.commits.is_empty() || !info.target_exists));
                let m = menu_choice.clone();
                if git {
                    btn.set_menu(move |cx| {
                        let chosen: Rc<Cell<Option<usize>>> = Rc::default();
                        let mut row =
                            MenuRow::new("Force Push", FORCE).enabled(!protected && can_push);
                        if protected {
                            row.title = "Force Push (prohibited: the branch is protected)".into();
                        }
                        cx.show_overlay(
                            ContextMenu::new(vec![MenuEntry::Item(row)], chosen.clone()),
                            cx.bounds(),
                            OverlayOptions {
                                placement: Placement::Below,
                                gap: 2.0,
                                takes_keys_first: true,
                                dismiss_on_outside_click: true,
                                window: Default::default(),
                            },
                        );
                        *m.borrow_mut() = Some(chosen);
                    });
                }
            }
        }
        PushDialog {
            overlay,
            choice,
            menu_choice,
            shown_for: (info.remote.clone().unwrap_or_default(), info.target.clone()),
            info,
            form,
        }
    }

    /// Each frame: what was asked, once.
    pub fn poll(&mut self, tree: &mut WidgetTree) -> Option<Outcome> {
        // Force Push from the ▾.
        let forced = self
            .menu_choice
            .borrow()
            .as_ref()
            .is_some_and(|m| m.get() == Some(FORCE));
        if forced {
            *self.menu_choice.borrow_mut() = None;
            self.choice.set(Some(FORCE));
        }
        if let Some(o) = {
            let mut f = self.form.borrow_mut();
            (!f.asked.is_empty()).then(|| f.asked.remove(0))
        } {
            return Some(o);
        }
        // The target edited, or another remote: its commits again (when
        // the field rests on a name).
        let (remote, target) = {
            let f = self.form.borrow();
            (
                self.info.remotes.get(f.remote).cloned().unwrap_or_default(),
                f.target.trim().to_string(),
            )
        };
        if (remote.clone(), target.clone()) != self.shown_for && !target.is_empty() {
            self.shown_for = (remote.clone(), target.clone());
            return Some(Outcome::Reload { remote, target });
        }
        let c = self.choice.get()?;
        if !tree.is_overlay(self.overlay) && c != CANCEL {
            return Some(Outcome::Cancel);
        }
        self.choice.set(None);
        if c == CANCEL {
            self.close(tree);
            return Some(Outcome::Cancel);
        }
        let f = self.form.borrow();
        let request = PushRequest {
            remote,
            branch: self.info.branch.clone().unwrap_or_default(),
            target,
            set_upstream: !self.info.has_upstream,
            force: None,
            tags: f.tags.then(|| {
                if f.tag_mode == 1 {
                    TagMode::Follow
                } else {
                    TagMode::All
                }
            }),
            no_verify: self.info.pre_push_hook && !f.hooks,
        };
        Some(Outcome::Push {
            request,
            force: c == FORCE,
        })
    }

    pub fn close(&self, tree: &mut WidgetTree) {
        if tree.is_overlay(self.overlay) {
            tree.close_overlay(self.overlay);
        }
    }

    /// The form's choices as tests would make them.
    #[cfg(test)]
    pub(crate) fn edit_for_tests(&self, f: impl FnOnce(&mut Form)) {
        f(&mut self.form.borrow_mut());
    }

    #[cfg(test)]
    pub fn choose_for_tests(&self, c: usize) {
        self.choice.set(Some(c));
    }
}

/// The dialog's body.
#[allow(clippy::too_many_arguments)]
fn build(
    tree: &mut WidgetTree,
    body: WidgetId,
    info: &PushInfo,
    form: &Rc<RefCell<Form>>,
    files: Rc<CommitFiles>,
    icon_for: IconFor,
    commits: Rc<Vec<oxide_vcs::Commit>>,
    force: Force,
    checks: Option<&str>,
) {
    let col = tree.add_child(
        body,
        Panel::new(Style {
            flex_direction: FlexDirection::Column,
            gap: Size {
                width: LengthPercentage::length(0.0),
                height: LengthPercentage::length(12.0),
            },
            size: Size {
                width: Dimension::length(760.0),
                height: Dimension::auto(),
            },
            ..Default::default()
        }),
    );
    // The target: branch → remote : target.
    let target_row = tree.add_child(col, Panel::new(row(6.0)));
    match &info.branch {
        None => {
            tree.add_child(
                target_row,
                Label::new("Detached HEAD: check out a branch to push").color(theme::ERROR_TEXT),
            );
        }
        Some(b) => {
            tree.add_child(target_row, Pill(Tag::new(b.as_str(), theme::GRAPH_1)));
            let arrow = Label::new("\u{2192}").color(theme::UI_TEXT_SECONDARY);
            tree.add_child(target_row, arrow);
            if info.remotes.is_empty() {
                let f = form.clone();
                tree.add_child(
                    target_row,
                    oxide_ui::kit::widgets::Link::new("Define remote")
                        .on_click(move |_| f.borrow_mut().asked.push(Outcome::DefineRemote)),
                );
            } else {
                if info.remotes.len() > 1 {
                    let f = form.clone();
                    let sel = form.borrow().remote;
                    tree.add_child(
                        target_row,
                        PopUpButton::new(info.remotes.clone(), sel)
                            .on_change(move |_, i| f.borrow_mut().remote = i),
                    );
                } else {
                    tree.add_child(target_row, Label::new(info.remotes[0].clone()));
                }
                tree.add_child(target_row, Label::new("/").color(theme::UI_TEXT_MUTED));
                let f = form.clone();
                let mut field = TextField::new("branch")
                    .width(220.0)
                    .on_change(move |_, t| f.borrow_mut().target = t.to_string());
                field.set_text(info.target.clone());
                tree.add_child(target_row, field);
                if !info.target_exists {
                    tree.add_child(target_row, Pill(Tag::new("New", theme::POSITIVE)));
                }
            }
        }
    }
    // The banner: the push would be rejected.
    if let Some(b) = banner(info, force) {
        vcs_cards::warning(tree, col, &b);
    }
    // The last commit's checks (IntelliJ's push dialog notification).
    if let Some(c) = checks {
        vcs_cards::warning(tree, col, c);
    }
    // The commits, and the selected one's files.
    let lists = tree.add_child(
        col,
        Panel::new(Style {
            size: Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(300.0),
            },
            ..row(10.0)
        }),
    );
    let files_id: Rc<Cell<Option<WidgetId>>> = Rc::default();
    let (c2, f2, fid) = (commits.clone(), form.clone(), files_id.clone());
    let commit_rows = commits.len();
    let now = vcs_cards::now();
    let cards = commits.iter().map(|c| vcs_cards::commit(c, &[], now));
    let cards = vcs_cards::joined(cards.collect());
    let none = match info.target_exists {
        true => "No commits to push",
        false => "The branch is new at the remote",
    };
    let mut commits_list = ListView::cards(commit_rows, move |i| {
        cards.get(i).cloned().unwrap_or_default()
    })
    .labeled("Commits")
    .empty_text(none)
    .on_select(move |cx, i| {
        f2.borrow_mut().selected = Some(i);
        if let Some(id) = fid.get()
            && let Some(l) = cx.widget_mut::<ListView>(id)
        {
            let count = c2.get(i).map_or(0, |c| files_len(&c.id));
            l.set_rows(count);
            l.selected = None;
            l.refresh();
            if let Some(r) = cx.widget_frame(id) {
                cx.invalidate(r);
            }
        }
    });
    commits_list.selected = form.borrow().selected;
    let commits_box = tree.add_child(lists, half());
    tree.add_child(commits_box, commits_list);
    let files_box = tree.add_child(lists, half());
    // The files: shared by the selection.
    FILES.with(|f| *f.borrow_mut() = files.clone());
    let (form3, commits3) = (form.clone(), commits.clone());
    let current = move || -> Vec<(char, String)> {
        let sel = form3.borrow().selected;
        sel.and_then(|i| commits3.get(i))
            .and_then(|c| FILES.with(|f| f.borrow().get(&c.id).cloned()))
            .unwrap_or_default()
    };
    let cur2 = current.clone();
    let (form4, commits4) = (form.clone(), commits.clone());
    let first = current().len();
    let files_list = ListView::cards(first, move |i| {
        let of = cur2();
        let card = of.get(i).map(|(letter, path)| {
            let kinds = [StatusKind::Added, StatusKind::Deleted, StatusKind::Renamed];
            let kind = kinds.into_iter().find(|k| k.letter() == *letter);
            let (did, color) = vcs_cards::happened(kind.unwrap_or(StatusKind::Modified));
            vcs_cards::file(path, &icon_for, vec![Tag::new(did, color)])
        });
        card.unwrap_or_default()
    })
    .labeled("Changed files")
    .empty_text("No files to show")
    .on_activate(move |_, i| {
        let sel = form4.borrow().selected;
        let Some(c) = sel.and_then(|s| commits4.get(s)) else {
            return;
        };
        if let Some((_, p)) = current().get(i).cloned() {
            form4.borrow_mut().asked.push(Outcome::Diff {
                commit: c.id.clone(),
                parent: c.parents.first().cloned(),
                path: p,
            });
        }
    });
    let fl = tree.add_child(files_box, files_list);
    files_id.set(Some(fl));
    if force == Force::Never {
        return;
    }
    // Options: Push tags, Run Git hooks.
    let opts = tree.add_child(col, Panel::new(row(8.0)));
    let tag_on = form.borrow().tags;
    let mode = form.borrow().tag_mode;
    let mode_id: Rc<Cell<Option<WidgetId>>> = Rc::default();
    let (f5, m5) = (form.clone(), mode_id.clone());
    tree.add_child(
        opts,
        Toggle::new("Push tags:", tag_on).on_change(move |cx, on| {
            f5.borrow_mut().tags = on;
            if let Some(id) = m5.get()
                && let Some(b) = cx.widget_mut::<PopUpButton>(id)
                && b.set_enabled(on)
                && let Some(r) = cx.widget_frame(id)
            {
                cx.invalidate(r);
            }
        }),
    );
    let f6 = form.clone();
    let mut tags = PopUpButton::new(vec!["All".into(), "Current Branch".into()], mode)
        .on_change(move |_, i| f6.borrow_mut().tag_mode = i);
    tags.set_enabled(tag_on);
    mode_id.set(Some(tree.add_child(opts, tags)));
    if info.pre_push_hook {
        let f7 = form.clone();
        tree.add_child(
            opts,
            Toggle::new("Run Git hooks", true).on_change(move |_, on| f7.borrow_mut().hooks = on),
        );
    }
}

/// The frame of one of two lists beside each other.
fn half() -> Panel {
    let mut frame = vcs_cards::frame(Dimension::length(0.0), Dimension::percent(1.0));
    frame.style.flex_grow = 1.0;
    frame
}

std::thread_local! {
    /// The open dialog's commits' files (its lists read them as they draw).
    static FILES: RefCell<Rc<CommitFiles>> = RefCell::new(Rc::default());
}

fn files_len(id: &str) -> usize {
    FILES.with(|f| f.borrow().get(id).map_or(0, Vec::len))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commit(id: &str, summary: &str) -> oxide_vcs::Commit {
        oxide_vcs::Commit {
            id: id.into(),
            parents: vec!["p".into()],
            author: "A".into(),
            email: String::new(),
            time: 0,
            offset: 0,
            summary: summary.into(),
            message: summary.into(),
            change: None,
        }
    }

    fn loaded(info: PushInfo, files: CommitFiles) -> Loaded {
        Loaded {
            info,
            files,
            github: Vec::new(),
        }
    }

    fn icon() -> IconFor {
        Rc::new(|_: &str| icons::text().clone())
    }

    #[test]
    fn protected_branches() {
        let p = patterns("master, main; release/.*");
        assert!(is_protected("main", &p) && is_protected("release/1.0", &p));
        assert!(!is_protected("main2", &p) && !is_protected("feature", &p));
        assert!(
            !is_protected("x", &patterns("[")),
            "an invalid pattern is skipped"
        );
    }

    /// The dialog (D-650): its title and target; the target edited asks
    /// for the commits again; Push with tags and hooks as chosen; Force
    /// Push from the ▾; the banner's words; a protected target's ▾ off.
    #[test]
    fn the_push_dialog_asks_and_pushes() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Default::default()));
        tree.set_root(root);
        let info = PushInfo {
            branch: Some("main".into()),
            remotes: vec!["origin".into(), "fork".into()],
            remote: Some("origin".into()),
            target: "main".into(),
            has_upstream: true,
            target_exists: true,
            commits: vec![commit("c2", "second"), commit("c1", "first")],
            more: false,
            diverged: 0,
            pre_push_hook: true,
        };
        assert_eq!(about(&info), "2 commits for origin.");
        let many = PushInfo {
            more: true,
            ..info.clone()
        };
        assert_eq!(about(&many), "More than 2 commits for origin.");
        let mut files = CommitFiles::new();
        files.insert("c2".into(), vec![('M', "src/a.rs".into())]);
        let mut d = PushDialog::show(
            &mut tree,
            "repo",
            loaded(info.clone(), files),
            icon(),
            Some(TagMode::Follow),
            Force::Allowed,
            Some("Commit contains problems: 1 TODO".into()),
        );
        tree.layout((1200.0, 900.0), 1.0, &mut oxide_render::TextSystem::new());
        assert_eq!(d.poll(&mut tree), None);
        // Another target: its commits are read again.
        d.edit_for_tests(|f| f.target = "release".into());
        assert_eq!(
            d.poll(&mut tree),
            Some(Outcome::Reload {
                remote: "origin".into(),
                target: "release".into()
            })
        );
        d.edit_for_tests(|f| {
            f.target = "main".into();
            f.hooks = false;
        });
        let _ = d.poll(&mut tree);
        d.choose_for_tests(0);
        let Some(Outcome::Push { request, force }) = d.poll(&mut tree) else {
            panic!("pushed")
        };
        assert!(!force);
        assert_eq!(
            request,
            PushRequest {
                remote: "origin".into(),
                branch: "main".into(),
                target: "main".into(),
                set_upstream: false,
                force: None,
                tags: Some(TagMode::Follow),
                no_verify: true,
            }
        );
        // Force Push from the ▾'s menu.
        d.menu_choice
            .borrow_mut()
            .replace(Rc::new(Cell::new(Some(FORCE))));
        assert!(matches!(
            d.poll(&mut tree),
            Some(Outcome::Push { force: true, .. })
        ));
        d.close(&mut tree);
        // The banner, as IntelliJ words it.
        let diverged = PushInfo {
            diverged: 2,
            ..info
        };
        assert_eq!(
            banner(&diverged, Force::Allowed).as_deref(),
            Some(
                "Push will be rejected, branch \u{2018}main\u{2019} has diverged from the remote: 2 remote commits are not in your local branch. To keep them, update the project first. To replace them, use Force Push."
            )
        );
        assert!(
            banner(&diverged, Force::Protected)
                .unwrap()
                .ends_with("The target branch is protected, so update the project first.")
        );
        assert!(
            banner(&diverged, Force::Never)
                .unwrap()
                .ends_with("not in your local branch. Update the project first.")
        );
        // Another system's: no tags sent, though Git's were last time, and
        // no Force Push.
        let mut d = PushDialog::show(
            &mut tree,
            "repo",
            loaded(diverged, CommitFiles::new()),
            icon(),
            Some(TagMode::All),
            Force::Never,
            None,
        );
        assert_eq!(d.poll(&mut tree), None);
        d.choose_for_tests(0);
        let Some(Outcome::Push { request, .. }) = d.poll(&mut tree) else {
            panic!("pushed")
        };
        assert_eq!((request.tags, request.force), (None, None));
        d.close(&mut tree);
    }
}
