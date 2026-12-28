//! Files locked on the version control system's server (ADR 0027), for a
//! system that has locks: a padlock in the Project view, "Locked by …"
//! over the editor, Lock and Unlock. Git has none of it.
//!
//! The lists are the server's, so they're asked for on threads: when the
//! project opens, when a branch changes, and when the system says locks
//! may have changed.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use oxide_ui::kit::widgets::{MenuEntry, MenuRow};
use oxide_ui::kit::{Action, WidgetTree};
use oxide_ui::tree::Badge;
use oxide_vcs::locks::{Lock, Locks, Owner};
use oxide_vcs::{Repository, StatusKind};

use crate::git::{Done, Git};
use crate::profile::Notice;
use crate::settings::SettingDef;
use crate::{BranchAnswer, CtxAct, Workbench};

/// Hold the open file, or the Project view's selected ones, for the user.
pub const LOCK: Action = Action::new("vcs.lock");
/// Let go of them.
pub const UNLOCK: Action = Action::new("vcs.unlock");

/// Whether locked files are shown.
pub const SHOW_KEY: &str = "vcs.show_locks";

pub fn settings() -> Vec<SettingDef> {
    vec![
        SettingDef::bool(SHOW_KEY, "Show locked files", "Version Control/Locks", true)
            .help("Asks the server which files are locked, and is told when that changes. Only for version control systems that lock files; Git doesn't.")
            .per_project(),
    ]
}

const NO_LOCKS: &str = "The version control system has no locks";

fn locks(repo: &dyn Repository) -> Result<&dyn Locks, String> {
    repo.locks().ok_or_else(|| NO_LOCKS.into())
}

/// Asks a repository's server for its locks; the answer comes to `poll`.
type Ask = Arc<dyn Fn() + Send + Sync>;

/// A repository whose locks are kept up with.
struct Followed {
    branch: Option<String>,
    ask: Ask,
    /// The latest answer, and which asking it's from.
    asked: u64,
    list: Vec<Lock>,
    /// Dropped, the system stops telling.
    _watch: Box<dyn Send>,
}

/// The locks of the project's repositories.
#[derive(Default)]
pub(crate) struct Known {
    on: bool,
    /// Askings are numbered: an older answer can come after a newer.
    asking: Arc<AtomicU64>,
    followed: HashMap<PathBuf, Followed>,
    files: HashMap<PathBuf, Lock>,
    /// Bumped when `files` changes.
    pub generation: u64,
}

impl Known {
    fn collect(&mut self) {
        let all = self.followed.values().flat_map(|f| &f.list);
        let files: HashMap<_, _> = all.map(|l| (l.path.clone(), l.clone())).collect();
        if files != self.files {
            self.files = files;
            self.generation += 1;
        }
    }

    /// An answer, unless a later asking's is here already. A server that
    /// can't be reached leaves what it last said.
    pub fn answered(&mut self, root: &Path, asked: u64, list: Result<Vec<Lock>, String>) {
        if let (Some(f), Ok(list)) = (self.followed.get_mut(root), list)
            && asked > f.asked
        {
            (f.asked, f.list) = (asked, list);
            self.collect();
        }
    }

    /// Forget them all, and stop hearing of them.
    pub fn clear(&mut self) {
        self.followed.clear();
        self.collect();
    }
}

fn on_a_thread(ask: &Ask) {
    let ask = ask.clone();
    let thread = std::thread::Builder::new().name("vcs-locks".into());
    // Without a thread to spare, the next change asks.
    let _ = thread.spawn(move || ask());
}

impl Git {
    /// Whether any of the project's repositories has locks.
    pub(crate) fn has_locks(&self) -> bool {
        self.repositories().iter().any(|r| r.locks().is_some())
    }

    /// The lock on `path`, as last heard.
    pub(crate) fn lock_of(&self, path: &Path) -> Option<&Lock> {
        self.locks.files.get(path)
    }

    pub(crate) fn locked(&self) -> impl Iterator<Item = &Lock> {
        self.locks.files.values()
    }

    /// Show locks, or not. Each frame; it only acts when that changed.
    pub(crate) fn show_locks(&mut self, on: bool) {
        if self.locks.on != on {
            self.locks.on = on;
            self.follow_locks();
        }
    }

    fn asker(&self, repo: Arc<dyn Repository>) -> Ask {
        let (asking, answer) = (self.locks.asking.clone(), self.answer());
        Arc::new(move || {
            let asked = asking.fetch_add(1, Ordering::SeqCst) + 1;
            let list = locks(&*repo).and_then(|l| l.list());
            answer(Done::Locks(repo.root().to_path_buf(), asked, list));
        })
    }

    /// Follow each repository's locks, asking again where the branch is
    /// another. After a status.
    pub(crate) fn follow_locks(&mut self) {
        if !self.locks.on {
            return self.locks.clear();
        }
        let repos = self.repositories();
        let roots: Vec<&Path> = repos.iter().map(|r| r.root()).collect();
        let before = self.locks.followed.len();
        self.locks
            .followed
            .retain(|root, _| roots.contains(&root.as_path()));
        if self.locks.followed.len() != before {
            self.locks.collect();
        }
        for repo in &repos {
            let Some(its) = repo.locks() else {
                continue;
            };
            let branch = self.branch_of(repo.root());
            if let Some(f) = self.locks.followed.get_mut(repo.root()) {
                if f.branch != branch {
                    f.branch = branch;
                    on_a_thread(&f.ask);
                }
                continue;
            }
            let ask = self.asker(repo.clone());
            on_a_thread(&ask);
            let again = ask.clone();
            let followed = Followed {
                branch,
                ask,
                asked: 0,
                list: Vec::new(),
                _watch: its.watch(Box::new(move || again())),
            };
            let root = repo.root().to_path_buf();
            self.locks.followed.insert(root, followed);
        }
    }

    /// Lock `files`, or unlock them, each repository's together; its locks
    /// are asked for again after, whether it worked or not.
    fn set_locked(&mut self, files: &[PathBuf], on: bool) {
        let mut by_root: Vec<(PathBuf, Vec<PathBuf>)> = Vec::new();
        for file in files {
            let Some(root) = self.root_of(file) else {
                continue;
            };
            match by_root.iter_mut().find(|(r, _)| *r == root) {
                Some((_, its)) => its.push(file.clone()),
                None => by_root.push((root, vec![file.clone()])),
            }
        }
        for (root, files) in by_root {
            let ask = self.locks.followed.get(&root).map(|f| f.ask.clone());
            let title = if on { "Lock" } else { "Unlock" };
            self.run_repo(&root, title, move |repo| {
                let locks = locks(repo)?;
                let done = match on {
                    true => locks.lock(&files),
                    false => locks.unlock(&files),
                };
                if let Some(ask) = ask {
                    ask();
                }
                done.map(|()| String::new())
            });
        }
    }
}

/// A lock in words.
fn words(lock: &Lock) -> String {
    let who = match &lock.owner {
        Owner::Me => " by you",
        Owner::Other(who) => &format!(" by {who}"),
        Owner::Unknown => "",
    };
    let when = lock.since.map(|t| {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        oxide_vcs::when(t, oxide_ui::local_utc_offset(), now)
    });
    match when {
        Some(when) => format!("Locked{who} ({when})"),
        None => format!("Locked{who}"),
    }
}

/// The padlock after a locked file's name: amber when it isn't the user's.
pub(crate) fn badge(lock: &Lock) -> Badge {
    let icon = match lock.owner {
        Owner::Me => oxide_ui::icons::lock(),
        _ => oxide_ui::icons::lock_other(),
    };
    Badge {
        icon: icon.clone(),
        text: words(lock),
    }
}

/// What's said over the editor of a file that's locked, unless by the
/// user.
pub(crate) fn notice(lock: &Lock) -> Option<Notice> {
    let (text, warning) = match lock.owner {
        Owner::Me => return None,
        Owner::Other(_) => (words(lock), true),
        Owner::Unknown => (
            format!("{}. The server doesn't say by whom.", words(lock)),
            false,
        ),
    };
    Some(Notice {
        text,
        links: Vec::new(),
        warning,
    })
}

impl Workbench {
    /// Whether `path` can be locked: a committed file nobody holds, as far
    /// as is known.
    fn can_lock(&self, path: &Path) -> bool {
        let new = [
            StatusKind::Untracked,
            StatusKind::Ignored,
            StatusKind::Added,
            StatusKind::Deleted,
        ];
        let has = |r: Arc<dyn Repository>| r.locks().is_some();
        self.git.repository(path).is_some_and(has)
            && path.is_file()
            && self.git.status.get(path).is_none_or(|s| !new.contains(s))
            && self.git.lock_of(path).is_none()
    }

    fn can_unlock(&self, path: &Path) -> bool {
        // Not shown, they aren't known: the server says.
        let hidden = !self.settings.bool(SHOW_KEY) && path.is_file();
        self.git.lock_of(path).is_some() || hidden
    }

    /// Lock and Unlock in a file's menu, where a system has them; Unlock
    /// is there once something is locked.
    pub(crate) fn lock_rows(&self, files: &[PathBuf], acts: &mut Vec<CtxAct>) -> Vec<MenuEntry> {
        if !self.git.has_locks() {
            return Vec::new();
        }
        let pick = |can: &dyn Fn(&Path) -> bool| -> Vec<PathBuf> {
            files.iter().filter(|p| can(p)).cloned().collect()
        };
        let free = pick(&|p| self.can_lock(p));
        let held = pick(&|p| self.can_unlock(p));
        let mut rows = vec![MenuEntry::Separator];
        for (title, files, on) in [("Lock", free, true), ("Unlock", held, false)] {
            let some = !files.is_empty();
            acts.push(CtxAct::Lock(files, on));
            rows.push(MenuRow::new(title, acts.len() - 1).enabled(some).into());
        }
        rows
    }

    /// The menu bar's Lock and Unlock: on the Project view's selection,
    /// else the open file.
    pub(crate) fn lock_action(&mut self, tree: &mut WidgetTree, on: bool) {
        let targets: Vec<PathBuf> = match self.project_tree_selection(tree) {
            Some((path, selected)) if selected.contains(&path) => selected,
            Some((path, _)) => vec![path],
            None => {
                let open = self.editors.active().map(|d| d.path.clone());
                open.into_iter().collect()
            }
        };
        let held = targets.iter().find_map(|p| self.git.lock_of(p)).map(words);
        let files: Vec<PathBuf> = targets
            .into_iter()
            .filter(|p| {
                if on {
                    self.can_lock(p)
                } else {
                    self.can_unlock(p)
                }
            })
            .collect();
        if files.is_empty() {
            self.notice = Some(match (on, held) {
                (true, Some(held)) => held,
                (true, None) => "Nothing to lock: only committed files can be".into(),
                (false, _) => "Nothing to unlock".into(),
            });
            return;
        }
        self.set_locked(tree, files, on);
    }

    /// Lock or unlock `files`; other people's only once confirmed, and if
    /// the server lets the user.
    pub(crate) fn set_locked(&mut self, tree: &mut WidgetTree, files: Vec<PathBuf>, on: bool) {
        let theirs = files.iter().find_map(|p| {
            let lock = self.git.lock_of(p).filter(|_| !on)?;
            match &lock.owner {
                Owner::Other(who) => Some((p, who)),
                _ => None,
            }
        });
        if let Some((path, who)) = theirs {
            let name = path.strip_prefix(&self.root_dir).unwrap_or(path).display();
            let message = format!(
                "{name} is locked by {who}, who may be working on it.\nThe server decides whether you can unlock it."
            );
            let answers = vec![BranchAnswer::Unlock(files), BranchAnswer::Nothing];
            self.ask_branch(
                tree,
                "Unlock Another Person's File",
                &message,
                &["Unlock", "Cancel"],
                answers,
            );
            return;
        }
        self.git.set_locked(&files, on);
    }

    /// Once confirmed.
    pub(crate) fn unlock_anyway(&mut self, files: &[PathBuf]) {
        self.git.set_locked(files, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::tests::told;
    use crate::*;
    use oxide_ui::kit::WidgetTree;

    fn lock(path: &Path, owner: Owner) -> Lock {
        Lock {
            path: path.to_path_buf(),
            owner,
            since: None,
        }
    }

    /// The answers taken until `is`.
    fn wait(git: &mut Git, what: &str, is: impl Fn(&Git) -> bool) {
        let start = std::time::Instant::now();
        while !is(git) {
            assert!(start.elapsed().as_secs() < 10, "waiting for {what}");
            git.poll(None);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    #[test]
    fn locks_in_words() {
        let path = Path::new("/p/a.png");
        let ann = lock(path, Owner::Other("Ann".into()));
        assert_eq!(words(&ann), "Locked by Ann");
        assert!(notice(&ann).unwrap().warning);
        assert_eq!(words(&lock(path, Owner::Me)), "Locked by you");
        assert_eq!(notice(&lock(path, Owner::Me)), None);
        let unknown = notice(&lock(path, Owner::Unknown)).unwrap();
        assert_eq!(unknown.text, "Locked. The server doesn't say by whom.");
        assert!(!unknown.warning);
        let long_ago = Lock {
            since: Some(0),
            ..ann
        };
        assert!(words(&long_ago).starts_with("Locked by Ann ("));
    }

    /// An answer asked for before the one that's here is dropped, and a
    /// failure leaves what was known.
    #[test]
    fn only_newer_answers_count() {
        let (root, path) = (Path::new("/p"), Path::new("/p/a.png"));
        let mut known = Known::default();
        let followed = Followed {
            branch: None,
            ask: Arc::new(|| ()),
            asked: 0,
            list: Vec::new(),
            _watch: Box::new(()),
        };
        known.followed.insert(root.to_path_buf(), followed);
        known.answered(root, 2, Ok(vec![lock(path, Owner::Me)]));
        assert_eq!((known.files.len(), known.generation), (1, 1));
        known.answered(root, 1, Ok(Vec::new()));
        known.answered(root, 3, Err("away".into()));
        assert_eq!((known.files.len(), known.generation), (1, 1));
        known.answered(Path::new("/elsewhere"), 4, Ok(vec![lock(path, Owner::Me)]));
        known.answered(root, 5, Ok(Vec::new()));
        assert_eq!((known.files.len(), known.generation), (0, 2));
    }

    /// Someone else's lock is said over the file's tab, a picture's too,
    /// and not over a diff of it (D-1798487333).
    #[test]
    fn the_notice_is_over_pictures_too() {
        let dir = std::env::temp_dir().join(format!("oxide-lock-notice-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        let (text, picture) = (dir.join("a.txt"), dir.join("b.png"));
        std::fs::write(&text, "r1\nsame\n").unwrap();
        std::fs::write(&picture, b"\x89PNG\r\n\x1a\njunk").unwrap();
        let mut tree = WidgetTree::new();
        let mut wb = Workbench::build(
            &mut tree,
            dir.clone(),
            Vec::new(),
            Box::new(|_| Box::new(|_| Vec::new())),
        );
        let repo = told(&dir);
        wb.git.set_for_tests(Some(repo.clone()));
        let ann = || Owner::Other("Ann".into());
        *repo.locked.lock().unwrap() = Some(vec![lock(&text, ann()), lock(&picture, ann())]);
        wb.git.show_locks(true);
        wb.git.start_for_tests();
        wait(&mut wb.git, "Ann's locks", |g| {
            g.lock_of(&picture).is_some()
        });
        let shown = |tree: &mut WidgetTree, wb: &mut Workbench| {
            wb.sync_banner(tree);
            let banner = tree.get_mut_quiet::<safe_mode::Banner>(wb.banner);
            banner.and_then(|b| b.notice().map(|n| n.text.clone()))
        };
        let locked = Some("Locked by Ann".to_string());
        wb.open(&mut tree, &picture).unwrap();
        assert_eq!(shown(&mut tree, &mut wb), locked, "a picture");
        wb.open(&mut tree, &text).unwrap();
        assert_eq!(shown(&mut tree, &mut wb), locked, "text");
        wb.open_diff(&mut tree, &text, "old\n".into(), "HEAD (Read-only)");
        assert_eq!(shown(&mut tree, &mut wb), None, "its diff");
        // Unlocked while it's open.
        wb.open(&mut tree, &picture).unwrap();
        assert_eq!(shown(&mut tree, &mut wb), locked);
        *repo.locked.lock().unwrap() = Some(Vec::new());
        repo.watching.lock().unwrap().as_ref().unwrap()();
        wait(&mut wb.git, "the unlock", |g| g.lock_of(&picture).is_none());
        assert_eq!(shown(&mut tree, &mut wb), None, "unlocked");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A system with locks: another's shows and is asked about before it's
    /// unlocked; the user's comes and goes with Lock and Unlock. Git, and a
    /// system without, offer neither.
    #[test]
    fn locking_and_unlocking() {
        let dir = std::env::temp_dir().join(format!("oxide-locks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        let (a, b) = (dir.join("a.txt"), dir.join("b.txt"));
        for f in [&a, &b] {
            std::fs::write(f, "r1\nsame\n").unwrap();
        }
        let mut tree = WidgetTree::new();
        let mut wb = Workbench::build(
            &mut tree,
            dir.clone(),
            Vec::new(),
            Box::new(|_| Box::new(|_| Vec::new())),
        );
        assert!(!wb.vcs_offers(&LOCK), "Git, or nothing");
        let repo = told(&dir);
        wb.git.set_for_tests(Some(repo.clone()));
        assert!(!wb.vcs_offers(&LOCK) && !wb.validate_action(&UNLOCK));
        assert!(
            wb.lock_rows(std::slice::from_ref(&a), &mut Vec::new())
                .is_empty()
        );

        let ann = || Owner::Other("Ann".into());
        *repo.locked.lock().unwrap() = Some(vec![lock(&a, ann())]);
        assert!(wb.vcs_offers(&LOCK) && wb.validate_action(&UNLOCK));
        let mut bar = Some(oxide_ui::kit::MenuBar::standard("OxIDE"));
        let mut registry = ActionRegistry::default();
        wb.install(&mut Default::default(), &mut registry, &mut bar);
        assert!(wb.sync_vcs_menu(&mut registry, &mut bar));
        let menus = &bar.as_ref().unwrap().menus;
        let menu = menus.iter().find(|m| m.title == "Told").unwrap();
        assert!(menu.items.contains(&MenuItem::Action(UNLOCK)));
        wb.git.show_locks(true);
        wb.git.start_for_tests();
        wait(&mut wb.git, "Ann's lock", |g| g.lock_of(&a).is_some());
        assert!(!wb.can_lock(&a) && wb.can_unlock(&a));
        assert!(wb.can_lock(&b) && !wb.can_unlock(&b) && !wb.can_lock(&dir));

        // The user's own, taken and let go.
        wb.set_locked(&mut tree, vec![b.clone()], true);
        wait(&mut wb.git, "the lock", |g| g.lock_of(&b).is_some());
        assert_eq!(wb.git.lock_of(&b).unwrap().owner, Owner::Me);
        wb.set_locked(&mut tree, vec![b.clone()], false);
        wait(&mut wb.git, "the unlock", |g| g.lock_of(&b).is_none());

        // Ann's: asked first.
        wb.set_locked(&mut tree, vec![a.clone()], false);
        assert!(wb.branch_ask.is_some());
        assert_eq!(repo.locked.lock().unwrap().as_ref().unwrap().len(), 1);
        wb.unlock_anyway(std::slice::from_ref(&a));
        wait(&mut wb.git, "Ann's unlock", |g| g.lock_of(&a).is_none());

        // The system says something changed.
        *repo.locked.lock().unwrap() = Some(vec![lock(&b, ann())]);
        repo.watching.lock().unwrap().as_ref().unwrap()();
        wait(&mut wb.git, "the news", |g| g.lock_of(&b).is_some());
        let before = wb.git.locks.generation;
        wb.git.show_locks(false);
        assert!(wb.git.lock_of(&b).is_none() && wb.git.locks.generation > before);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
