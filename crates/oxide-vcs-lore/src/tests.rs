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

use oxide_vcs::locks::Owner;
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
    port: u16,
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
        Server::start_with(slot, "")
    }

    /// One that takes each clone's word for who its user is.
    fn start_naming(slot: u16) -> Server {
        Server::start_with(slot, "[server]\ntrust_unsigned_identity = true\n")
    }

    fn start_with(slot: u16, settings: &str) -> Server {
        let dir = home().join(format!("server-{slot}"));
        std::fs::create_dir_all(dir.join("conf")).unwrap();
        let port = 42_000 + slot * 10;
        let store = dir.join("store");
        let host = "host = \"127.0.0.1\"";
        let conf = format!(
            "{settings}[server.quic]\n{host}\nport = {port}\n[server.grpc]\n{host}\nport = {port}\n\
             [server.http]\n{host}\nport = {}\n[immutable_store.local]\npath = {store:?}\n\
             [mutable_store.local]\npath = {store:?}\n",
            port + 2
        );
        std::fs::write(dir.join("conf/default.toml"), conf).unwrap();
        Server {
            process: Server::spawn(&dir, port),
            dir,
            url: format!("lore://127.0.0.1:{port}/test"),
            port,
        }
    }

    /// The process, once it answers.
    fn spawn(dir: &Path, port: u16) -> Child {
        let mut process = Command::new("loreserver")
            .arg("--config")
            .arg(dir.join("conf"))
            .env("HOME", home())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("loreserver is on the PATH");
        for _ in 0..100 {
            if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
                return process;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let _ = process.kill();
        let _ = process.wait();
        panic!("loreserver didn't start");
    }

    /// Stopped as a service is, so that it writes its stores, and started
    /// again. It forgets the locks, which it keeps in memory.
    #[cfg(unix)]
    fn restart(&mut self) {
        let id = self.process.id().to_string();
        assert!(Command::new("kill").arg(id).status().unwrap().success());
        self.process.wait().unwrap();
        self.process = Server::spawn(&self.dir, self.port);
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

    // Given up: as before, and what's beside the merge as it was, though
    // the scan has marked it (Lore alone would delete and undo it).
    a.write("new/deep.txt", "new\n");
    a.write("keep.txt", "changed\n");
    a.told(&[]);
    a.repo.status(&Changed::Everything).unwrap();
    merging.abort(Operation::Merge).unwrap();
    assert_eq!((merging.stopped(), a.current()), (None, before));
    assert_eq!(a.read("x.txt"), "a\n");
    assert!(!a.at("del-a.txt").exists());
    assert_eq!(a.read("new/deep.txt"), "new\n");
    assert_eq!(a.read("keep.txt"), "changed\n");
    let left = std::fs::read_dir(a.at(".lore")).unwrap().flatten();
    let mut left = left.map(|e| e.file_name().to_string_lossy().into_owned());
    assert!(!left.any(|n| n.starts_with("oxide-aside")));
    // Deleted beside it: still so.
    stop();
    std::fs::remove_file(a.at("keep.txt")).unwrap();
    a.repo.status(&Changed::Everything).unwrap();
    merging.abort(Operation::Merge).unwrap();
    assert!(!a.at("keep.txt").exists());
    std::fs::remove_dir_all(a.at("new")).unwrap();
    let keep = a.repo.content(&a.at("keep.txt"), &Revision::Current, 1000);
    a.write("keep.txt", keep.unwrap().into_text().unwrap());
    a.repo.status(&Changed::Everything).unwrap();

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

/// Two people's locks: each sees whose they are and hears of changes; one
/// can't take or let go of the other's.
#[test]
#[ignore = "needs lore and loreserver on the PATH"]
fn locks_between_two_people() {
    let mut server = Server::start_naming(4);
    let a = server.create("a");
    let files = [("x.png", "x"), ("y.png", "y"), ("-z.png", "z")];
    a.commit(&files, "First");
    a.repo.remote().unwrap().push_current().unwrap();
    let b = server.clone("b");
    let (mine, theirs) = (a.repo.locks().unwrap(), b.repo.locks().unwrap());
    assert_eq!(mine.list(), Ok(Vec::new()));

    let (tell, told) = std::sync::mpsc::channel();
    let watch = theirs.watch(Box::new(move || {
        let _ = tell.send(());
    }));
    let wait = std::time::Duration::from_secs(10);
    told.recv_timeout(wait).expect("subscribed");

    mine.lock(&[a.at("x.png"), a.at("-z.png")]).unwrap();
    told.recv_timeout(wait).expect("heard of the locks");
    mine.lock(&[a.at("x.png")]).expect("held already");
    let owners = |locks: &dyn Locks| {
        let mut all = locks.list().unwrap();
        all.sort_by(|a, b| a.path.cmp(&b.path));
        assert!(all.iter().all(|l| l.since.is_some()));
        let named = all.into_iter().map(|l| {
            let name = l.path.file_name().unwrap().to_str().unwrap().to_string();
            (name, l.owner)
        });
        named.collect::<Vec<_>>()
    };
    let other = || Owner::Other("a@example.test".into());
    let both = |o: fn() -> Owner| vec![("-z.png".to_string(), o()), ("x.png".to_string(), o())];
    assert_eq!(owners(mine), both(|| Owner::Me));
    assert_eq!(
        owners(theirs),
        both(|| Owner::Other("a@example.test".into()))
    );

    // One held file stops them all.
    let refused = theirs.lock(&[b.at("y.png"), b.at("x.png")]).unwrap_err();
    assert_eq!(refused, "x.png is locked by a@example.test");
    assert_eq!(owners(theirs).len(), 2);
    let refused = theirs.unlock(&[b.at("x.png")]).unwrap_err();
    assert!(
        refused.starts_with("x.png is locked by a@example.test, and"),
        "{refused}"
    );
    b.write("new.png", "n");
    let refused = theirs.lock(&[b.at("new.png")]).unwrap_err();
    assert!(refused.contains("committed"), "{refused}");

    // One whose file is gone can still be let go.
    std::fs::remove_file(a.at("x.png")).unwrap();
    a.told(&["x.png"]);
    mine.unlock(&[a.at("x.png")]).unwrap();
    told.recv_timeout(wait).expect("heard of the unlock");
    assert_eq!(owners(theirs), [("-z.png".to_string(), other())]);
    // Another branch's locks aren't this one's.
    let ops = b.repo.branches().unwrap();
    ops.create(&NewBranch {
        name: "side".into(),
        from: None,
        checkout: true,
        overwrite: false,
    })
    .unwrap();
    assert_eq!(theirs.list(), Ok(Vec::new()));
    drop(watch);
    server.process.kill().unwrap();
    server.process.wait().unwrap();
    assert!(mine.list().unwrap_err().contains("can't be reached"));
}

/// A server started again leaves a subscription that hears nothing: the
/// next one says that the locks are to be read again (D-1798487333).
#[cfg(unix)]
#[test]
#[ignore = "needs lore and loreserver on the PATH"]
fn locks_after_the_server_starts_again() {
    use std::time::Duration;
    let mut server = Server::start_naming(6);
    let a = server.create("a");
    a.commit(&[("x.png", "x"), ("y.png", "y")], "First");
    a.repo.remote().unwrap().push_current().unwrap();
    let locks = a.repo.locks().unwrap();
    locks.lock(&[a.at("x.png")]).unwrap();
    let (tell, told) = std::sync::mpsc::channel();
    let changed = Box::new(move || {
        let _ = tell.send(());
    });
    let second = Duration::from_secs(1);
    let _watch = crate::locks::watch(&a.root, 5 * second, second, changed);
    told.recv_timeout(10 * second).expect("subscribed");
    server.restart();
    locks.lock(&[a.at("y.png")]).unwrap();
    told.recv_timeout(15 * second).expect("subscribed again");
    let held = locks.list().unwrap();
    assert_eq!(held.len(), 1, "the first went with the server");
    assert_eq!(held[0].path, a.at("y.png"));
}

/// A server that names nobody: whose a lock is isn't known.
#[test]
#[ignore = "needs lore and loreserver on the PATH"]
fn locks_without_names() {
    let server = Server::start(5);
    let a = server.create("a");
    a.commit(&[("x.png", "x")], "First");
    a.repo.remote().unwrap().push_current().unwrap();
    let locks = a.repo.locks().unwrap();
    locks.lock(&[a.at("x.png")]).unwrap();
    assert_eq!(locks.list().unwrap()[0].owner, Owner::Unknown);
    locks.unlock(&[a.at("x.png")]).unwrap();
    assert_eq!(locks.list(), Ok(Vec::new()));
}
