//! Against a real `jj` (0.48.0) and `git`, which CI's `jj` isn't there for:
//!
//! ```sh
//! PATH=<jj's folder>:$PATH cargo test -p oxide-vcs-jj -- --ignored
//! ```
//!
//! The server is a folder. Settings are in a temporary folder, not the
//! user's.

use std::process::Command;
use std::sync::OnceLock;

use oxide_vcs::{
    BlameOptions, Branches, Checkout, LocalChanges, Moved, NewBranch, Part, Place, PushError,
    PushRequest, RefKind, TagMode, Target, UpdateMethod, UpdateOptions,
};

use super::*;

/// Where the tests' `jj` keeps its settings.
pub fn home() -> &'static Path {
    static HOME: OnceLock<PathBuf> = OnceLock::new();
    HOME.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("oxide-jj-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let settings = "user.name = \"Ann\"\nuser.email = \"ann@example.test\"\n";
        std::fs::write(dir.join("jj.toml"), settings).unwrap();
        dir.canonicalize().unwrap()
    })
}

fn git(dir: &Path, args: &[&str]) -> String {
    let who = ["-c", "user.name=Bo", "-c", "user.email=bo@example.test"];
    let out = Command::new("git")
        .args(who)
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "git {args:?}: {err}");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// A server's folder, `up.git`, somebody else's clone of it, `theirs`, and
/// ours, `ours`: on `main`, with one commit, "Start".
struct Bench {
    dir: PathBuf,
    jj: Arc<Jj>,
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

const ALL: Changed = Changed::Everything;

impl Bench {
    fn new(name: &str) -> Bench {
        Bench::cloned(name, "--colocate")
    }

    /// `--colocate`d with a Git repository, or not.
    fn cloned(name: &str, how: &str) -> Bench {
        let dir = home().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        git(&dir, &["init", "-q", "--bare", "-b", "main", "up.git"]);
        git(&dir, &["clone", "-q", "up.git", "theirs"]);
        let theirs = dir.join("theirs");
        std::fs::create_dir_all(theirs.join("src")).unwrap();
        std::fs::write(theirs.join("a.txt"), "1\n2\n3\n4\n5\n").unwrap();
        std::fs::write(theirs.join("src/b c.txt"), "b\n").unwrap();
        git(&theirs, &["add", "."]);
        git(&theirs, &["commit", "-qm", "Start\n\nMore"]);
        git(&theirs, &["push", "-q", "origin", "HEAD:main"]);
        let up = dir.join("up.git");
        let args = ["git", "clone", how, up.to_str().unwrap(), "ours"];
        cli::run(&dir, How::Write, &args).unwrap();
        let jj = Arc::new(Jj::new(&dir.join("ours")));
        Bench { dir, jj }
    }

    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.jj.root.join(name), text).unwrap();
    }

    /// Somebody else commits and pushes.
    fn theirs(&self, name: &str, text: &str) {
        let theirs = self.dir.join("theirs");
        git(&theirs, &["pull", "-q", "--rebase", "origin", "main"]);
        std::fs::write(theirs.join(name), text).unwrap();
        git(&theirs, &["add", "."]);
        git(&theirs, &["commit", "-qm", &format!("Theirs: {name}")]);
        git(&theirs, &["push", "-q", "origin", "HEAD:main"]);
    }

    fn files(&self) -> Vec<(String, StatusKind)> {
        self.names(self.jj.status(&ALL).unwrap().files)
    }

    fn names(&self, files: Vec<FileStatus>) -> Vec<(String, StatusKind)> {
        let each = files.into_iter();
        each.map(|f| (self.jj.rel(&f.path).unwrap(), f.kind))
            .collect()
    }

    fn path(&self, name: &str) -> PathBuf {
        self.jj.root.join(name)
    }

    fn summaries(&self) -> Vec<String> {
        let log = self.jj.log(100).unwrap();
        log.into_iter().map(|c| c.summary).collect()
    }

    fn operations(&self) -> usize {
        let args = ["op", "log", "--no-graph", "-T", r#""x\n""#];
        self.jj.run(How::Seen, &args).unwrap().out.len()
    }

    fn change(&self) -> oxide_vcs::Change {
        WorkingChange::current(&*self.jj).unwrap()
    }

    fn text(&self, name: &str, at: &str) -> Content {
        let at = Revision::Id(at.into());
        let path = self.path(name);
        self.jj.content(&path, &at, oxide_vcs::NO_LIMIT).unwrap()
    }
}

fn kinds(all: &[(&str, StatusKind)]) -> Vec<(String, StatusKind)> {
    all.iter().map(|(n, k)| (n.to_string(), *k)).collect()
}

#[test]
fn a_repository_is_found_by_its_folder() {
    let dir = home().join("found");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("deep/repo/.jj/repo")).unwrap();
    assert!(!JJ.is_root(&dir.join("deep/repo")));
    std::fs::create_dir_all(dir.join("deep/repo/.jj/working_copy")).unwrap();
    assert!(JJ.is_root(&dir.join("deep/repo")));
    assert_eq!(JJ.inside(&dir), [dir.join("deep/repo")]);
    let root = Path::new("/p");
    let state = |p: &str| JJ.is_state(root, Path::new(p));
    assert!(state("/p/.jj/repo/op_heads/heads/12ab"));
    assert!(!state("/p/.jj/working_copy/tree_state") && !state("/p/a"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn searches_as_revsets() {
    let set = |query: &LogQuery| sought(query, true).unwrap();
    let mut query = LogQuery {
        text: "say \"hi\"".into(),
        ..Default::default()
    };
    assert_eq!(
        set(&query),
        r#"(all() | ::remote_bookmarks()) & (description(substring-i:"say \"hi\""))"#
    );
    query.text = "beef".into();
    query.branches = vec!["main".into(), "origin/x".into()];
    query.users = vec!["Ann".into()];
    query.me = true;
    query.paths = vec!["src".into()];
    query.since = Some(When::Local("2026-01-02 00:00:00".into()));
    let found = set(&query);
    assert!(found.contains(r#"(::("main"|coalesce(present("origin/x"), present("x"@"origin"))))"#));
    assert!(found.contains("| commit_id(beef)") || found.contains("|commit_id(beef)"));
    assert!(found.contains(r#"(author(substring-i:"Ann")|mine())"#));
    assert!(found.contains(r#"files(root:"src")"#) && found.contains("author_date(after:\"2026-"));
    assert!(!sought(&query, false).unwrap().contains("commit_id"));
    query.regex = true;
    query.match_case = true;
    assert!(set(&query).contains(r#"(description(regex:"(?m)beef"))"#));
    query.since = Some(When::Local("soon".into()));
    assert!(sought(&query, true).is_err());
}

#[test]
fn times_and_files_as_jj_prints_them() {
    assert_eq!(moment("1700000000 +0130"), (1_700_000_000, 5400));
    assert_eq!(moment("1700000000 -0800"), (1_700_000_000, -28_800));
    let file = |status: &str, conflict: bool| serde_json::json!({ "path": "b", "from": "a", "status": status, "conflict": conflict });
    let of = |status, conflict| {
        let files = changes(Path::new("/p"), &[file(status, conflict)]).into_iter();
        files
            .map(|f| (f.path.display().to_string(), f.kind))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        of("renamed", false),
        kinds(&[("/p/a", StatusKind::Deleted), ("/p/b", StatusKind::Added)])
    );
    assert_eq!(
        of("removed", false),
        kinds(&[("/p/b", StatusKind::Deleted)])
    );
    assert_eq!(of("copied", false), kinds(&[("/p/b", StatusKind::Added)]));
    assert_eq!(
        of("modified", true),
        kinds(&[("/p/b", StatusKind::Conflicted)])
    );
}

/// Reading the files adds nothing to the user's operations, and doesn't
/// look like one to the watcher.
#[test]
#[ignore = "needs jj"]
fn the_status_and_files() {
    let b = Bench::new("status");
    let before = b.operations();
    let start = b.jj.resolve("main").unwrap();
    let status = b.jj.status(&ALL).unwrap();
    assert_eq!(
        (status.current, status.files.len()),
        (Some(start.clone()), 0)
    );
    b.write("a.txt", "1\nTWO\n3\n4\n5\n");
    b.write("new \"one\".txt", "new\n");
    std::fs::rename(b.path("src/b c.txt"), b.path("src/d.txt")).unwrap();
    assert_eq!(
        b.files(),
        kinds(&[
            ("a.txt", StatusKind::Modified),
            ("new \"one\".txt", StatusKind::Added),
            ("src/b c.txt", StatusKind::Deleted),
            ("src/d.txt", StatusKind::Added),
        ])
    );
    let at = |name: &str, limit| {
        let path = b.path(name);
        b.jj.content(&path, &Revision::Current, limit).unwrap()
    };
    let text = |t: &str| Content::Text(t.into());
    assert_eq!(at("a.txt", u64::MAX), text("1\n2\n3\n4\n5\n"));
    assert_eq!(at("a.txt", 3), Content::TooLarge(10));
    assert_eq!(at("new \"one\".txt", u64::MAX), Content::Missing);
    let since = |scope: Option<&Path>| {
        let files =
            b.jj.changed_since(&Revision::Id("origin/main".into()), scope);
        b.names(files.unwrap()).len()
    };
    assert_eq!(since(None), 4);
    assert_eq!(since(Some(&b.path("src"))), 2);
    assert_eq!(since(Some(&b.jj.root)), 4);
    assert_eq!(b.jj.user_email().as_deref(), Some("ann@example.test"));
    assert_eq!(b.operations(), before, "nothing in the operation log");

    // The current change's commit in the log: its files from the disk.
    let now = b.jj.log(10).unwrap()[0].id.clone();
    assert_eq!(b.jj.commit_files(&now).unwrap().len(), 4);
    assert_eq!(b.text("a.txt", &now), text("1\nTWO\n3\n4\n5\n"));
    assert_eq!(b.jj.files_between(&start, &now).unwrap().len(), 4);
    // Answers are kept until there's another operation, by anybody.
    assert!(lock(&b.jj.answers).said.len() > 3);
    let main = || b.jj.resolve("elsewhere");
    assert!(main().is_err());
    let elsewhere = Jj::new(&b.jj.root);
    let args = ["bookmark", "create", "elsewhere", "-r", "@-"];
    elsewhere.run(How::Write, &args).unwrap();
    assert_eq!(main().unwrap(), start);
    let before = b.operations();
    assert_eq!(b.operations(), before);

    let deleted = FileStatus {
        path: b.path("src/b c.txt"),
        kind: StatusKind::Deleted,
    };
    let added = FileStatus {
        path: b.path("src/d.txt"),
        kind: StatusKind::Added,
    };
    b.jj.revert(&[deleted, added.clone()]).unwrap();
    assert!(b.path("src/b c.txt").exists() && added.path.exists());
    b.jj.revert(&[added]).unwrap();
}

#[test]
#[ignore = "needs jj"]
fn a_git_commit_is_taken_in() {
    let b = Bench::new("beside");
    b.write("a.txt", "one\n");
    b.files();
    git(&b.jj.root, &["commit", "-qam", "By git"]);
    b.write("a.txt", "two\n");
    assert_eq!(b.files(), kinds(&[("a.txt", StatusKind::Modified)]));
    assert!(b.summaries().contains(&"By git".to_string()));
    let on = b.change().parents;
    assert_eq!(on[0].description, "By git");

    // A second workspace, with a current change of its own.
    let second = b.dir.join("second");
    let add = ["workspace", "add", second.to_str().unwrap()];
    b.jj.run(How::Write, &add).unwrap();
    assert!(JJ.is_root(&second));
    let two = Jj::new(&second);
    assert!(latest(&two.operations).is_some());
    std::fs::write(second.join("a.txt"), "three\n").unwrap();
    assert_eq!(two.status(&ALL).unwrap().files.len(), 1);
    assert_ne!(WorkingChange::current(&two).unwrap().id, b.change().id);
}

#[test]
#[ignore = "needs jj"]
fn changes_are_made_split_and_squashed() {
    let b = Bench::new("changes");
    let jj = &*b.jj;
    let first = b.change();
    assert_eq!(first.description, "");
    assert_eq!(first.parents[0].description, "Start\n\nMore");
    assert!(first.squashes_into().is_err(), "the server has it");
    b.write("a.txt", "1\nTWO\n3\n4\nFIVE\n");
    b.write("n.txt", "n\n");
    b.write("m.txt", "m\n");
    jj.describe("-Work \"here\"\n\nAnd more").unwrap();
    assert_eq!(b.change().description, "-Work \"here\"\n\nAnd more");

    // Whole files, and one of a file's two changes.
    let options = CommitOptions::default();
    let base = jj.before().unwrap();
    let part = (b.path("a.txt"), b"1\nTWO\n3\n4\n5\n".to_vec());
    let made = jj
        .partial()
        .unwrap()
        .commit_parts(&[b.path("n.txt")], &[part], "Two", &options)
        .unwrap();
    assert_eq!(made.before, base);
    assert!(made.said.ends_with("] Two"), "{}", made.said);
    let now = b.change();
    assert_eq!(
        (now.id.clone(), now.description),
        (first.id, "-Work \"here\"\n\nAnd more".into())
    );
    assert_eq!(now.parents[0].description, "Two");
    let two = now.parents[0].id.clone();
    assert_eq!(
        b.names(jj.commit_files(&two).unwrap()),
        kinds(&[
            ("a.txt", StatusKind::Modified),
            ("n.txt", StatusKind::Added)
        ])
    );
    assert_eq!(
        b.text("a.txt", &two),
        Content::Text("1\nTWO\n3\n4\n5\n".into())
    );
    let on_disk = std::fs::read_to_string(b.path("a.txt")).unwrap();
    assert_eq!(on_disk, "1\nTWO\n3\n4\nFIVE\n");
    assert_eq!(
        b.files(),
        kinds(&[
            ("a.txt", StatusKind::Modified),
            ("m.txt", StatusKind::Added)
        ])
    );

    // Some of it, then all of it, into the one before.
    b.write("a.txt", "1\nTWO\nTHREE\n4\nFIVE\n");
    let some = Part {
        whole: Vec::new(),
        texts: vec![(b.path("a.txt"), b"1\nTWO\nTHREE\n4\n5\n".to_vec())],
    };
    jj.squash(Some(&some), "Two and three").unwrap();
    let now = b.change();
    assert_eq!(now.parents[0].description, "Two and three");
    let two = now.parents[0].id.clone();
    assert_eq!(
        b.text("a.txt", &two),
        Content::Text("1\nTWO\nTHREE\n4\n5\n".into())
    );
    assert_eq!(b.files().len(), 2);
    let into = now.squashes_into().unwrap();
    jj.squash(None, &into.described_with(&now.description))
        .unwrap();
    assert!(b.files().is_empty());
    assert_eq!(b.change().description, "");
    let before = &b.change().parents[0].description;
    assert_eq!(before, "Two and three\n\n-Work \"here\"\n\nAnd more");

    b.write("z.txt", "z\n");
    jj.start_new("").unwrap();
    assert_eq!(b.summaries()[..2], ["(no description)", "(no description)"]);
    assert!(jj.commit(&[], "x", &options).is_err());
    let amend = CommitOptions {
        amend: true,
        ..Default::default()
    };
    assert!(jj.commit(&[b.path("z.txt")], "x", &amend).is_err());
}

#[test]
#[ignore = "needs jj"]
fn the_history() {
    let b = Bench::new("history");
    let jj = &*b.jj;
    b.write("a.txt", "1\nTWO\n3\n4\n5\n");
    jj.start_new("Second (it's)").unwrap();
    std::fs::rename(b.path("a.txt"), b.path("src/moved.txt")).unwrap();
    jj.start_new("Move").unwrap();
    b.write("src/moved.txt", "1\nTWO\n3\n4\n5\n6\n");
    jj.start_new("Third").unwrap();
    assert_eq!(
        b.summaries(),
        [
            "(no description)",
            "Third",
            "Move",
            "Second (it's)",
            "Start"
        ]
    );
    let log = jj.log(100).unwrap();
    let start = &log[4];
    assert_eq!(
        (start.author.as_str(), start.email.as_str()),
        ("Bo", "bo@example.test")
    );
    assert_eq!(start.message, "Start\n\nMore");
    assert!(start.parents.is_empty() && start.time > 1_700_000_000);
    assert_eq!(log[3].parents, std::slice::from_ref(&start.id));
    assert_eq!(jj.log(2).unwrap().len(), 2);
    let own = jj
        .log_of(
            &Revision::Current,
            Some(&Revision::Id("origin/main".into())),
            100,
        )
        .unwrap();
    assert_eq!(own.len(), 3);

    let history = jj.file_history(&b.path("src/moved.txt")).unwrap();
    let history: Vec<_> = history
        .iter()
        .map(|(c, p)| (c.summary.as_str(), jj.rel(p).unwrap()))
        .collect();
    let (new, old) = ("src/moved.txt".to_string(), "a.txt".to_string());
    assert_eq!(
        history,
        [
            ("Third", new.clone()),
            ("Move", new),
            ("Second (it's)", old.clone()),
            ("Start", old)
        ]
    );
    assert_eq!(jj.file_history(&b.path("src")).unwrap().len(), 3);
    assert_eq!(jj.file_history(&jj.root).unwrap().len(), 4);

    let find = |query: LogQuery| -> Vec<String> {
        let found = jj.search(&query, 100).unwrap();
        found.into_iter().map(|c| c.summary).collect()
    };
    let text = |text: &str| LogQuery {
        text: text.into(),
        ..Default::default()
    };
    assert_eq!(find(text("second (IT'S)")), ["Second (it's)"]);
    assert_eq!(find(text(&start.id[..10])), ["Start"]);
    let mut query = text("^(Third|Move)$");
    query.regex = true;
    assert_eq!(find(query), ["Third", "Move"]);
    let mut query = text("");
    query.users = vec!["bo".into()];
    assert_eq!(find(query.clone()), ["Start"]);
    query.me = true;
    assert_eq!(find(query).len(), 5);
    let mut query = text("");
    query.paths = vec!["a.txt".into()];
    query.since = Some(When::Ago(86_400));
    assert_eq!(find(query), ["Move", "Second (it's)", "Start"]);
    let mut query = text("");
    query.branches = vec!["origin/main".into()];
    query.until = Some(When::Ago(0));
    assert_eq!(find(query), ["Start"]);

    let blame = jj
        .annotate(
            &b.path("src/moved.txt"),
            &Revision::Current,
            &BlameOptions::default(),
        )
        .unwrap();
    let who: Vec<_> = blame
        .lines
        .iter()
        .map(|l| &blame.commits[l.commit].summary)
        .collect();
    assert_eq!(
        who,
        ["Start", "Second (it's)", "Start", "Start", "Start", "Third"]
    );
    assert_eq!(blame.lines[5].orig_line, 5);
    let previous = |summary: &str| {
        let i = blame
            .commits
            .iter()
            .position(|c| c.summary == summary)
            .unwrap();
        blame.previous[i].clone()
    };
    assert_eq!(previous("Start"), None);
    // As it was called there.
    assert_eq!(
        previous("Second (it's)"),
        Some((start.id.clone(), b.path("a.txt")))
    );
    assert_eq!(
        previous("Third"),
        Some((log[2].id.clone(), b.path("src/moved.txt")))
    );

    assert_eq!(jj.resolve(&start.id[..8]).unwrap(), start.id);
    assert!(jj.resolve("nope").is_err() && jj.resolve("no/pe").is_err());
    assert!(jj.commit_text(&log[3].id).unwrap().contains("+TWO"));
}

#[test]
#[ignore = "needs jj"]
fn bookmarks_as_branches() {
    let b = Bench::new("bookmarks");
    let ops = b.jj.branches().unwrap();
    let list = ops.list().unwrap();
    assert_eq!(list.current.as_deref(), Some("main"));
    assert_eq!(
        (list.local, list.remote),
        (vec!["main".to_string()], vec!["origin/main".to_string()])
    );
    assert_eq!(list.refs[0].upstream.as_deref(), Some("origin/main"));

    // On the change while there's something in it, and it goes along.
    let new = |name: &str| NewBranch {
        name: name.into(),
        ..Default::default()
    };
    b.write("a.txt", "x\n");
    ops.create(&new("feat/x")).unwrap();
    b.jj.start_new("X").unwrap();
    let list = ops.list().unwrap();
    assert_eq!(list.current.as_deref(), Some("feat/x"));
    assert_eq!(
        b.jj.resolve("feat/x").unwrap(),
        list.head_commit.clone().unwrap()
    );
    // Empty: on the one before.
    ops.create(&new("same")).unwrap();
    assert_eq!(b.jj.resolve("same"), b.jj.resolve("feat/x"));
    assert!(ops.create(&new("same")).is_err());
    ops.create(&NewBranch {
        name: "same".into(),
        from: Some("main".into()),
        checkout: true,
        overwrite: true,
    })
    .unwrap();
    assert_eq!(b.jj.resolve("same"), b.jj.resolve("main"));
    assert_eq!(
        std::fs::read_to_string(b.path("a.txt")).unwrap(),
        "1\n2\n3\n4\n5\n"
    );

    // What's on disk stays in its change.
    b.write("a.txt", "mine\n");
    let done = ops.checkout(Target::Local("feat/x"), LocalChanges::Refuse);
    assert_eq!(done, Ok(Checkout::Done));
    assert_eq!(std::fs::read_to_string(b.path("a.txt")).unwrap(), "x\n");
    assert_eq!(ops.list().unwrap().current.as_deref(), Some("feat/x"));

    ops.rename("same", "other", false).unwrap();
    let gone = ops.delete("feat/x").unwrap();
    assert!(!gone.unmerged, "the current change is on it");
    ops.restore(&gone).unwrap();
    assert_eq!(b.jj.resolve("feat/x").unwrap(), gone.tip);
    ops.checkout(Target::Detached("main"), LocalChanges::Refuse)
        .unwrap();
    assert!(ops.delete("feat/x").unwrap().unmerged);

    // The server's stays when ours goes, and comes back followed.
    let gone = ops.delete("main").unwrap();
    assert_eq!(gone.upstream.as_deref(), Some("origin/main"));
    let list = ops.list().unwrap();
    assert_eq!(
        (list.local, list.remote),
        (vec!["other".to_string()], vec!["origin/main".to_string()])
    );
    let done = ops.checkout(Target::Remote("origin/main"), LocalChanges::Refuse);
    assert_eq!(done, Ok(Checkout::Done));
    let list = ops.list().unwrap();
    let main = list.refs.iter().find(|r| r.name == "main").unwrap();
    assert_eq!(main.upstream.as_deref(), Some("origin/main"));
    b.write("a.txt", "more\n");
    b.jj.start_new("Own").unwrap();
    ops.create(&NewBranch {
        overwrite: true,
        ..new("main")
    })
    .unwrap();
    let main = |list: Branches| list.refs.into_iter().find(|r| r.name == "main").unwrap();
    let now = main(ops.list().unwrap());
    assert_eq!((now.ahead, now.behind), (1, 0));
    let ahead = ops.checkout(Target::Remote("origin/main"), LocalChanges::Refuse);
    assert_eq!(
        ahead,
        Ok(Checkout::LocalAhead {
            local: "main".into()
        })
    );
    ops.checkout_dropping_local("origin/main").unwrap();
    assert_eq!(main(ops.list().unwrap()).ahead, 0);
    b.jj.run(How::Write, &["tag", "set", "v1", "-r", "main"])
        .unwrap();
    assert_eq!(ops.list().unwrap().tags, ["v1"]);
    let tag = b.jj.refs().unwrap().into_iter().find(|r| r.name == "v1");
    assert_eq!(tag.unwrap().kind, RefKind::Tag);
}

fn push(branch: &str) -> PushRequest {
    PushRequest {
        remote: "origin".into(),
        branch: branch.into(),
        target: branch.into(),
        set_upstream: false,
        force: None,
        tags: None,
        no_verify: false,
    }
}

#[test]
#[ignore = "needs jj"]
fn updating_and_pushing() {
    let b = Bench::new("pushing");
    let (remote, ops) = (b.jj.remote().unwrap(), b.jj.branches().unwrap());
    let set = |name: &str| {
        ops.create(&NewBranch {
            name: name.into(),
            overwrite: true,
            ..Default::default()
        })
        .unwrap()
    };
    let there = |branch: &str| git(&b.dir.join("up.git"), &["log", "-1", "--format=%s", branch]);
    assert_eq!(remote.addresses().unwrap()[0].0, "origin");
    assert!(
        remote
            .update(&UpdateOptions::default())
            .unwrap()
            .commits
            .is_empty()
    );

    // Only theirs: the change being worked on goes on top.
    b.write("mine.txt", "mine\n");
    b.theirs("t1.txt", "1\n");
    let updated = remote.update(&UpdateOptions::default()).unwrap();
    assert_eq!(
        (updated.branch.as_str(), updated.commits.len()),
        ("origin/main", 1)
    );
    assert_eq!(
        b.names(updated.files),
        kinds(&[("t1.txt", StatusKind::Added)])
    );
    assert_ne!(updated.before, updated.after);
    assert_eq!(b.files(), kinds(&[("mine.txt", StatusKind::Added)]));

    // Both sides: refused, then updated and pushed.
    b.jj.start_new("Mine").unwrap();
    set("main");
    b.write("later.txt", "later\n");
    let info = remote.outgoing(None, None, None).unwrap();
    assert_eq!(info.branch.as_deref(), Some("main"));
    assert_eq!((info.commits.len(), info.diverged), (1, 0));
    assert!(info.has_upstream && info.target_exists);
    b.theirs("t2.txt", "2\n");
    assert!(matches!(
        remote.push(&push("main")),
        Err(PushError::Rejected(_))
    ));
    remote.fetch().unwrap();
    // Moved here and there, by name still ours.
    let info = remote.outgoing(Some("main"), None, None).unwrap();
    assert_eq!((info.commits.len(), info.diverged), (1, 1));
    let list = ops.list().unwrap();
    assert_eq!(list.current.as_deref(), Some("main"));
    let main = list.refs.iter().find(|r| r.name == "main").unwrap();
    assert_eq!((main.ahead, main.behind), (1, 1));
    assert!(matches!(
        remote.push(&push("main")),
        Err(PushError::Rejected(_))
    ));
    let done = remote
        .update_and_push(&push("main"), UpdateMethod::Merge)
        .unwrap();
    assert_eq!(done, "Pushed 1 commit to origin/main");
    assert_eq!(there("main"), "Mine");
    assert_eq!(b.files(), kinds(&[("later.txt", StatusKind::Added)]));
    assert_eq!(remote.push(&push("main")).unwrap(), "main is up to date");

    // The same, by an update.
    b.jj.start_new("Later").unwrap();
    set("main");
    b.theirs("t3.txt", "3\n");
    assert_eq!(remote.pull().unwrap(), "1 commits brought in");
    let list = ops.list().unwrap();
    let main = list.refs.iter().find(|r| r.name == "main").unwrap();
    assert_eq!((main.ahead, main.behind), (1, 0));
    assert_eq!(
        remote.push_current().unwrap(),
        "Pushed 1 commit to origin/main"
    );

    // A new one, rewritten after: only by force, and not under another
    // name. Tags on what's sent go with it.
    b.write("f.txt", "f\n");
    b.jj.start_new("Feature").unwrap();
    set("feat/x");
    b.jj.run(How::Write, &["tag", "set", "v1", "-r", "feat/x"])
        .unwrap();
    let info = remote.outgoing(Some("feat/x"), None, None).unwrap();
    assert_eq!(
        (info.commits.len(), info.target_exists, info.has_upstream),
        (1, false, false)
    );
    let mut request = push("feat/x");
    request.tags = Some(TagMode::Follow);
    remote.push(&request).unwrap();
    assert_eq!(
        (there("feat/x"), there("v1")),
        ("Feature".into(), "Feature".into())
    );
    b.jj.run(
        How::Write,
        &[
            "describe",
            "--ignore-immutable",
            "-r",
            "feat/x",
            "-m",
            "Feature 2",
        ],
    )
    .unwrap();
    let mut request = push("feat/x");
    assert!(matches!(remote.push(&request), Err(PushError::Rejected(_))));
    request.force = Some(true);
    remote.push(&request).unwrap();
    assert_eq!(there("feat/x"), "Feature 2");
    request.target = "y".into();
    assert!(matches!(remote.push(&request), Err(PushError::Other(_))));

    // Moved here and there, and ours wanted.
    let theirs = b.dir.join("theirs");
    git(&theirs, &["fetch", "-q"]);
    git(&theirs, &["switch", "-q", "feat/x"]);
    git(&theirs, &["commit", "-q", "--allow-empty", "-m", "Theirs"]);
    git(&theirs, &["push", "-q", "origin", "feat/x"]);
    let describe = [
        "describe",
        "--ignore-immutable",
        "-r",
        "feat/x",
        "-m",
        "Feature 3",
    ];
    b.jj.run(How::Write, &describe).unwrap();
    request.target = "feat/x".into();
    remote.fetch().unwrap();
    remote.push(&request).unwrap();
    assert_eq!(there("feat/x"), "Feature 3");

    // At the server alone.
    remote.delete_branch("origin/feat/x").unwrap();
    assert!(!git(&b.dir.join("up.git"), &["branch"]).contains("feat/x"));
    assert!(b.jj.resolve("feat/x").is_ok());
    remote.delete_branch("origin/feat/x").unwrap_err();

    // No description, and none of its own.
    b.write("g.txt", "g\n");
    b.jj.start_new("").unwrap();
    set("nameless");
    let failed = remote.push(&push("nameless"));
    assert!(matches!(failed, Err(PushError::Other(e)) if e.contains("no description")));
    b.jj.start_new("").unwrap();
    b.jj.start_new("").unwrap();
    assert_eq!(ops.list().unwrap().current, None);
    assert!(remote.push_current().unwrap_err().contains("bookmark"));
}

/// An update that conflicts succeeds, and the change says which files.
#[test]
#[ignore = "needs jj"]
fn conflicts_stay_in_the_change() {
    let b = Bench::new("conflicts");
    b.write("a.txt", "1\nMINE\n3\n4\n5\n");
    b.theirs("a.txt", "1\nTHEIRS\n3\n4\n5\n");
    let updated = b.jj.remote().unwrap().update(&UpdateOptions::default());
    assert_eq!(updated.unwrap().commits.len(), 1);
    assert_eq!(b.files(), kinds(&[("a.txt", StatusKind::Conflicted)]));
    assert!(
        std::fs::read_to_string(b.path("a.txt"))
            .unwrap()
            .contains("<<<<<<<")
    );
    b.write("a.txt", "1\nBOTH\n3\n4\n5\n");
    assert_eq!(b.files(), kinds(&[("a.txt", StatusKind::Modified)]));
}

impl Bench {
    /// `One`, `Two`, `Three`, each with a file of its own, on `Start`; the
    /// current change after them, empty.
    fn stack(&self) {
        for name in ["One", "Two", "Three"] {
            self.write(&format!("{name}.txt"), &format!("{name}\n"));
            self.jj.start_new(name).unwrap();
        }
    }

    /// The commit's id with this description, as the log has it.
    fn id(&self, summary: &str) -> String {
        let log = self.jj.log(100).unwrap();
        let found = log.into_iter().find(|c| c.summary == summary);
        found.unwrap_or_else(|| panic!("no {summary}")).id
    }

    fn change_of(&self, summary: &str) -> LogChange {
        let log = self.jj.log(100).unwrap();
        let found = log.into_iter().find(|c| c.summary == summary);
        found.unwrap().change.unwrap()
    }

    fn files_of(&self, summary: &str) -> Vec<String> {
        let files = self.jj.commit_files(&self.id(summary)).unwrap();
        self.names(files).into_iter().map(|(n, _)| n).collect()
    }
}

const NEW: &str = "(no description)";

#[test]
#[ignore = "needs jj"]
fn changes_in_the_log_are_rewritten() {
    let b = Bench::new("rewritten");
    let jj = &*b.jj;
    b.stack();
    assert_eq!(b.summaries(), [NEW, "Three", "Two", "One", "Start"]);
    assert!(b.change_of(NEW).current && b.change_of(NEW).empty);
    assert!(b.change_of("Start").fixed && !b.change_of("One").fixed);

    // One in the middle, by an id it had before.
    let two = b.id("Two");
    assert_eq!(jj.reword(&two, "Two, better").unwrap(), "");
    jj.reword(&two, "Two\n\nAnd more").unwrap();
    assert_eq!(b.summaries(), [NEW, "Three", "Two", "One", "Start"]);
    assert_ne!(b.id("Two"), two);
    let refused = jj.reword(&b.id("Start"), "No").unwrap_err();
    assert!(refused.contains("immutable"), "{refused}");
    assert!(!refused.contains("http"), "{refused}");

    // The current change's commit is another as soon as a file is edited.
    let now = b.id(NEW);
    b.write("late.txt", "late\n");
    jj.reword(&now, "Late").unwrap();
    assert_eq!(b.files_of("Late"), ["late.txt"]);
    assert!(!b.change_of("Late").divergent);

    // Back to one, and what's done to it is in it.
    jj.edit(&b.id("One")).unwrap();
    assert!(b.change_of("One").current && !b.path("Two.txt").exists());
    b.write("One.txt", "One!\n");
    jj.start_on(&[b.id("Late")]).unwrap();
    assert_eq!(
        b.text("One.txt", &b.id("Three")),
        Content::Text("One!\n".into())
    );

    // A merge.
    jj.start_on(&[b.id("Late"), b.id("Start")]).unwrap();
    assert_eq!(b.change().parents.len(), 2);
    jj.start_on(&[b.id("Late")]).unwrap();

    // Moved: alone, with those after it, and copied.
    let on = |name: &str| Place::On(b.id(name));
    jj.rebase(&[b.id("One")], Moved::Alone, &Place::After(b.id("Two")))
        .unwrap();
    assert_eq!(b.summaries()[1..], ["Late", "Three", "One", "Two", "Start"]);
    let said = jj.rebase(&[b.id("One")], Moved::Alone, &Place::After(b.id("Two")));
    assert_eq!(said.unwrap(), "nothing to change");
    jj.rebase(&[b.id("Three")], Moved::WithLater, &on("Start"))
        .unwrap();
    assert!(!b.path("One.txt").exists() && b.path("late.txt").exists());
    jj.rebase(&[b.id("Late")], Moved::Line, &on("One")).unwrap();
    assert!(b.path("One.txt").exists());
    assert!(
        jj.rebase(&[b.id("One")], Moved::WithLater, &on("Late"))
            .is_err()
    );
    jj.duplicate(&[b.id("Two")], &on("Start")).unwrap();
    let twos = b.summaries().into_iter().filter(|s| s == "Two").count();
    assert_eq!(twos, 2);

    // Undone by a new one, before the current one.
    jj.reverse(&[b.id("Late")]).unwrap();
    assert!(!b.path("late.txt").exists());
    assert_eq!(b.change().parents.len(), 1);
}

#[test]
#[ignore = "needs jj"]
fn changes_in_the_log_are_squashed_and_taken_apart() {
    let b = Bench::new("apart");
    let jj = &*b.jj;
    b.stack();
    let start = b.id("Start");
    jj.squash_into(&[b.id("Two"), b.id("Three")], &b.id("One"), "All")
        .unwrap();
    assert_eq!(b.summaries(), [NEW, "All", "Start"]);
    assert_eq!(b.files_of("All"), ["One.txt", "Three.txt", "Two.txt"]);

    // Files: made a change of their own, moved, and dropped.
    let file = |name: &str| vec![b.path(name)];
    jj.extract_files(&b.id("All"), &file("Two.txt"), "Two")
        .unwrap();
    assert_eq!(b.summaries(), [NEW, "All", "Two", "Start"]);
    assert_eq!(b.files_of("Two"), ["Two.txt"]);
    jj.move_files(&b.id("All"), &file("One.txt"), &b.id("Two"))
        .unwrap();
    assert_eq!(b.files_of("Two"), ["One.txt", "Two.txt"]);
    jj.move_files(&b.id("All"), &file("Three.txt"), &b.id("Two"))
        .unwrap();
    assert!(b.change_of("All").empty, "it stays, with its description");
    jj.drop_files(&b.id("Two"), &file("One.txt")).unwrap();
    assert!(!b.path("One.txt").exists());
    assert!(jj.drop_files(&b.id("Two"), &[]).is_err());

    // Out of the history. What had conflicts with it says so.
    b.write("Two.txt", "Two\nmore\n");
    jj.start_new("More").unwrap();
    let gone = b.id("Two");
    assert_eq!(
        jj.drop(std::slice::from_ref(&gone)).unwrap(),
        "1 change has conflicts now"
    );
    assert!(b.change_of("More").conflict && !b.change_of("All").conflict);
    let said = jj.reword(&gone, "Back?").unwrap_err();
    assert!(said.contains("isn't in the history"), "{said}");
    assert_eq!(b.id("Start"), start);
}

#[test]
#[ignore = "needs jj"]
fn tags_are_made_and_deleted() {
    let b = Bench::new("tags");
    b.stack();
    let tags = b.jj.tags().unwrap();
    tags.create("v1", &b.id("One")).unwrap();
    assert!(tags.create("v1", &b.id("Two")).is_err(), "it's taken");
    let of = |b: &Bench| BranchOps::list(&*b.jj).unwrap().tags;
    assert_eq!(of(&b), ["v1"]);
    assert!(b.change_of("One").fixed, "a tagged one isn't rewritten");
    tags.delete("v1").unwrap();
    assert!(of(&b).is_empty());
}

impl Bench {
    /// "Left" changes each file one way, "Right" another, and Right is put
    /// on Left: every kind of conflict. "Later" is after it, and the
    /// current change, "Now", after that.
    fn conflicts(&self) {
        let jj = &self.jj;
        let log = |what: &str| self.id(what);
        self.write("t.txt", "a\nb\nc\n");
        self.write("del l", "x\n");
        self.write("del r", "x\n");
        std::fs::write(self.path("bin"), b"\0\xff\x01").unwrap();
        jj.start_new("Base").unwrap();
        self.write("t.txt", "a\nL\nc\n");
        std::fs::remove_file(self.path("del l")).unwrap();
        self.write("del r", "xL\n");
        self.write("new", "l\n");
        std::fs::write(self.path("bin"), b"\0\xff\x02").unwrap();
        jj.start_new("Left \"one\"").unwrap();
        jj.start_on(&[log("Base")]).unwrap();
        self.write("t.txt", "a\nR\nc\n");
        self.write("del l", "xR\n");
        std::fs::remove_file(self.path("del r")).unwrap();
        self.write("new", "r\n");
        std::fs::write(self.path("bin"), b"\0\xff\x03").unwrap();
        jj.start_new("Right").unwrap();
        self.write("later.txt", "later\n");
        jj.start_new("Later").unwrap();
        jj.describe("Now").unwrap();
        let on = Place::On(log("Left \"one\""));
        let said = jj.rebase(&[log("Right")], Moved::WithLater, &on).unwrap();
        // An empty one, as "Now" is, isn't counted.
        assert_eq!(said, "2 changes have conflicts now");
    }
}

#[test]
#[ignore = "needs jj"]
fn conflicts_are_settled_in_the_change_that_has_them() {
    use StatusKind::{Added, Deleted, Modified};
    use oxide_vcs::merge::{Conflict, Merging, Resolution, Sides};
    let b = Bench::new("kept");
    b.conflicts();
    let jj = &b.jj;
    let right = b.id("Right");
    let of = |id: &str| jj.kept(id).unwrap();
    let before = b.operations();
    let kept = of(&right);
    assert!(!kept.stops() && kept.stopped().is_none());
    assert_eq!(kept.heading(), "Conflicts in \u{201c}Right\u{201d}");
    let now = Merging::heading(&**jj);
    assert!(now.contains("Now") && now.contains("before it") && now.contains("Right"));
    let sides = ["\u{201c}Left \"one\"\u{201d}", "\u{201c}Right\u{201d}"].map(str::to_string);
    let found = kept.conflicted().unwrap();
    let each: Vec<_> = found
        .iter()
        .map(|c| (jj.rel(&c.path).unwrap(), c.ours, c.theirs))
        .collect();
    let want = [
        ("bin", Modified, Modified),
        ("del l", Deleted, Modified),
        ("del r", Modified, Deleted),
        ("new", Added, Added),
        ("t.txt", Modified, Modified),
    ];
    assert_eq!(each, want.map(|(n, a, b)| (n.to_string(), a, b)));
    assert!(
        found.iter().all(|c| c.names.as_ref() == Some(&sides)),
        "{found:?}"
    );
    assert_eq!(kept.names(&b.path("t.txt")), Some(sides));
    let conflict = |name: &str| kept.conflict(&b.path(name)).unwrap();
    let text = |base: &str, ours: &str, theirs: &str| {
        let [base, ours, theirs] = [base, ours, theirs].map(str::to_string);
        Conflict::Text(Sides { base, ours, theirs })
    };
    assert_eq!(
        conflict("t.txt"),
        text("a\nb\nc\n", "a\nL\nc\n", "a\nR\nc\n")
    );
    assert_eq!(conflict("new"), text("", "l\n", "r\n"));
    let theirs = "xR\n".to_string();
    assert_eq!(conflict("del l"), Conflict::DeletedByUs { theirs });
    let ours = "xL\n".to_string();
    assert_eq!(conflict("del r"), Conflict::DeletedByThem { ours });
    assert_eq!(conflict("bin"), Conflict::Binary);
    assert!(
        kept.conflict(&b.path("a.txt"))
            .unwrap_err()
            .contains("isn't in conflict")
    );
    assert_eq!(b.operations(), before, "reading adds nothing");

    // Settled there, by the id it had before each.
    kept.settle_with(&b.path("t.txt"), "a\nboth\nc\n").unwrap();
    kept.settle_with(&b.path("new"), "").unwrap();
    kept.settle(&b.path("bin"), Resolution::Theirs).unwrap();
    kept.settle(&b.path("del l"), Resolution::Delete).unwrap();
    kept.settle(&b.path("del r"), Resolution::Ours).unwrap();
    assert_eq!(kept.conflicted().unwrap(), []);
    assert_eq!(
        b.text("t.txt", &b.id("Right")),
        Content::Text("a\nboth\nc\n".into())
    );
    assert_eq!(b.text("new", &b.id("Right")), Content::Text(String::new()));
    assert_eq!(b.text("del l", &b.id("Right")), Content::Missing);
    assert_eq!(
        b.text("del r", &b.id("Right")),
        Content::Text("xL\n".into())
    );
    // The changes after it, and the files, have the result.
    assert!(!b.change_of("Now").conflict && b.change_of("Now").current);
    assert_eq!(jj.conflicted().unwrap(), []);
    assert_eq!(
        std::fs::read_to_string(b.path("t.txt")).unwrap(),
        "a\nboth\nc\n"
    );
    assert_eq!(std::fs::read(b.path("bin")).unwrap(), b"\0\xff\x03");
    assert!(!b.path("del l").exists());
}

#[test]
#[ignore = "needs jj"]
fn conflicts_are_settled_in_the_files_on_disk() {
    use oxide_vcs::merge::{Conflict, Merging, Resolution};
    let b = Bench::new("ondisk");
    b.conflicts();
    let jj = &b.jj;
    // Come down from the change before, and shown all the same.
    let all = ["bin", "del l", "del r", "new", "t.txt"];
    assert_eq!(
        b.files(),
        all.map(|f| (f.to_string(), StatusKind::Conflicted))
    );
    let file = b.path("t.txt");
    assert!(jj.mark_resolved(&file).unwrap_err().contains("markers"));
    // As the merge tool does: written, then said to be settled.
    b.write("t.txt", "a\nmine\nc\n");
    jj.mark_resolved(&file).unwrap();
    jj.settle(&b.path("del l"), Resolution::Theirs).unwrap();
    assert_eq!(std::fs::read_to_string(b.path("del l")).unwrap(), "xR\n");
    jj.settle(&b.path("del r"), Resolution::Delete).unwrap();
    assert!(!b.path("del r").exists());
    let left = jj.conflicted().unwrap();
    let left: Vec<String> = left.iter().map(|c| jj.rel(&c.path).unwrap()).collect();
    assert_eq!(left, ["bin", "new"]);
    jj.settle_with(&b.path("new"), "both\n").unwrap();
    jj.settle(&b.path("bin"), Resolution::Ours).unwrap();
    assert_eq!(jj.conflicted().unwrap(), []);
    // The change it began in has it still.
    assert!(!b.change_of("Now").conflict && b.change_of("Right").conflict);
    // One in between, which has it from the change before.
    let later = b.id("Later");
    let later = jj.kept(&later).unwrap();
    later.settle_with(&b.path("new"), "later\n").unwrap();
    let left = later.conflicted().unwrap();
    assert!(left.len() == 4 && left.iter().all(|c| c.path != b.path("new")));

    // A merge of three has three sides.
    let mut ids = Vec::new();
    let start = b.id("Start");
    for side in ["one", "two", "three"] {
        jj.start_on(std::slice::from_ref(&start)).unwrap();
        b.write("a.txt", &format!("{side}\n"));
        jj.describe(side).unwrap();
        ids.push(b.id(side));
    }
    jj.start_on(&ids).unwrap();
    let file = b.path("a.txt");
    assert_eq!(jj.conflict(&file).unwrap(), Conflict::Many(3));
    assert!(jj.settle(&file, Resolution::Ours).is_err());
    jj.settle_with(&file, "all\n").unwrap();
    assert_eq!(jj.conflicted().unwrap(), []);
}

#[test]
#[ignore = "needs jj"]
fn operations_are_undone_and_edits_kept() {
    use oxide_vcs::Operations;
    let b = Bench::new("undo");
    b.stack();
    let jj = &b.jj;
    let list = || Operations::list(&**jj, 100).unwrap();
    let top = || list().remove(0);
    let on_disk = |name: &str| std::fs::read_to_string(b.path(name)).ok();

    // Typing before and after a change's end: neither is told of, nor lost.
    b.write("a.txt", "before\n");
    let old = b.summaries();
    jj.start_new("Mistake").unwrap();
    b.write("a.txt", "before\nafter\n");
    b.write("made.txt", "made\n");
    std::fs::remove_file(b.path("src/b c.txt")).unwrap();
    jj.status(&ALL).unwrap();
    let mistake = top();
    assert!(mistake.what.starts_with("Commit ") && mistake.time > 1_700_000_000);
    assert!(mistake.command.contains("--message=Mistake"), "{mistake:?}");
    jj.undo(&mistake.id, false).unwrap();
    assert_eq!(b.summaries(), old);
    assert_eq!(on_disk("a.txt").unwrap(), "before\nafter\n");
    assert_eq!(on_disk("made.txt").unwrap(), "made\n");
    assert_eq!(on_disk("src/b c.txt"), None);
    assert_eq!(top().what, format!("Undo: {}", mistake.what));
    // Undone itself: there again.
    jj.undo(&top().id, false).unwrap();
    assert!(b.summaries().contains(&"Mistake".to_string()));
    assert_eq!(on_disk("a.txt").unwrap(), "before\nafter\n");
    assert!(
        !b.summaries().is_empty()
            && jj
                .log(100)
                .unwrap()
                .iter()
                .all(|c| { !c.change.as_ref().unwrap().divergent })
    );

    // Going to another change and back, files and all.
    let was = b.files();
    let first = b.id(old.iter().rev().nth(1).unwrap());
    jj.edit(&first).unwrap();
    assert_eq!(on_disk("made.txt"), None);
    let edit = top();
    b.write("fresh.txt", "fresh\n");
    b.write("a.txt", "over it\n");
    let refused = jj.undo(&edit.id, false).unwrap_err();
    assert!(
        refused.contains("a.txt") && !refused.contains("fresh"),
        "{refused}"
    );
    assert_eq!(on_disk("a.txt").unwrap(), "over it\n", "nothing done");
    let there = b.text("a.txt", &first);
    let Content::Text(there) = there else {
        panic!()
    };
    b.write("a.txt", &there);
    jj.undo(&edit.id, false).unwrap();
    assert_eq!(on_disk("a.txt").unwrap(), "before\nafter\n");
    assert_eq!(on_disk("fresh.txt").unwrap(), "fresh\n");
    std::fs::remove_file(b.path("fresh.txt")).unwrap();
    assert_eq!(b.files(), was);

    // Several at once, only if they're asked for.
    let before = b.summaries();
    jj.describe("One").unwrap();
    let one = top();
    jj.start_new("Two").unwrap();
    let refused = jj.undo(&one.id, false).unwrap_err();
    assert!(refused.contains("since"), "{refused}");
    jj.undo(&one.id, true).unwrap();
    assert_eq!(b.summaries(), before);
    assert!(
        top().what.starts_with("Go back to before: Describe "),
        "{:?}",
        top()
    );

    // Again and again: one further back each time.
    let mut left = Vec::new();
    for _ in 0..3 {
        let next = jj.last().unwrap().unwrap();
        jj.undo(&next.id, true).unwrap();
        left.push(b.summaries().len());
    }
    assert!(left.windows(2).all(|w| w[1] < w[0]), "{left:?}");

    let all = list();
    let first = all.iter().find(|o| o.first).unwrap();
    assert!(
        jj.undo(&first.id, true)
            .unwrap_err()
            .contains("no repository")
    );
    assert!(jj.undo("0123", true).is_err());
}

/// What was pushed is on the server still, and OxIDE knows it.
#[test]
#[ignore = "needs jj"]
fn an_undone_push_is_still_on_the_server() {
    use oxide_vcs::Operations;
    let b = Bench::new("undopush");
    let jj = &b.jj;
    b.write("a.txt", "mine\n");
    jj.start_new("Mine").unwrap();
    BranchOps::create(
        &**jj,
        &NewBranch {
            name: "main".into(),
            from: Some(b.id("Mine")),
            checkout: false,
            overwrite: true,
        },
    )
    .unwrap();
    jj.push(&push("main")).unwrap();
    let pushed = Operations::list(&**jj, 1).unwrap().remove(0);
    assert!(pushed.what.starts_with("Push "), "{pushed:?}");
    assert!(!pushed.undoable());
    let refused = jj.undo(&pushed.id, false).unwrap_err();
    assert!(refused.contains("stays on the server"), "{refused}");
    // What came before it is what's undone.
    let last = jj.last().unwrap().unwrap();
    assert!(last.what.contains("bookmark main"), "{last:?}");
    jj.undo(&last.id, false).unwrap();
    let at = |kind| {
        let refs = jj.refs().unwrap();
        let found = refs.iter().find(|r| r.kind == kind);
        found.unwrap_or_else(|| panic!("{refs:?}")).commit.clone()
    };
    assert_eq!(at(RefKind::Remote), b.id("Mine"));
    assert_eq!(at(RefKind::Local), b.id("Start"));

    // Nor is there anything to undo of a fetch before a push that only
    // told of the server's; what it brought stays in the log.
    let theirs = b.dir.join("theirs");
    git(&theirs, &["checkout", "-q", "-b", "side"]);
    std::fs::write(theirs.join("side.txt"), "side\n").unwrap();
    git(&theirs, &["add", "."]);
    git(&theirs, &["commit", "-qm", "Side"]);
    git(&theirs, &["push", "-q", "origin", "side"]);
    jj.describe("Later").unwrap();
    jj.fetch().unwrap();
    let fetched = Operations::list(&**jj, 1).unwrap().remove(0);
    assert!(fetched.what.starts_with("Fetch "), "{fetched:?}");
    assert_eq!(jj.last().unwrap().unwrap().id, fetched.id);
    let new = NewBranch {
        name: "other".into(),
        from: Some(b.id("Mine")),
        checkout: false,
        overwrite: false,
    };
    BranchOps::create(&**jj, &new).unwrap();
    jj.push(&push("other")).unwrap();
    for what in ["bookmark other", "Describe "] {
        let last = jj.last().unwrap().unwrap();
        assert!(last.what.contains(what), "{last:?}");
        jj.undo(&last.id, true).unwrap();
        assert!(b.summaries().contains(&"Side".to_string()), "{what}");
    }
    assert!(!b.summaries().contains(&"Later".to_string()));
}

/// Somebody else's pull requests: 5, of a fork, and 7, of `topic`; `main`
/// has moved on since.
fn proposing(b: &Bench) {
    let theirs = b.dir.join("theirs");
    for (number, branch) in [(5, "fork"), (7, "topic")] {
        git(&theirs, &["checkout", "-q", "-b", branch, "origin/main"]);
        std::fs::write(theirs.join("a.txt"), format!("1\n{branch}\n")).unwrap();
        std::fs::write(theirs.join(format!("{branch}.txt")), "new\n").unwrap();
        git(&theirs, &["add", "."]);
        git(&theirs, &["commit", "-qm", branch]);
        let head = format!("HEAD:refs/pull/{number}/head");
        git(&theirs, &["push", "-q", "origin", &head]);
    }
    git(&theirs, &["push", "-q", "origin", "topic"]);
    git(&theirs, &["checkout", "-q", "--detach", "origin/main"]);
    b.theirs("later.txt", "later\n");
}

fn pull_request(number: u64, branch: &str) -> oxide_vcs::PullRequest {
    oxide_vcs::PullRequest {
        number,
        branch: branch.into(),
        base: "main".into(),
        fork: number == 5,
        ..Default::default()
    }
}

#[test]
#[ignore = "needs jj"]
fn pull_requests_are_compared_and_checked_out() {
    use oxide_vcs::Hosting;
    for how in ["--colocate", "--no-colocate"] {
        let b = Bench::cloned(&format!("pulls{how}"), how);
        proposing(&b);
        let jj = &b.jj;
        let (fork, topic) = (pull_request(5, "fork"), pull_request(7, "topic"));

        // Looking at one isn't an operation, and brings nothing in.
        let (before, refs) = (b.operations(), jj.refs().unwrap());
        for pr in [&fork, &topic, &fork] {
            let (old, new) = jj.compared("origin", pr, "a.txt").unwrap();
            assert_eq!(old, "1\n2\n3\n4\n5\n", "where it left main");
            assert_eq!(new, format!("1\n{}\n", pr.branch));
            let added = format!("{}.txt", pr.branch);
            let (old, new) = jj.compared("origin", pr, &added).unwrap();
            assert_eq!((old.as_str(), new.as_str()), ("", "new\n"));
        }
        assert_eq!((b.operations(), jj.refs().unwrap()), (before, refs));

        // A fork's has a bookmark of its own; what was being worked on
        // stays where it was.
        b.write("mine.txt", "mine\n");
        jj.describe("Mine").unwrap();
        let out = jj.check_out("origin", &fork, false).unwrap();
        assert_eq!(out, ("pr/5-fork".to_string(), None));
        assert!(b.files().is_empty() && b.path("fork.txt").exists());
        assert!(!b.path("mine.txt").exists());
        let all = jj.branches().unwrap().list().unwrap();
        assert_eq!(all.current.as_deref(), Some("pr/5-fork"));
        assert_eq!(jj.newest_pushed(), Some(b.id("Start")));

        // It's rewritten there while there's something on it here.
        b.write("fix.txt", "fix\n");
        jj.start_new("A fix").unwrap();
        jj.put("pr/5-fork", &b.id("A fix")).unwrap();
        jj.check_out("origin", &fork, false).unwrap();
        assert!(b.path("fix.txt").exists(), "nothing new there: ours stays");
        let theirs = b.dir.join("theirs");
        git(&theirs, &["checkout", "-q", "fork"]);
        git(&theirs, &["commit", "-q", "--amend", "-m", "fork again"]);
        let put = ["push", "-qf", "origin", "HEAD:refs/pull/5/head"];
        git(&theirs, &put);
        let e = jj.check_out("origin", &fork, false).unwrap_err();
        assert!(e.contains("rename or delete pr/5-fork"), "{e}");
        assert!(b.summaries().contains(&"A fix".to_string()));

        // One of the repository's own is followed.
        let out = jj.check_out("origin", &topic, false).unwrap();
        assert_eq!(out, ("topic".to_string(), None));
        assert!(b.path("topic.txt").exists());
        assert_eq!(jj.remote_in_use().as_deref(), Some("origin"));
        assert_eq!(jj.newest_pushed(), Some(b.id("topic")));

        // Beside: a workspace, which is a repository like any other.
        let (name, folder) = jj.check_out("origin", &topic, true).unwrap();
        let folder = folder.unwrap();
        assert_eq!(name, "topic");
        assert_eq!(folder, b.dir.join("ours-pr-7"));
        assert!(folder.join("topic.txt").exists());
        let there = JjVcs.find(&folder).unwrap();
        assert_eq!(there.root(), folder);
        assert_eq!(there.log(1).unwrap().len(), 1);
        assert!(there.hosting().unwrap().newest_pushed().is_some());

        // Merged and deleted there: gone here too.
        git(&b.dir.join("up.git"), &["branch", "-D", "topic"]);
        jj.deleted_there("origin", "topic", false);
        assert_eq!(jj.branches_at("origin"), ["main"]);
        let left = jj.branches().unwrap().list().unwrap().local;
        assert!(!left.contains(&"topic".to_string()), "{left:?}");
    }
}

#[test]
#[ignore = "needs jj"]
fn changes_are_proposed_and_forks_synced() {
    use oxide_vcs::Hosting;
    let b = Bench::new("proposing");
    let jj = &b.jj;
    b.stack();
    jj.branches()
        .unwrap()
        .create(&NewBranch {
            name: "feat".into(),
            ..Default::default()
        })
        .unwrap();
    let commits = jj.proposed("origin", "main", "feat").unwrap();
    let said = oxide_vcs::describe_pull_request(&commits, "feat");
    assert_eq!(said, ("One".into(), "- Two\n- Three".into()));
    assert!(jj.proposed("origin", "none", "feat").is_err());
    jj.ensure_pushed("origin", "feat").unwrap();
    let before = b.operations();
    jj.ensure_pushed("origin", "feat").unwrap();
    assert_eq!(b.operations(), before, "it's there");
    assert_eq!(jj.newest_pushed(), Some(b.id("Three")));
    let mut there = jj.branches_at("origin");
    there.sort();
    assert_eq!(there, ["feat", "main"]);

    // A fork of `orig.git`, which has moved on.
    git(&b.dir, &["clone", "-q", "--bare", "up.git", "orig.git"]);
    let theirs = b.dir.join("theirs");
    let orig = b.dir.join("orig.git").display().to_string();
    git(&theirs, &["remote", "add", "orig", &orig]);
    for name in ["n1", "n2"] {
        git(&theirs, &["commit", "-q", "--allow-empty", "-m", name]);
        git(&theirs, &["push", "-q", "orig", "HEAD:main"]);
        let said = jj.sync_fork(&orig, "main").unwrap();
        assert_eq!(said, "Synced with upstream/main");
        assert!(b.summaries().contains(&name.to_string()));
        let all = jj.refs().unwrap();
        let main = all.iter().find(|r| r.name == "main").unwrap();
        assert_eq!(main.commit, b.id(name), "main goes along");
        let own = jj.proposed("upstream", "main", "feat").unwrap();
        assert_eq!(own.len(), 3, "put on top");
    }
}

#[test]
#[ignore = "needs jj"]
fn a_repository_is_shared() {
    use oxide_vcs::Hosting;
    for how in ["--colocate", "--no-colocate"] {
        let dir = home().join(format!("sharing{how}"));
        std::fs::create_dir_all(&dir).unwrap();
        git(&dir, &["init", "-q", "--bare", "-b", "main", "up.git"]);
        cli::run(&dir, How::Write, &["git", "init", how, "ours"]).unwrap();
        let b = Bench {
            jj: Arc::new(Jj::new(&dir.join("ours"))),
            dir,
        };
        assert_eq!(b.jj.uncommitted(), Some(vec![]));
        assert_eq!(b.jj.newest_pushed(), None);
        b.write("a.txt", "a\n");
        b.write("not yet.txt", "b\n");
        let files = b.jj.uncommitted().unwrap();
        assert_eq!(files, ["a.txt", "not yet.txt"]);
        b.jj.first_commit(&files[..1], "First").unwrap();
        assert_eq!(b.jj.uncommitted(), None);
        let up = b.dir.join("up.git");
        b.jj.share("origin", up.to_str().unwrap()).unwrap();
        assert_eq!(git(&up, &["log", "--format=%s", "main"]), "First");
        assert_eq!(b.files(), kinds(&[("not yet.txt", StatusKind::Added)]));
        assert_eq!(b.jj.newest_pushed(), Some(b.id("First")));
    }
}

#[test]
#[ignore = "needs jj"]
fn remotes_are_added_changed_and_removed() {
    use oxide_vcs::{Operations, RemoteAddress, Remotes};
    for how in ["--colocate", "--no-colocate"] {
        let b = Bench::cloned(&format!("remotes{how}"), how);
        let jj = &b.jj;
        let set: &dyn Remotes = &**jj;
        let named = |name: &str| set.list().unwrap().into_iter().find(|r| r.name == name);
        let place = |name: &str| b.dir.join(name).to_str().unwrap().to_string();
        git(&b.dir, &["clone", "-q", "--bare", "up.git", "copy.git"]);
        let (up, copy, nowhere) = (place("up.git"), place("copy.git"), place("nowhere"));

        // Nothing's saved until the address answers.
        for (name, url, why) in [
            ("fork", nowhere.as_str(), "Remote URL test failed"),
            ("origin", copy.as_str(), "already exists"),
            ("-f", copy.as_str(), "isn't a valid"),
            ("git", copy.as_str(), "reserved"),
        ] {
            let e = set.add(name, url).unwrap_err();
            assert!(e.contains(why), "{e}");
        }
        assert_eq!(set.list().unwrap().len(), 1);

        b.write("a.txt", "mine\n");
        jj.start_new("Mine").unwrap();
        set.add("fork", &copy).unwrap();
        assert_eq!(named("fork").unwrap().url, copy);
        jj.fetch().unwrap();
        // Pushed to elsewhere: that isn't part of the address.
        let to = ["git", "remote", "set-url", "fork", "--push", &up];
        jj.run(How::Write, &to).unwrap();
        let fork = RemoteAddress {
            name: "fork".into(),
            url: copy.clone(),
            push_url: Some(up.clone()),
        };
        assert_eq!(named("fork"), Some(fork));
        let all = jj.addresses().unwrap();
        assert!(all.contains(&("fork".into(), copy.clone())), "{all:?}");
        assert!(all.contains(&("fork".into(), up.clone())), "{all:?}");
        assert_eq!(jj.outgoing(None, None, None).unwrap().remotes.len(), 2);

        // Renamed and moved: `main` follows it still.
        let origin = named("origin").unwrap();
        assert!(set.edit(&origin, "mine", &nowhere).is_err());
        assert!(set.edit(&origin, "fork", &up).is_err());
        assert_eq!(named("origin"), Some(origin.clone()));
        set.edit(&origin, "mine", &copy).unwrap();
        assert_eq!(named("mine").unwrap().url, copy);
        assert_eq!(named("origin"), None);
        let follows = |remote: &str| {
            let all = jj.bookmarks().unwrap();
            let of = |b: &&crate::bookmarks::Bookmark| b.remote.as_deref() == Some(remote);
            all.iter().find(of).map(|b| (b.name.clone(), b.tracked))
        };
        assert_eq!(follows("mine"), Some(("main".into(), true)));

        // On record, but not undone: what came before it is, and the
        // server's bookmarks are the remotes' there are.
        let all = Operations::list(&**jj, 20).unwrap();
        let renamed = all.iter().find(|o| o.what.starts_with("Rename git remote"));
        let renamed = renamed.unwrap();
        assert!(renamed.stays && !renamed.undoable());
        let e = jj.undo(&renamed.id, true).unwrap_err();
        assert!(e.contains("Manage Remotes"), "{e}");
        // Past the fetch too, which only told of the server's.
        let last = jj.last().unwrap().unwrap();
        assert!(last.what.starts_with("Commit "), "{last:?}");
        jj.undo(&last.id, true).unwrap();
        assert!(!b.summaries().contains(&"Mine".to_string()));
        assert_eq!(std::fs::read_to_string(b.path("a.txt")).unwrap(), "mine\n");
        assert_eq!(follows("mine"), Some(("main".into(), true)));
        assert_eq!(follows("origin"), None);
        assert_eq!(jj.ids("trunk()").unwrap(), [b.id("Start")]);
        jj.fetch().unwrap();

        set.remove("mine").unwrap();
        assert_eq!((named("mine"), follows("mine")), (None, None));
        assert!(set.remove("mine").is_err());
    }
}

#[test]
#[ignore = "needs jj"]
fn patches_are_made_and_applied() {
    use oxide_vcs::Patches;
    for how in ["--colocate", "--no-colocate"] {
        let b = Bench::cloned(&format!("patches{how}"), how);
        let jj = &b.jj;
        let set: &dyn Patches = &**jj;
        let read = |name: &str| std::fs::read(b.path(name)).ok();
        let logged = || {
            let said = jj.run(How::Seen, &["op", "log", "--no-graph", "-T", "\"x\""]);
            said.unwrap().out.len()
        };
        // Settings that make patches nobody else can apply.
        let store = jj.run(How::Seen, &["git", "root"]).unwrap().out;
        let store = String::from_utf8(store).unwrap();
        let config = ["--git-dir", store.trim(), "config", "diff.noprefix", "true"];
        git(&b.dir, &config);

        // The change as it is on disk: a binary file, a new one and one gone.
        assert_eq!(set.of_changes(&[]).unwrap(), "");
        b.write("a.txt", "1\ntwo\n3\n4\n5\n");
        std::fs::write(b.path("data.bin"), [0u8, 1, 2, 255]).unwrap();
        b.write("new [1].txt", "new\n");
        std::fs::remove_file(b.path("src/b c.txt")).unwrap();
        let before = logged();
        let all = set.of_changes(&[]).unwrap();
        let one = set.of_changes(&[b.path("new [1].txt")]).unwrap();
        assert_eq!(logged(), before, "making one isn't an operation");
        assert!(one.contains("+new") && !one.contains("two"), "{one}");
        assert!(all.contains("GIT binary patch"), "{all}");

        jj.start_new("First").unwrap();
        b.write("a.txt", "1\ntwo\n3\nfour\n5\n");
        jj.start_new("Second").unwrap();
        let (first, second) = (b.id("First"), b.id("Second"));
        assert_eq!(set.of_commits(std::slice::from_ref(&first)).unwrap(), all);
        let both = set.of_commits(&[first.clone(), second.clone()]).unwrap();
        assert!(both.contains("+two") && both.contains("+four"), "{both}");
        let start = set.of_commits(&[b.id("Start")]).unwrap();
        assert!(start.contains("+++ b/a.txt"), "{start}");

        // Onto the start: all of it's there again.
        jj.start_on(&[b.id("Start")]).unwrap();
        assert_eq!(read("data.bin"), None);
        assert_eq!(set.apply(&both).unwrap(), "");
        assert_eq!(read("a.txt").unwrap(), b"1\ntwo\n3\nfour\n5\n");
        assert_eq!(read("data.bin").unwrap(), [0, 1, 2, 255]);
        assert_eq!(read("new [1].txt").unwrap(), b"new\n");
        assert_eq!(read("src/b c.txt"), None);

        // Where it doesn't fit: merged, and what isn't is marked.
        jj.start_on(&[b.id("Start")]).unwrap();
        b.write("a.txt", "0\n1\n2\n3\n4\n5\n");
        let only = set.of_commits(std::slice::from_ref(&second)).unwrap();
        assert_eq!(set.apply(&only).unwrap(), "");
        assert_eq!(read("a.txt").unwrap(), b"0\n1\n2\n3\nfour\n5\n");
        b.write("a.txt", "1\n2\n3\nvier\n5\n");
        let said = set.apply(&only).unwrap();
        assert_eq!(said, "with conflicts, marked in a.txt");
        let marked = String::from_utf8(read("a.txt").unwrap()).unwrap();
        assert!(marked.contains("vier\n=======\nfour\n"), "{marked}");

        // Nothing's done of one that can't be, or that isn't one, or that
        // changes jj's own.
        b.write("a.txt", "else\n");
        let own = "diff --git a/.jj/x b/.jj/x\nnew file mode 100644\n--- /dev/null\n\
                   +++ b/.jj/x\n@@ -0,0 +1 @@\n+x\n";
        let moved = "diff --git a/.jj/repo/store/type b/type\nsimilarity index 100%\n\
                     rename from .jj/repo/store/type\nrename to type\n";
        let odd = only.replace("a.txt", "none.txt");
        for (patch, why) in [
            ("", "empty"),
            ("words", "No valid patches"),
            (own, "isn't yours"),
            (moved, "does not exist in index"),
            (odd.as_str(), "none.txt"),
        ] {
            let e = set.apply(patch).unwrap_err();
            assert!(e.contains(why), "{e}");
        }
        assert_eq!(read(".jj/x"), None);
        assert!(b.path(".jj/repo/store/type").exists());
        assert_eq!(read("a.txt").unwrap(), b"else\n");

        // A merge's own changes, not all that either side made.
        jj.start_on(&[first, b.id("Start")]).unwrap();
        b.write("merge.txt", "merged\n");
        let own = set.of_changes(&[]).unwrap();
        assert!(own.contains("+merged") && !own.contains("two"), "{own}");
        jj.start_new("Merge").unwrap();
        assert_eq!(set.of_commits(&[b.id("Merge")]).unwrap(), own);
    }
}
