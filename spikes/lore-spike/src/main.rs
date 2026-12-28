//! Lore through its CLI (ADR 0027): checks what an IDE's integration would
//! rely on, then times each call on a generated repository. See README.md.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

/// What a command answered: its exit code, its events, and how long it took.
struct Answer {
    code: i32,
    events: Vec<Value>,
    took: Duration,
}

impl Answer {
    /// The data of each event named `tag`.
    fn all<'a>(&'a self, tag: &'a str) -> impl Iterator<Item = &'a Value> {
        self.events
            .iter()
            .filter(move |e| e["tagName"] == tag)
            .map(|e| &e["data"])
    }

    /// The paths of the files `status` listed.
    fn files(&self) -> Vec<&str> {
        self.all("repositoryStatusFile")
            .filter(|f| f["type"] == "file")
            .filter_map(|f| f["path"].as_str())
            .collect()
    }
}

struct Lore {
    program: PathBuf,
    /// Lore's settings and stores go here, not in the user's home.
    home: PathBuf,
}

impl Lore {
    fn command(&self, dir: &Path, args: &[&str]) -> Command {
        let mut command = Command::new(&self.program);
        command
            .args(["--json", "--non-interactive"])
            .args(args)
            .current_dir(dir)
            .env("HOME", &self.home)
            .env("LORE_USE_SERVICE", "0")
            .env("LORE_LOG_FILE", "0")
            .stdin(Stdio::null());
        command
    }

    fn run(&self, dir: &Path, args: &[&str]) -> Answer {
        let start = Instant::now();
        let output = self.command(dir, args).output().expect("lore runs");
        let took = start.elapsed();
        let events = String::from_utf8_lossy(&output.stdout)
            .lines()
            .map(|line| serde_json::from_str(line).expect("each line is a JSON event"))
            .collect();
        Answer {
            code: output.status.code().unwrap_or(-1),
            events,
            took,
        }
    }

    /// Runs a command that has to succeed.
    fn ok(&self, dir: &Path, args: &[&str]) -> Answer {
        let answer = self.run(dir, args);
        assert_eq!(answer.code, 0, "lore {args:?}: {:?}", answer.events.last());
        answer
    }

    /// A file's text at a revision. Lore only writes it to a file,
    /// and refuses one that exists.
    fn text_at(&self, dir: &Path, path: &str, revision: &str) -> (String, Duration) {
        let out = self.home.join("text-at");
        let _ = std::fs::remove_file(&out);
        let args = ["file", "write", "--path", path, "--revision", revision];
        let args = [&args[..], &["--output", out.to_str().unwrap()]].concat();
        let answer = self.ok(dir, &args);
        (std::fs::read_to_string(out).unwrap(), answer.took)
    }
}

fn check(what: &str, held: bool) {
    println!("{} {what}", if held { "yes" } else { "NO " });
}

fn write(path: PathBuf, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// What the integration would rely on. Each line prints whether it held.
fn semantics(lore: &Lore, work: &Path, remote: &str) {
    let (a, b) = (work.join("a"), work.join("b"));
    std::fs::create_dir_all(&a).unwrap();
    lore.ok(
        &a,
        &[
            "repository",
            "create",
            remote,
            "--identity",
            "a@example.test",
        ],
    );
    write(a.join("x.txt"), "one\ntwo\nthree\n");
    write(a.join("y.txt"), "y\n");
    lore.ok(&a, &["stage", "x.txt", "y.txt"]);
    lore.ok(&a, &["commit", "First"]);
    lore.ok(&a, &["push"]);

    println!("\n# Status");
    write(a.join("x.txt"), "one\nTWO\nthree\n");
    check(
        "status alone misses an edit",
        lore.ok(&a, &["status"]).files().is_empty(),
    );
    lore.ok(&a, &["dirty", "x.txt"]);
    check(
        "status lists it after `lore dirty`",
        lore.ok(&a, &["status"]).files() == ["x.txt"],
    );
    write(a.join("x.txt"), "one\ntwo\nthree\n");
    check(
        "a file put back as it was stays listed",
        lore.ok(&a, &["status"]).files() == ["x.txt"],
    );
    check(
        "status --check-dirty drops it",
        lore.ok(&a, &["status", "--check-dirty"]).files().is_empty(),
    );

    println!("\n# Staging and committing");
    write(a.join("x.txt"), "one\nstaged\nthree\n");
    lore.ok(&a, &["stage", "x.txt"]);
    write(a.join("x.txt"), "one\non disk\nthree\n");
    write(a.join("y.txt"), "changed, not staged\n");
    check(
        "stage on a folder misses files not marked dirty",
        lore.ok(&a, &["stage", "."])
            .all("fileStageFile")
            .all(|f| f["path"] != "y.txt"),
    );
    lore.ok(&a, &["dirty", "y.txt"]);
    lore.ok(&a, &["commit", "Second"]);
    let (text, _) = lore.text_at(&a, "x.txt", "main@LATEST");
    check(
        "a commit takes the disk's text, not the text when staged",
        text == "one\non disk\nthree\n",
    );
    let (text, _) = lore.text_at(&a, "y.txt", "main@LATEST");
    check("a commit leaves out files not staged", text == "y\n");
    lore.ok(&a, &["reset", "y.txt"]);
    check(
        "reset puts a file back",
        std::fs::read_to_string(a.join("y.txt")).unwrap() == "y\n",
    );
    lore.ok(&a, &["push"]);

    println!("\n# Conflicts");
    lore.ok(
        work,
        &["clone", remote, "b", "--identity", "b@example.test"],
    );
    for (dir, line) in [(&a, "from a"), (&b, "from b")] {
        write(dir.join("x.txt"), &format!("one\n{line}\nthree\n"));
        lore.ok(dir, &["stage", "x.txt"]);
        lore.ok(dir, &["commit", line]);
    }
    lore.ok(&a, &["push"]);
    check(
        "a push behind the server fails with 41",
        lore.run(&b, &["push"]).code == 41,
    );
    let sync = lore.run(&b, &["sync"]);
    check("a sync that conflicts still exits 0", sync.code == 0);
    check(
        "its conflicts are events",
        sync.all("branchMergeConflictFile")
            .any(|f| f["path"] == "x.txt"),
    );
    let side = |name: &str| std::fs::read_to_string(b.join(format!("x.txt~{name}")));
    check(
        "base, mine and theirs are files beside it",
        side("base").is_ok_and(|t| t.contains("on disk"))
            && side("mine").is_ok_and(|t| t.contains("from b"))
            && side("theirs").is_ok_and(|t| t.contains("from a")),
    );
    check(
        "a scan doesn't list them",
        lore.ok(&b, &["status", "--scan"]).files() == ["x.txt"],
    );
    check(
        "a commit with conflicts left fails with 43",
        lore.run(&b, &["commit", "Too soon"]).code == 43,
    );
    write(b.join("x.txt"), "one\nboth\nthree\n");
    lore.ok(&b, &["branch", "merge", "resolve", "x.txt"]);
    lore.ok(&b, &["commit", "Merged"]);
    check("resolving removes them", side("base").is_err());
    lore.ok(&b, &["push"]);

    println!("\n# Locks and notifications");
    let listener = lore
        .command(&a, &["notification", "subscribe", "4"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    lore.ok(&b, &["lock", "acquire", "y.txt"]);
    let query = lore.ok(&a, &["lock", "query"]);
    check(
        "another clone sees a lock",
        query.all("lockFileQuery").any(|l| l["path"] == "y.txt"),
    );
    lore.ok(&b, &["lock", "release", "y.txt"]);
    let heard = listener.wait_with_output().unwrap();
    let heard = String::from_utf8_lossy(&heard.stdout).into_owned();
    check(
        "a subscriber hears of locking and unlocking",
        heard.contains("notificationResourceLocked")
            && heard.contains("notificationResourceUnlocked"),
    );
}

/// Prints the median, best and worst of `runs` timed calls.
fn time(what: &str, runs: usize, mut call: impl FnMut(usize) -> Duration) {
    let mut took: Vec<Duration> = (0..runs).map(&mut call).collect();
    took.sort();
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    println!(
        "{what:<44} {:>8.1} {:>8.1} {:>8.1}",
        ms(took[runs / 2]),
        ms(took[0]),
        ms(took[runs - 1])
    );
}

/// Times each call on a repository of `count` small files, 100 a folder.
fn latency(lore: &Lore, work: &Path, remote: &str, count: usize) {
    let dir = work.join("big");
    std::fs::create_dir_all(&dir).unwrap();
    lore.ok(
        &dir,
        &[
            "repository",
            "create",
            remote,
            "--identity",
            "a@example.test",
        ],
    );
    let name = |i: usize| format!("dir{}/file{i}.txt", i / 100);
    let body = "a line of text in a file\n".repeat(80);
    for i in 0..count {
        write(dir.join(name(i)), &format!("{i}\n{body}"));
    }
    println!("\n# {count} files: milliseconds (median, best, worst)");
    let once = |what: &str, args: &[&str]| time(what, 1, |_| lore.ok(&dir, args).took);
    once("stage everything (once)", &["stage", "--scan", "."]);
    once("commit everything (once)", &["commit", "First"]);
    once("push everything (once)", &["push"]);
    for r in 0..20 {
        write(dir.join(name(0)), &format!("edit {r}\n{body}"));
        lore.ok(&dir, &["stage", &name(0)]);
        lore.ok(&dir, &["commit", "Another"]);
    }

    let runs = 20;
    time("--version (starting the process)", runs, |_| {
        let start = Instant::now();
        let mut version = Command::new(&lore.program);
        version.arg("--version").output().unwrap();
        start.elapsed()
    });
    let every = |what: &str, args: &[&str]| time(what, runs, |_| lore.ok(&dir, args).took);
    every("status", &["status"]);
    every("status --offline", &["--offline", "status"]);
    write(dir.join(name(1)), "changed\n");
    every("dirty, one file", &["dirty", &name(1)]);
    every("status --check-dirty", &["status", "--check-dirty"]);
    every("status --scan", &["status", "--scan"]);
    time("file write (text at a revision)", runs, |_| {
        lore.text_at(&dir, &name(0), "main@LATEST").1
    });
    every(
        "file audit (blame), 21 revisions",
        &["file", "audit", &name(0)],
    );
    every("history 20", &["history", "20"]);
    every("lock query", &["lock", "query"]);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [program, server, work, counts @ ..] = &args[..] else {
        eprintln!("usage: lore-spike <lore binary> <lore://host:port> <new folder> [files…]");
        std::process::exit(2);
    };
    let work = PathBuf::from(work);
    // Never an existing folder: the spike fills it.
    std::fs::create_dir(&work).expect("the work folder must not exist yet");
    let work = work.canonicalize().unwrap();
    let home = work.join("home");
    std::fs::create_dir(&home).unwrap();
    let lore = Lore {
        program: PathBuf::from(program).canonicalize().expect("lore's path"),
        home,
    };
    // Names on the server are new each run.
    let run = std::process::id();
    semantics(&lore, &work, &format!("{server}/semantics-{run}"));
    for count in counts {
        let count = count.parse().expect("a number of files");
        let work = work.join(format!("files-{count}"));
        latency(
            &lore,
            &work,
            &format!("{server}/files-{count}-{run}"),
            count,
        );
    }
}
