//! JavaScript and TypeScript run configuration types (D-372, ADR 0011):
//! the engine they run on (Node, Bun or Deno) and their tests (Jest,
//! Vitest, `node:test`, `bun:test`).
//!
//! - **The engine:** each configuration's Runtime field, or the project's
//!   (Settings ▸ Languages & Frameworks ▸ JavaScript Runtime, from the
//!   profile: [`set_project_runtime`]), whose Automatic is Deno for a
//!   `deno.json`/`deno.lock`, Bun for a `bun.lock`/`bunfig.toml`, else
//!   Node.
//! - **JavaScript File:** a script on the engine (`node f`, `bun run f`,
//!   `deno run -A f`; Node 23.6+ and the others run TypeScript as is).
//! - **Package Script:** a `package.json` script or `deno.json` task:
//!   `npm`/`pnpm`/`yarn run` by the lockfile on Node, `bun run`, `deno
//!   task`. Detected: each of them.
//! - **JavaScript Tests:** a file's tests, a `describe`'s or one test (the
//!   gutter's ▶), or all of them, with the runner the project uses
//!   (Automatic: the file's import, `bun:test`, `node:test` or `vitest`,
//!   else the package's dependencies, else Bun's or Node's own).
//!   - Jest and Vitest run their CLI on the engine with OxIDE's reporter,
//!     which streams `##oxide-test {json}` lines (`reporters/`);
//!   - `node:test` on Node uses OxIDE's `--test-reporter`; on Bun and Deno
//!     their own `test` command runs it, reporting JUnit XML on stdout
//!     (results when the run ends);
//!   - `bun:test` is `bun test`'s, JUnit too.
//!
//!   Tests are named `file::describe::test`, the file relative to the
//!   package.

use std::path::{Path, PathBuf};

use oxide_workbench::language::RunnableKind;
use oxide_workbench::profile::{DebugPlan, RunConfig};
use oxide_workbench::run_configs::{
    CWD, ConfigField, ConfigType, FieldKind, Values, folder, split_args,
};
use oxide_workbench::test_runner::{TestEvent, TestFormat, TestOutput};

/// A JavaScript engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Runtime {
    Node,
    Bun,
    Deno,
}

impl Runtime {
    fn program(self) -> &'static str {
        match self {
            Runtime::Node => "node",
            Runtime::Bun => "bun",
            Runtime::Deno => "deno",
        }
    }

    fn from_id(id: &str) -> Option<Runtime> {
        match id {
            "node" => Some(Runtime::Node),
            "bun" => Some(Runtime::Bun),
            "deno" => Some(Runtime::Deno),
            _ => None,
        }
    }
}

/// The project's engine (the profile's setting): `auto`, `node`, `bun` or
/// `deno`.
static PROJECT_RUNTIME: std::sync::RwLock<String> = std::sync::RwLock::new(String::new());

/// Set the project's engine (the profile, when its setting changes).
pub fn set_project_runtime(id: &str) {
    if let Ok(mut r) = PROJECT_RUNTIME.write() {
        *r = id.to_string();
    }
}

/// The engine for a configuration run in `dir`: its own choice, else the
/// project's, else (Automatic) the project's markers.
pub fn runtime_for(dir: &Path, choice: Option<&String>) -> Runtime {
    let project = PROJECT_RUNTIME
        .read()
        .map(|r| r.clone())
        .unwrap_or_default();
    choice
        .and_then(|c| Runtime::from_id(c))
        .or_else(|| Runtime::from_id(&project))
        .unwrap_or_else(|| detect_runtime(dir))
}

/// Automatic: Deno or Bun by their files at or above `dir`, else Node.
pub fn detect_runtime(dir: &Path) -> Runtime {
    for d in dir.ancestors() {
        let has = |f: &str| d.join(f).is_file();
        if has("deno.json") || has("deno.jsonc") || has("deno.lock") {
            return Runtime::Deno;
        }
        if has("bun.lock") || has("bun.lockb") || has("bunfig.toml") {
            return Runtime::Bun;
        }
        if has("package.json") {
            return Runtime::Node;
        }
    }
    Runtime::Node
}

/// The package a file belongs to: the nearest folder with `package.json`,
/// `deno.json` or `deno.jsonc`.
pub fn package_dir(file: &Path) -> Option<PathBuf> {
    file.ancestors().skip(1).find_map(|d| {
        ["package.json", "deno.json", "deno.jsonc"]
            .iter()
            .any(|f| d.join(f).is_file())
            .then(|| d.to_path_buf())
    })
}

/// A program (an engine, a package manager) where it's installed: the
/// project's `node_modules/.bin` (Deno and Bun come as npm packages too),
/// the usual folders, Bun's and Deno's own; else its bare name.
fn program(name: &str, dir: &Path) -> String {
    for d in dir.ancestors() {
        let p = d.join("node_modules/.bin").join(name);
        if p.is_file() {
            return p.to_string_lossy().into_owned();
        }
    }
    let mut dirs = oxide_workbench::agents::program_dirs();
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        dirs.extend(
            [".bun/bin", ".deno/bin", ".volta/bin"]
                .iter()
                .map(|d| home.join(d)),
        );
    }
    oxide_workbench::agents::find_program_in(&dirs, name)
        .map_or_else(|| name.to_string(), |p| p.to_string_lossy().into_owned())
}

/// A package's file at or above `dir` (`node_modules/jest/bin/jest.js`).
fn installed(dir: &Path, rel: &str) -> Option<PathBuf> {
    dir.ancestors()
        .map(|d| d.join("node_modules").join(rel))
        .find(|p| p.is_file())
}

/// A JavaScript program on an engine: `node f`, `bun f`, `deno run -A f`.
fn on(runtime: Runtime, dir: &Path, script: &Path, args: Vec<String>) -> (String, Vec<String>) {
    let mut out = match runtime {
        Runtime::Deno => vec!["run".to_string(), "-A".to_string()],
        _ => Vec::new(),
    };
    out.push(script.to_string_lossy().into_owned());
    out.extend(args);
    (program(runtime.program(), dir), out)
}

const RUNTIME_FIELD: &str = "runtime";

fn runtime_field() -> ConfigField {
    ConfigField {
        key: RUNTIME_FIELD,
        title: "Runtime",
        kind: FieldKind::Choice(vec![
            ("", "Project default"),
            ("auto", "Automatic"),
            ("node", "Node"),
            ("bun", "Bun"),
            ("deno", "Deno"),
        ]),
        default: "",
        placeholder: "",
        help: "The JavaScript engine: the project's (Settings ▸ Languages & Frameworks ▸ JavaScript Runtime), or one for this configuration",
    }
}

fn cwd_field() -> ConfigField {
    ConfigField {
        key: CWD,
        title: "Working directory",
        kind: FieldKind::Text,
        default: "",
        placeholder: "Project root",
        help: "",
    }
}

fn text(
    key: &'static str,
    title: &'static str,
    placeholder: &'static str,
    help: &'static str,
) -> ConfigField {
    ConfigField {
        key,
        title,
        kind: FieldKind::Text,
        default: "",
        placeholder,
        help,
    }
}

fn get<'a>(v: &'a Values, key: &str) -> &'a str {
    v.get(key).map_or("", |s| s.trim())
}

// ── JavaScript File ────────────────────────────────────────────────────

pub fn file_type(icon: Option<oxide_render::Icon>) -> ConfigType {
    ConfigType {
        id: "javascript-file",
        name: "JavaScript File",
        icon,
        fields: vec![
            runtime_field(),
            text("file", "File", "src/main.ts", "The script to run"),
            text("args", "Arguments", "", "The script's arguments"),
            cwd_field(),
        ],
        command: Box::new(|root, v| {
            let file = get(v, "file");
            if file.is_empty() {
                return Err("Name the file to run".into());
            }
            let cwd = folder(root, v.get(CWD));
            let runtime = runtime_for(&cwd, v.get(RUNTIME_FIELD));
            let script = cwd.join(file);
            let args = split_args(get(v, "args"));
            let (program, args) = match runtime {
                // `bun run` (not `bun f`): the same for TypeScript files.
                Runtime::Bun => {
                    let mut a = vec!["run".to_string(), script.to_string_lossy().into_owned()];
                    a.extend(args);
                    (program("bun", &cwd), a)
                }
                _ => on(runtime, &cwd, &script, args),
            };
            Ok(RunConfig {
                name: String::new(),
                program,
                args,
                cwd,
                env: Vec::new(),
                ..Default::default()
            })
        }),
        // js-debug (D-526): what it runs, debugged.
        debug: Some(Box::new(|root, v| {
            debug_plan((file_type(None).command)(root, v)?)
        })),
        runnables: None,
        upgrade: None,
        detect: None,
        tests: None,
        for_tests: None,
        test_id: None,
        build: None,
        destination: None,
        coverage: Some(Box::new(|root, v, report| {
            c8((file_type(None).command)(root, v)?, root, report)
        })),
    }
}

// ── Package Script ─────────────────────────────────────────────────────

/// Node's package manager for a project, by its lockfile.
fn package_manager(dir: &Path) -> &'static str {
    for d in dir.ancestors() {
        if d.join("pnpm-lock.yaml").is_file() {
            return "pnpm";
        }
        if d.join("yarn.lock").is_file() {
            return "yarn";
        }
        if d.join("package-lock.json").is_file() || d.join("package.json").is_file() {
            return "npm";
        }
    }
    "npm"
}

/// The command running script `name` with `args` on `runtime`.
pub fn script_command(
    runtime: Runtime,
    dir: &Path,
    name: &str,
    args: &[String],
) -> (String, Vec<String>) {
    let (prog, mut out): (String, Vec<String>) = match runtime {
        Runtime::Bun => (program("bun", dir), vec!["run".into(), name.into()]),
        Runtime::Deno => (program("deno", dir), vec!["task".into(), name.into()]),
        Runtime::Node => {
            let pm = package_manager(dir);
            let mut a = vec!["run".to_string(), name.to_string()];
            // npm passes arguments on after `--`; the others as they are.
            if pm == "npm" && !args.is_empty() {
                a.push("--".into());
            }
            (program(pm, dir), a)
        }
    };
    out.extend(args.iter().cloned());
    (prog, out)
}

pub fn script_type(icon: Option<oxide_render::Icon>) -> ConfigType {
    ConfigType {
        id: "package-script",
        name: "Package Script",
        icon,
        fields: vec![
            runtime_field(),
            text(
                "script",
                "Script",
                "dev",
                "A package.json script or deno.json task",
            ),
            text("args", "Arguments", "", "Passed on to the script"),
            cwd_field(),
        ],
        command: Box::new(|root, v| {
            let script = get(v, "script");
            if script.is_empty() {
                return Err("Name the script to run".into());
            }
            let cwd = folder(root, v.get(CWD));
            let runtime = runtime_for(&cwd, v.get(RUNTIME_FIELD));
            let (program, args) =
                script_command(runtime, &cwd, script, &split_args(get(v, "args")));
            Ok(RunConfig {
                name: String::new(),
                program,
                args,
                cwd,
                env: Vec::new(),
                ..Default::default()
            })
        }),
        // js-debug (D-526): what it runs, debugged.
        debug: Some(Box::new(|root, v| {
            debug_plan((script_type(None).command)(root, v)?)
        })),
        runnables: None,
        upgrade: None,
        detect: Some(detect_scripts),
        tests: None,
        for_tests: None,
        test_id: None,
        build: None,
        destination: None,
        coverage: Some(Box::new(|root, v, report| {
            c8((script_type(None).command)(root, v)?, root, report)
        })),
    }
}

/// The package's scripts and tasks, as configurations (`npm run dev`).
pub fn detect_scripts(root: &Path) -> Vec<(String, Values)> {
    let read = |f: &str| -> Option<serde_json::Value> {
        serde_json::from_str(&std::fs::read_to_string(root.join(f)).ok()?).ok()
    };
    let mut names: Vec<String> = Vec::new();
    if let Some(p) = read("package.json") {
        names.extend(
            p["scripts"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(k, _)| k.clone()),
        );
    }
    for f in ["deno.json", "deno.jsonc"] {
        if let Some(p) = read(f) {
            for (k, _) in p["tasks"].as_object().into_iter().flatten() {
                if !names.contains(k) {
                    names.push(k.clone());
                }
            }
        }
    }
    let runtime = runtime_for(root, None);
    names
        .into_iter()
        .map(|name| {
            let title = match runtime {
                Runtime::Bun => format!("bun run {name}"),
                Runtime::Deno => format!("deno task {name}"),
                Runtime::Node => format!("{} run {name}", package_manager(root)),
            };
            (
                title,
                Values::from([
                    ("script".to_string(), name),
                    (RUNTIME_FIELD.to_string(), String::new()),
                    (CWD.to_string(), String::new()),
                ]),
            )
        })
        .collect()
}

// ── JavaScript Tests ───────────────────────────────────────────────────

/// A test runner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Runner {
    Jest,
    Vitest,
    NodeTest,
    BunTest,
}

impl Runner {
    fn from_id(id: &str) -> Option<Runner> {
        match id {
            "jest" => Some(Runner::Jest),
            "vitest" => Some(Runner::Vitest),
            "node" => Some(Runner::NodeTest),
            "bun" => Some(Runner::BunTest),
            _ => None,
        }
    }
}

/// Automatic: the file's import says, else the package's dependencies,
/// else the engine's own runner.
pub fn detect_runner(dir: &Path, file_text: Option<&str>, runtime: Runtime) -> Runner {
    if let Some(t) = file_text {
        let imports = |m: &str| t.contains(&format!("\"{m}\"")) || t.contains(&format!("'{m}'"));
        if imports("bun:test") {
            return Runner::BunTest;
        }
        if imports("node:test") {
            return Runner::NodeTest;
        }
        if imports("vitest") {
            return Runner::Vitest;
        }
        if imports("@jest/globals") {
            return Runner::Jest;
        }
    }
    for d in dir.ancestors() {
        let Ok(text) = std::fs::read_to_string(d.join("package.json")) else {
            continue;
        };
        let p: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        let has = |name: &str| {
            ["dependencies", "devDependencies"]
                .iter()
                .any(|k| p[k].get(name).is_some())
        };
        if has("vitest") {
            return Runner::Vitest;
        }
        if has("jest") {
            return Runner::Jest;
        }
        break;
    }
    match runtime {
        Runtime::Bun => Runner::BunTest,
        _ => Runner::NodeTest,
    }
}

/// Escape regex syntax.
fn escape(s: &str) -> String {
    s.chars().fold(String::new(), |mut o, c| {
        if "\\.+*?()|[]{}^$/".contains(c) {
            o.push('\\');
        }
        o.push(c);
        o
    })
}

/// A test's (or a `describe`'s) path, as the configuration keeps it:
/// `describe > test`.
const SEP: &str = " > ";

/// The name pattern for tests `paths` (each `a > b`), for runners that
/// match the full name with spaces (Jest, Vitest, Bun): exactly that test,
/// or everything under that `describe`.
fn full_pattern(paths: &[String]) -> String {
    let alts: Vec<String> = paths
        .iter()
        .map(|p| escape(&p.split(SEP).collect::<Vec<_>>().join(" ")))
        .collect();
    let body = if alts.len() == 1 {
        alts[0].clone()
    } else {
        format!("(?:{})", alts.join("|"))
    };
    format!("^{body}(?: |$)")
}

/// `node --test-name-pattern` and Deno's `--filter` match a test's own
/// name: the last part of each path.
fn leaf_pattern(paths: &[String]) -> String {
    let alts: Vec<String> = paths
        .iter()
        .map(|p| escape(p.rsplit(SEP).next().unwrap_or(p)))
        .collect();
    format!("^(?:{})$", alts.join("|"))
}

/// Where OxIDE's reporters are written for runners to load: a folder of
/// the temporary directory, by version, written once.
fn reporter(name: &str, source: &str) -> Result<PathBuf, String> {
    let dir = std::env::temp_dir().join(format!("oxide-js-reporters-{}", hash(source)));
    let path = dir.join(name);
    if std::fs::read_to_string(&path).ok().as_deref() != Some(source) {
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        std::fs::write(&path, source).map_err(|e| e.to_string())?;
    }
    Ok(path)
}

fn hash(s: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

const JEST_REPORTER: &str = include_str!("reporters/jest.cjs");
const VITEST_REPORTER: &str = include_str!("reporters/vitest.mjs");
const NODE_REPORTER: &str = include_str!("reporters/node-test.mjs");

/// The tests command: the runner on the engine, for `target` (a file or
/// folder, or everything) and tests `paths` (none: all).
pub fn test_command(
    runner: Runner,
    runtime: Runtime,
    dir: &Path,
    target: &str,
    paths: &[String],
    extra: Vec<String>,
) -> Result<(String, Vec<String>), String> {
    let target: Vec<String> = (!target.is_empty())
        .then(|| target.to_string())
        .into_iter()
        .collect();
    let junit = |args: &mut Vec<String>, runtime: Runtime| match runtime {
        Runtime::Deno => {
            args.extend(["--reporter=junit".into(), "--junit-path=/dev/stdout".into()])
        }
        _ => args.extend([
            "--reporter=junit".into(),
            "--reporter-outfile=/dev/stdout".into(),
        ]),
    };
    Ok(match runner {
        Runner::Jest => {
            let bin = installed(dir, "jest/bin/jest.js")
                .ok_or("Jest isn't installed in this project (npm i -D jest)")?;
            let mut args = target;
            if !paths.is_empty() {
                args.extend(["-t".into(), full_pattern(paths)]);
            }
            args.extend(extra);
            // Last: `--reporters` takes every value after it.
            args.push("--reporters=default".into());
            args.push(format!(
                "--reporters={}",
                reporter("jest.cjs", JEST_REPORTER)?.display()
            ));
            on(runtime, dir, &bin, args)
        }
        Runner::Vitest => {
            let bin = installed(dir, "vitest/vitest.mjs")
                .ok_or("Vitest isn't installed in this project (npm i -D vitest)")?;
            let mut args = vec!["run".to_string()];
            args.extend(target);
            if !paths.is_empty() {
                args.extend(["-t".into(), full_pattern(paths)]);
            }
            args.push("--reporter=default".into());
            args.push(format!(
                "--reporter={}",
                reporter("vitest.mjs", VITEST_REPORTER)?.display()
            ));
            args.extend(extra);
            on(runtime, dir, &bin, args)
        }
        Runner::NodeTest => match runtime {
            Runtime::Node => {
                let mut args = vec![
                    "--test".to_string(),
                    "--test-reporter=spec".into(),
                    "--test-reporter-destination=stderr".into(),
                    format!(
                        "--test-reporter={}",
                        reporter("node-test.mjs", NODE_REPORTER)?.display()
                    ),
                    "--test-reporter-destination=stdout".into(),
                ];
                if !paths.is_empty() {
                    args.push(format!("--test-name-pattern={}", leaf_pattern(paths)));
                }
                args.extend(extra);
                args.extend(target);
                (program("node", dir), args)
            }
            Runtime::Bun => {
                let mut args = vec!["test".to_string()];
                args.extend(target);
                if !paths.is_empty() {
                    args.extend(["-t".into(), full_pattern(paths)]);
                }
                junit(&mut args, Runtime::Bun);
                args.extend(extra);
                (program("bun", dir), args)
            }
            Runtime::Deno => {
                let mut args = vec!["test".to_string(), "-A".into()];
                if !paths.is_empty() {
                    args.push(format!("--filter={}", leaf_pattern(paths)));
                }
                junit(&mut args, Runtime::Deno);
                args.extend(extra);
                args.extend(target);
                (program("deno", dir), args)
            }
        },
        // Bun's runner, whatever the engine.
        Runner::BunTest => {
            let mut args = vec!["test".to_string()];
            args.extend(target);
            if !paths.is_empty() {
                args.extend(["-t".into(), full_pattern(paths)]);
            }
            junit(&mut args, Runtime::Bun);
            args.extend(extra);
            (program("bun", dir), args)
        }
    })
}

/// A program run under c8 (S25: a file or a package script with
/// coverage): Node's own coverage of it and the processes it starts,
/// written as LCOV into the `report` folder. c8 from the project.
fn c8(c: RunConfig, root: &Path, report: &Path) -> Result<RunConfig, String> {
    let engine = Path::new(&c.program)
        .file_name()
        .map_or(String::new(), |n| n.to_string_lossy().into_owned());
    if engine.starts_with("bun") || engine.starts_with("deno") {
        return Err("Run with Coverage measures Node: run it on Node, or run its tests".into());
    }
    let bin = installed(&c.cwd, "c8/bin/c8.js")
        .or_else(|| installed(root, "c8/bin/c8.js"))
        .ok_or("Run with Coverage of a program needs c8 in the project (npm i -D c8)")?;
    let mut args = vec![
        bin.display().to_string(),
        "--reporter=lcovonly".into(),
        format!("--report-dir={}", report.display()),
        c.program.clone(),
    ];
    args.extend(c.args);
    Ok(RunConfig {
        program: program("node", &c.cwd),
        args,
        ..c
    })
}

/// A tests run made to write an LCOV report at `report` (a file, or for
/// runners that write a folder, that folder), by the runner's own means.
pub fn with_coverage(
    mut c: RunConfig,
    runner: Runner,
    runtime: Runtime,
    dir: &Path,
    report: &Path,
) -> Result<RunConfig, String> {
    let r = report.display().to_string();
    match (runner, runtime) {
        (Runner::Jest, _) => {
            // Before `--reporters`, which takes all after it.
            let at = c
                .args
                .iter()
                .position(|a| a.starts_with("--reporters"))
                .unwrap_or(c.args.len());
            let add = [
                "--coverage".to_string(),
                "--coverageReporters=lcovonly".into(),
                format!("--coverageDirectory={r}"),
            ];
            c.args.splice(at..at, add);
        }
        (Runner::Vitest, _) => {
            if installed(dir, "@vitest/coverage-v8/package.json").is_none()
                && installed(dir, "@vitest/coverage-istanbul/package.json").is_none()
            {
                return Err("Vitest's coverage needs @vitest/coverage-v8 in the project (npm i -D @vitest/coverage-v8)".into());
            }
            c.args.extend([
                "--coverage.enabled=true".to_string(),
                "--coverage.reporter=lcovonly".into(),
                format!("--coverage.reportsDirectory={r}"),
            ]);
        }
        (Runner::NodeTest, Runtime::Node) => {
            let at = c
                .args
                .iter()
                .position(|a| a == "--test")
                .map_or(0, |i| i + 1);
            let add = [
                "--experimental-test-coverage".to_string(),
                "--test-reporter=lcov".into(),
                format!("--test-reporter-destination={r}"),
            ];
            c.args.splice(at..at, add);
        }
        (Runner::BunTest, _) | (Runner::NodeTest, Runtime::Bun) => {
            let at = c.args.iter().position(|a| a == "test").map_or(0, |i| i + 1);
            let add = [
                "--coverage".to_string(),
                "--coverage-reporter=lcov".into(),
                format!("--coverage-dir={r}"),
            ];
            c.args.splice(at..at, add);
        }
        (Runner::NodeTest, Runtime::Deno) => {
            return Err("Run with Coverage doesn't measure Deno's tests yet".into());
        }
    }
    Ok(c)
}

const RUNNER_FIELD: &str = "runner";
/// node:test's TypeScript loader (S19, IntelliJ's Node.js Test Runner).
const LOADER_FIELD: &str = "loader";

/// Node's arguments for the loader chosen, for tests in `target`:
/// Automatic strips types for a TypeScript target (Node's own), none for
/// JavaScript.
fn loader_args(loader: &str, target: &str) -> Vec<String> {
    let ts = [".ts", ".mts", ".cts", ".tsx"]
        .iter()
        .any(|e| target.ends_with(e))
        || (target.is_empty() || !target.contains('.'));
    match loader {
        "none" => Vec::new(),
        "strip" => vec!["--experimental-strip-types".into()],
        "tsx" => vec!["--import".into(), "tsx".into()],
        "ts-node" => vec!["--import".into(), "ts-node/register".into()],
        // Automatic: a TypeScript file (or a folder) stripped by Node.
        _ if ts && !target.ends_with(".js") => vec!["--experimental-strip-types".into()],
        _ => Vec::new(),
    }
}

pub fn tests_type(icon: Option<oxide_render::Icon>) -> ConfigType {
    ConfigType {
        id: "javascript-tests",
        name: "JavaScript Tests",
        icon,
        fields: vec![
            ConfigField {
                key: RUNNER_FIELD,
                title: "Test runner",
                kind: FieldKind::Choice(vec![
                    ("auto", "Automatic"),
                    ("jest", "Jest"),
                    ("vitest", "Vitest"),
                    ("node", "node:test"),
                    ("bun", "bun:test"),
                ]),
                default: "auto",
                placeholder: "",
                help: "Automatic: the file's import (bun:test, node:test, vitest), else the package's dependencies (Vitest, Jest), else the engine's own",
            },
            runtime_field(),
            ConfigField {
                key: LOADER_FIELD,
                title: "TypeScript loader",
                kind: FieldKind::Choice(vec![
                    ("auto", "Automatic"),
                    ("none", "None (JavaScript)"),
                    ("strip", "Node's type stripping"),
                    ("tsx", "tsx"),
                    ("ts-node", "ts-node"),
                ]),
                default: "auto",
                placeholder: "",
                help: "How node:test on Node runs TypeScript: Node's own type stripping (--experimental-strip-types; Automatic for TypeScript tests), or a loader installed in the project (--import tsx, --import ts-node/register).",
            },
            text(
                "target",
                "Tests",
                "src/math.test.ts",
                "A test file or folder; empty: all of them",
            ),
            text(
                "tests",
                "Test",
                "",
                "describe > test, or a describe for all of its tests; empty: every test in Tests",
            ),
            text("args", "Arguments", "", "Passed on to the runner"),
            cwd_field(),
        ],
        command: Box::new(|root, v| {
            let cwd = folder(root, v.get(CWD));
            let runtime = runtime_for(&cwd, v.get(RUNTIME_FIELD));
            let target = get(v, "target");
            let text = (!target.is_empty())
                .then(|| std::fs::read_to_string(cwd.join(target)).ok())
                .flatten();
            let runner = Runner::from_id(get(v, RUNNER_FIELD))
                .unwrap_or_else(|| detect_runner(&cwd, text.as_deref(), runtime));
            let paths: Vec<String> = get(v, "tests")
                .split('\n')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect();
            // node:test's TypeScript loader (S19), before its arguments.
            let mut extra = split_args(get(v, "args"));
            if runner == Runner::NodeTest && runtime == Runtime::Node {
                let mut l = loader_args(get(v, LOADER_FIELD), target);
                l.append(&mut extra);
                extra = l;
            }
            let (program, args) = test_command(runner, runtime, &cwd, target, &paths, extra)?;
            Ok(RunConfig {
                name: String::new(),
                program,
                args,
                cwd,
                env: vec![("FORCE_COLOR".into(), "0".into())],
                ..Default::default()
            })
        }),
        // js-debug (D-526): what it runs, debugged.
        debug: Some(Box::new(|root, v| {
            debug_plan((tests_type(None).command)(root, v)?)
        })),
        // Run with Coverage (S25): the runner's own LCOV report.
        coverage: Some(Box::new(|root, v, report| {
            let c = (tests_type(None).command)(root, v)?;
            let cwd = folder(root, v.get(CWD));
            let runtime = runtime_for(&cwd, v.get(RUNTIME_FIELD));
            let target = get(v, "target");
            let text = (!target.is_empty())
                .then(|| std::fs::read_to_string(cwd.join(target)).ok())
                .flatten();
            let runner = Runner::from_id(get(v, RUNNER_FIELD))
                .unwrap_or_else(|| detect_runner(&cwd, text.as_deref(), runtime));
            with_coverage(c, runner, runtime, &cwd, report)
        })),
        runnables: Some((
            "typescript",
            Box::new(|file, r| {
                let dir = package_dir(file)?;
                let rel = file.strip_prefix(&dir).ok()?.to_string_lossy().into_owned();
                let (name, tests) = match &r.kind {
                    RunnableKind::Test { path } | RunnableKind::TestGroup { path } => {
                        (path.join(SEP), path.join(SEP))
                    }
                    RunnableKind::Main
                    | RunnableKind::Command { .. }
                    | RunnableKind::Entry { .. } => return None,
                };
                Some((
                    name,
                    Values::from([
                        (RUNNER_FIELD.to_string(), "auto".to_string()),
                        (RUNTIME_FIELD.to_string(), String::new()),
                        ("target".to_string(), rel),
                        ("tests".to_string(), tests),
                        ("args".to_string(), String::new()),
                        (CWD.to_string(), dir.to_string_lossy().into_owned()),
                    ]),
                ))
            }),
        )),
        upgrade: None,
        detect: None,
        tests: Some(|_| Some(js_tests as TestFormat)),
        for_tests: Some(|v, tests| {
            // `file::a::b` names: their files, and their paths.
            let mut files: Vec<String> = Vec::new();
            let mut paths: Vec<String> = Vec::new();
            for t in tests {
                let mut parts = t.split("::");
                let file = parts.next().unwrap_or("").to_string();
                let path: Vec<&str> = parts.collect();
                if !files.contains(&file) {
                    files.push(file);
                }
                if !path.is_empty() {
                    paths.push(path.join(SEP));
                }
            }
            let mut out = v.clone();
            let target = if files.len() == 1 {
                files[0].clone()
            } else {
                String::new()
            };
            out.insert("target".into(), target);
            out.insert("tests".into(), paths.join("\n"));
            out
        }),
        test_id: Some(|file, r| {
            let dir = package_dir(file)?;
            let rel = file.strip_prefix(&dir).ok()?.to_string_lossy().into_owned();
            match &r.kind {
                RunnableKind::Test { path } | RunnableKind::TestGroup { path } => Some(
                    std::iter::once(rel)
                        .chain(path.iter().cloned())
                        .collect::<Vec<_>>()
                        .join("::"),
                ),
                RunnableKind::Main | RunnableKind::Command { .. } | RunnableKind::Entry { .. } => {
                    None
                }
            }
        }),
        build: None,
        destination: None,
    }
}

// ── Debugging (D-526) ──────────────────────────────────────────────────

/// js-debug (Microsoft's JavaScript debugger, MIT; what VS Code runs), its
/// standalone DAP server, downloaded once (D-525).
pub fn js_debug_download() -> oxide_workbench::language::ServerDownload {
    oxide_workbench::language::ServerDownload {
        what: "js-debug 1.140.1",
        folder: "js-debug-1.140.1",
        files: vec![oxide_workbench::language::DownloadFile {
            os: "any",
            arch: "any",
            url: "https://github.com/microsoft/vscode-js-debug/releases/download/v1.140.1/js-debug-dap-v1.140.1.tar.gz",
            checksum: "c72fab31bcbfdce6ad1f42adfd28eff8d4681dd3b03b5e2e6f9e72e6f9927faf",
            bytes: 1_249_566,
        }],
        prune: Vec::new(),
    }
}

/// The HTML page in the project that loads the script `cx.path` (S19):
/// a `<script src>` (or `type="module"`'s) naming it, relative to the
/// page or to the project's folder (`/js/app.js`); the nearest page
/// first.
pub fn page_of_script(cx: &oxide_workbench::language::CommandCx) -> Result<PathBuf, String> {
    let script = cx.path;
    let name = script
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or("No file")?;
    let mut pages = Vec::new();
    let mut stack = vec![cx.root.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            let n = e.file_name().to_string_lossy().into_owned();
            if n.starts_with('.') || n == "node_modules" || n == "target" {
                continue;
            }
            if p.is_dir() {
                stack.push(p);
            } else if n.ends_with(".html") || n.ends_with(".htm") {
                pages.push(p);
            }
        }
    }
    // Nearest first: the script's folder's pages before others.
    pages.sort_by_key(|p| {
        let common = p
            .components()
            .zip(script.components())
            .take_while(|(a, b)| a == b)
            .count();
        (std::cmp::Reverse(common), p.clone())
    });
    for page in pages {
        let Ok(html) = std::fs::read_to_string(&page) else {
            continue;
        };
        let dir = page.parent().unwrap_or(cx.root);
        for (i, _) in html.match_indices("src=") {
            let rest = &html[i + 4..];
            let quote = rest.chars().next().unwrap_or(' ');
            let src = if quote == '"' || quote == '\'' {
                rest[1..].split(quote).next().unwrap_or("")
            } else {
                rest.split([' ', '>']).next().unwrap_or("")
            };
            let src = src.split(['?', '#']).next().unwrap_or(src);
            if !src.ends_with(name.as_str()) {
                continue;
            }
            let target = match src.strip_prefix('/') {
                Some(r) => cx.root.join(r),
                None => dir.join(src),
            };
            let same = |a: &Path, b: &Path| {
                a.canonicalize()
                    .ok()
                    .zip(b.canonicalize().ok())
                    .is_some_and(|(x, y)| x == y)
            };
            if same(&target, script) {
                return Ok(page);
            }
        }
    }
    Err(format!("No HTML page in the project loads {name}"))
}

/// The JavaScript debugger's page (S19, IntelliJ's Debugger ▸
/// JavaScript): files stepping passes over, source maps, smart stepping.
pub const DEBUGGER_PAGE: &str = "Build, Execution, Deployment/Debugger/JavaScript";

pub fn debugger_settings() -> Vec<oxide_workbench::settings::SettingDef> {
    use oxide_workbench::settings::SettingDef;
    vec![
        SettingDef::bool(
            "typescript.debugger.skip_node_internals",
            "Do not step into Node.js internals",
            DEBUGGER_PAGE,
            true,
        ),
        SettingDef::text(
            "typescript.debugger.skip_files",
            "Do not step into these files",
            DEBUGGER_PAGE,
            "",
        )
        .help("Globs separated by semicolons (`**/node_modules/**; **/vendor/*.js`): stepping into a function in them steps over it instead, and they're left out of the stack.")
        .per_project(),
        SettingDef::bool(
            "typescript.debugger.source_maps",
            "Use source maps",
            DEBUGGER_PAGE,
            true,
        )
        .help("Breakpoints and stepping follow the source maps the build writes, so TypeScript and bundled code are debugged as written."),
        SettingDef::bool(
            "typescript.debugger.smart_step",
            "Smart step into",
            DEBUGGER_PAGE,
            true,
        )
        .help("Code that source maps don't cover (a compiler's helpers) is stepped through without stopping."),
    ]
}

/// js-debug's launch arguments from the page's settings (S19).
pub fn debugger_launch(s: &oxide_workbench::settings::Settings) -> serde_json::Value {
    let mut skip: Vec<String> = Vec::new();
    if s.bool("typescript.debugger.skip_node_internals") {
        skip.push("<node_internals>/**".into());
    }
    skip.extend(
        s.text("typescript.debugger.skip_files")
            .split([';', ','])
            .map(str::trim)
            .filter(|g| !g.is_empty())
            .map(str::to_string),
    );
    serde_json::json!({
        "skipFiles": skip,
        "sourceMaps": s.bool("typescript.debugger.source_maps"),
        "smartStep": s.bool("typescript.debugger.smart_step"),
    })
}

/// Debugging a command: js-debug's server on Node, launching the same
/// command (`runtimeExecutable`, `runtimeArgs`) in the same folder and
/// environment. Its bootloader (in `NODE_OPTIONS`) attaches to every Node
/// process the command starts, a package manager's script or a test
/// runner's workers included, each a session of its own (DAP's
/// `startDebugging`). Node only: js-debug doesn't debug Bun or Deno.
fn debug_plan(c: RunConfig) -> Result<DebugPlan, String> {
    let engine = Path::new(&c.program)
        .file_name()
        .map_or(String::new(), |n| n.to_string_lossy().into_owned());
    if engine.starts_with("bun") || engine.starts_with("deno") {
        return Err("Debugging runs on Node: js-debug doesn't debug Bun or Deno".into());
    }
    let d = js_debug_download();
    let server = d
        .dir()
        .ok_or("There's no data folder to keep js-debug in")?
        .join("src/dapDebugServer.js");
    let env: serde_json::Map<String, serde_json::Value> = c
        .env
        .iter()
        .map(|(k, v)| (k.clone(), v.clone().into()))
        .collect();
    let launch = serde_json::json!({
        "type": "pwa-node",
        "request": "launch",
        "name": engine,
        "runtimeExecutable": c.program,
        "runtimeArgs": c.args,
        "cwd": c.cwd,
        "env": env,
        "console": "internalConsole",
        "outputCapture": "std",
        "autoAttachChildProcesses": true,
    });
    Ok(DebugPlan {
        name: String::new(),
        language: "typescript",
        build: None,
        waits: None,
        hosted_by: None,
        reload: None,
        adapter: Some((
            program("node", &c.cwd),
            vec![
                server.to_string_lossy().into_owned(),
                "0".into(),
                "127.0.0.1".into(),
            ],
        )),
        download: Some(d),
        launch: Box::new(move |_| Ok(launch)),
    })
}

// ── Reading test output ────────────────────────────────────────────────

/// Reads OxIDE's reporters' `##oxide-test` lines, and JUnit XML (Bun's and
/// Deno's runners).
#[derive(Default)]
struct JsTests {
    /// JUnit: the open `testsuite`s (file-level ones as `None`), the
    /// current file, and the test being read with its failure so far.
    suites: Vec<Option<String>>,
    file: String,
    /// The last real file seen (Deno files `describe`s' tests under a
    /// pseudo-file of its own).
    last_file: String,
    case: Option<Case>,
    in_failure: bool,
}

struct Case {
    name: String,
    secs: Option<f64>,
    failure: Option<String>,
    skipped: bool,
}

fn js_tests() -> Box<dyn TestOutput> {
    Box::new(JsTests::default())
}

/// `file::a::b` from a file and a path.
fn test_name(file: &str, path: &[String]) -> String {
    std::iter::once(file.trim_start_matches("./").to_string())
        .chain(path.iter().cloned())
        .collect::<Vec<_>>()
        .join("::")
}

/// An XML attribute's value, unescaped.
fn attr(tag: &str, name: &str) -> Option<String> {
    let key = format!(" {name}=\"");
    let start = tag.find(&key)? + key.len();
    let end = tag[start..].find('"')? + start;
    Some(unescape(&tag[start..end]))
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest.find(';') else { break };
        let entity = &rest[1..end];
        let c = match entity {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            e if e.starts_with("#x") => u32::from_str_radix(&e[2..], 16)
                .ok()
                .and_then(char::from_u32),
            e if e.starts_with('#') => e[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match c {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

impl JsTests {
    fn reporter_line(&mut self, json: &str) -> Option<Vec<TestEvent>> {
        let v: serde_json::Value = serde_json::from_str(json).ok()?;
        let path: Vec<String> = v["path"]
            .as_array()?
            .iter()
            .filter_map(|p| p.as_str().map(str::to_string))
            .collect();
        let name = test_name(v["file"].as_str().unwrap_or(""), &path);
        let secs = v["duration"].as_f64().map(|ms| ms / 1000.0);
        let output = v["message"].as_str().unwrap_or("").to_string();
        Some(vec![match v["event"].as_str()? {
            "started" => TestEvent::Started(name),
            "passed" => TestEvent::Passed { name, secs, output },
            "failed" => TestEvent::Failed { name, secs, output },
            _ => TestEvent::Ignored(name),
        }])
    }

    /// The test just closed, as an event.
    fn close_case(&mut self) -> Option<TestEvent> {
        let c = self.case.take()?;
        self.in_failure = false;
        let mut path: Vec<String> = self.suites.iter().flatten().cloned().collect();
        // Deno names a `describe`'s tests `describe > test`.
        path.extend(c.name.split(" > ").map(str::to_string));
        let name = test_name(&self.file, &path);
        Some(if c.skipped {
            TestEvent::Ignored(name)
        } else if let Some(output) = c.failure {
            TestEvent::Failed {
                name,
                secs: c.secs,
                output,
            }
        } else {
            TestEvent::Passed {
                name,
                secs: c.secs,
                output: String::new(),
            }
        })
    }

    fn junit_line(&mut self, line: &str) -> Option<Vec<TestEvent>> {
        let t = line.trim();
        if self.in_failure {
            if let Some(case) = &mut self.case
                && let Some(f) = &mut case.failure
            {
                let (text, done) = match t.find("</failure>") {
                    Some(i) => (&line[..line.find("</failure>").unwrap_or(i)], true),
                    None => (line, false),
                };
                f.push('\n');
                f.push_str(&unescape(text));
                if done {
                    self.in_failure = false;
                }
            }
            return Some(Vec::new());
        }
        if t.starts_with("<?xml") || t.starts_with("<testsuites") || t == "</testsuites>" {
            return Some(Vec::new());
        }
        if t.starts_with("<testsuite ") || t.starts_with("<testsuite>") {
            let name = attr(t, "name").unwrap_or_default();
            let file = attr(t, "file");
            // A file's suite (Bun: `file` = its name; Deno: a path; Deno's
            // `ext:` pseudo-file keeps the last real one).
            let is_file = file.as_deref() == Some(name.as_str())
                || (file.is_none() && (name.contains('/') || name.contains('.')));
            if is_file {
                if name.starts_with("ext:") {
                    self.file = self.last_file.clone();
                } else {
                    self.file = name.trim_start_matches("./").to_string();
                    self.last_file = self.file.clone();
                }
                self.suites.push(None);
            } else {
                self.suites.push(Some(name));
            }
            return Some(Vec::new());
        }
        if t == "</testsuite>" {
            self.suites.pop();
            return Some(Vec::new());
        }
        if t.starts_with("<testcase ") {
            let mut events: Vec<TestEvent> = self.close_case().into_iter().collect();
            self.case = Some(Case {
                name: attr(t, "name").unwrap_or_default(),
                secs: attr(t, "time").and_then(|s| s.parse().ok()),
                failure: None,
                skipped: false,
            });
            if t.ends_with("/>") {
                events.extend(self.close_case());
            }
            return Some(events);
        }
        if t == "</testcase>" {
            return Some(self.close_case().into_iter().collect());
        }
        if t.starts_with("<skipped") {
            if let Some(c) = &mut self.case {
                c.skipped = true;
            }
            return Some(Vec::new());
        }
        if t.starts_with("<failure") || t.starts_with("<error") {
            if let Some(c) = &mut self.case {
                let body_start = t.find('>').map_or(t.len(), |i| i + 1);
                let body = &t[body_start..];
                let message = attr(t, "message").unwrap_or_default();
                let (text, done) = match body.find("</failure>").or_else(|| body.find("</error>")) {
                    Some(i) => (&body[..i], true),
                    None => (body, t.ends_with("/>")),
                };
                let text = unescape(text);
                c.failure = Some(if text.trim().is_empty() {
                    message
                } else {
                    text
                });
                self.in_failure = !done;
            }
            return Some(Vec::new());
        }
        None
    }
}

impl TestOutput for JsTests {
    fn line(&mut self, line: &str) -> Option<Vec<TestEvent>> {
        if let Some(json) = line.trim().strip_prefix("##oxide-test ") {
            return self.reporter_line(json);
        }
        // Reporters start their lines on a fresh line: what's left before
        // is the program's.
        if line.trim().is_empty() {
            return None;
        }
        self.junit_line(line)
    }
}

/// Where the ▶ goes: test files' `describe`/`it`/`test` calls (see
/// [`crate::runnables`]).
pub fn is_test_file(path: &Path, text: &str) -> bool {
    let name = path
        .file_name()
        .map_or(String::new(), |n| n.to_string_lossy().into_owned());
    let in_tests = path.components().any(|c| {
        matches!(
            c.as_os_str().to_str(),
            Some("__tests__" | "test" | "tests" | "spec")
        )
    });
    name.contains(".test.")
        || name.contains(".spec.")
        || in_tests
        || ["bun:test", "node:test", "vitest", "@jest/globals"]
            .iter()
            .any(|m| text.contains(&format!("\"{m}\"")) || text.contains(&format!("'{m}'")))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// node:test's loader (S19): Automatic by the target's language,
    /// or the one chosen.
    #[test]
    fn node_test_loaders() {
        assert_eq!(
            loader_args("auto", "src/a.test.ts"),
            ["--experimental-strip-types"]
        );
        assert!(loader_args("auto", "src/a.test.js").is_empty());
        assert_eq!(loader_args("tsx", "src/a.test.ts"), ["--import", "tsx"]);
        assert_eq!(loader_args("ts-node", ""), ["--import", "ts-node/register"]);
        assert!(loader_args("none", "a.ts").is_empty());
    }

    /// A script's page (S19): the HTML page that loads it, by a path
    /// relative to the page or to the project; none for one no page loads.
    #[test]
    fn a_scripts_page_is_found() {
        let dir = std::env::temp_dir().join(format!("oxide-script-page-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("site/js")).unwrap();
        std::fs::write(
            dir.join("site/index.html"),
            "<script type=\"module\" src=\"js/app.js?v=2\"></script>",
        )
        .unwrap();
        std::fs::write(
            dir.join("other.html"),
            "<script src=\"/site/js/lib.js\"></script>",
        )
        .unwrap();
        for f in ["site/js/app.js", "site/js/lib.js", "site/js/alone.js"] {
            std::fs::write(dir.join(f), "").unwrap();
        }
        let settings = oxide_workbench::settings::Settings::default();
        let find = |f: &str| {
            let path = dir.join(f);
            let cx = oxide_workbench::language::CommandCx {
                path: &path,
                root: &dir,
                text: "",
                selection: 0..0,
                clipboard: None,
                settings: &settings,
            };
            page_of_script(&cx)
        };
        assert_eq!(find("site/js/app.js").unwrap(), dir.join("site/index.html"));
        assert_eq!(find("site/js/lib.js").unwrap(), dir.join("other.html"));
        assert!(find("site/js/alone.js").unwrap_err().contains("alone.js"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn feed(lines: &str) -> Vec<TestEvent> {
        let mut r = JsTests::default();
        lines.lines().filter_map(|l| r.line(l)).flatten().collect()
    }

    fn names(events: &[TestEvent]) -> Vec<String> {
        events
            .iter()
            .map(|e| match e {
                TestEvent::Started(n) => format!("start {n}"),
                TestEvent::Passed { name, .. } => format!("pass {name}"),
                TestEvent::Failed { name, .. } => format!("fail {name}"),
                TestEvent::Ignored(n) => format!("skip {n}"),
                TestEvent::SuiteStarted(n) => format!("suite {n}"),
                TestEvent::Output(t) => format!("output {t}"),
            })
            .collect()
    }

    /// OxIDE's reporters' lines (Jest's, Vitest's, node:test's, as they
    /// print them), other output left alone.
    /// js-debug's launch (D-526): the command as it runs, on its server
    /// from the download; Bun and Deno refused.
    #[test]
    fn debugging_launches_the_command_under_js_debug() {
        let c = RunConfig {
            name: String::new(),
            program: "/p/node_modules/.bin/vitest".into(),
            args: vec!["run".into(), "src/a.test.ts".into()],
            cwd: PathBuf::from("/p"),
            env: vec![("FORCE_COLOR".into(), "0".into())],
            ..Default::default()
        };
        let plan = debug_plan(c).unwrap();
        assert_eq!(plan.language, "typescript");
        assert_eq!(plan.download.as_ref().unwrap().folder, "js-debug-1.140.1");
        let (_, args) = plan.adapter.clone().unwrap();
        assert!(args[0].ends_with("src/dapDebugServer.js"));
        assert_eq!(args[1..], ["0", "127.0.0.1"]);
        let l = (plan.launch)("").unwrap();
        assert_eq!(l["type"], "pwa-node");
        assert_eq!(l["runtimeExecutable"], "/p/node_modules/.bin/vitest");
        assert_eq!(
            l["runtimeArgs"],
            serde_json::json!(["run", "src/a.test.ts"])
        );
        assert_eq!(l["env"]["FORCE_COLOR"], "0");
        assert_eq!(l["autoAttachChildProcesses"], true);
        let bun = RunConfig {
            name: String::new(),
            program: "bun".into(),
            args: vec!["test".into()],
            cwd: PathBuf::from("/p"),
            env: Vec::new(),
            ..Default::default()
        };
        assert!(debug_plan(bun).is_err());
    }

    #[test]
    fn reporter_lines_are_events() {
        let out = r#"
##oxide-test {"event":"started","file":"test/math.test.js","path":["add","adds"]}
some output
##oxide-test {"event":"passed","file":"test/math.test.js","path":["add","adds"],"duration":2}
##oxide-test {"event":"failed","file":"test/math.test.js","path":["add","fails"],"duration":6,"message":"Error: expected"}
##oxide-test {"event":"skipped","file":"test/math.test.js","path":["add","skipped"]}
"#;
        let mut r = JsTests::default();
        assert_eq!(r.line("some output"), None, "the program's");
        let e = feed(out);
        assert_eq!(
            names(&e),
            [
                "start test/math.test.js::add::adds",
                "pass test/math.test.js::add::adds",
                "fail test/math.test.js::add::fails",
                "skip test/math.test.js::add::skipped"
            ]
        );
        assert!(
            matches!(&e[1], TestEvent::Passed { secs: Some(s), .. } if (*s - 0.002).abs() < 1e-9)
        );
        assert!(matches!(&e[2], TestEvent::Failed { output, .. } if output == "Error: expected"));
    }

    /// Bun's JUnit (recorded from `bun test` 1.4.5): suites nest under the
    /// file's, a failure's text and skipped tests are read.
    #[test]
    fn bun_junit_is_read() {
        let out = r#"bun test v1.4.5 (a7733435c)
noise
<?xml version="1.0" encoding="UTF-8"?>
<testsuites name="bun test" tests="5" assertions="2" failures="1" skipped="1" time="0.003037">
  <testsuite name="test/math.bun.test.ts" file="test/math.bun.test.ts" tests="5" assertions="2" failures="1" skipped="1" time="0.00085" hostname="h">
    <testsuite name="add" file="test/math.bun.test.ts" line="3" tests="4" assertions="2" failures="1" skipped="1" time="0" hostname="h">
      <testcase name="adds" classname="add" time="0.000019" file="test/math.bun.test.ts" line="4" assertions="1" />
      <testcase name="fails" classname="add" time="0.000114" file="test/math.bun.test.ts" line="5" assertions="1">
        <failure type="AssertionError" message="expect(received).toBe(expected)&#10;">AssertionError: expect(received).toBe(expected)&#10;&#10;Expected: 4&#10;</failure>
      </testcase>
      <testcase name="skipped" classname="add" time="0" file="test/math.bun.test.ts" line="6" assertions="0">
        <skipped />
      </testcase>
      <testsuite name="nested" file="test/math.bun.test.ts" line="7" tests="1" assertions="0" failures="0" skipped="0" time="0" hostname="h">
        <testcase name="deep" classname="nested &gt; add" time="0.000002" file="test/math.bun.test.ts" line="7" assertions="0" />
      </testsuite>
    </testsuite>
    <testcase name="top level" classname="" time="0.000001" file="test/math.bun.test.ts" line="9" assertions="0" />
  </testsuite>
</testsuites>"#;
        let e = feed(out);
        assert_eq!(
            names(&e),
            [
                "pass test/math.bun.test.ts::add::adds",
                "fail test/math.bun.test.ts::add::fails",
                "skip test/math.bun.test.ts::add::skipped",
                "pass test/math.bun.test.ts::add::nested::deep",
                "pass test/math.bun.test.ts::top level"
            ]
        );
        assert!(
            matches!(&e[1], TestEvent::Failed { output, .. } if output.contains("Expected: 4")),
            "{e:?}"
        );
    }

    /// Deno's JUnit (recorded from `deno test` 2.9.6 on a node:test file):
    /// its `describe`s' tests under a pseudo-file go to the file run, named
    /// `describe > test`; failures span lines.
    #[test]
    fn deno_junit_is_read() {
        let out = r#"<?xml version="1.0" encoding="UTF-8"?>
<testsuites name="deno test" tests="4" failures="1" errors="0" time="0.004">
    <testsuite name="./test/math.node.test.js" tests="2" disabled="0" errors="0" failures="0">
        <testcase name="top level" classname="./test/math.node.test.js" time="0.000" line="10" col="1">
        </testcase>
        <testcase name="top level &gt; subtest" classname="./test/math.node.test.js" time="0.000" line="10" col="42">
        </testcase>
    </testsuite>
    <testsuite name="ext:deno_node/testing.ts" tests="2" disabled="1" errors="0" failures="1">
        <testcase name="add &gt; adds" classname="ext:deno_node/testing.ts" time="0.000" line="1" col="23191">
        </testcase>
        <testcase name="add &gt; fails" classname="ext:deno_node/testing.ts" time="0.001" line="1" col="21231">
            <failure message="Uncaught AssertionError: Expected values to be strictly equal:

3 !== 4
">AssertionError: Expected values to be strictly equal:

3 !== 4
</failure>
        </testcase>
    </testsuite>
</testsuites>"#;
        let e = feed(out);
        assert_eq!(
            names(&e),
            [
                "pass test/math.node.test.js::top level",
                "pass test/math.node.test.js::top level::subtest",
                "pass test/math.node.test.js::add::adds",
                "fail test/math.node.test.js::add::fails"
            ]
        );
        assert!(matches!(&e[3], TestEvent::Failed { output, .. } if output.contains("3 !== 4")));
    }

    /// Commands: each runner on each engine, with a test's pattern; Jest's
    /// reporters last; Bun's runner whatever the engine.
    #[test]
    fn commands_put_runner_and_engine_together() {
        let dir = std::env::temp_dir().join("oxide-js-commands-test");
        let _ = std::fs::remove_dir_all(&dir);
        for f in ["jest/bin/jest.js", "vitest/vitest.mjs"] {
            let p = dir.join("node_modules").join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, "").unwrap();
        }
        let paths = ["add > adds".to_string()];
        let (_, a) = test_command(
            Runner::Jest,
            Runtime::Node,
            &dir,
            "t.test.js",
            &paths,
            vec![],
        )
        .unwrap();
        assert!(a[0].ends_with("jest.js"));
        assert_eq!(&a[1..4], ["t.test.js", "-t", "^add adds(?: |$)"]);
        assert!(
            a.last().unwrap().starts_with("--reporters=")
                && a.last().unwrap().ends_with("jest.cjs")
        );
        let (p, a) = test_command(
            Runner::Vitest,
            Runtime::Deno,
            &dir,
            "t.test.ts",
            &[],
            vec![],
        )
        .unwrap();
        assert!(p.ends_with("deno"));
        assert_eq!(&a[..2], ["run", "-A"]);
        assert!(a[2].ends_with("vitest.mjs") && a[3] == "run" && a[4] == "t.test.ts");
        let (p, a) = test_command(
            Runner::NodeTest,
            Runtime::Node,
            &dir,
            "t.test.js",
            &paths,
            vec![],
        )
        .unwrap();
        assert!(p.ends_with("node"));
        assert!(a.contains(&"--test".to_string()));
        assert!(a.contains(&"--test-name-pattern=^(?:adds)$".to_string()));
        assert_eq!(a.last().unwrap(), "t.test.js");
        let (p, a) = test_command(
            Runner::NodeTest,
            Runtime::Deno,
            &dir,
            "t.test.js",
            &[],
            vec![],
        )
        .unwrap();
        assert!(p.ends_with("deno") && a[0] == "test");
        assert!(a.contains(&"--junit-path=/dev/stdout".to_string()));
        let (p, a) = test_command(
            Runner::BunTest,
            Runtime::Node,
            &dir,
            "t.test.ts",
            &paths,
            vec![],
        )
        .unwrap();
        assert!(p.ends_with("bun"), "bun:test is Bun's");
        assert_eq!(&a[..4], ["test", "t.test.ts", "-t", "^add adds(?: |$)"]);
        std::fs::remove_dir_all(dir.join("node_modules")).unwrap();
        assert!(
            test_command(Runner::Jest, Runtime::Node, &dir, "", &[], vec![]).is_err(),
            "not installed"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Automatic: the engine by the project's files; the runner by the
    /// file's import, the package's dependencies, the engine.
    #[test]
    fn automatic_picks_engine_and_runner() {
        let dir = std::env::temp_dir().join("oxide-js-auto-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(
            dir.join("package.json"),
            r#"{ "devDependencies": { "vitest": "5" } }"#,
        )
        .unwrap();
        assert_eq!(detect_runtime(&dir.join("src")), Runtime::Node);
        std::fs::write(dir.join("bun.lock"), "").unwrap();
        assert_eq!(detect_runtime(&dir), Runtime::Bun);
        std::fs::write(dir.join("deno.json"), "{}").unwrap();
        assert_eq!(detect_runtime(&dir), Runtime::Deno);
        assert_eq!(
            detect_runner(
                &dir,
                Some("import { test } from 'bun:test';"),
                Runtime::Node
            ),
            Runner::BunTest
        );
        assert_eq!(
            detect_runner(&dir, Some("import test from \"node:test\";"), Runtime::Bun),
            Runner::NodeTest
        );
        assert_eq!(
            detect_runner(&dir, Some("test('x', () => {})"), Runtime::Node),
            Runner::Vitest,
            "the package's"
        );
        std::fs::write(
            dir.join("package.json"),
            r#"{ "devDependencies": { "jest": "30" } }"#,
        )
        .unwrap();
        assert_eq!(detect_runner(&dir, None, Runtime::Node), Runner::Jest);
        std::fs::write(dir.join("package.json"), "{}").unwrap();
        assert_eq!(detect_runner(&dir, None, Runtime::Bun), Runner::BunTest);
        assert_eq!(detect_runner(&dir, None, Runtime::Node), Runner::NodeTest);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Scripts: by the lockfile's manager on Node (npm's arguments after
    /// `--`), `bun run`, `deno task`; detected from package.json and
    /// deno.json.
    #[test]
    fn scripts_run_and_are_detected() {
        let dir = std::env::temp_dir().join("oxide-js-scripts-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("package.json"),
            r#"{ "scripts": { "dev": "vite", "build": "vite build" } }"#,
        )
        .unwrap();
        let args = ["--port".to_string(), "3000".to_string()];
        let (p, a) = script_command(Runtime::Node, &dir, "dev", &args);
        assert!(p.ends_with("npm"));
        assert_eq!(a, ["run", "dev", "--", "--port", "3000"]);
        std::fs::write(dir.join("pnpm-lock.yaml"), "").unwrap();
        let (p, a) = script_command(Runtime::Node, &dir, "dev", &args);
        assert!(p.ends_with("pnpm"));
        assert_eq!(a, ["run", "dev", "--port", "3000"]);
        let (_, a) = script_command(Runtime::Deno, &dir, "dev", &[]);
        assert_eq!(a, ["task", "dev"]);
        let found: Vec<String> = detect_scripts(&dir).into_iter().map(|(n, _)| n).collect();
        // In package.json's order (serde_json keeps it: D-384).
        assert_eq!(found, ["pnpm run dev", "pnpm run build"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

// ── JavaScript Debug (a browser) ────────────────────────────────────────

const URL: &str = "url";
const BROWSER: &str = "browser";
const MAPPINGS: &str = "mappings";

/// js-debug's launch for a browser page (S25, IntelliJ's JavaScript Debug):
/// Chrome or Edge opened on `url` with a profile of its own, scripts
/// found through the mappings (`http://localhost:3000/ = src`, a line
/// each; else the project's folder), workers and iframes followed.
pub fn browser_launch(root: &Path, v: &Values) -> Result<serde_json::Value, String> {
    let url = v.get(URL).map(|s| s.trim()).unwrap_or("");
    if url.is_empty() {
        return Err("Give the page's URL".into());
    }
    let (kind, exe) = match v.get(BROWSER).map(String::as_str).unwrap_or("chrome") {
        "edge" => ("pwa-msedge", "stable"),
        "canary" => ("pwa-chrome", "canary"),
        _ => ("pwa-chrome", "stable"),
    };
    let mut mapping = serde_json::Map::new();
    for line in v.get(MAPPINGS).map(String::as_str).unwrap_or("").lines() {
        if let Some((u, dir)) = line.split_once('=') {
            let dir = Path::new(dir.trim());
            let dir = if dir.is_absolute() {
                dir.to_path_buf()
            } else {
                root.join(dir)
            };
            mapping.insert(
                u.trim().to_string(),
                dir.to_string_lossy().into_owned().into(),
            );
        }
    }
    let mut launch = serde_json::json!({
        "type": kind,
        "request": "launch",
        "name": url,
        "url": url,
        "webRoot": root,
        "runtimeExecutable": exe,
        "userDataDir": true,
        "sourceMaps": true,
    });
    if !mapping.is_empty() {
        launch["pathMapping"] = serde_json::Value::Object(mapping);
    }
    Ok(launch)
}

pub fn browser_type(icon: Option<oxide_render::Icon>) -> ConfigType {
    ConfigType {
        id: "javascript-debug",
        name: "JavaScript Debug",
        icon,
        fields: vec![
            ConfigField {
                key: URL,
                title: "URL",
                kind: FieldKind::Text,
                default: "",
                placeholder: "http://localhost:3000",
                help: "The page opened in the browser and debugged",
            },
            ConfigField {
                key: BROWSER,
                title: "Browser",
                kind: FieldKind::Choice(vec![
                    ("chrome", "Chrome"),
                    ("canary", "Chrome Canary"),
                    ("edge", "Edge"),
                ]),
                default: "chrome",
                placeholder: "",
                help: "Opened with a profile of its own for debugging",
            },
            ConfigField {
                key: MAPPINGS,
                title: "Remote URL mappings",
                kind: FieldKind::Text,
                default: "",
                placeholder: "http://localhost:3000/ = public",
                help: "A URL and the project folder it serves, one a line; empty: the project's folder",
            },
        ],
        // Run opens the page (in your default browser), Debug debugs it.
        command: Box::new(|root, v| {
            let url = v.get(URL).map(|s| s.trim()).unwrap_or("");
            if url.is_empty() {
                return Err("Give the page's URL".into());
            }
            let (program, args) = if cfg!(target_os = "macos") {
                ("open".to_string(), vec![url.to_string()])
            } else if cfg!(windows) {
                (
                    "cmd".to_string(),
                    vec!["/C".into(), "start".into(), url.to_string()],
                )
            } else {
                ("xdg-open".to_string(), vec![url.to_string()])
            };
            Ok(RunConfig {
                name: url.to_string(),
                program,
                args,
                cwd: root.to_path_buf(),
                env: Vec::new(),
                ..Default::default()
            })
        }),
        debug: Some(Box::new(|root, v| {
            let launch = browser_launch(root, v)?;
            let d = js_debug_download();
            let server = d
                .dir()
                .ok_or("There's no data folder to keep js-debug in")?
                .join("src/dapDebugServer.js");
            Ok(DebugPlan {
                name: String::new(),
                language: "typescript",
                build: None,
                waits: None,
                hosted_by: None,
                reload: None,
                adapter: Some((
                    program("node", root),
                    vec![
                        server.to_string_lossy().into_owned(),
                        "0".into(),
                        "127.0.0.1".into(),
                    ],
                )),
                download: Some(d),
                launch: Box::new(move |_| Ok(launch)),
            })
        })),
        runnables: None,
        upgrade: None,
        detect: None,
        tests: None,
        for_tests: None,
        test_id: None,
        build: None,
        destination: None,
        coverage: None,
    }
}

#[cfg(test)]
mod browser_tests {
    use super::*;

    #[test]
    fn browser_launches() {
        let root = Path::new("/p");
        let v = Values::from([
            (URL.to_string(), "http://localhost:3000".to_string()),
            (BROWSER.to_string(), "edge".to_string()),
            (
                MAPPINGS.to_string(),
                "http://localhost:3000/ = public".to_string(),
            ),
        ]);
        let l = browser_launch(root, &v).unwrap();
        assert_eq!(l["type"], "pwa-msedge");
        assert_eq!(l["url"], "http://localhost:3000");
        assert_eq!(l["pathMapping"]["http://localhost:3000/"], "/p/public");
        assert_eq!(l["userDataDir"], true);
        let plain = Values::from([(URL.to_string(), "http://x".to_string())]);
        let l = browser_launch(root, &plain).unwrap();
        assert_eq!(
            (l["type"].as_str(), l["webRoot"].as_str()),
            (Some("pwa-chrome"), Some("/p"))
        );
        assert!(browser_launch(root, &Values::new()).is_err());
    }
}

#[cfg(test)]
mod coverage_tests {
    use super::*;

    fn cfg(args: &[&str]) -> RunConfig {
        RunConfig {
            name: String::new(),
            program: "node".into(),
            args: args.iter().map(|a| a.to_string()).collect(),
            cwd: PathBuf::from("/p"),
            ..Default::default()
        }
    }

    #[test]
    fn runners_write_lcov() {
        let report = Path::new("/r/x.lcov");
        let jest = with_coverage(
            cfg(&[
                "jest.js",
                "a.test.ts",
                "--reporters=default",
                "--reporters=/o.cjs",
            ]),
            Runner::Jest,
            Runtime::Node,
            Path::new("/p"),
            report,
        )
        .unwrap();
        assert_eq!(
            jest.args,
            [
                "jest.js",
                "a.test.ts",
                "--coverage",
                "--coverageReporters=lcovonly",
                "--coverageDirectory=/r/x.lcov",
                "--reporters=default",
                "--reporters=/o.cjs"
            ]
        );
        let node = with_coverage(
            cfg(&["--test", "x.test.js"]),
            Runner::NodeTest,
            Runtime::Node,
            Path::new("/p"),
            report,
        )
        .unwrap();
        assert_eq!(
            node.args,
            [
                "--test",
                "--experimental-test-coverage",
                "--test-reporter=lcov",
                "--test-reporter-destination=/r/x.lcov",
                "x.test.js"
            ]
        );
        let bun = with_coverage(
            cfg(&["test", "a"]),
            Runner::BunTest,
            Runtime::Bun,
            Path::new("/p"),
            report,
        )
        .unwrap();
        assert_eq!(
            bun.args[1..4],
            [
                "--coverage",
                "--coverage-reporter=lcov",
                "--coverage-dir=/r/x.lcov"
            ]
        );
        assert!(
            with_coverage(
                cfg(&[]),
                Runner::Vitest,
                Runtime::Node,
                Path::new("/nowhere"),
                report
            )
            .is_err()
        );
        assert!(
            with_coverage(
                cfg(&[]),
                Runner::NodeTest,
                Runtime::Deno,
                Path::new("/p"),
                report
            )
            .is_err()
        );
        assert!(c8(cfg(&["a.js"]), Path::new("/nowhere"), report).is_err());
    }

    /// node:test's own coverage, for real, where Node is installed.
    #[test]
    fn node_test_coverage_for_real() {
        let Some(node) = std::env::var_os("PATH").and_then(|p| {
            std::env::split_paths(&p)
                .map(|d| d.join("node"))
                .find(|n| n.is_file())
        }) else {
            return;
        };
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("oxide-jscov-{stamp}"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("lib.mjs"),
            "export function f(x) {\n  if (x) {\n    return 1;\n  }\n  return 2;\n}\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("lib.test.mjs"),
            "import { test } from 'node:test';\nimport { f } from './lib.mjs';\ntest('f', () => { f(true); });\n",
        )
        .unwrap();
        let report = dir.join("out.lcov");
        let mut c = cfg(&["--test", "lib.test.mjs"]);
        c.program = node.display().to_string();
        c.cwd = dir.clone();
        let c = with_coverage(c, Runner::NodeTest, Runtime::Node, &dir, &report).unwrap();
        let out = std::process::Command::new(&c.program)
            .args(&c.args)
            .current_dir(&c.cwd)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let lcov = std::fs::read_to_string(&report).unwrap();
        assert!(lcov.contains("SF:") && lcov.contains("lib.mjs"), "{lcov}");
        // The line not run (`return 2`) has no hits.
        assert!(lcov.contains("DA:5,0"), "{lcov}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
