//! What the active version control system offers (ADR 0027): the actions
//! only Git has, and those that need a part a system may not have, are
//! hidden and refused where they can't be done; the menu and the windows
//! any system shares have its name. For Git, everything's as it always
//! was; without a repository too, as Create Git Repository… is offered.

use oxide_ui::kit::widgets::{Label, Panel};
use oxide_ui::kit::{Action, ActionRegistry, Menu, MenuBar, MenuItem, WidgetTree};
use oxide_vcs::Repository;

use crate::change_view::{STEPS, Step};
use crate::*;

/// What only Git does: it isn't behind `oxide-vcs`.
const ONLY_GIT: &[Action] = &[
    GIT_STASH,
    GIT_UNSTASH,
    GIT_SHELVE,
    GIT_UNSHELVE,
    GIT_PULL,
    GIT_MERGE,
    GIT_REBASE,
    GIT_UNSHALLOW,
    GIT_INIT,
    GIT_SHOW_CONSOLE,
    GIT_SHOW_WORKTREES,
    gpg::CONFIGURE,
];

/// GitHub's and GitLab's.
const HOSTED: &[Action] = &[
    GITHUB_OPEN,
    GITHUB_SYNC_FORK,
    GITHUB_ACCOUNTS,
    github_share::SHARE,
    github_gist::GIST,
    gitlab_ui::SHARE,
    gitlab_ui::OPEN,
    gitlab_ui::SNIPPET,
    gitlab_ui::ACCOUNTS,
];

/// Whether `repo`'s system can do `action`: what isn't version control's,
/// always.
fn offers(repo: &dyn Repository, action: &Action) -> bool {
    if git::is_git(repo) {
        return true;
    }
    let is = |actions: &[Action]| actions.contains(action);
    if is(ONLY_GIT) {
        false
    } else if is(HOSTED) || *action == pull_requests::PullRequests::action() {
        repo.hosting().is_some()
    } else if is(&[GIT_BRANCHES]) {
        repo.branches().is_some()
    } else if is(&[GIT_FETCH, GIT_UPDATE_PROJECT, GIT_PUSH]) {
        repo.remote().is_some()
    } else if is(&[
        GIT_CREATE_PATCH,
        GIT_COPY_PATCH,
        GIT_APPLY_PATCH,
        GIT_APPLY_PATCH_CLIPBOARD,
    ]) {
        repo.patches().is_some()
    } else if is(&[GIT_MANAGE_REMOTES]) {
        repo.remotes().is_some()
    } else if is(&[GIT_RESOLVE]) {
        repo.merging().is_some()
    } else if is(&[GIT_ANNOTATE]) {
        repo.annotations().is_some()
    } else if is(&[GIT_SHOW_HISTORY_SELECTION]) {
        repo.line_history().is_some()
    } else if is(&[
        git_add::ADD,
        STAGE_ALL,
        STAGE_ALL_TRACKED,
        STAGE_LINES,
        UNSTAGE_LINES,
        COMPARE_THREE,
    ]) {
        repo.index().is_some()
    } else {
        true
    }
}

/// `items` that `keep` keeps, with no separator first, last or doubled.
pub(crate) fn kept<T>(
    items: impl IntoIterator<Item = T>,
    separator: impl Fn(&T) -> bool,
    keep: impl Fn(&T) -> bool,
) -> Vec<T> {
    let mut out: Vec<T> = Vec::new();
    for item in items {
        let doubled = separator(&item) && out.last().is_none_or(&separator);
        if !doubled && keep(&item) {
            out.push(item);
        }
    }
    if out.last().is_some_and(&separator) {
        out.pop();
    }
    out
}

/// The version control menu, as Git's.
pub(crate) fn menu() -> Menu {
    const GROUPS: &[&[Action]] = &[
        &[
            GIT_COMMIT,
            // Add (S24), IntelliJ's ⌥⌘A.
            git_add::ADD,
            GIT_SHOW_DIFF,
            GIT_SHOW_HISTORY,
            GIT_SHOW_HISTORY_SELECTION,
            GIT_COMPARE_REVISION,
            GIT_COMPARE_BRANCH,
        ],
        &[GIT_STASH, GIT_UNSTASH, GIT_SHELVE, GIT_UNSHELVE],
        &[
            GIT_CREATE_PATCH,
            GIT_COPY_PATCH,
            GIT_APPLY_PATCH,
            GIT_APPLY_PATCH_CLIPBOARD,
        ],
        &[GIT_ANNOTATE, GIT_RESOLVE, GIT_BRANCHES, GIT_GO_TO_REF],
        &[
            GIT_UPDATE_PROJECT,
            GIT_FETCH,
            GIT_PULL,
            GIT_MERGE,
            GIT_REBASE,
            GIT_PUSH,
        ],
        &[GIT_MANAGE_REMOTES, GIT_UNSHALLOW, GIT_INIT],
        &[operations::UNDO, operations::SHOW],
        &[vcs_choice::CHOOSE],
        &[
            github_share::SHARE,
            github_gist::GIST,
            GITHUB_OPEN,
            GITHUB_SYNC_FORK,
            GITHUB_ACCOUNTS,
        ],
        &[
            gitlab_ui::SHARE,
            gitlab_ui::OPEN,
            gitlab_ui::SNIPPET,
            gitlab_ui::ACCOUNTS,
            VCS_OPERATIONS,
        ],
    ];
    let mut items = Vec::new();
    for group in GROUPS {
        if !items.is_empty() {
            items.push(MenuItem::Separator);
        }
        items.extend(group.iter().cloned().map(MenuItem::Action));
    }
    Menu::new(oxide_git::provider::NAME, items)
}

/// The system the menu bar and the windows were last made for.
#[derive(Default)]
pub(crate) struct Shown {
    /// Its name, whether it has locks, whether there's another to choose, and
    /// whether it has a current change.
    menu: Option<(&'static str, bool, bool, bool)>,
    windows: Option<&'static str>,
}

impl Workbench {
    /// Whether the project's version control system can do `action`; what
    /// isn't version control's, always, and everything without one.
    pub(crate) fn vcs_offers(&self, action: &Action) -> bool {
        if *action == vcs_choice::CHOOSE {
            return self.can_choose_system();
        }
        // Any repository in the project may have them; Git has none.
        if [operations::UNDO, operations::SHOW].contains(action) {
            return self.has_operations();
        }
        if [vcs_locks::LOCK, vcs_locks::UNLOCK].contains(action) {
            return self.git.has_locks();
        }
        if Step::of(action).is_some() {
            return self.change_root().is_some();
        }
        self.git.vcs().is_none_or(|repo| offers(&**repo, action))
    }

    /// The title of the action that shows who changed each line.
    pub(crate) fn annotate_title(&self) -> &'static str {
        match self.git.only_shared() {
            true => "Annotate",
            false => "Annotate with Git Blame",
        }
    }

    /// The version control menu and its actions' titles follow the
    /// system. Whether they changed.
    pub(crate) fn sync_vcs_menu(
        &mut self,
        registry: &mut ActionRegistry,
        bar: &mut Option<MenuBar>,
    ) -> bool {
        let choose = self.can_choose_system();
        let change = self.change_root().is_some();
        let now = (self.git.system(), self.git.has_locks(), choose, change);
        let shown = self.vcs_shown.menu.replace(now);
        if shown == Some(now) {
            return false;
        }
        let before = shown.map_or(oxide_git::provider::NAME, |s| s.0);
        let (system, locks, ..) = now;
        for entry in &mut registry.entries {
            if entry.action == GIT_ANNOTATE {
                entry.title = self.annotate_title().into();
            } else if entry.action == GIT_WINDOW {
                entry.title = system.into();
            }
        }
        let place = bar.as_mut().map(|b| b.menus.iter_mut());
        if let Some(shown) = place.and_then(|mut m| m.find(|m| m.title == before)) {
            let mut items = menu().items;
            if locks {
                let both = [vcs_locks::LOCK, vcs_locks::UNLOCK].map(MenuItem::Action);
                items.push(MenuItem::Separator);
                items.extend(both);
            }
            if change {
                let steps = STEPS.map(|s| MenuItem::Action(s.action()));
                items.splice(0..0, steps.into_iter().chain([MenuItem::Separator]));
            }
            let items = kept(
                items,
                |i| matches!(i, MenuItem::Separator),
                |i| !matches!(i, MenuItem::Action(a) if !self.vcs_offers(a)),
            );
            *shown = Menu::new(system, items);
        }
        true
    }

    /// The log's window has the system's name, and what's in it is what
    /// the system can do. Each frame; it only looks when that changed.
    pub(crate) fn sync_vcs_windows(&mut self, tree: &mut WidgetTree) {
        let system = self.git.system();
        let before = self.vcs_shown.windows.unwrap_or(oxide_git::provider::NAME);
        self.vcs_shown.windows = Some(system);
        if before == system {
            return;
        }
        self.git_log.set_offers(self.git.branches_offer());
        self.sync_available(tree, &pull_requests::PullRequests::action());
        let Some((area, at)) = self.find_tool_window(&GIT_WINDOW) else {
            return;
        };
        let (_, content, button) = self.areas[area].windows[at].clone();
        if let Some(b) = tree.get_mut::<stripe::StripeButton>(button) {
            b.set_title(system);
        }
        if let Some(p) = tree.get_mut::<Panel>(content) {
            p.set_label(system);
        }
        // The header's title is its first label.
        let mut under: Vec<WidgetId> = tree.children(content).iter().rev().copied().collect();
        while let Some(id) = under.pop() {
            if tree.get_mut_quiet::<Label>(id).is_some() {
                tree.get_mut::<Label>(id).unwrap().set_text(system);
                break;
            }
            under.extend(tree.children(id).iter().rev().copied());
        }
        tree.set_needs_layout();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::tests::told;

    fn titles(menu: &Menu) -> Vec<Action> {
        let actions = menu.items.iter().filter_map(|i| match i {
            MenuItem::Action(a) => Some(a.clone()),
            _ => None,
        });
        actions.collect()
    }

    /// In a system that isn't Git (one with branches and blame, no server,
    /// merges or staging area), what it can't do isn't in the menu, isn't
    /// enabled and is refused; the menu and the window have its name. Git
    /// back, everything's as it was.
    #[test]
    fn a_rejected_push_offers_what_the_system_can() {
        use oxide_vcs::UpdateMethod::{Merge, Rebase};
        let of = crate::rejected_buttons;
        assert_eq!(of(None, true), ["Merge", "Rebase", "Cancel", "Force Push"]);
        assert_eq!(of(None, false), ["Merge", "Rebase", "Cancel"]);
        assert_eq!(of(Some(Merge), false), ["Merge", "Cancel"]);
        assert_eq!(of(Some(Rebase), true), ["Rebase", "Cancel", "Force Push"]);
    }

    #[test]
    fn only_what_the_system_can_do() {
        let dir = std::env::temp_dir().join(format!("oxide-vcs-shown-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        std::fs::write(dir.join("a.txt"), "r1\nsame\n").unwrap();
        let mut tree = WidgetTree::new();
        let mut wb = Workbench::build(
            &mut tree,
            dir.clone(),
            Vec::new(),
            Box::new(|_| Box::new(|_| Vec::new())),
        );
        let mut keymap = oxide_ui::kit::Keymap::default();
        let mut registry = ActionRegistry::default();
        let mut bar = Some(MenuBar::standard("OxIDE"));
        wb.install(&mut keymap, &mut registry, &mut bar);
        let shown = |bar: &Option<MenuBar>, title: &str| {
            let menus = &bar.as_ref().unwrap().menus;
            menus.iter().find(|m| m.title == title).cloned()
        };
        // No repository: Git's menu, whole, with no other to choose.
        assert!(wb.sync_vcs_menu(&mut registry, &mut bar));
        assert!(!wb.sync_vcs_menu(&mut registry, &mut bar), "once");
        let whole = shown(&bar, "Git").unwrap();
        let mut all = titles(&menu());
        let not = [vcs_choice::CHOOSE, operations::UNDO, operations::SHOW];
        all.retain(|a| !not.contains(a));
        assert_eq!(titles(&whole), all);
        assert!(wb.vcs_offers(&GIT_STASH));

        wb.git.set_for_tests(Some(told(&dir)));
        assert!(wb.sync_vcs_menu(&mut registry, &mut bar));
        assert!(shown(&bar, "Git").is_none());
        let told_menu = shown(&bar, "Told").unwrap();
        assert_eq!(
            titles(&told_menu),
            [
                GIT_COMMIT,
                GIT_SHOW_DIFF,
                GIT_SHOW_HISTORY,
                GIT_COMPARE_REVISION,
                GIT_COMPARE_BRANCH,
                GIT_ANNOTATE,
                GIT_BRANCHES,
                GIT_GO_TO_REF,
                VCS_OPERATIONS,
            ]
        );
        let separators = |m: &Menu| {
            let all = m.items.iter();
            all.filter(|i| matches!(i, MenuItem::Separator)).count()
        };
        assert_eq!(separators(&told_menu), 2);
        assert_eq!(registry.title(&GIT_ANNOTATE), Some("Annotate"));
        assert_eq!(registry.title(&GIT_WINDOW), Some("Told"));
        assert!(!wb.sync_vcs_menu(&mut registry, &mut bar), "once");

        for action in [GIT_FETCH, GIT_PUSH, GIT_REBASE, GIT_SHOW_CONSOLE] {
            assert!(!wb.validate_action(&action), "{action:?}");
        }
        assert!(wb.validate_action(&GIT_COMMIT) && wb.validate_action(&GIT_BRANCHES));
        assert!(wb.perform_action_without_cx(&mut tree, &GIT_STASH));
        assert_eq!(wb.notice.as_deref(), Some("Told can't do this"));
        assert!(wb.stash_dialog.is_none());

        // The window: its name, its tabs.
        wb.sync_vcs_windows(&mut tree);
        assert_eq!(wb.git_log.open_pages_for_tests(), [log::Page::Log]);
        let (area, at) = wb.find_tool_window(&GIT_WINDOW).unwrap();
        let (_, content, _) = wb.areas[area].windows[at].clone();
        assert_eq!(tree.accessibility_label(content).as_deref(), Some("Told"));
        let requests = pull_requests::PullRequests::action();
        let (area, at) = wb.find_tool_window(&requests).unwrap();
        let button = wb.areas[area].windows[at].2;
        assert!(tree.is_hidden(button));
        assert!(!wb.validate_action(&requests));

        wb.git.set_for_tests(None);
        assert!(wb.sync_vcs_menu(&mut registry, &mut bar));
        assert_eq!(shown(&bar, "Git"), Some(whole));
        assert_eq!(
            registry.title(&GIT_ANNOTATE),
            Some("Annotate with Git Blame")
        );
        wb.sync_vcs_windows(&mut tree);
        assert_eq!(wb.git_log.open_pages_for_tests().len(), 3);
        assert!(!tree.is_hidden(button));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Patches in a system that isn't Git: of its changes and commits, and
    /// applied.
    #[test]
    fn a_systems_own_patches_are_made_and_applied() {
        let mut b = crate::change_view::tests::bench("own-patches");
        let actions = [
            GIT_CREATE_PATCH,
            GIT_COPY_PATCH,
            GIT_APPLY_PATCH,
            GIT_APPLY_PATCH_CLIPBOARD,
        ];
        assert!(!actions.iter().any(|a| b.wb.vcs_offers(a)));
        assert!(!b.wb.git.branches_offer().patches);
        let on = std::sync::atomic::Ordering::Relaxed;
        b.told.hosted.store(true, on);
        assert!(actions.iter().all(|a| b.wb.vcs_offers(a)));
        assert!(b.wb.git.branches_offer().patches);

        oxide_ui::clipboard::stand_in_for_tests();
        b.wb.perform_action_without_cx(&mut b.tree, &GIT_COPY_PATCH);
        b.until("the patch", |b| {
            b.wb.notice.as_deref() == Some("Patch copied")
        });
        let copied = oxide_ui::clipboard::get().unwrap();
        assert!(copied.starts_with("diff --git of "), "{copied}");
        b.wb.perform_action_without_cx(&mut b.tree, &GIT_APPLY_PATCH_CLIPBOARD);
        let told = b.told.clone();
        b.until("it applied", move |_| {
            !told.steps.lock().unwrap().is_empty()
        });
        assert_eq!(b.steps(), [format!("apply {copied}")]);

        let of = vec!["r2".to_string(), "r3".into()];
        let op = crate::log::CommitOp::CreatePatch(of);
        b.wb.commit_op(&mut b.tree, op);
        b.until("the commits' patch", |b| b.wb.save_patch.is_some());
        let (text, name) = b.wb.save_patch.take().unwrap();
        assert_eq!(
            (text.as_str(), name.as_str()),
            ("diff --git of r2 r3", "r3.patch")
        );
    }

    /// Manage Remotes in a system that isn't Git: its name on the dialog,
    /// and each change asked of it. Push's Define Remote too.
    #[test]
    fn a_systems_own_remotes_are_managed() {
        let mut b = crate::change_view::tests::bench("own-remotes");
        assert!(!b.wb.vcs_offers(&GIT_MANAGE_REMOTES));
        let on = std::sync::atomic::Ordering::Relaxed;
        b.told.hosted.store(true, on);
        assert!(b.wb.vcs_offers(&GIT_MANAGE_REMOTES));
        b.wb.perform_action_without_cx(&mut b.tree, &GIT_MANAGE_REMOTES);
        b.until("the dialog", |b| b.wb.remotes_dialog.is_some());
        let text = format!("{:?}", b.tree.accessibility("t"));
        assert!(text.contains("Told Remotes"), "{text}");

        let step = |b: &mut crate::change_view::tests::Bench,
                    press: usize,
                    answer: &dyn Fn(&remotes_dialog::RemotesDialog)| {
            b.wb.remotes_dialog.as_ref().unwrap().press_for_tests(press);
            b.wb.run_remotes_dialog(&mut b.tree);
            answer(b.wb.remotes_dialog.as_ref().unwrap());
            let told = b.told.clone();
            b.until("the change", |b| {
                b.wb.run_remotes_dialog(&mut b.tree);
                !told.steps.lock().unwrap().is_empty()
                    && !b.wb.remotes_dialog.as_ref().unwrap().is_checking()
            });
            b.steps()
        };
        let added = step(&mut b, 0, &|d| d.define_for_tests("fork", "u"));
        assert_eq!(added, ["add remote fork u"]);
        b.wb.remotes_dialog.as_ref().unwrap().select_for_tests(0);
        let edited = step(&mut b, 2, &|d| d.define_for_tests("ours", "v"));
        assert_eq!(edited, ["edit remote mine ours v"]);
        let removed = step(&mut b, 1, &|d| d.confirm_for_tests());
        assert_eq!(removed, ["remove remote mine"]);
    }

    /// A system that isn't Git but keeps Git's commits has GitHub's and
    /// GitLab's features, through what it says itself.
    #[test]
    fn a_system_that_hosts_has_githubs_features() {
        github::use_mock_store();
        let mut b = crate::change_view::tests::bench("hosted");
        let requests = pull_requests::PullRequests::action();
        for action in HOSTED.iter().chain([&requests]) {
            assert!(!b.wb.vcs_offers(action), "{action:?}");
        }
        let on = std::sync::atomic::Ordering::Relaxed;
        b.told.hosted.store(true, on);
        for action in HOSTED.iter().chain([&requests]) {
            assert!(b.wb.vcs_offers(action), "{action:?}");
        }
        assert!(!b.wb.vcs_offers(&GIT_STASH));

        let account = github::Account {
            server: "github.example".into(),
            login: "me".into(),
        };
        github::store_token(&account, "t").unwrap();
        b.wb.github_accounts = vec![account];
        let repo = github::Repo {
            server: "github.example".into(),
            owner: "octo".into(),
            name: "hello".into(),
            remote: "mine".into(),
        };
        b.wb.github_repo = Some(repo.clone());
        let pr = github::Pr {
            number: 7,
            head_ref: "feat".into(),
            head_repo: "octo/hello".into(),
            base_ref: "main".into(),
            ..Default::default()
        };
        b.wb.pr_ask(&mut b.tree, pull_requests::PrAsk::Checkout(pr.clone()));
        b.until("the checkout", |b| {
            let said = b.wb.notice.as_deref().unwrap_or("");
            said == "Checked out pull request #7 as feat"
        });
        assert_eq!(b.steps(), ["check out 7 of mine false"]);
        let texts = crate::review_texts(&*b.told, &repo, &pr, "a.txt").unwrap();
        assert_eq!(texts, (String::new(), "a.txt".to_string()));

        // Nothing current to make one of: it says what to do.
        b.wb.git.branches.current = None;
        b.wb.pr_ask(&mut b.tree, pull_requests::PrAsk::Create);
        let said = b.wb.notice.clone().unwrap();
        assert!(said.contains("Put a branch on your changes"), "{said}");
    }
}
