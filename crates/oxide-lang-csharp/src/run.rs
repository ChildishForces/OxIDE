//! .NET's run configuration type (D-457, ADR 0011), Rider's ".NET
//! Project" in spirit: a `dotnet` command line and a working directory.
//! The gutter's ▶ makes one for a runnable, in the file's project folder:
//! `dotnet run` for `Main` or top-level statements (`dotnet run file.cs`
//! for a file-based app, outside any project), `dotnet test --filter …`
//! for a test or a class's tests.
//!
//! - **Tests** report to the test runner: a `dotnet test` gets the console
//!   logger at normal verbosity, whose `Passed`/`Failed`/`Skipped` lines
//!   (a failure's message and stack after it) become the tree's. Names are
//!   nested as Rider shows them: class (with its namespace), method, then a
//!   theory's cases. Rerunning chosen tests swaps in a `--filter` of their
//!   fully qualified names.
//! - **Detection** reads the projects (no tool runs): `dotnet run` for each
//!   executable project, `dotnet test` for the solution or each test
//!   project.
//!
//! The only file of the language that runs .NET's tools (D-174).

use std::path::{Path, PathBuf};

use oxide_workbench::language::{Runnable, RunnableKind};
use oxide_workbench::profile::{DebugPlan, RunConfig};
use oxide_workbench::run_configs::{
    CWD, ConfigField, ConfigType, FieldKind, Values, folder, join_args, split_args,
};
use oxide_workbench::test_runner::{TestEvent, TestFormat, TestOutput};

use crate::{files_with, projects_under};

/// The program (`command`, `dotnet` by default) and its arguments.
pub fn dotnet_command(values: &Values) -> (String, Vec<String>) {
    let command = values.get("command").map_or("", |c| c.trim());
    let program = if command.is_empty() {
        "dotnet"
    } else {
        command
    };
    let args = values
        .get("args")
        .map(|a| split_args(a))
        .unwrap_or_default();
    (program.to_string(), args)
}

/// Whether `dotnet`'s arguments run tests.
pub fn runs_tests(args: &[String]) -> bool {
    args.first().is_some_and(|a| a == "test")
}

/// The console logger at normal verbosity (each test's result), unless a
/// console logger was asked for.
const LOGGER: &str = "console;verbosity=normal";

fn with_logger(args: &mut Vec<String>) {
    let asked = args
        .windows(2)
        .any(|w| (w[0] == "--logger" || w[0] == "-l") && w[1].starts_with("console"));
    if !asked {
        args.push("--logger".into());
        args.push(LOGGER.into());
    }
}

/// A test tool's fully qualified name as the tree nests it: `Ns.Class.M`
/// is `Ns.Class::M`; a theory's case `Ns.Class.M(n: 2)` is
/// `Ns.Class::M::M(n: 2)`.
pub(crate) fn tree_name(full: &str) -> String {
    let (head, args) = match full.find('(') {
        Some(i) => full.split_at(i),
        None => (full, ""),
    };
    let Some((class, method)) = head.rsplit_once('.') else {
        return full.to_string();
    };
    if args.is_empty() {
        format!("{class}::{method}")
    } else {
        format!("{class}::{method}::{method}{args}")
    }
}

/// A tree name's `--filter` term: a class's tests (by prefix), else a
/// method's (a theory's cases run with it).
fn filter_term(name: &str) -> String {
    let mut parts = name.split("::");
    let class = parts.next().unwrap_or(name);
    match parts.next() {
        None => format!("FullyQualifiedName~{class}."),
        Some(method) => format!("FullyQualifiedName={class}.{method}"),
    }
}

/// The values running just `tests` (tree names): any `--filter` replaced
/// by theirs.
fn for_tests(values: &Values, tests: &[String]) -> Values {
    let (program, args) = dotnet_command(values);
    let mut terms: Vec<String> = tests.iter().map(|t| filter_term(t)).collect();
    terms.dedup();
    let mut kept = Vec::new();
    let mut skip = false;
    for a in &args {
        if skip {
            skip = false;
            continue;
        }
        if a == "--filter" {
            skip = true;
            continue;
        }
        if a.starts_with("--filter=") {
            continue;
        }
        kept.push(a.clone());
    }
    if kept.is_empty() {
        kept.push("test".into());
    }
    kept.insert(1, "--filter".into());
    kept.insert(2, terms.join("|"));
    let mut v = values.clone();
    v.insert("command".into(), program);
    v.insert("args".into(), join_args(&kept));
    v
}

/// A result line's duration: `[4 ms]`, `[< 1 ms]`, `[1 s]`, `[2 m 3 s]`.
fn duration(s: &str) -> Option<f64> {
    let inner = s.trim().strip_prefix('[')?.strip_suffix(']')?;
    let words: Vec<&str> = inner.split_whitespace().filter(|w| *w != "<").collect();
    let mut secs = 0.0;
    for pair in words.chunks(2) {
        let [n, unit] = pair else { return None };
        let n: f64 = n.parse().ok()?;
        secs += n * match *unit {
            "ms" => 0.001,
            "s" => 1.0,
            "m" => 60.0,
            "h" => 3600.0,
            _ => return None,
        };
    }
    Some(secs)
}

/// The VSTest console logger's results (`dotnet test`). A failure's
/// details (`Error Message:`, `Stack Trace:`, its output) follow its line
/// and are given with it when the next result, or the run's summary,
/// comes.
#[derive(Default)]
struct DotnetTest {
    failing: Option<(String, Option<f64>, String)>,
}

fn dotnet_test() -> Box<dyn TestOutput> {
    Box::new(DotnetTest::default())
}

impl DotnetTest {
    fn flush(&mut self) -> Vec<TestEvent> {
        self.failing
            .take()
            .map(|(name, secs, output)| TestEvent::Failed {
                name,
                secs,
                output: output.trim_end().to_string() + "\n",
            })
            .into_iter()
            .collect()
    }
}

impl TestOutput for DotnetTest {
    fn line(&mut self, line: &str) -> Option<Vec<TestEvent>> {
        let l = line.trim_end();
        // `  Passed Ns.Class.M [4 ms]`
        let result = ["Passed", "Failed", "Skipped"].iter().find_map(|word| {
            let rest = l
                .strip_prefix("  ")?
                .strip_prefix(word)?
                .strip_prefix(' ')?;
            let open = rest.rfind(" [")?;
            l.ends_with(']')
                .then(|| (*word, &rest[..open], duration(&rest[open..])))
        });
        if let Some((word, full, secs)) = result {
            let mut events = self.flush();
            let name = tree_name(full);
            match word {
                "Passed" => events.push(TestEvent::Passed {
                    name,
                    secs,
                    output: String::new(),
                }),
                "Skipped" => events.push(TestEvent::Ignored(name)),
                _ => self.failing = Some((name, secs, String::new())),
            }
            return Some(events);
        }
        if self.failing.is_some() {
            if l.starts_with("Test Run ")
                || l.starts_with("Total tests:")
                || l.starts_with("Failed!")
                || l.starts_with("Passed!")
            {
                // The failure's done; the summary line stays output.
                let mut events = self.flush();
                events.push(TestEvent::Output(format!("{l}\n")));
                return Some(events);
            }
            if let Some((_, _, output)) = &mut self.failing {
                output.push_str(l.strip_prefix("  ").unwrap_or(l));
                output.push('\n');
            }
            return Some(Vec::new());
        }
        None
    }
}

/// The project folder a file belongs to: the nearest above it with a
/// `.csproj`.
fn project_dir(file: &Path) -> Option<PathBuf> {
    file.ancestors()
        .skip(1)
        .find(|d| !files_with(d, &["csproj"]).is_empty())
        .map(Path::to_path_buf)
}

/// The `dotnet` command for a runnable, in its project's folder.
fn run(file: &Path, runnable: &Runnable) -> Option<RunConfig> {
    let project = project_dir(file);
    let (name, args, cwd): (String, Vec<String>, PathBuf) = match (&runnable.kind, project) {
        (RunnableKind::Main, Some(dir)) => {
            let name = dir
                .file_name()
                .map_or_else(|| "project".into(), |n| n.to_string_lossy().into_owned());
            (format!("dotnet run {name}"), vec!["run".into()], dir)
        }
        // A file-based app (.NET 10): `dotnet run app.cs`.
        (RunnableKind::Main, None) => {
            let f = file.file_name()?.to_string_lossy().into_owned();
            (
                format!("dotnet run {f}"),
                vec!["run".into(), f],
                file.parent()?.to_path_buf(),
            )
        }
        (RunnableKind::Test { path }, Some(dir)) => {
            let [class, method] = path.as_slice() else {
                return None;
            };
            (
                method.clone(),
                vec![
                    "test".into(),
                    "--filter".into(),
                    filter_term(&format!("{class}::{method}")),
                ],
                dir,
            )
        }
        (RunnableKind::TestGroup { path }, Some(dir)) => {
            let class = path.first()?;
            let short = class.rsplit(['.', '+']).next().unwrap_or(class);
            (
                short.to_string(),
                vec!["test".into(), "--filter".into(), filter_term(class)],
                dir,
            )
        }
        _ => return None,
    };
    Some(RunConfig {
        name,
        program: "dotnet".into(),
        args,
        cwd,
        env: Vec::new(),
        ..Default::default()
    })
}

/// A runnable's name in the test runner's tree.
fn test_id(_file: &Path, runnable: &Runnable) -> Option<String> {
    match &runnable.kind {
        RunnableKind::Test { path } => Some(path.join("::")),
        RunnableKind::TestGroup { path } => path.first().cloned(),
        RunnableKind::Main | RunnableKind::Command { .. } | RunnableKind::Entry { .. } => None,
    }
}

/// The .NET configuration type.
pub fn config_type(icon: Option<oxide_render::Icon>) -> ConfigType {
    ConfigType {
        id: "dotnet",
        name: ".NET",
        icon,
        fields: vec![
            ConfigField {
                key: "command",
                title: "Command",
                kind: FieldKind::Text,
                default: "dotnet",
                placeholder: "dotnet",
                help: "",
            },
            ConfigField {
                key: "args",
                title: "Arguments",
                kind: FieldKind::Text,
                default: "run",
                placeholder: "run --project src/App -- --verbose",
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
            let (program, mut args) = dotnet_command(v);
            if args.is_empty() {
                return Err("No dotnet arguments".into());
            }
            if runs_tests(&args) {
                with_logger(&mut args);
            }
            Ok(RunConfig {
                name: String::new(),
                program,
                args,
                cwd: folder(root, v.get(CWD)),
                env: Vec::new(),
                ..Default::default()
            })
        }),
        debug: Some(Box::new(debug)),
        runnables: Some((
            "csharp",
            Box::new(|file, r| {
                let c = run(file, r)?;
                let values = Values::from([
                    ("command".to_string(), "dotnet".to_string()),
                    ("args".to_string(), join_args(&c.args)),
                    (CWD.to_string(), c.cwd.to_string_lossy().into_owned()),
                ]);
                Some((c.name, values))
            }),
        )),
        detect: Some(detect),
        tests: Some(|v| runs_tests(&dotnet_command(v).1).then_some(dotnet_test as TestFormat)),
        for_tests: Some(for_tests),
        test_id: Some(test_id),
        upgrade: None,
        build: None,
        destination: None,
        coverage: None,
    }
}

/// `dotnet run`'s and `dotnet test`'s options that choose what's built, as
/// `dotnet build` takes them, and what follows `--` (the program's
/// arguments). A positional `.cs` (a file-based app) or project is kept.
fn build_options(rest: &[String]) -> (Vec<String>, Vec<String>) {
    let mut build = Vec::new();
    let mut i = 0;
    while i < rest.len() {
        let a = &rest[i];
        if a == "--" {
            return (build, rest[i + 1..].to_vec());
        }
        let takes = |names: &[&str]| names.contains(&a.as_str()) && i + 1 < rest.len();
        if takes(&["--project", "-p"]) {
            build.push(rest[i + 1].clone());
            i += 2;
        } else if takes(&[
            "-c",
            "--configuration",
            "-f",
            "--framework",
            "-r",
            "--runtime",
        ]) {
            build.push(a.clone());
            build.push(rest[i + 1].clone());
            i += 2;
        } else if !a.starts_with('-') && (a.ends_with(".cs") || a.ends_with("proj")) {
            build.push(a.clone());
            i += 1;
        } else {
            i += 1;
        }
    }
    (build, Vec::new())
}

/// The process VSTest's host gives for a debugger to attach to
/// (`VSTEST_HOST_DEBUG=1`): `Process Id: 30964, Name: dotnet`.
fn host_process(line: &str) -> Option<String> {
    let rest = line.trim().strip_prefix("Process Id:")?;
    let id = rest.split(',').next()?.trim();
    id.parse::<u32>().ok().map(|_| id.to_string())
}

/// How to debug a .NET configuration (D-458): `run` builds the program
/// (asking MSBuild where it put it) and netcoredbg launches it; `test`
/// runs `dotnet test` with VSTest's host waiting for a debugger, and
/// netcoredbg attaches to it.
fn debug(root: &Path, values: &Values) -> Result<DebugPlan, String> {
    let (program, args) = dotnet_command(values);
    let cwd = folder(root, values.get(CWD));
    let (sub, rest) = args.split_first().ok_or("No dotnet command")?;
    match sub.as_str() {
        "run" => {
            let (mut build, program_args) = build_options(rest);
            build.insert(0, "build".into());
            build.push("-getProperty:TargetPath".into());
            let at = cwd.clone();
            Ok(DebugPlan {
                name: String::new(),
                language: "csharp",
                build: Some(RunConfig {
                    name: "Build".into(),
                    program,
                    args: build,
                    cwd,
                    env: Vec::new(),
                    ..Default::default()
                }),
                waits: None,
                hosted_by: None,
                reload: None,
                adapter: None,
                download: None,
                launch: Box::new(move |stdout: &str| {
                    let target = stdout
                        .lines()
                        .map(str::trim)
                        .rfind(|l| !l.is_empty())
                        .ok_or("The build didn't say where the program is")?;
                    if !target.ends_with(".dll") {
                        return Err(format!(
                            "The build gave no single program (`{target}`): choose a framework with -f"
                        ));
                    }
                    Ok(serde_json::json!({
                        "program": target,
                        "args": program_args,
                        "cwd": at,
                        "stopAtEntry": false,
                    }))
                }),
            })
        }
        "test" => {
            let mut test = args.clone();
            with_logger(&mut test);
            Ok(DebugPlan {
                name: String::new(),
                language: "csharp",
                build: Some(RunConfig {
                    name: "Test host".into(),
                    program,
                    args: test,
                    cwd,
                    env: vec![("VSTEST_HOST_DEBUG".into(), "1".into())],
                    ..Default::default()
                }),
                waits: Some(host_process),
                hosted_by: None,
                reload: None,
                adapter: None,
                download: None,
                launch: Box::new(|pid: &str| {
                    let pid: u32 = pid.parse().map_err(|_| "No test host to attach to")?;
                    Ok(serde_json::json!({ "request": "attach", "processId": pid }))
                }),
            })
        }
        other => Err(format!(
            "Debugging needs a program: `dotnet {other}` runs none (use run or test)"
        )),
    }
}

/// What a project is, from its `.csproj`: a test project (it says so, or
/// references a test framework), an executable, or neither.
fn project_kind(csproj: &str) -> Option<&'static str> {
    let lower = csproj.to_lowercase();
    let test = lower.contains("<istestproject>true")
        || ["\"xunit", "\"nunit", "\"mstest", "\"microsoft.net.test.sdk"]
            .iter()
            .any(|p| lower.contains(&format!("include={p}")));
    if test {
        Some("test")
    } else if lower.contains("<outputtype>exe") || lower.contains("<outputtype>winexe") {
        Some("run")
    } else {
        None
    }
}

/// The configurations a folder suggests: `dotnet run` for each executable
/// project, then `dotnet test` (for the solution if there is one, else for
/// each test project).
fn detect(root: &Path) -> Vec<(String, Values)> {
    let config = |args: Vec<String>, cwd: &Path| {
        let rel = cwd.strip_prefix(root).unwrap_or(cwd);
        Values::from([
            ("command".to_string(), "dotnet".to_string()),
            ("args".to_string(), join_args(&args)),
            (CWD.to_string(), rel.to_string_lossy().into_owned()),
        ])
    };
    let solution = !files_with(root, &["sln", "slnx"]).is_empty();
    let mut runs = Vec::new();
    let mut tests = Vec::new();
    for p in projects_under(root) {
        let Ok(text) = std::fs::read_to_string(&p) else {
            continue;
        };
        let name = p
            .file_stem()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let dir = p.parent().unwrap_or(root);
        match project_kind(&text) {
            Some("run") => runs.push((
                format!("dotnet run {name}"),
                config(vec!["run".into()], dir),
            )),
            Some("test") => tests.push((
                format!("dotnet test {name}"),
                config(vec!["test".into()], dir),
            )),
            _ => {}
        }
    }
    if solution && !tests.is_empty() {
        tests = vec![("dotnet test".to_string(), config(vec!["test".into()], root))];
    }
    runs.extend(tests);
    runs
}

#[cfg(test)]
mod tests;
