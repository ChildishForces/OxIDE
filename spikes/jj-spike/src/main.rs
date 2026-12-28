//! jj through its command line (ADR 0028): checks what an IDE's
//! integration would rely on, then times each call on a generated
//! repository. See README.md.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

/// Take the files as they are, and add nothing to the operation log.
const FRESH: &str = "--no-integrate-operation";
/// The repository as jj last saw it: the files aren't looked at.
const STALE: &str = "--ignore-working-copy";
const CHANGES: &str = r#"json({"path"=>path,"from"=>source.path(),"status"=>status,"conflict"=>target.conflict()})++"\n""#;

struct Answer {
    ok: bool,
    out: String,
    err: String,
    took: Duration,
}

impl Answer {
    fn json(&self) -> Vec<Value> {
        let lines = self.out.lines();
        lines
            .map(|l| serde_json::from_str(l).expect("each line is JSON"))
            .collect()
    }

    fn paths(&self) -> Vec<String> {
        let each = |v: &Value| v["path"].as_str().unwrap_or("?").to_string();
        self.json().iter().map(each).collect()
    }
}

struct Jj {
    program: PathBuf,
    /// Its settings and home, not the user's.
    home: PathBuf,
}

impl Jj {
    fn command(&self, dir: &Path, args: &[&str]) -> Command {
        let mut command = Command::new(&self.program);
        command
            .args(["--no-pager", "--color=never"])
            .args(args)
            .current_dir(dir)
            .env("HOME", &self.home)
            .env("JJ_CONFIG", self.home.join("jj.toml"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .stdin(Stdio::null());
        command
    }

    fn run(&self, dir: &Path, args: &[&str]) -> Answer {
        let start = Instant::now();
        let output = self.command(dir, args).output().expect("jj runs");
        Answer {
            took: start.elapsed(),
            ok: output.status.success(),
            out: String::from_utf8_lossy(&output.stdout).into(),
            err: String::from_utf8_lossy(&output.stderr).into(),
        }
    }

    /// Runs a command that has to succeed.
    fn ok(&self, dir: &Path, args: &[&str]) -> Answer {
        let answer = self.run(dir, args);
        assert!(answer.ok, "jj {args:?}: {}", answer.err);
        answer
    }

    /// The operations, newest first: whether each only took the files in.
    fn operations(&self, dir: &Path) -> Vec<Value> {
        let each = r#"json({"id"=>id,"snapshot"=>snapshot})++"\n""#;
        self.ok(dir, &[STALE, "op", "log", "--no-graph", "-T", each])
            .json()
    }

    /// One field of a revision.
    fn field(&self, dir: &Path, rev: &str, field: &str) -> String {
        let args = [STALE, "log", "--no-graph", "-r", rev, "-T", field];
        self.ok(dir, &args).out
    }

    /// `args` with a tool that runs a shell script on what jj hands it.
    fn with_tool(&self, dir: &Path, args: &[&str], kind: &str, script: &str, vars: &str) -> Answer {
        let program = r#"merge-tools.oxide.program="/bin/sh""#;
        let script = serde_json::to_string(script).unwrap();
        let given = format!(r#"merge-tools.oxide.{kind}=["-c",{script},"sh",{vars}]"#);
        let tool = ["--tool", "oxide", "--config", program, "--config", &given];
        self.run(dir, &[args, &tool[..]].concat())
    }
}

fn check(what: &str, held: bool) {
    println!("{} {what}", if held { "yes" } else { "NO " });
}

fn write(path: PathBuf, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn read(path: PathBuf) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

fn git(dir: &Path, args: &[&str]) -> String {
    let mut git = Command::new("git");
    git.args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null");
    let out = git.output().expect("git runs");
    String::from_utf8_lossy(&out.stdout).trim().into()
}

/// What the integration would rely on. Each line prints whether it held.
fn semantics(jj: &Jj, work: &Path) {
    let (up, a) = (work.join("up.git"), work.join("a"));
    git(work, &["init", "-q", "--bare", "-b", "main", "up.git"]);
    jj.ok(
        work,
        &["git", "clone", "--colocate", up.to_str().unwrap(), "a"],
    );
    let lines = |two: &str, end: &str| format!("1\n{two}\n3\n4\n5\n6\n7\n8\n9\n{end}\n");
    write(a.join("x.txt"), &lines("2", "10"));
    write(a.join("y.txt"), "y\n");
    jj.ok(&a, &["commit", "-m", "Base"]);
    jj.ok(&a, &["bookmark", "create", "main", "-r", "@-"]);
    jj.ok(&a, &["git", "push", "-b", "main"]);

    println!("\n# Reading in the background");
    let before = jj.operations(&a).len();
    write(a.join("x.txt"), &lines("TWO", "TEN"));
    write(a.join("new.txt"), "new\n");
    let changed = |how: &str| jj.ok(&a, &[how, "diff", "-T", CHANGES]);
    check(
        "--ignore-working-copy misses an edit",
        changed(STALE).out.is_empty(),
    );
    let fresh = changed(FRESH);
    check(
        "--no-integrate-operation sees it",
        fresh.paths() == ["new.txt", "x.txt"],
    );
    check(
        "and adds nothing to the operation log",
        jj.operations(&a).len() == before,
    );
    let id = fresh
        .err
        .trim()
        .rsplit(' ')
        .next()
        .unwrap_or("")
        .to_string();
    let at = format!("--at-operation={id}");
    check(
        "its operation, named on stderr, can be read again",
        jj.ok(&a, &[&at, "diff", "-T", CHANGES]).out == fresh.out,
    );
    check(
        "a plain command adds an operation",
        jj.ok(&a, &["status"]).ok && jj.operations(&a).len() == before + 1,
    );

    println!("\n# New files");
    write(a.join(".env"), "SECRET\n");
    let ask = ["--config", r#"snapshot.auto-track="none()""#];
    let status = jj.ok(&a, &[&ask[..], &[FRESH, "status"]].concat());
    check(
        "auto-track=none() leaves them out, listed as untracked",
        status.out.contains("? .env") && !status.out.contains("A .env"),
    );
    jj.ok(&a, &[&ask[..], &["status"]].concat());
    check(
        "a terminal's jj, with the user's settings, takes them in all the same",
        jj.ok(&a, &["diff", "-T", CHANGES])
            .paths()
            .contains(&".env".into()),
    );
    let _ = std::fs::remove_file(a.join(".env"));

    println!("\n# Splitting");
    let want = work.join("want");
    write(want.join("x.txt"), &lines("TWO", "10"));
    // jj hands the tool both sides; what it leaves on the right is taken.
    let script = format!(
        r#"cp '{}/x.txt' "$1/x.txt"; rm "$1/new.txt""#,
        want.display()
    );
    let split = ["split", "-i", "-m", "Two"];
    let split = jj.with_tool(&a, &split, "edit-args", &script, r#""$right""#);
    check("one hunk of a file, with no terminal", split.ok);
    check(
        "the first has it and nothing else",
        jj.ok(&a, &["file", "show", "-r", "@-", "x.txt"]).out == lines("TWO", "10"),
    );
    check(
        "the files on disk aren't touched",
        read(a.join("x.txt")) == lines("TWO", "TEN"),
    );
    jj.ok(&a, &["split", "-m", "New file", "new.txt"]);
    check(
        "chosen files need no tool",
        jj.ok(&a, &["diff", "-r", "@-", "-T", CHANGES]).paths() == ["new.txt"],
    );
    let id = jj.field(&a, "@", "change_id");
    jj.ok(&a, &["describe", "-m", "Ten"]);
    check(
        "a change's id stays when its commit's changes",
        jj.field(&a, "@", "change_id") == id,
    );
    let into = ["squash", "-u", "--into", r#"subject("Two")"#, "x.txt"];
    jj.ok(&a, &into);
    check(
        "squash takes chosen files into an older change",
        jj.ok(&a, &["file", "show", "-r", r#"subject("Two")"#, "x.txt"])
            .out
            == lines("TWO", "TEN"),
    );

    println!("\n# Undo");
    write(a.join("y.txt"), "typed\n");
    jj.ok(&a, &["describe", "-m", "Described"]);
    write(a.join("y.txt"), "typed more\n");
    jj.ok(&a, &["undo"]);
    check(
        "after an edit, `jj undo` takes back the edit, on disk",
        read(a.join("y.txt")) == "typed\n",
    );
    check(
        "and not what was last asked for",
        jj.field(&a, "@", "description.first_line()") == "Described",
    );
    write(a.join("y.txt"), "typed again\n");
    jj.ok(&a, &["status"]);
    jj.ok(&a, &["describe", "-m", "Again"]);
    write(a.join("y.txt"), "typed last\n");
    jj.ok(&a, &["status"]);
    let all = jj.operations(&a);
    let last = all.iter().position(|o| o["snapshot"] == false).unwrap();
    let id = |i: usize| all[i]["id"].as_str().unwrap();
    jj.ok(&a, &["op", "revert", id(last)]);
    check(
        "`jj op revert` of what's before an edit leaves two of the change",
        !jj.field(&a, "divergent()", "change_id").is_empty(),
    );
    jj.ok(&a, &["op", "restore", id(0)]);
    let files = jj.field(&a, "@", "commit_id");
    jj.ok(&a, &["op", "restore", id(last + 1)]);
    jj.ok(&a, &["restore", "--from", &files]);
    check(
        "`jj op restore` to before it, then the files put back, undoes only it",
        jj.field(&a, "@", "description.first_line()") != "Again"
            && jj.field(&a, "divergent()", "change_id").is_empty()
            && read(a.join("y.txt")) == "typed last\n",
    );

    println!("\n# Conflicts");
    jj.ok(&a, &["new", "main", "-m", "Left"]);
    write(a.join("x.txt"), &lines("LEFT", "10"));
    jj.ok(&a, &["new", "main", "-m", "Right"]);
    write(a.join("x.txt"), &lines("RIGHT", "10"));
    let rebase = jj.run(&a, &["rebase", "-r", "@", "-o", r#"subject("Left")"#]);
    check("a rebase that conflicts succeeds", rebase.ok);
    let list = r#"json(conflicted_files.map(|f| f.path()))++"\n""#;
    let listed = jj.ok(
        &a,
        &[STALE, "log", "--no-graph", "-r", "conflicts()", "-T", list],
    );
    check(
        "the commits with conflicts are listed, and the files",
        listed.out.trim() == r#"["x.txt"]"#,
    );
    let sides = work.join("sides");
    std::fs::create_dir_all(&sides).unwrap();
    let script = format!(
        r#"cp "$1" '{0}/base'; cp "$2" '{0}/left'; cp "$3" '{0}/right'; exit 1"#,
        sides.display()
    );
    let vars = r#""$base","$left","$right","$output""#;
    let marked = read(a.join("x.txt"));
    jj.with_tool(
        &a,
        &[FRESH, "resolve", "x.txt"],
        "merge-args",
        &script,
        vars,
    );
    let side = |name: &str| read(sides.join(name));
    check(
        "a tool that gives up is a way to read the three sides",
        (side("base"), side("left"), side("right"))
            == (lines("2", "10"), lines("LEFT", "10"), lines("RIGHT", "10")),
    );
    check(
        "and changes nothing",
        read(a.join("x.txt")) == marked && marked.contains("<<<<<<<"),
    );
    write(a.join("x.txt"), &lines("BOTH", "10"));
    jj.ok(&a, &["status"]);
    check(
        "writing the file without markers settles it",
        jj.field(&a, "conflicts()", "change_id").is_empty(),
    );

    println!("\n# Pushing");
    let main = jj.run(&a, &["describe", "main", "-m", "No"]);
    check(
        "what's on the server can't be changed",
        !main.ok && main.err.contains("immutable"),
    );
    check(
        "a bookmark stays when a change is made on top",
        jj.field(&a, "main", "description.first_line()") == "Base",
    );
    let push = jj.run(&a, &["git", "push", "--change", "@"]);
    check("a change can be pushed without naming a branch", push.ok);
    let there = git(&up, &["branch", "--format=%(refname:short)"]);
    println!("    its branch there: {}", there.replace('\n', ", "));
    git(work, &["clone", "-q", "up.git", "b"]);
    let b = work.join("b");
    write(b.join("z.txt"), "z\n");
    git(&b, &["add", "."]);
    let who = ["-c", "user.name=B", "-c", "user.email=b@example.test"];
    git(&b, &[&who[..], &["commit", "-qm", "Theirs"]].concat());
    git(&b, &["push", "-q"]);
    jj.ok(
        &a,
        &["bookmark", "set", "main", "-r", "@", "--allow-backwards"],
    );
    let push = jj.run(&a, &["git", "push", "-b", "main"]);
    check("a push over others' work is refused", !push.ok);
    jj.ok(&a, &["git", "fetch"]);
    let conflicted = jj.ok(&a, &["bookmark", "list", "main"]).out;
    check(
        "a bookmark moved here and there is then in conflict",
        conflicted.contains("conflicted"),
    );

    println!("\n# Git beside it");
    check(
        "Git is on no branch",
        git(&a, &["branch", "--show-current"]).is_empty(),
    );
    check(
        "Git's current commit is the change's parent",
        git(&a, &["rev-parse", "HEAD"]) == jj.field(&a, "@-", "commit_id"),
    );

    println!("\n# Two at once");
    let before = jj.operations(&a).len();
    let names: Vec<String> = (0..8).map(|i| format!("b{i}")).collect();
    let many: Vec<_> = names
        .iter()
        .map(|n| {
            let args = ["bookmark", "create", n.as_str(), "-r", "@"];
            let mut c = jj.command(&a, &args);
            c.stdout(Stdio::null()).stderr(Stdio::null());
            c.spawn().unwrap()
        })
        .collect();
    let done = many.into_iter().map(|mut c| c.wait().unwrap().success());
    check(
        "eight writers at once all succeed",
        done.filter(|d| *d).count() == 8,
    );
    let made = jj.ok(&a, &["bookmark", "list", "-T", r#"name++"\n""#]).out;
    let made = names
        .iter()
        .filter(|n| made.lines().any(|l| l == *n))
        .count();
    check("and all that they did is there", made == 8);
    let more = jj.operations(&a).len() - before;
    println!("    operations added: {more}");
}

/// The size and number of the files in a folder.
fn weight(dir: &Path) -> (u64, u64) {
    let mut all = (0, 0);
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(m) = e.metadata() else { continue };
        let more = if m.is_dir() {
            weight(&e.path())
        } else {
            (m.len(), 1)
        };
        all = (all.0 + more.0, all.1 + more.1);
    }
    all
}

fn timings(jj: &Jj, work: &Path, files: usize) {
    let r = work.join(format!("r{files}"));
    std::fs::create_dir_all(&r).unwrap();
    for i in 0..files {
        let text = format!("file {i}\n").repeat(40);
        write(
            r.join(format!("d{}/s{}/f{i}.txt", i % 50, i / 50 % 20)),
            &text,
        );
    }
    println!("\n# {files} files");
    let init =
        jj.ok(&r, &["git", "init", "--colocate"]).took + jj.ok(&r, &["commit", "-m", "0"]).took;
    println!("    taking them all in: {} ms", init.as_millis());
    let file = r.join("d0/s0/f0.txt");
    for i in 1..=20 {
        write(file.clone(), &format!("{}{i}\n", read(file.clone())));
        jj.ok(&r, &["commit", "-m", &i.to_string()]);
    }
    let time = |what: &str, before: &dyn Fn(usize), args: &[&str]| {
        let mut all: Vec<f64> = (0..20)
            .map(|i| {
                before(i);
                jj.ok(&r, args).took.as_secs_f64() * 1000.0
            })
            .collect();
        all.sort_by(f64::total_cmp);
        println!("    {what}: {:.1} ms (worst {:.1})", all[10], all[19]);
    };
    let nothing = |_: usize| {};
    let edit = |i: usize| write(file.clone(), &format!("edit {i}\n").repeat(40));
    let log = [
        STALE,
        "log",
        "--no-graph",
        "-r",
        "::@",
        "-n",
        "100",
        "-T",
        r#"json(self)++"\n""#,
    ];
    let id = r#"json({"c"=>commit.commit_id()})++"\n""#;
    time("starting (--version)", &nothing, &["--version"]);
    time(
        "changes, files not looked at",
        &nothing,
        &[STALE, "diff", "-T", CHANGES],
    );
    time(
        "changes, nothing changed",
        &nothing,
        &[FRESH, "diff", "-T", CHANGES],
    );
    let git = r.join(".git/objects");
    let ops = r.join(".jj/repo");
    let before = (weight(&git), weight(&ops));
    time(
        "changes, a file edited",
        &edit,
        &[FRESH, "diff", "-T", CHANGES],
    );
    let after = (weight(&git), weight(&ops));
    println!(
        "    each such read leaves {} files, {} KB",
        ((after.0.1 - before.0.1) + (after.1.1 - before.1.1)) / 20,
        ((after.0.0 - before.0.0) + (after.1.0 - before.1.0)) / 20 / 1024,
    );
    jj.ok(&r, &["util", "gc", "--expire", "now"]);
    let left = (weight(&git), weight(&ops));
    println!(
        "    `jj util gc` leaves {} files of {}",
        left.0.1 + left.1.1,
        after.0.1 + after.1.1,
    );
    time(
        "a file at a revision",
        &nothing,
        &[STALE, "file", "show", "-r", "@-", "d0/s0/f0.txt"],
    );
    time("log, 100 commits", &nothing, &log);
    time(
        "annotate",
        &nothing,
        &[STALE, "file", "annotate", "d0/s0/f0.txt", "-T", id],
    );
    time("describe", &nothing, &["describe", "-m", "d"]);
}

fn main() {
    let mut args = std::env::args().skip(1);
    let (Some(program), Some(work)) = (args.next(), args.next()) else {
        eprintln!("jj-spike JJ FOLDER [FILES…]");
        std::process::exit(2);
    };
    let work = PathBuf::from(work);
    std::fs::create_dir(&work).expect("a new folder");
    let work = work.canonicalize().unwrap();
    let home = work.join("home");
    write(
        home.join("jj.toml"),
        "user.name = \"Trial\"\nuser.email = \"trial@example.test\"\n",
    );
    let program = PathBuf::from(program).canonicalize().expect("jj");
    let jj = Jj { program, home };
    print!("{}", jj.ok(&work, &["--version"]).out);
    semantics(&jj, &work);
    for files in args {
        timings(&jj, &work, files.parse().expect("a number of files"));
    }
}
