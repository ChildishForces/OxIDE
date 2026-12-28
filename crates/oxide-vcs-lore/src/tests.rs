//! Against a real `lore` and `loreserver` (0.16.0), which CI hasn't:
//!
//! ```sh
//! PATH=<their folder>:$PATH cargo test -p oxide-vcs-lore -- --ignored
//! ```
//!
//! The server listens on this machine alone; settings and stores are in a
//! temporary folder.

use std::process::{Child, Command, Stdio};
use std::sync::OnceLock;

use oxide_vcs::merge::{Conflict, Resolution};
use oxide_vcs::{
    BlameOptions, Checkout, LocalChanges, NewBranch, Operation, PushError, Target, UpdateMethod,
    UpdateOptions,
};

use super::*;

/// Where the tests' `lore` keeps its settings.
pub fn home() -> &'static Path {
    static HOME: OnceLock<PathBuf> = OnceLock::new();
    HOME.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("oxide-lore-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.canonicalize().unwrap()
    })
}

/// A server and a folder for clones, both gone with it.
struct Server {
    process: Child,
    dir: PathBuf,
    url: String,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Server {
    /// `slot` keeps the tests' ports apart.
    fn start(slot: u16) -> Server {
        let dir = home().join(format!("server-{slot}"));
        std::fs::create_dir_all(dir.join("conf")).unwrap();
        let port = 42_000 + slot * 10;
        let store = dir.join("store");
        let host = "host = \"127.0.0.1\"";
        let conf = format!(
            "[server.quic]\n{host}\nport = {port}\n[server.grpc]\n{host}\nport = {port}\n\
             [server.http]\n{host}\nport = {}\n[immutable_store.local]\npath = {store:?}\n\
             [mutable_store.local]\npath = {store:?}\n",
            port + 2
        );
        std::fs::write(dir.join("conf/default.toml"), conf).unwrap();
        let process = Command::new("loreserver")
            .arg("--config")
            .arg(dir.join("conf"))
            .env("HOME", home())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("loreserver is on the PATH");
        let server = Server {
            process,
            dir,
            url: format!("lore://127.0.0.1:{port}/test"),
        };
        let up = || std::net::TcpStream::connect(("127.0.0.1", port)).is_ok();
        for _ in 0..100 {
            if up() {
                return server;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!("loreserver didn't start");
    }

    fn create(&self, name: &str) -> Working {
        let dir = self.dir.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        let who = format!("{name}@example.test");
        cli::run(
            &dir,
            &["repository", "create", &self.url, "--identity", &who],
        )
        .unwrap();
        Working::open(&dir)
    }

    fn clone(&self, name: &str) -> Working {
        let who = format!("{name}@example.test");
        cli::run(&self.dir, &["clone", &self.url, name, "--identity", &who]).unwrap();
        Working::open(&self.dir.join(name))
    }
}

struct Working {
    root: PathBuf,
    repo: Arc<dyn Repository>,
}

impl Working {
    fn open(dir: &Path) -> Working {
        let repo = LORE.find(dir).expect("a repository");
        Working {
            root: repo.root().to_path_buf(),
            repo,
        }
    }

    fn at(&self, path: &str) -> PathBuf {
        self.root.join(path)
    }

    fn write(&self, path: &str, text: impl AsRef<[u8]>) -> PathBuf {
        let path = self.at(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }

    fn read(&self, path: &str) -> String {
        std::fs::read_to_string(self.at(path)).unwrap()
    }

    /// The status, as `M path`.
    fn status(&self, changed: Changed) -> Vec<String> {
        let status = self.repo.status(&changed).unwrap();
        self.lines(&status.files)
    }

    fn told(&self, paths: &[&str]) -> Vec<String> {
        self.status(Changed::Paths(paths.iter().map(|p| self.at(p)).collect()))
    }

    fn lines(&self, files: &[FileStatus]) -> Vec<String> {
        let line = |f: &FileStatus| {
            let path = f.path.strip_prefix(&self.root).unwrap();
            format!("{} {}", f.kind.letter(), path.display())
        };
        files.iter().map(line).collect()
    }

    /// Write files and commit them. The commit's id.
    fn commit(&self, files: &[(&str, &str)], message: &str) -> String {
        let paths: Vec<PathBuf> = files.iter().map(|(p, t)| self.write(p, t)).collect();
        let options = CommitOptions::default();
        self.repo.commit(&paths, message, &options).unwrap();
        self.current()
    }

    fn current(&self) -> String {
        self.repo.resolve_current()
    }

    fn text(&self, path: &str, at: &Revision) -> Content {
        self.repo.content(&self.at(path), at, 1_000).unwrap()
    }

    fn messages(&self, commits: &[Commit]) -> Vec<String> {
        commits.iter().map(|c| c.message.clone()).collect()
    }

    fn epoch(&self) -> Vec<u8> {
        std::fs::read(self.at(".lore/mutable/epoch")).unwrap()
    }
}

trait Current {
    fn resolve_current(&self) -> String;
}

impl Current for Arc<dyn Repository> {
    fn resolve_current(&self) -> String {
        let empty = Changed::Paths(Vec::new());
        self.status(&empty).unwrap().current.unwrap()
    }
}

const NONE: &[&str] = &[];

#[test]
#[ignore = "needs lore and loreserver on the PATH"]
fn files_commits_and_history() {
    let server = Server::start(0);
    let a = server.create("a");
    let repo = &a.repo;
    assert_eq!((repo.system(), LORE.is_root(&a.root)), ("Lore", true));
    assert_eq!(LORE.inside(&server.dir), std::slice::from_ref(&a.root));

    // Before the first commit.
    a.write("x.txt", "one\ntwo\nthree\n");
    a.write("d/n.txt", "n\n");
    a.write("-dash.txt", "dash\n");
    a.write(".loreignore", "*.log\n");
    a.write("z.log", "l");
    let first = repo.status(&Changed::Everything).unwrap();
    assert_eq!(first.current, None);
    let new = ["? -dash.txt", "? .loreignore", "? d/n.txt", "? x.txt"];
    assert_eq!(a.lines(&first.files), new);
    assert_eq!(repo.ignored().unwrap(), [a.at("z.log")]);
    assert_eq!(a.text("x.txt", &Revision::Current), Content::Missing);
    assert!(repo.log(10).unwrap().is_empty());
    let options = CommitOptions::default();
    let files: Vec<PathBuf> = first.files.into_iter().map(|f| f.path).collect();
    let made = repo.commit(&files, "First\n\nBody", &options).unwrap();
    assert_eq!(made.before, None);
    assert!(made.said.starts_with("[main "), "{}", made.said);
    let one = a.current();
    assert_eq!(a.told(&[]), NONE);

    // Told what changed, whether changed, put back, touched, new, deleted.
    a.write("x.txt", "one\nTWO\nthree\n");
    assert_eq!(a.told(&["x.txt"]), ["M x.txt"]);
    a.write("x.txt", "one\ntwo\nthree\n");
    assert_eq!(a.told(&["x.txt"]), NONE);
    a.write("e/f/q.txt", "q\n");
    assert_eq!(a.told(&["e"]), ["? e/f/q.txt"]);
    std::fs::remove_dir_all(a.at("e")).unwrap();
    assert_eq!(a.told(&["e"]), NONE);
    std::fs::remove_dir_all(a.at("d")).unwrap();
    assert_eq!(a.told(&["d"]), ["D d/n.txt"]);
    // Read again after the store changed: nothing's written, so it ends.
    let before = a.epoch();
    assert_eq!(a.told(&[]), ["D d/n.txt"]);
    assert_eq!(a.epoch(), before);
    let gone = FileStatus {
        path: a.at("d/n.txt"),
        kind: StatusKind::Deleted,
    };
    repo.revert(&[gone]).unwrap();
    assert_eq!((a.read("d/n.txt").as_str(), a.told(&[])), ("n\n", vec![]));

    // Only the files chosen are committed; what else was staged still is.
    a.write("x.txt", "one\nTWO\nthree\n");
    a.write("d/n.txt", "staged\n");
    a.told(&["x.txt", "d/n.txt"]);
    cli::run(&a.root, &["stage", "d/n.txt"]).unwrap();
    let dash = a.write("-dash.txt", "dashed\n");
    repo.commit(&[a.at("x.txt"), dash], "-m Second", &options)
        .unwrap();
    let two = a.current();
    let changed = repo.commit_files(&two).unwrap();
    assert_eq!(a.lines(&changed), ["M -dash.txt", "M x.txt"]);
    let lore = Lore::new(&a.root);
    let left = lore.look().unwrap().files;
    assert_eq!(left.len(), 1);
    assert!(left[0].staged && left[0].path == "d/n.txt");
    let modified = FileStatus {
        path: a.at("d/n.txt"),
        kind: StatusKind::Modified,
    };
    repo.revert(&[modified]).unwrap();
    assert_eq!(a.told(&[]), NONE);

    // Text at revisions, and too large.
    let at = |id: &str| Revision::Id(id.to_string());
    let text = |t: &str| Content::Text(t.into());
    assert_eq!(a.text("x.txt", &at(&one)), text("one\ntwo\nthree\n"));
    assert_eq!(
        a.text("x.txt", &Revision::Current),
        text("one\nTWO\nthree\n")
    );
    a.write("only-here.txt", "x");
    assert_eq!(a.text("only-here.txt", &at(&one)), Content::Missing);
    let small = repo.content(&a.at("x.txt"), &Revision::Current, 5).unwrap();
    assert_eq!(small, Content::TooLarge(14));
    std::fs::remove_file(a.at("only-here.txt")).unwrap();

    // Options it can't do say so, and commit nothing.
    let author = CommitOptions {
        author: Some("X <x@example.test>".into()),
        ..Default::default()
    };
    let x = [a.at("x.txt")];
    assert!(repo.commit(&x, "No", &author).is_err());
    let amend = CommitOptions {
        amend: true,
        ..Default::default()
    };
    assert!(repo.commit(&x, "No", &amend).is_err());
    assert_eq!(a.current(), two);
    repo.commit(&[], "Second, better", &amend).unwrap();
    let two = a.current();

    // Moved: followed by the history and blame.
    std::fs::rename(a.at("x.txt"), a.at("y.txt")).unwrap();
    cli::run(&a.root, &["stage", "move", "x.txt", "y.txt"]).unwrap();
    assert_eq!(a.told(&["x.txt", "y.txt"]), ["R y.txt"]);
    let since = repo.changed_since(&at(&one), None).unwrap();
    assert_eq!(a.lines(&since), ["M -dash.txt", "D x.txt", "A y.txt"]);
    repo.commit(&[a.at("y.txt")], "Moved", &options).unwrap();
    let three = a.current();
    let files = repo.commit_files(&three).unwrap();
    assert_eq!(a.lines(&files), ["D x.txt", "A y.txt"]);
    let history = repo.file_history(&a.at("y.txt")).unwrap();
    let shown: Vec<(String, PathBuf)> = history.into_iter().map(|(c, p)| (c.summary, p)).collect();
    let x = a.at("x.txt");
    let expected = [
        ("Moved".to_string(), a.at("y.txt")),
        ("Second, better".to_string(), x.clone()),
        ("First".to_string(), x.clone()),
    ];
    assert_eq!(shown, expected);
    let folder = repo.file_history(&a.at("d")).unwrap();
    assert_eq!(folder.len(), 1);

    let blame = repo.annotations().unwrap();
    let latest = blame.latest(&a.at("y.txt")).unwrap();
    let who = |line| latest.commit(line).unwrap().summary.clone();
    assert_eq!(
        [who(0), who(1), who(2)],
        ["First", "Second, better", "First"]
    );
    assert_eq!(latest.lines.len(), 3);
    let full = BlameOptions::default();
    let full = blame.annotate(&a.at("y.txt"), &Revision::Current, &full);
    let full = full.unwrap();
    assert_eq!(full.lines[2].orig_line, 2);
    let second = full.lines[1].commit;
    assert_eq!(full.previous[second], Some((one.clone(), x)));

    // Searches and names.
    let find = |q: LogQuery| a.messages(&repo.search(&q, 10).unwrap());
    let by_text = LogQuery {
        text: "BETTER".into(),
        ..Default::default()
    };
    assert_eq!(find(by_text), ["Second, better"]);
    let by_path = LogQuery {
        paths: vec!["-dash.txt".into()],
        me: true,
        ..Default::default()
    };
    assert_eq!(find(by_path), ["Second, better", "First\n\nBody"]);
    let past = LogQuery {
        until: Some(When::Local("2020-01-01 00:00:00".into())),
        ..Default::default()
    };
    assert_eq!(find(past), NONE);
    assert_eq!(repo.resolve("main").unwrap(), three);
    assert_eq!(repo.resolve(&one[..10]).unwrap(), one);
    assert_eq!(repo.resolve("2").unwrap(), two);
    assert!(repo.resolve("nothing").is_err());
    assert_eq!(repo.user_email().as_deref(), Some("a@example.test"));
}

#[test]
#[ignore = "needs lore and loreserver on the PATH"]
fn branches_and_the_server() {
    let server = Server::start(1);
    let a = server.create("a");
    a.commit(&[("x.txt", "one\n"), ("y.txt", "y\n")], "First");
    let (ops, remote) = (a.repo.branches().unwrap(), a.repo.remote().unwrap());
    let refuse = LocalChanges::Refuse;
    let first = remote.outgoing(None, None, None).unwrap();
    assert_eq!((first.commits.len(), first.target_exists), (1, true));
    remote.push_current().unwrap();
    assert!(
        remote
            .outgoing(None, None, None)
            .unwrap()
            .commits
            .is_empty()
    );
    assert_eq!(ops.list().unwrap().remote, ["server/main"]);

    // Made without switching to it, though Lore does.
    let make = |name: &str, from: Option<&str>, checkout| {
        ops.create(&NewBranch {
            name: name.into(),
            from: from.map(str::to_string),
            checkout,
            overwrite: false,
        })
    };
    make("side", None, false).unwrap();
    assert_eq!(ops.list().unwrap().current.as_deref(), Some("main"));
    assert!(make("side", None, false).is_err());
    let main = a.commit(&[("x.txt", "two\n")], "On main");
    assert!(make("late", Some("side"), false).is_err());
    make("late", Some("side"), true).unwrap();
    assert_eq!(a.read("x.txt"), "one\n");
    let done = ops.checkout(Target::Local("main"), refuse).unwrap();
    assert_eq!((done, a.current()), (Checkout::Done, main.clone()));
    let list = ops.list().unwrap();
    let on_main = list.current_ref().unwrap();
    assert_eq!((on_main.ahead, on_main.behind), (1, 0));

    // Local changes in the way are kept, unless they're to go.
    a.write("x.txt", "mine\n");
    a.told(&["x.txt"]);
    let blocked = ops.checkout(Target::Local("side"), refuse).unwrap();
    assert_eq!(blocked, Checkout::WouldOverwrite(vec!["x.txt".into()]));
    assert_eq!(a.read("x.txt"), "mine\n");
    let carry = ops.checkout(Target::Local("side"), LocalChanges::Carry);
    assert!(carry.is_err());
    let forced = ops.checkout(Target::Local("side"), LocalChanges::Discard);
    assert_eq!(forced.unwrap(), Checkout::Done);
    assert_eq!(a.read("x.txt"), "one\n");

    // Deleted here and restored; the server's untouched.
    let own = a.commit(&[("s.txt", "s\n")], "On side");
    remote.push_current().unwrap();
    ops.checkout(Target::Local("main"), refuse).unwrap();
    let gone = ops.delete("side").unwrap();
    assert_eq!((gone.tip.as_str(), gone.unmerged), (own.as_str(), false));
    assert_eq!(gone.upstream.as_deref(), Some("server/side"));
    // The server lists a branch a second or so after its push.
    let listed = (0..50).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(100));
        remote.fetch().unwrap();
        let list = ops.list().unwrap();
        assert!(!list.local.contains(&"side".into()));
        list.remote.contains(&"server/side".into())
    });
    assert!(listed);
    ops.restore(&gone).unwrap();
    assert_eq!(a.repo.resolve("side").unwrap(), own);
    assert_eq!(a.current(), main);
    assert!(ops.delete("main").is_err(), "the current one");
    assert!(remote.delete_branch("server/side").is_err(), "one is here");
    ops.delete("side").unwrap();
    remote.delete_branch("server/side").unwrap();
    assert_eq!(ops.list().unwrap().remote, ["server/main"]);

    // Another clone, behind: a branch not checked out moves on.
    remote.push_current().unwrap();
    let b = server.clone("b");
    let there = b.repo.remote().unwrap();
    let on_b = b.repo.branches().unwrap();
    on_b.create(&NewBranch {
        name: "work".into(),
        checkout: true,
        ..Default::default()
    })
    .unwrap();
    let newer = a.commit(&[("x.txt", "three\n")], "Newer");
    remote.push_current().unwrap();
    there.fetch().unwrap();
    let list = on_b.list().unwrap();
    let behind = list.refs.iter().find(|r| r.name == "main").unwrap();
    assert_eq!((behind.ahead, behind.behind), (0, 1));
    b.write("x.txt", "b's own\n");
    b.told(&["x.txt"]);
    there.update_branch("main").unwrap();
    assert_eq!(b.repo.resolve("main").unwrap(), newer);
    assert_eq!(b.read("x.txt"), "b's own\n");

    // An older revision, on no newer branch.
    let detached = ops.checkout(Target::Detached(&main[..12]), refuse);
    assert_eq!(detached.unwrap(), Checkout::Done);
    assert_eq!(a.read("x.txt"), "two\n");
}

#[test]
#[ignore = "needs lore and loreserver on the PATH"]
fn updates_and_conflicts() {
    let mut server = Server::start(2);
    let a = server.create("a");
    let base = [
        ("x.txt", "one\n"),
        ("del-a.txt", "k\n"),
        ("del-b.txt", "k\n"),
        ("bin", "a\0b"),
        ("keep.txt", "k\n"),
    ];
    a.commit(&base, "First");
    let on_a = a.repo.remote().unwrap();
    on_a.push_current().unwrap();
    let b = server.clone("b");
    let on_b = b.repo.remote().unwrap();

    // Both sides have commits, in different files: merged by itself.
    a.commit(&[("a.txt", "a\n")], "A's");
    on_a.push_current().unwrap();
    let own = b.commit(&[("b.txt", "b\n")], "B's");
    b.write("keep.txt", "not committed\n");
    b.told(&["keep.txt"]);
    let request = remote::request("main");
    assert!(matches!(on_b.push(&request), Err(PushError::Rejected(_))));
    let updated = on_b.update(&UpdateOptions::default()).unwrap();
    assert_eq!(updated.before, own);
    assert_eq!(b.lines(&updated.files), ["A a.txt"]);
    assert_eq!(b.read("keep.txt"), "not committed\n");
    assert_eq!(b.told(&[]), ["M keep.txt"]);
    // What was merged in is in the log, though `lore history` skips it.
    let log = b.messages(&b.repo.log(10).unwrap());
    let has = |m: &str| log.iter().any(|l| l == m);
    assert!(has("A's") && has("B's") && has("First"), "{log:?}");
    on_b.push(&request).unwrap();
    on_a.update(&UpdateOptions::default()).unwrap();

    // A change of the same file here stops an update, and stays.
    b.commit(&[("x.txt", "b\n")], "B's x");
    on_b.push_current().unwrap();
    a.write("x.txt", "mine\n");
    a.told(&["x.txt"]);
    on_a.fetch().unwrap();
    assert_eq!(on_a.incoming_conflicts(), [a.at("x.txt")]);
    let why = on_a.update(&UpdateOptions::default()).unwrap_err();
    assert!(why.contains("x.txt"), "{why}");
    assert_eq!(a.read("x.txt"), "mine\n");
    let rebase = UpdateOptions {
        method: UpdateMethod::Rebase,
        shelf: None,
    };
    assert!(on_a.update(&rebase).is_err());

    // Conflicts of each kind.
    std::fs::remove_file(b.at("del-b.txt")).unwrap();
    b.repo
        .commit(&[b.at("del-b.txt")], "B deletes", &CommitOptions::default())
        .unwrap();
    let theirs = [
        ("bin", "b\0b"),
        ("both.txt", "b\n"),
        ("del-a.txt", "b\n"),
        ("x.txt", "b2\n"),
    ];
    b.commit(&theirs, "B's all");
    on_b.push_current().unwrap();
    std::fs::remove_file(a.at("del-a.txt")).unwrap();
    a.repo
        .commit(&[a.at("del-a.txt")], "A deletes", &CommitOptions::default())
        .unwrap();
    let ours = [
        ("bin", "a\0a"),
        ("both.txt", "a\n"),
        ("del-b.txt", "a\n"),
        ("x.txt", "a\n"),
    ];
    let before = a.commit(&ours, "A's all");
    let merging = a.repo.merging().unwrap();
    assert_eq!(merging.stopped(), None);
    let stop = || {
        let said = on_a.update(&UpdateOptions::default()).unwrap_err();
        assert!(merging.says_conflicts(&said), "{said}");
        assert_eq!(merging.stopped(), Some(Operation::Merge));
    };
    stop();
    let all = ["bin", "both.txt", "del-a.txt", "del-b.txt", "x.txt"];
    let conflicted = merging.conflicted().unwrap();
    let names: Vec<PathBuf> = conflicted.iter().map(|c| c.path.clone()).collect();
    assert_eq!(names, all.map(|p| a.at(p)));
    let kinds: Vec<(char, char)> = conflicted
        .iter()
        .map(|c| (c.ours.letter(), c.theirs.letter()))
        .collect();
    assert_eq!(
        kinds,
        [('M', 'M'), ('A', 'A'), ('D', 'M'), ('M', 'D'), ('M', 'M')]
    );
    let conflict = |p: &str| merging.conflict(&a.at(p)).unwrap();
    assert_eq!(conflict("bin"), Conflict::Binary);
    let theirs = "b\n".to_string();
    assert_eq!(conflict("del-a.txt"), Conflict::DeletedByUs { theirs });
    let ours = "a\n".to_string();
    assert_eq!(conflict("del-b.txt"), Conflict::DeletedByThem { ours });
    let Conflict::Text(sides) = conflict("x.txt") else {
        panic!("text");
    };
    assert_eq!(
        (sides.ours.as_str(), sides.theirs.as_str()),
        ("a\n", "b2\n")
    );
    assert!(merging.conflict(&a.at("keep.txt")).is_err());

    // Given up: as before.
    merging.abort(Operation::Merge).unwrap();
    assert_eq!((merging.stopped(), a.current()), (None, before));
    assert_eq!(a.read("x.txt"), "a\n");
    assert!(!a.at("del-a.txt").exists());

    // Settled, yours being yours after a sync too.
    stop();
    assert!(merging.resume(Operation::Merge).is_err(), "too soon");
    merging.settle(&a.at("bin"), Resolution::Ours).unwrap();
    merging
        .settle(&a.at("both.txt"), Resolution::Theirs)
        .unwrap();
    merging
        .settle(&a.at("del-a.txt"), Resolution::Ours)
        .unwrap();
    merging
        .settle(&a.at("del-b.txt"), Resolution::Ours)
        .unwrap();
    let x = a.write("x.txt", "both\n");
    merging.mark_resolved(&x).unwrap();
    assert!(merging.conflicted().unwrap().is_empty());
    merging.resume(Operation::Merge).unwrap();
    assert_eq!((merging.stopped(), a.told(&[])), (None, vec![]));
    let now = |p: &str| a.repo.content(&a.at(p), &Revision::Current, 1000).unwrap();
    let text = |t: &str| Content::Text(t.into());
    assert_eq!(std::fs::read(a.at("bin")).unwrap(), b"a\0a");
    let bin = Lore::new(&a.root).bytes("bin", &a.current()).unwrap();
    assert_eq!(bin.as_deref(), Some(&b"a\0a"[..]));
    assert_eq!(now("both.txt"), text("b\n"));
    assert_eq!(now("del-a.txt"), Content::Missing);
    assert_eq!(now("del-b.txt"), text("a\n"));
    assert_eq!(now("x.txt"), text("both\n"));
    on_a.push_current().unwrap();

    // The server gone: what's here goes on, and what isn't says so.
    server.process.kill().unwrap();
    server.process.wait().unwrap();
    a.write("x.txt", "offline\n");
    assert_eq!(a.told(&["x.txt"]), ["M x.txt"]);
    a.repo.branches().unwrap().list().unwrap();
    assert_eq!(a.repo.log(3).unwrap().len(), 3);
    a.repo
        .commit(&[a.at("x.txt")], "Offline", &CommitOptions::default())
        .unwrap();
    let down = "Lore's server can't be reached";
    let said = on_a.update(&UpdateOptions::default());
    assert_eq!(said.unwrap_err(), down);
    assert_eq!(on_a.push_current().unwrap_err(), down);
    assert_eq!(on_a.outgoing(None, None, None).unwrap().commits.len(), 1);
}
