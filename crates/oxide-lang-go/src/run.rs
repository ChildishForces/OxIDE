//! Go's run configuration type (D-412, ADR 0011), GoLand's in spirit: a
//! `go` command line and a working directory. The gutter's ▶ makes one for
//! a runnable (`go run .` for `main`, `go test -run '^TestX$' .` for a
//! test, `-bench` for a benchmark, the package's tests from its `package`
//! line), each in the file's package folder.
//!
//! - **Tests** report to the test runner: `-json` is added to a `go test`
//!   that has none, and its events (Go's test2json) become the tree's.
//!   Rerunning chosen tests swaps in a `-run` of their names.
//! - **Detection** (`go list` in the project): `go run` for each `main`
//!   package, then `go test ./...`.
//!
//! The only file of the language that runs the Go tool (D-174).

use std::collections::HashMap;
use std::path::Path;

use oxide_workbench::language::{Runnable, RunnableKind};
use oxide_workbench::profile::RunConfig;
use oxide_workbench::run_configs::{
    CWD, ConfigField, ConfigType, FieldKind, Values, folder, join_args, split_args,
};
use oxide_workbench::test_runner::{TestEvent, TestFormat, TestOutput};

/// The program (`command`, `go` by default) and its arguments.
pub fn go_command(values: &Values) -> (String, Vec<String>) {
    let command = values.get("command").map_or("", |c| c.trim());
    let program = if command.is_empty() { "go" } else { command };
    let args = values
        .get("args")
        .map(|a| split_args(a))
        .unwrap_or_default();
    (program.to_string(), args)
}

/// Whether the Go tool's arguments run tests.
pub fn runs_tests(args: &[String]) -> bool {
    args.first().is_some_and(|a| a == "test")
}

/// `-json` for the test runner, unless it's there (or `-v`'s plain text was
/// asked for in its place, as `-json=false`).
fn with_json(args: &mut Vec<String>) {
    if args.iter().any(|a| a.starts_with("-json")) {
        return;
    }
    args.insert(1, "-json".into());
}

/// The values running just `tests` (top-level names; a subtest runs with
/// its test): any `-run` replaced by theirs.
fn for_tests(values: &Values, tests: &[String]) -> Values {
    let (program, args) = go_command(values);
    let mut names: Vec<&str> = tests
        .iter()
        .map(|t| t.split('/').next().unwrap_or(t))
        .collect();
    names.dedup();
    let mut kept = Vec::new();
    let mut skip = false;
    for a in &args {
        if skip {
            skip = false;
            continue;
        }
        if a == "-run" || a == "-test.run" {
            skip = true;
            continue;
        }
        if a.starts_with("-run=") || a.starts_with("-test.run=") {
            continue;
        }
        kept.push(a.clone());
    }
    if kept.is_empty() {
        kept.push("test".into());
    }
    kept.insert(1, "-run".into());
    kept.insert(2, format!("^({})$", names.join("|")));
    let mut v = values.clone();
    v.insert("command".into(), program);
    v.insert("args".into(), join_args(&kept));
    v
}

/// test2json's events (`go test -json`), one JSON object a line. A test's
/// output is kept and given with its result. Lines that aren't JSON (a
/// build error) show as they are.
#[derive(Default)]
struct GoTest {
    output: HashMap<String, String>,
}

fn go_test() -> Box<dyn TestOutput> {
    Box::new(GoTest::default())
}

impl TestOutput for GoTest {
    fn line(&mut self, line: &str) -> Option<Vec<TestEvent>> {
        let l = line.trim_end();
        if !l.starts_with('{') {
            return None;
        }
        let v: serde_json::Value = serde_json::from_str(l).ok()?;
        let Some(name) = v["Test"].as_str().map(str::to_string) else {
            // The package's own lines (`ok …`, `FAIL`, a build's output),
            // as text.
            let out = v["Output"].as_str().unwrap_or("");
            return Some(if v["Action"] == "output" && !out.trim().is_empty() {
                vec![TestEvent::Output(out.to_string())]
            } else {
                Vec::new()
            });
        };
        let secs = v["Elapsed"].as_f64();
        Some(match v["Action"].as_str()? {
            "run" => vec![TestEvent::Started(name)],
            "output" => {
                let out = v["Output"].as_str().unwrap_or("");
                // The `=== RUN` / `--- PASS` lines are the tree's own.
                let t = out.trim_start();
                if !(t.starts_with("=== ") || t.starts_with("--- ")) {
                    self.output.entry(name).or_default().push_str(out);
                }
                Vec::new()
            }
            "pass" => {
                let output = self.output.remove(&name).unwrap_or_default();
                vec![TestEvent::Passed { name, secs, output }]
            }
            "fail" => {
                let output = self.output.remove(&name).unwrap_or_default();
                vec![TestEvent::Failed { name, secs, output }]
            }
            "skip" => {
                self.output.remove(&name);
                vec![TestEvent::Ignored(name)]
            }
            _ => Vec::new(),
        })
    }
}

/// The Go command for a runnable: its name and arguments, in its package's
/// folder.
fn run(file: &Path, runnable: &Runnable) -> Option<RunConfig> {
    let dir = file.parent()?.to_path_buf();
    let package = dir
        .file_name()
        .map_or_else(|| "package".into(), |n| n.to_string_lossy().into_owned());
    let (name, args): (String, Vec<String>) = match &runnable.kind {
        RunnableKind::Main => (format!("go run {package}"), vec!["run".into(), ".".into()]),
        RunnableKind::Test { path } => {
            let test = path.last()?;
            let anchored = format!("^{test}$");
            let args = if test.starts_with("Benchmark") {
                vec!["test", "-run", "^$", "-bench", &anchored, "."]
            } else {
                vec!["test", "-run", &anchored, "."]
            };
            (test.clone(), args.into_iter().map(String::from).collect())
        }
        RunnableKind::TestGroup { .. } => (
            format!("go test {package}"),
            vec!["test".into(), ".".into()],
        ),
    };
    Some(RunConfig {
        name,
        program: "go".into(),
        args,
        cwd: dir,
        env: Vec::new(),
    })
}

/// A runnable's name in the test runner (test2json's `Test`).
fn test_id(_file: &Path, runnable: &Runnable) -> Option<String> {
    match &runnable.kind {
        RunnableKind::Test { path } => path.last().cloned(),
        _ => None,
    }
}

/// The Go configuration type.
pub fn config_type(icon: Option<oxide_render::Icon>) -> ConfigType {
    ConfigType {
        id: "go",
        name: "Go",
        icon,
        fields: vec![
            ConfigField {
                key: "command",
                title: "Command",
                kind: FieldKind::Text,
                default: "go",
                placeholder: "go",
                help: "",
            },
            ConfigField {
                key: "args",
                title: "Arguments",
                kind: FieldKind::Text,
                default: "run .",
                placeholder: "run ./cmd/app",
                help: "",
            },
            ConfigField {
                key: CWD,
                title: "Working directory",
                kind: FieldKind::Text,
                default: "",
                placeholder: "Project root",
                help: "",
            },
        ],
        command: Box::new(|root, v| {
            let (program, mut args) = go_command(v);
            if args.is_empty() {
                return Err("No Go arguments".into());
            }
            if runs_tests(&args) {
                with_json(&mut args);
            }
            Ok(RunConfig {
                name: String::new(),
                program,
                args,
                cwd: folder(root, v.get(CWD)),
                env: Vec::new(),
            })
        }),
        debug: None,
        runnables: Some((
            "go",
            Box::new(|file, r| {
                let c = run(file, r)?;
                let values = Values::from([
                    ("command".to_string(), "go".to_string()),
                    ("args".to_string(), join_args(&c.args)),
                    (CWD.to_string(), c.cwd.to_string_lossy().into_owned()),
                ]);
                Some((c.name, values))
            }),
        )),
        detect: Some(detect),
        tests: Some(|v| runs_tests(&go_command(v).1).then_some(go_test as TestFormat)),
        for_tests: Some(for_tests),
        test_id: Some(test_id),
        upgrade: None,
        destination: None,
    }
}

/// The configurations a Go module suggests: `go run` for each `main`
/// package, then `go test ./...`. From `go list` (fast; with
/// `GOFLAGS=-mod=mod` nothing is downloaded that isn't already needed).
fn detect(root: &Path) -> Vec<(String, Values)> {
    if !root.join("go.mod").is_file() && !root.join("go.work").is_file() {
        return Vec::new();
    }
    let Ok(out) = std::process::Command::new("go")
        .args(["list", "-f", "{{.Name}}\t{{.Dir}}", "./..."])
        .current_dir(root)
        .stderr(std::process::Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    detected(root, &String::from_utf8_lossy(&out.stdout))
}

/// `detect`'s configurations from `go list`'s lines (`name<TAB>dir`).
fn detected(root: &Path, list: &str) -> Vec<(String, Values)> {
    let config = |args: Vec<String>| {
        Values::from([
            ("command".to_string(), "go".to_string()),
            ("args".to_string(), join_args(&args)),
            (CWD.to_string(), String::new()),
        ])
    };
    let mut out = Vec::new();
    for line in list.lines() {
        let Some((name, dir)) = line.split_once('\t') else {
            continue;
        };
        if name != "main" {
            continue;
        }
        let rel = Path::new(dir).strip_prefix(root).unwrap_or(Path::new(dir));
        let target = if rel.as_os_str().is_empty() {
            ".".to_string()
        } else {
            format!("./{}", rel.to_string_lossy())
        };
        let label = rel.file_name().map_or_else(
            || "go run .".to_string(),
            |n| format!("go run {}", n.to_string_lossy()),
        );
        out.push((label, config(vec!["run".into(), target])));
    }
    out.push((
        "go test ./...".to_string(),
        config(vec!["test".into(), "./...".into()]),
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(args: &str) -> Values {
        Values::from([
            ("command".to_string(), "go".to_string()),
            ("args".to_string(), args.to_string()),
        ])
    }

    #[test]
    fn runnables_make_go_commands() {
        let file = Path::new("/m/greet/greet_test.go");
        let r = |kind| Runnable { line: 0, kind };
        let test = run(
            file,
            &r(RunnableKind::Test {
                path: vec!["TestGreet".into()],
            }),
        )
        .unwrap();
        assert_eq!(test.args, ["test", "-run", "^TestGreet$", "."]);
        assert_eq!(test.cwd, Path::new("/m/greet"));
        let bench = run(
            file,
            &r(RunnableKind::Test {
                path: vec!["BenchmarkGreet".into()],
            }),
        )
        .unwrap();
        assert_eq!(
            bench.args,
            ["test", "-run", "^$", "-bench", "^BenchmarkGreet$", "."]
        );
        let group = run(file, &r(RunnableKind::TestGroup { path: vec![] })).unwrap();
        assert_eq!(
            (group.name.as_str(), group.args.as_slice()),
            ("go test greet", &["test".to_string(), ".".into()][..])
        );
        let main = run(Path::new("/m/cmd/app/main.go"), &r(RunnableKind::Main)).unwrap();
        assert_eq!(
            (main.name.as_str(), main.args.as_slice()),
            ("go run app", &["run".to_string(), ".".into()][..])
        );
    }

    #[test]
    fn tests_rerun_by_name_with_json() {
        let v = for_tests(
            &values("test -v -run Old ./..."),
            &["TestA".into(), "TestB/sub".into()],
        );
        assert_eq!(
            go_command(&v).1,
            ["test", "-run", "^(TestA|TestB)$", "-v", "./..."]
        );
        let mut args = split_args("test ./...");
        with_json(&mut args);
        assert_eq!(args, ["test", "-json", "./..."]);
    }

    /// test2json's events: a pass with its output, a failure, a skip, the
    /// package's own lines quiet and build errors shown.
    #[test]
    fn test2json_events() {
        let mut t = GoTest::default();
        let ev = |t: &mut GoTest, l: &str| t.line(l);
        assert_eq!(
            ev(&mut t, r#"{"Action":"run","Test":"TestA"}"#),
            Some(vec![TestEvent::Started("TestA".into())])
        );
        ev(
            &mut t,
            r#"{"Action":"output","Test":"TestA","Output":"=== RUN   TestA\n"}"#,
        );
        ev(
            &mut t,
            r#"{"Action":"output","Test":"TestA","Output":"    a_test.go:5: hello\n"}"#,
        );
        assert_eq!(
            ev(&mut t, r#"{"Action":"pass","Test":"TestA","Elapsed":0.01}"#),
            Some(vec![TestEvent::Passed {
                name: "TestA".into(),
                secs: Some(0.01),
                output: "    a_test.go:5: hello\n".into()
            }])
        );
        assert!(matches!(
            ev(&mut t, r#"{"Action":"fail","Test":"TestB","Elapsed":0}"#).unwrap()[0],
            TestEvent::Failed { .. }
        ));
        assert_eq!(
            ev(&mut t, r#"{"Action":"skip","Test":"TestC"}"#),
            Some(vec![TestEvent::Ignored("TestC".into())])
        );
        assert_eq!(
            ev(&mut t, r#"{"Action":"pass","Package":"m","Elapsed":0.2}"#),
            Some(Vec::new())
        );
        assert_eq!(
            ev(
                &mut t,
                r#"{"Action":"output","Package":"m","Output":"ok  \tm\t0.2s\n"}"#
            ),
            Some(vec![TestEvent::Output("ok  \tm\t0.2s\n".into())]),
            "the package's own line, as text"
        );
        assert_eq!(
            ev(&mut t, "./a.go:3:2: undefined: x"),
            None,
            "shown as it is"
        );
    }

    #[test]
    fn detection_from_go_list() {
        let root = Path::new("/m");
        let found = detected(root, "main\t/m\nlib\t/m/greet\nmain\t/m/cmd/tool\n");
        let names: Vec<&str> = found.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["go run .", "go run tool", "go test ./..."]);
        assert_eq!(found[1].1["args"], "run ./cmd/tool");
    }
}
