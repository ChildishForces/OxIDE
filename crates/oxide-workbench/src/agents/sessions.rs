//! Agent Sessions across projects (D-1077), as RustRover's Air lists
//! them: every recent project's sessions, each with the files it changed.
//!
//! - **Files:** a session remembers the files it changed ([`Touched`]) with
//!   its record, so they're listed under it while it's closed too. An open
//!   session's come from its edits (or its worktree's git changes), merged
//!   over what was remembered: a replayed session's edits may not all come
//!   back, and a file whose edits you undid goes.
//! - **Other projects:** each recent project's `agents.json` is read on a
//!   worker, again whenever any window in this process saves its sessions
//!   ([`SAVES`]).
//! - **One owner per file:** a window owns its project's sessions file. A
//!   rename or delete asked for in another window goes to the owner, if
//!   one is open in this process ([`send_op`]); else it's done to the file
//!   itself ([`apply_to_file`]).
//! - **Open anywhere (D-1084):** a session can be opened in any window,
//!   its project's or another's (an *away* chat, its record still in its
//!   own project's file, written there with [`Op::Put`]). Each window
//!   publishes the chats it has open and their states ([`publish`]), so
//!   every window's list shows every open session's state, and a session
//!   open in one window is shown there when another asks for it
//!   ([`open_elsewhere`], [`Op::Show`]).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

use super::*;

/// A file a session changed, as remembered with it: lines added and
/// removed over its edits, and whether the session made or deleted it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Touched {
    pub path: PathBuf,
    pub added: usize,
    pub removed: usize,
    pub created: bool,
    pub deleted: bool,
}

pub(super) fn touched_to_json(files: &[Touched]) -> Value {
    Value::Array(
        files
            .iter()
            .map(|f| {
                let mut v = json!({ "path": f.path, "added": f.added, "removed": f.removed });
                if f.created {
                    v["created"] = json!(true);
                }
                if f.deleted {
                    v["deleted"] = json!(true);
                }
                v
            })
            .collect(),
    )
}

pub(super) fn touched_from_json(v: &Value) -> Vec<Touched> {
    v.as_array().map_or_else(Vec::new, |a| {
        a.iter()
            .filter_map(|f| {
                Some(Touched {
                    path: PathBuf::from(f["path"].as_str()?),
                    added: f["added"].as_u64().unwrap_or(0) as usize,
                    removed: f["removed"].as_u64().unwrap_or(0) as usize,
                    created: f["created"].as_bool().unwrap_or(false),
                    deleted: f["deleted"].as_bool().unwrap_or(false),
                })
            })
            .collect()
    })
}

/// A session's files from its edits (each file's in order).
pub(super) fn touched_of_edits<'a>(
    changes: impl IntoIterator<Item = (&'a Path, &'a [Step])>,
) -> Vec<Touched> {
    changes
        .into_iter()
        .filter(|(_, steps)| !steps.is_empty())
        .map(|(path, steps)| {
            let (added, removed) = log::steps_counts(steps);
            let last = steps.last().expect("not empty");
            Touched {
                path: path.to_path_buf(),
                added,
                removed,
                created: steps[0].0.is_none(),
                deleted: last.1.is_empty() && last.0.as_ref().is_some_and(|o| !o.is_empty()),
            }
        })
        .collect()
}

/// A worktree session's files from git: uncommitted and committed, each
/// file once (its counts added up), in the worktree at `top`.
pub(super) fn touched_of_git(g: &oxide_git::worktree::Changes, top: &Path) -> Vec<Touched> {
    let mut out: Vec<Touched> = Vec::new();
    // Each file's place in `out`: a long-lived worktree's commits list
    // tens of thousands of changes (searching `out` for each took seconds
    // on the UI thread).
    let mut at: std::collections::HashMap<PathBuf, usize> = std::collections::HashMap::new();
    let all = g
        .uncommitted
        .iter()
        .chain(g.commits.iter().flat_map(|c| &c.files));
    for f in all {
        let path = top.join(&f.path);
        match at.get(&path) {
            Some(&k) => {
                let t = &mut out[k];
                t.added += f.added;
                t.removed += f.removed;
            }
            None => {
                at.insert(path.clone(), out.len());
                out.push(Touched {
                    path,
                    added: f.added,
                    removed: f.removed,
                    created: f.status == 'A',
                    deleted: f.status == 'D',
                });
            }
        }
    }
    out
}

/// What's remembered for a session: its files `now`, then those
/// remembered (`saved`) that aren't among them, unless they were
/// `dropped` (their edits undone).
pub(super) fn merge(
    saved: &[Touched],
    now: Vec<Touched>,
    dropped: &std::collections::HashSet<PathBuf>,
) -> Vec<Touched> {
    let now_at: std::collections::HashMap<&Path, &Touched> =
        now.iter().rev().map(|n| (n.path.as_path(), n)).collect();
    let mut out: Vec<Touched> = saved
        .iter()
        .filter(|s| !dropped.contains(&s.path))
        .map(|s| (*now_at.get(s.path.as_path()).unwrap_or(&s)).clone())
        .collect();
    let mut seen: std::collections::HashSet<PathBuf> = out.iter().map(|o| o.path.clone()).collect();
    for n in now {
        if seen.insert(n.path.clone()) {
            out.push(n);
        }
    }
    out
}

/// Bumped by each save of any project's sessions in this process: other
/// windows read the other projects' again.
pub(super) static SAVES: AtomicU64 = AtomicU64::new(0);

pub(super) fn saved() {
    SAVES.fetch_add(1, Ordering::Relaxed);
    // The owners' windows may be showing other projects: they're woken
    // to read them again.
    let live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    for l in live.iter().filter(|l| l.alive.strong_count() > 0) {
        (l.wake)();
    }
}

pub(super) fn saves() -> u64 {
    SAVES.load(Ordering::Relaxed)
}

/// A window's sessions: its project, whether it's still there, and how
/// to wake it.
struct Live {
    root: PathBuf,
    alive: Weak<()>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

static LIVE: Mutex<Vec<Live>> = Mutex::new(Vec::new());

/// Something to do to a project's sessions in the window that owns them.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Op {
    Rename {
        id: String,
        title: String,
    },
    /// Sessions deleted, all in one go.
    Delete {
        ids: Vec<String>,
    },
    /// An away chat's record, as it now is (D-1084): put in place of the
    /// one with its id, or added.
    Put(Box<Record>),
    /// Show the chat of session `id` open here, its window brought
    /// forward (D-1084). Nothing to do to a file.
    Show {
        id: String,
    },
}

static OPS: Mutex<Vec<(PathBuf, Op)>> = Mutex::new(Vec::new());

/// `root`'s sessions are owned here (`alive` while they are), woken by
/// `wake`.
pub(super) fn register(root: &Path, alive: &Arc<()>, wake: Arc<dyn Fn() + Send + Sync>) {
    let mut live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    live.retain(|l| l.alive.strong_count() > 0);
    let token = Arc::downgrade(alive);
    if !live.iter().any(|l| l.alive.ptr_eq(&token)) {
        live.push(Live {
            root: root.to_path_buf(),
            alive: token,
            wake,
        });
    }
}

/// Whether a window in this process owns `root`'s sessions.
#[cfg(test)]
fn is_live(root: &Path) -> bool {
    let live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    live.iter()
        .any(|l| l.root == root && l.alive.strong_count() > 0)
}

/// What's been asked of `root`'s sessions.
pub(super) fn take_ops(root: &Path) -> Vec<Op> {
    let mut ops = OPS.lock().unwrap_or_else(|e| e.into_inner());
    if !ops.iter().any(|(r, _)| r == root) {
        return Vec::new();
    }
    let (mine, rest): (Vec<_>, Vec<_>) = ops.drain(..).partition(|(r, _)| r == root);
    *ops = rest;
    mine.into_iter().map(|(_, op)| op).collect()
}

/// Ask the window owning `root`'s sessions to do `op`. False if none in
/// this process does.
pub(super) fn send_op(root: &Path, op: Op) -> bool {
    let wake = {
        let live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
        live.iter()
            .find(|l| l.root == root && l.alive.strong_count() > 0)
            .map(|l| l.wake.clone())
    };
    let Some(wake) = wake else {
        return false;
    };
    OPS.lock()
        .unwrap_or_else(|e| e.into_inner())
        .push((root.to_path_buf(), op));
    wake();
    true
}

/// Whether `r` works in the worktree `w`.
pub(super) fn works_in(r: &Record, w: &SessionWorktree) -> bool {
    r.worktree
        .as_ref()
        .is_some_and(|x| x.tree.path == w.tree.path)
}

/// Worktrees and their branches removed, off the UI thread and one after
/// another: git locks the repository for each, so several at once fail.
pub(super) fn remove_worktrees(mut all: Vec<SessionWorktree>) {
    all.sort_by(|a, b| a.tree.path.cmp(&b.tree.path));
    all.dedup_by(|a, b| a.tree.path == b.tree.path);
    if all.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        for w in all {
            let _ = oxide_git::worktree::remove(&w.repo, &w.tree);
        }
    });
}

/// `op` done to a sessions file no window owns. A deleted session's
/// worktree goes too, unless another session there works in it; the
/// agent itself isn't asked (it isn't running for that project).
pub(super) fn apply_to_file(store: &Path, op: &Op) -> Result<(), String> {
    let text = match std::fs::read_to_string(store) {
        Ok(t) => t,
        // A project's first session, from another window (D-1084).
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && matches!(op, Op::Put(_)) => {
            if let Some(dir) = store.parent() {
                std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            }
            "[]".into()
        }
        Err(e) => return Err(e.to_string()),
    };
    let v: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let mut records = records_from_json(&v);
    match op {
        Op::Rename { id, title } => {
            let title = title.trim();
            if title.is_empty() {
                return Ok(());
            }
            for r in records.iter_mut().filter(|r| r.id == *id) {
                r.title = title.to_string();
            }
        }
        Op::Show { .. } => return Ok(()),
        Op::Put(record) => match records.iter_mut().find(|r| r.id == record.id) {
            Some(r) => *r = (**record).clone(),
            None => records.push((**record).clone()),
        },
        Op::Delete { ids } => {
            let (gone, kept) = records.into_iter().partition(|r| ids.contains(&r.id));
            records = kept;
            let gone: Vec<Record> = gone;
            if gone.is_empty() {
                return Ok(());
            }
            remove_worktrees(
                gone.into_iter()
                    .filter_map(|r| r.worktree)
                    .filter(|w| !records.iter().any(|o| works_in(o, w)))
                    .collect(),
            );
        }
    }
    let text = serde_json::to_string_pretty(&records_to_json(&records)).unwrap_or_default();
    std::fs::write(store, text).map_err(|e| e.to_string())?;
    saved();
    Ok(())
}

/// A chat open in some window (D-1084): the project its session is of,
/// its id, the window's project, its state, and whether the window's
/// still there.
struct Open {
    home: PathBuf,
    id: String,
    window: PathBuf,
    state: ChatState,
    alive: Weak<()>,
}

static OPEN: Mutex<Vec<Open>> = Mutex::new(Vec::new());

/// Bumped whenever a window's open chats or their states change.
static OPEN_CHANGES: AtomicU64 = AtomicU64::new(0);

/// The chats open in the window of project `window` (`alive` while it's
/// there): each its session's project, id and state. Other windows are
/// woken when that changes, to show it.
pub(super) fn publish(window: &Path, alive: &Arc<()>, chats: Vec<(PathBuf, String, ChatState)>) {
    let token = Arc::downgrade(alive);
    {
        let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
        let before: Vec<(&PathBuf, &String, ChatState)> = open
            .iter()
            .filter(|o| o.alive.ptr_eq(&token))
            .map(|o| (&o.home, &o.id, o.state))
            .collect();
        let now: Vec<(&PathBuf, &String, ChatState)> =
            chats.iter().map(|(h, id, st)| (h, id, *st)).collect();
        if before == now && open.iter().all(|o| o.alive.strong_count() > 0) {
            return;
        }
        open.retain(|o| o.alive.strong_count() > 0 && !o.alive.ptr_eq(&token));
        open.extend(chats.into_iter().map(|(home, id, state)| Open {
            home,
            id,
            window: window.to_path_buf(),
            state,
            alive: token.clone(),
        }));
    }
    OPEN_CHANGES.fetch_add(1, Ordering::Relaxed);
    let live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    for l in live
        .iter()
        .filter(|l| l.alive.strong_count() > 0 && !l.alive.ptr_eq(&token))
    {
        (l.wake)();
    }
}

pub(super) fn open_changes() -> u64 {
    OPEN_CHANGES.load(Ordering::Relaxed)
}

/// Where session `id` of project `home` is open other than in the window
/// `alive` is of: that window's project and the chat's state.
pub(super) fn open_elsewhere(
    alive: &Arc<()>,
    home: &Path,
    id: &str,
) -> Option<(PathBuf, ChatState)> {
    let token = Arc::downgrade(alive);
    let open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    open.iter()
        .find(|o| {
            o.home == home && o.id == id && o.alive.strong_count() > 0 && !o.alive.ptr_eq(&token)
        })
        .map(|o| (o.window.clone(), o.state))
}

/// A project's sessions file, in its state folder.
pub fn store_of(root: &Path) -> Option<PathBuf> {
    crate::state::project_dir(root).map(|d| d.join("agents.json"))
}

/// Other projects' sessions (each recent project but `root`, in the
/// recent list's order), those with any, each newest first.
pub(super) fn read_others(root: &Path, recent: &[PathBuf]) -> Vec<(PathBuf, Vec<Record>)> {
    recent
        .iter()
        .filter(|p| p.as_path() != root)
        .filter_map(|p| {
            let text = std::fs::read_to_string(store_of(p)?).ok()?;
            let v: Value = serde_json::from_str(&text).ok()?;
            let mut records = records_from_json(&v);
            if records.is_empty() {
                return None;
            }
            records.sort_by_key(|r| std::cmp::Reverse(r.updated));
            Some((p.clone(), records))
        })
        .collect()
}

/// A recent project a phone may start a session in while it isn't open
/// here: its folder, and whether it's in a Git repository (so a session
/// there may have a worktree).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecentProject {
    pub root: PathBuf,
    pub repository: bool,
}

/// The recent projects but `root` that a phone may start a session in:
/// those whose folder is still there and that the Mac trusts (an agent
/// runs what a project's settings say, D-750, and no one at the Mac is
/// asked first; `trusted` says which it trusts). On a worker: it reads
/// the disk.
pub(super) fn read_recent_projects(
    root: &Path,
    recent: &[PathBuf],
    trusted: impl Fn(&Path) -> bool,
) -> Vec<RecentProject> {
    recent
        .iter()
        .filter(|p| p.as_path() != root && p.is_dir() && trusted(p))
        .map(|p| RecentProject {
            root: p.clone(),
            repository: oxide_git::Repo::discover(p).is_some(),
        })
        .collect()
}

/// A path as the list shows a project's: under the home folder as `~/…`.
pub(super) fn shown_path(p: &Path) -> String {
    match std::env::var_os("HOME").map(PathBuf::from) {
        Some(home) if p.starts_with(&home) => {
            format!("~/{}", p.strip_prefix(&home).unwrap_or(p).to_string_lossy())
        }
        _ => p.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Phones are offered the other recent projects that are still there
    /// and trusted, with whether each is in a repository.
    #[test]
    fn recent_projects_for_phones_are_there_and_trusted() {
        let dir = std::env::temp_dir().join(format!("oxide-recent-{}", std::process::id()));
        let (own, plain, repo, untrusted) = (
            dir.join("own"),
            dir.join("plain"),
            dir.join("repo"),
            dir.join("untrusted"),
        );
        for d in [&own, &plain, &repo, &untrusted] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::create_dir_all(repo.join(".git/objects")).unwrap();
        std::fs::create_dir_all(repo.join(".git/refs")).unwrap();
        std::fs::write(repo.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        let recent = [
            own.clone(),
            plain.clone(),
            dir.join("gone"),
            untrusted.clone(),
            repo.clone(),
        ];
        let got = read_recent_projects(&own, &recent, |p| p != untrusted);
        assert_eq!(
            got,
            [
                RecentProject {
                    root: plain,
                    repository: false,
                },
                RecentProject {
                    root: repo,
                    repository: true,
                },
            ]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn t(path: &str, added: usize) -> Touched {
        Touched {
            path: PathBuf::from(path),
            added,
            ..Default::default()
        }
    }

    /// Files now win over what was remembered, keep its order, and add
    /// new ones after; one whose edits were undone goes.
    #[test]
    fn files_merge_over_what_was_remembered() {
        let saved = vec![t("/p/a", 1), t("/p/b", 2), t("/p/c", 3)];
        let now = vec![t("/p/d", 4), t("/p/b", 5)];
        let dropped = [PathBuf::from("/p/c")].into_iter().collect();
        let m = merge(&saved, now, &dropped);
        let got: Vec<(&str, usize)> = m
            .iter()
            .map(|f| (f.path.to_str().unwrap(), f.added))
            .collect();
        assert_eq!(got, [("/p/a", 1), ("/p/b", 5), ("/p/d", 4)]);
    }

    /// Edits and git's changes as remembered files: counts, made and
    /// deleted.
    #[test]
    fn files_from_edits_and_git() {
        let edits = [
            (
                PathBuf::from("/p/new.rs"),
                vec![(None, "a\nb\n".to_string())],
            ),
            (
                PathBuf::from("/p/old.rs"),
                vec![(Some("x\n".to_string()), String::new())],
            ),
            (PathBuf::from("/p/none.rs"), Vec::new()),
        ];
        let f = touched_of_edits(edits.iter().map(|(p, s)| (p.as_path(), s.as_slice())));
        assert_eq!(f.len(), 2);
        assert!(f[0].created && !f[0].deleted && f[0].added == 2);
        assert!(f[1].deleted && f[1].removed == 1);
        let g = oxide_git::worktree::Changes {
            uncommitted: vec![oxide_git::worktree::FileChange {
                status: 'M',
                path: PathBuf::from("src/a.rs"),
                added: 1,
                removed: 0,
            }],
            commits: vec![oxide_git::worktree::CommitChange {
                id: "c".into(),
                summary: "s".into(),
                files: vec![
                    oxide_git::worktree::FileChange {
                        status: 'M',
                        path: PathBuf::from("src/a.rs"),
                        added: 2,
                        removed: 1,
                    },
                    oxide_git::worktree::FileChange {
                        status: 'A',
                        path: PathBuf::from("b.rs"),
                        added: 3,
                        removed: 0,
                    },
                ],
            }],
        };
        let f = touched_of_git(&g, Path::new("/w"));
        assert_eq!(f.len(), 2);
        assert_eq!(
            (f[0].path.as_path(), f[0].added, f[0].removed),
            (Path::new("/w/src/a.rs"), 3, 1)
        );
        assert!(f[1].created);
    }

    /// Records keep their files through JSON; a project with none isn't
    /// listed among the others, and the project itself isn't.
    #[test]
    fn other_projects_are_read_from_their_files() {
        let dir = std::env::temp_dir().join(format!("oxide-sessions-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (a, b, c) = (dir.join("a"), dir.join("b"), dir.join("c"));
        let rec = |id: &str, updated: u64| Record {
            id: id.into(),
            agent: "x".into(),
            title: id.into(),
            created: 1,
            updated,
            files: vec![Touched {
                path: PathBuf::from("/a/f.rs"),
                added: 1,
                removed: 2,
                created: true,
                deleted: false,
            }],
            ..Default::default()
        };
        let back = records_from_json(&records_to_json(&[rec("s", 1)]));
        assert_eq!(back[0].files, rec("s", 1).files);
        // `store_of` is the state folder's: written through it.
        let write = |root: &Path, recs: &[Record]| {
            let p = store_of(root).unwrap();
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, records_to_json(recs).to_string()).unwrap();
        };
        write(&b, &[rec("old", 1), rec("new", 2)]);
        write(&c, &[]);
        let others = read_others(&a, &[a.clone(), b.clone(), c.clone()]);
        assert_eq!(others.len(), 1);
        assert_eq!(others[0].0, b);
        let ids: Vec<&str> = others[0].1.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["new", "old"], "newest first");
        // Renamed and deleted in the file when no window owns it.
        let store = store_of(&b).unwrap();
        apply_to_file(
            &store,
            &Op::Rename {
                id: "old".into(),
                title: "Renamed".into(),
            },
        )
        .unwrap();
        apply_to_file(
            &store,
            &Op::Delete {
                ids: vec!["new".into()],
            },
        )
        .unwrap();
        let others = read_others(&a, std::slice::from_ref(&b));
        let titles: Vec<&str> = others[0].1.iter().map(|r| r.title.as_str()).collect();
        assert_eq!(titles, ["Renamed"]);
        let _ = std::fs::remove_dir_all(store.parent().unwrap());
        let _ = std::fs::remove_dir_all(store_of(&c).unwrap().parent().unwrap());
    }

    /// An op goes to the window owning the project while it's there.
    #[test]
    fn ops_go_to_the_owning_window() {
        let root = PathBuf::from(format!("/oxide-ops-{}", std::process::id()));
        let op = Op::Delete {
            ids: vec!["s".into()],
        };
        assert!(!send_op(&root, op.clone()), "no owner yet");
        let woken = Arc::new(AtomicU64::new(0));
        let w = woken.clone();
        let alive = Arc::new(());
        register(
            &root,
            &alive,
            Arc::new(move || {
                w.fetch_add(1, Ordering::Relaxed);
            }),
        );
        assert!(is_live(&root));
        assert!(send_op(&root, op.clone()));
        assert!(woken.load(Ordering::Relaxed) >= 1);
        assert_eq!(take_ops(&root), std::slice::from_ref(&op));
        assert!(take_ops(&root).is_empty());
        drop(alive);
        assert!(!is_live(&root));
        assert!(!send_op(&root, op));
    }

    /// A window's open chats and their states are seen from the others,
    /// not from itself, and go with the window.
    #[test]
    fn open_chats_are_seen_from_other_windows() {
        let here = PathBuf::from(format!("/oxide-open-a-{}", std::process::id()));
        let there = PathBuf::from(format!("/oxide-open-b-{}", std::process::id()));
        let (a, b) = (Arc::new(()), Arc::new(()));
        let woken = Arc::new(AtomicU64::new(0));
        let w = woken.clone();
        register(
            &here,
            &a,
            Arc::new(move || {
                w.fetch_add(1, Ordering::Relaxed);
            }),
        );
        let before = open_changes();
        publish(
            &there,
            &b,
            vec![(here.clone(), "s1".into(), ChatState::Working)],
        );
        assert!(open_changes() > before);
        assert!(woken.load(Ordering::Relaxed) >= 1, "the other window woken");
        assert_eq!(
            open_elsewhere(&a, &here, "s1"),
            Some((there.clone(), ChatState::Working))
        );
        assert_eq!(open_elsewhere(&b, &here, "s1"), None, "not from itself");
        // The same again changes nothing.
        let same = open_changes();
        publish(
            &there,
            &b,
            vec![(here.clone(), "s1".into(), ChatState::Working)],
        );
        assert_eq!(open_changes(), same);
        publish(
            &there,
            &b,
            vec![(here.clone(), "s1".into(), ChatState::NeedsInput)],
        );
        assert_eq!(
            open_elsewhere(&a, &here, "s1").map(|o| o.1),
            Some(ChatState::NeedsInput)
        );
        drop(b);
        assert_eq!(open_elsewhere(&a, &here, "s1"), None, "its window closed");
    }

    /// An away chat's record is put in its project's file: in place of
    /// its own, or added.
    #[test]
    fn a_record_is_put_in_its_file() {
        let dir = std::env::temp_dir().join(format!("oxide-put-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = dir.join("agents.json");
        let rec = |id: &str, title: &str| Record {
            id: id.into(),
            agent: "fake".into(),
            title: title.into(),
            ..Default::default()
        };
        std::fs::write(
            &store,
            serde_json::to_string(&records_to_json(&[rec("a", "One")])).unwrap(),
        )
        .unwrap();
        apply_to_file(&store, &Op::Put(Box::new(rec("a", "One, renamed")))).unwrap();
        apply_to_file(&store, &Op::Put(Box::new(rec("b", "Two")))).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&store).unwrap()).unwrap();
        let titles: Vec<String> = records_from_json(&v).into_iter().map(|r| r.title).collect();
        assert_eq!(titles, ["One, renamed", "Two"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
