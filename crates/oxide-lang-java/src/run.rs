//! The Gradle run configuration type (D-464, ADR 0011), IntelliJ's
//! "Gradle" in spirit: tasks and arguments, run with the project's
//! wrapper (`gradlew`, else `gradle`) in its folder. Java's and Kotlin's
//! runnables (`jvm`) make one from the gutter's ▶:
//! - a test: `:app:test --tests 'pkg.Class.method' --rerun` (rerun: Gradle
//!   would skip tests it thinks are up to date), a class's tests the same
//!   with the class;
//! - `main`, in a project that applies the `application` plugin:
//!   `:app:run`. Others run with the Application type (milestone 5).
//!
//! **Test results:** a run of a test task gets OxIDE's init script
//! (`gradle/oxide-tests.gradle`, a test listener printing `##oxide-test`
//! lines), with the configuration cache off for it (listeners aren't
//! cacheable). Names are `pkg.Class::method`, a parameterized test's cases
//! under their method. Rerunning chosen tests swaps in `--tests` filters.
//!
//! **Detection:** `build` and `test`, and `run` where a build script applies
//! the `application` plugin (read, not run).
//!
//! **The Maven type** (D-465), IntelliJ's "Maven": goals and arguments,
//! run with the build's wrapper (`mvnw`), else `mvn`, else the Maven that
//! comes with IntelliJ's platform, non-interactive, with `JAVA_HOME` the
//! project's JDK. A test from the gutter is `test -Dtest=pkg.Class#method`
//! (with `-pl module -am` in a module); results come from Surefire's plain
//! report on the console, a line per test.
//!
//! The only file of the language that runs build tools (D-174).

use std::path::{Path, PathBuf};

use oxide_workbench::language::{Runnable, RunnableKind};
use oxide_workbench::profile::{DebugPlan, RunConfig};
use oxide_workbench::run_configs::{
    CWD, ConfigField, ConfigType, FieldKind, Values, folder, join_args, split_args,
};
use oxide_workbench::test_runner::{TestEvent, TestFormat, TestOutput};

/// The test listener's init script.
const TESTS_SCRIPT: &str = include_str!("gradle/oxide-tests.gradle");
/// Test and JavaExec JVMs waiting for a debugger (D-466).
const DEBUG_SCRIPT: &str = include_str!("gradle/oxide-debug.gradle");

const BUILD_FILES: &[&str] = &["build.gradle.kts", "build.gradle"];
const SETTINGS_FILES: &[&str] = &["settings.gradle.kts", "settings.gradle"];

fn has(dir: &Path, names: &[&str]) -> bool {
    names.iter().any(|n| dir.join(n).is_file())
}

/// The Gradle build a file is in: its settings' folder, else its nearest
/// build script's.
pub fn gradle_root(file: &Path) -> Option<PathBuf> {
    file.ancestors()
        .skip(1)
        .find(|d| has(d, SETTINGS_FILES))
        .or_else(|| file.ancestors().skip(1).find(|d| has(d, BUILD_FILES)))
        .map(Path::to_path_buf)
}

/// The Gradle project a file is in, as a path (`:app`, `:libs:core`; the
/// root project's is empty), from its nearest build script's folder.
pub fn project_path(root: &Path, file: &Path) -> String {
    let dir = file
        .ancestors()
        .skip(1)
        .take_while(|d| d.starts_with(root))
        .find(|d| has(d, BUILD_FILES))
        .unwrap_or(root);
    let rel = dir.strip_prefix(root).unwrap_or(Path::new(""));
    rel.components()
        .map(|c| format!(":{}", c.as_os_str().to_string_lossy()))
        .collect()
}

/// The wrapper in `dir`, else `gradle`.
fn program(dir: &Path) -> String {
    let wrapper = dir.join(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "gradlew"
    });
    if wrapper.is_file() {
        wrapper.to_string_lossy().into_owned()
    } else {
        "gradle".into()
    }
}

/// Whether the arguments run a test task (`test`, `:app:test`,
/// `integrationTest`).
pub fn runs_tests(args: &[String]) -> bool {
    args.iter().any(|a| {
        !a.starts_with('-')
            && a.rsplit(':')
                .next()
                .is_some_and(|t| t.ends_with("test") || t.ends_with("Test"))
    })
}

/// The test listener's script, written once (by content) to the temporary
/// folder.
fn tests_script() -> Result<PathBuf, String> {
    script("oxide-tests", TESTS_SCRIPT)
}

/// An init script, written once (by content) to the temporary folder.
fn script(name: &str, text: &str) -> Result<PathBuf, String> {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    let dir = std::env::temp_dir().join("oxide-gradle");
    let path = dir.join(format!("{name}-{:016x}.gradle", h.finish()));
    if !path.is_file() {
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        std::fs::write(&path, text).map_err(|e| e.to_string())?;
    }
    Ok(path)
}

// ------------------------------------------------------------ Debugging

/// The JDWP agent's options for a JVM that waits for a debugger on `port`.
pub fn jdwp_waits(port: u16) -> String {
    format!("-agentlib:jdwp=transport=dt_socket,server=y,suspend=y,address=127.0.0.1:{port}")
}

/// A port nothing listens on now, for a program to wait on. (Build tools
/// don't say which port a JVM they fork took until it ends: Surefire holds
/// its output back, so OxIDE chooses.)
pub fn free_port() -> Result<u16, String> {
    std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .map_err(|e| format!("No free port: {e}"))
}

/// A line saying the JVM to debug is starting: the JDWP agent's, Surefire's
/// ` T E S T S` banner, or Gradle starting a test or `run` task. The
/// debugger then waits until the JVM listens.
pub fn jvm_starting(line: &str) -> Option<String> {
    let l = line.trim();
    let gradle_task = l.strip_prefix("> Task ").is_some_and(|t| {
        let name = t.split_whitespace().next().unwrap_or("");
        let name = name.rsplit(':').next().unwrap_or(name);
        name.ends_with("test") || name.ends_with("Test") || name == "run" || name.ends_with("Run")
    });
    (l.contains("Listening for transport dt_socket") || l.ends_with("T E S T S") || gradle_task)
        .then(|| l.to_string())
}

/// How a waiting JVM is debugged (D-466): IntelliJ's debugger, in Java's
/// language server for `root`, attaches to `port`. The server says where
/// it listens once its project's open; that's waited for (a first import
/// takes a while).
pub fn attach_launch(root: &Path, port: u16) -> Result<serde_json::Value, String> {
    if !crate::server::platform().ready() {
        return Err(
            "Java's debugger is IntelliJ Community's: open a Java file and allow its download first"
                .into(),
        );
    }
    let file = crate::server::debugger_address_file(root).ok_or("No data folder")?;
    let end = std::time::Instant::now() + std::time::Duration::from_secs(300);
    let addr = loop {
        if let Ok(a) = std::fs::read_to_string(&file)
            && !a.trim().is_empty()
        {
            break a.trim().to_string();
        }
        if std::time::Instant::now() > end {
            return Err(
                "Java's language server, which runs the debugger, didn't start (it needs a JDK 25 or newer)"
                    .into(),
            );
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    };
    Ok(serde_json::json!({
        "request": "attach",
        "hostName": "127.0.0.1",
        "port": port,
        "debugServer": addr,
    }))
}

/// A file of the project at `dir`, for its Java server (`hosted_by`): it
/// needn't exist; the server's root is found from it as for any file.
fn server_file(dir: &Path) -> PathBuf {
    dir.join("OxIDE.java")
}

/// The project Java's server opens for a run in `dir` (its root, as a file
/// there would have it).
fn server_root(dir: &Path) -> PathBuf {
    crate::java_root(&server_file(dir)).unwrap_or_else(|| dir.to_path_buf())
}

/// The build Reload Changed Classes runs (D-480): the project's classes
/// compiled again by its build tool (Gradle's `classes testClasses` in
/// every project, Maven's `compile test-compile`); IntelliJ's debugger then
/// loads the changed ones. None outside a build (a source file runs from
/// memory).
fn reload_build(dir: &Path) -> Option<RunConfig> {
    let run = |program: String, args: Vec<String>, env: Vec<(String, String)>| RunConfig {
        name: "Build".into(),
        program,
        args,
        cwd: dir.to_path_buf(),
        env,
        ..Default::default()
    };
    if has(dir, SETTINGS_FILES) || has(dir, BUILD_FILES) {
        let args = ["--console=plain", "-q", "classes", "testClasses"];
        return Some(run(
            program(dir),
            args.map(String::from).to_vec(),
            Vec::new(),
        ));
    }
    if dir.join("pom.xml").is_file() {
        let (mvn, mut args, _) = maven(dir);
        args.extend(["-q", "-B", "compile", "test-compile"].map(String::from));
        let env = java_home(dir)
            .map(|h| ("JAVA_HOME".to_string(), h.to_string_lossy().into_owned()))
            .into_iter()
            .collect();
        return Some(run(mvn, args, env));
    }
    None
}

/// A plan whose program (`build`) starts a JVM waiting for the debugger
/// on `port`.
fn waiting_plan(build: RunConfig, dir: &Path, port: u16) -> DebugPlan {
    let reload = reload_build(dir);
    let root = server_root(dir);
    DebugPlan {
        name: String::new(),
        language: "jvm",
        hosted_by: Some(server_file(dir)),
        reload,
        adapter: None,
        download: None,
        build: Some(build),
        waits: Some(jvm_starting),
        launch: Box::new(move |_: &str| attach_launch(&root, port)),
    }
}

/// Whether Gradle's arguments run a JVM that can wait for the debugger: a
/// test task, or a JavaExec one (`run`, `bootRun`).
fn gradle_debuggable(args: &[String]) -> bool {
    runs_tests(args)
        || args.iter().any(|a| {
            !a.starts_with('-')
                && a.rsplit(':')
                    .next()
                    .is_some_and(|t| t == "run" || t.ends_with("Run"))
        })
}

/// Debugging a Gradle configuration: its test or JavaExec JVM waits for the
/// debugger (OxIDE's init script), and IntelliJ's attaches.
fn gradle_debug(root: &Path, v: &Values) -> Result<DebugPlan, String> {
    let mut args = split_args(v.get("args").map_or("", |a| a.as_str()));
    if !gradle_debuggable(&args) {
        return Err(
            "Debugging runs a test task or `run`: these tasks start no program to debug".into(),
        );
    }
    let cwd = folder(root, v.get(CWD));
    let port = free_port()?;
    // One test JVM at a time on the port (D-479): projects not in
    // parallel.
    let mut pre = vec![
        "--console=plain".to_string(),
        "--no-configuration-cache".into(),
        "--no-parallel".into(),
        format!("-Doxide.debugPort={port}"),
        "--init-script".into(),
        script("oxide-debug", DEBUG_SCRIPT)?
            .to_string_lossy()
            .into_owned(),
    ];
    if runs_tests(&args) {
        pre.push("--init-script".into());
        pre.push(tests_script()?.to_string_lossy().into_owned());
    }
    pre.append(&mut args);
    let build = RunConfig {
        name: "Gradle".into(),
        program: program(&cwd),
        args: pre,
        cwd: cwd.clone(),
        env: Vec::new(),
        ..Default::default()
    };
    Ok(waiting_plan(build, &cwd, port))
}

/// A test's name in the tree as Gradle's filter takes it: `pkg.Class::m`
/// (and its cases) is `pkg.Class.m`, a class itself.
fn filter_of(name: &str) -> String {
    let mut parts = name.split("::");
    let class = parts.next().unwrap_or(name);
    match parts.next() {
        Some(method) => format!("{class}.{method}"),
        None => class.to_string(),
    }
}

/// The values running just `tests`: any `--tests` replaced by theirs, after
/// the test task (`test` if there's none).
fn for_tests(values: &Values, tests: &[String]) -> Values {
    let args = split_args(values.get("args").map_or("", |a| a.as_str()));
    let mut kept: Vec<String> = Vec::new();
    let mut skip = false;
    for a in args {
        if skip {
            skip = false;
            continue;
        }
        if a == "--tests" {
            skip = true;
            continue;
        }
        if a.starts_with("--tests=") {
            continue;
        }
        kept.push(a);
    }
    let at = kept
        .iter()
        .position(|a| runs_tests(std::slice::from_ref(a)))
        .map_or_else(
            || {
                kept.insert(0, "test".into());
                1
            },
            |i| i + 1,
        );
    let mut filters: Vec<String> = tests.iter().map(|t| filter_of(t)).collect();
    filters.dedup();
    for (n, f) in filters.into_iter().enumerate() {
        kept.insert(at + 2 * n, "--tests".into());
        kept.insert(at + 2 * n + 1, f);
    }
    if !kept.iter().any(|a| a == "--rerun") {
        kept.push("--rerun".into());
    }
    let mut v = values.clone();
    v.insert("args".into(), join_args(&kept));
    v
}

/// The listener's lines (`##oxide-test {json}`) as the tree's events.
#[derive(Default)]
struct GradleTests;

fn gradle_tests() -> Box<dyn TestOutput> {
    Box::new(GradleTests)
}

impl TestOutput for GradleTests {
    fn line(&mut self, line: &str) -> Option<Vec<TestEvent>> {
        let json = line.trim().strip_prefix("##oxide-test ")?;
        let v: serde_json::Value = serde_json::from_str(json).ok()?;
        let name = v["name"].as_str()?.to_string();
        let secs = v["secs"].as_f64();
        let output = v["output"].as_str().unwrap_or("").to_string();
        Some(vec![match v["event"].as_str()? {
            "started" => TestEvent::Started(name),
            "success" => TestEvent::Passed { name, secs, output },
            "failure" => TestEvent::Failed { name, secs, output },
            "skipped" => TestEvent::Ignored(name),
            _ => return Some(Vec::new()),
        }])
    }
}

/// Whether a build script in `dir` applies the `application` plugin.
fn applies_application(dir: &Path) -> bool {
    BUILD_FILES.iter().any(|n| {
        std::fs::read_to_string(dir.join(n)).is_ok_and(|t| {
            t.lines().map(str::trim).any(|l| {
                l == "application"
                    || l.starts_with("id(\"application\")")
                    || l.starts_with("id 'application'")
                    || l.starts_with("id \"application\"")
            })
        })
    })
}

/// The Gradle command for a runnable, in its build's folder.
fn run(file: &Path, runnable: &Runnable) -> Option<(String, Vec<String>, PathBuf)> {
    let root = gradle_root(file)?;
    let project = project_path(&root, file);
    let quote = |s: &str| s.to_string();
    match &runnable.kind {
        RunnableKind::Test { path } => {
            let [class, method] = path.as_slice() else {
                return None;
            };
            Some((
                method.clone(),
                vec![
                    format!("{project}:test"),
                    "--tests".into(),
                    quote(&format!("{class}.{method}")),
                    "--rerun".into(),
                ],
                root,
            ))
        }
        RunnableKind::TestGroup { path } => {
            let class = path.first()?;
            let short = class.rsplit(['.', '$']).next().unwrap_or(class);
            Some((
                short.to_string(),
                vec![
                    format!("{project}:test"),
                    "--tests".into(),
                    class.clone(),
                    "--rerun".into(),
                ],
                root,
            ))
        }
        RunnableKind::Main => {
            let dir = root.join(project.trim_start_matches(':').replace(':', "/"));
            applies_application(&dir).then(|| {
                (
                    format!(
                        "gradle {}",
                        if project.is_empty() {
                            "run"
                        } else {
                            project.trim_start_matches(':')
                        }
                    ),
                    vec![format!("{project}:run")],
                    root.clone(),
                )
            })
        }
        RunnableKind::Command { .. } | RunnableKind::Entry { .. } => None,
    }
}

fn test_id(_file: &Path, runnable: &Runnable) -> Option<String> {
    match &runnable.kind {
        RunnableKind::Test { path } => Some(path.join("::")),
        RunnableKind::TestGroup { path } => path.first().cloned(),
        RunnableKind::Main | RunnableKind::Command { .. } | RunnableKind::Entry { .. } => None,
    }
}

/// The configurations a Gradle build suggests.
fn detect(root: &Path) -> Vec<(String, Values)> {
    if !has(root, SETTINGS_FILES) && !has(root, BUILD_FILES) {
        return Vec::new();
    }
    let config = |args: &str| {
        Values::from([
            ("args".to_string(), args.to_string()),
            (CWD.to_string(), String::new()),
        ])
    };
    let mut out = vec![
        ("gradle build".to_string(), config("build")),
        ("gradle test".to_string(), config("test")),
    ];
    let application = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .chain(std::iter::once(root.to_path_buf()))
        .any(|d| d.is_dir() && applies_application(&d));
    if application {
        out.push(("gradle run".to_string(), config("run")));
    }
    out
}

/// The Gradle type.
pub fn config_type(icon: Option<oxide_render::Icon>) -> ConfigType {
    ConfigType {
        id: "gradle",
        name: "Gradle",
        icon,
        fields: vec![
            ConfigField {
                key: "args",
                title: "Tasks and arguments",
                kind: FieldKind::Text,
                default: "build",
                placeholder: ":app:test --tests 'shop.CartTest'",
                help: "",
            },
            ConfigField {
                key: CWD,
                title: "Gradle project",
                kind: FieldKind::Text,
                default: "",
                placeholder: "Project root",
                help: "",
            },
        ],
        command: Box::new(|root, v| {
            let mut args = split_args(v.get("args").map_or("", |a| a.as_str()));
            if args.is_empty() {
                return Err("No Gradle tasks".into());
            }
            let cwd = folder(root, v.get(CWD));
            let mut pre = vec!["--console=plain".to_string()];
            if runs_tests(&args) {
                pre.push("--init-script".into());
                pre.push(tests_script()?.to_string_lossy().into_owned());
                pre.push("--no-configuration-cache".into());
            }
            pre.append(&mut args);
            Ok(RunConfig {
                name: String::new(),
                program: program(&cwd),
                args: pre,
                cwd,
                env: Vec::new(),
                ..Default::default()
            })
        }),
        debug: Some(Box::new(gradle_debug)),
        runnables: Some((
            "jvm",
            Box::new(|file, r| {
                let (name, args, root) = run(file, r)?;
                Some((
                    name,
                    Values::from([
                        ("args".to_string(), join_args(&args)),
                        (CWD.to_string(), root.to_string_lossy().into_owned()),
                    ]),
                ))
            }),
        )),
        detect: Some(detect),
        tests: Some(|v| {
            runs_tests(&split_args(v.get("args").map_or("", |a| a.as_str())))
                .then_some(gradle_tests as TestFormat)
        }),
        for_tests: Some(for_tests),
        test_id: Some(test_id),
        upgrade: None,
        build: None,
        destination: None,
        coverage: None,
    }
}

// ---------------------------------------------------------------- Maven

/// The Maven build a file is in: the outermost of the folders above it with
/// a `pom.xml` (an aggregator's), as IntelliJ opens it.
pub fn maven_root(file: &Path) -> Option<PathBuf> {
    let mut root = None;
    for d in file.ancestors().skip(1) {
        if d.join("pom.xml").is_file() {
            root = Some(d.to_path_buf());
        } else if root.is_some() {
            break;
        }
    }
    root
}

/// The Maven module a file is in: its nearest `pom.xml`'s folder.
pub fn maven_module(file: &Path) -> Option<PathBuf> {
    file.ancestors()
        .skip(1)
        .find(|d| d.join("pom.xml").is_file())
        .map(Path::to_path_buf)
}

/// How to run Maven for the build in `root`: the program, the arguments
/// before Maven's own, and how the console shows it. The build's wrapper
/// (`mvnw`), else `mvn`, else the Maven that comes with IntelliJ's platform
/// (Java's server's download), through `sh` (its archive doesn't keep the
/// script executable).
pub fn maven(root: &Path) -> (String, Vec<String>, &'static str) {
    let wrapper = root.join(if cfg!(windows) { "mvnw.cmd" } else { "mvnw" });
    if wrapper.is_file() {
        return (wrapper.to_string_lossy().into_owned(), Vec::new(), "./mvnw");
    }
    let name = if cfg!(windows) { "mvn.cmd" } else { "mvn" };
    if let Some(p) = oxide_workbench::agents::find_program(name) {
        return (p.to_string_lossy().into_owned(), Vec::new(), "mvn");
    }
    let platform = crate::server::platform();
    if let Some(dir) = platform.dir().filter(|_| platform.ready()) {
        let bin = dir.join("plugins/maven-plugin/lib/maven3/bin");
        if cfg!(windows) && bin.join("mvn.cmd").is_file() {
            return (
                bin.join("mvn.cmd").to_string_lossy().into_owned(),
                Vec::new(),
                "mvn",
            );
        }
        if bin.join("mvn").is_file() {
            return (
                "sh".into(),
                vec![bin.join("mvn").to_string_lossy().into_owned()],
                "mvn",
            );
        }
    }
    (name.into(), Vec::new(), "mvn")
}

/// `JAVA_HOME` for a build tool in `root`: the JDK setting's (Automatic:
/// the version the project asks for, else the newest), unless the setting's
/// Automatic and the environment already names one.
pub fn java_home(root: &Path) -> Option<PathBuf> {
    let chosen = crate::server::chosen_jdk();
    let auto = chosen.is_empty() || chosen == "auto";
    if auto && std::env::var_os("JAVA_HOME").is_some() {
        return None;
    }
    let all = crate::jdks::scan(&crate::jdks::Places::system());
    crate::jdks::resolve(&all, &chosen, Some(root)).map(|j| j.home.clone())
}

/// Lifecycle phases that run the tests (`test` and those after it).
const TESTING_PHASES: &[&str] = &["test", "package", "verify", "install", "deploy"];

/// Whether Maven's arguments run tests: a phase from `test` on (or
/// Surefire's goal), with no `-DskipTests`.
pub fn maven_runs_tests(args: &[String]) -> bool {
    let skipped = args
        .iter()
        .any(|a| a == "-DskipTests" || a == "-DskipTests=true" || a == "-Dmaven.test.skip=true");
    !skipped
        && args.iter().any(|a| {
            TESTING_PHASES.contains(&a.as_str()) || a == "surefire:test" || a.ends_with(":test")
        })
}

/// A test's name in the tree as Surefire's filter takes it:
/// `pkg.Class::m` (and its cases) is `pkg.Class#m`.
fn maven_filter_of(name: &str) -> String {
    let mut parts = name.split("::");
    let class = parts.next().unwrap_or(name);
    match parts.next() {
        Some(method) => format!("{class}#{method}"),
        None => class.to_string(),
    }
}

/// Maven's values running just `tests`: `-Dtest` replaced by theirs (and
/// `test` added if nothing runs tests).
fn maven_for_tests(values: &Values, tests: &[String]) -> Values {
    let mut args: Vec<String> = split_args(values.get("args").map_or("", |a| a.as_str()))
        .into_iter()
        .filter(|a| {
            !a.starts_with("-Dtest=") && !a.starts_with("-Dsurefire.failIfNoSpecifiedTests=")
        })
        .collect();
    if !maven_runs_tests(&args) {
        args.insert(0, "test".into());
    }
    let mut filters: Vec<String> = tests.iter().map(|t| maven_filter_of(t)).collect();
    filters.dedup();
    args.push(format!("-Dtest={}", filters.join(",")));
    args.push("-Dsurefire.failIfNoSpecifiedTests=false".into());
    let mut v = values.clone();
    v.insert("args".into(), join_args(&args));
    v
}

/// Surefire's plain report on the console (`-Dsurefire.reportFormat=plain`):
/// after each class, `Tests run: … -- in pkg.Class`, then a line per test
/// (`pkg.Class.m -- Time elapsed: 0.01 s`, `<<< FAILURE!` or `<<< ERROR!`
/// with the failure's trace up to a blank line, or `pkg.Class.m skipped`).
/// The class comes from the summary line: a nested class's tests are
/// printed with the outer class's name.
#[derive(Default)]
struct SurefireTests {
    class: Option<String>,
    /// A failed test whose trace is still coming.
    failing: Option<(String, Option<f64>, String)>,
}

fn surefire_tests() -> Box<dyn TestOutput> {
    Box::<SurefireTests>::default()
}

impl SurefireTests {
    /// The tree's name for a test Surefire printed as `pkg.Class.m`,
    /// `pkg.Class.m(int)[1]`.
    fn name(&self, printed: &str) -> Option<String> {
        let class = self.class.as_ref()?;
        let (head, case) = match printed.find('(') {
            Some(i) => {
                let rest = &printed[i..];
                let case = rest.rfind(')').map(|j| &rest[j + 1..]).unwrap_or("");
                (&printed[..i], case)
            }
            None => (printed, ""),
        };
        let method = head.rsplit('.').next()?;
        Some(if case.is_empty() {
            format!("{class}::{method}")
        } else {
            format!("{class}::{method}::{case}")
        })
    }

    fn flush(&mut self) -> Vec<TestEvent> {
        self.failing
            .take()
            .map(|(name, secs, output)| TestEvent::Failed { name, secs, output })
            .into_iter()
            .collect()
    }
}

impl TestOutput for SurefireTests {
    fn line(&mut self, line: &str) -> Option<Vec<TestEvent>> {
        let level = ["[INFO] ", "[ERROR] ", "[WARNING] ", "[WARN] "]
            .iter()
            .find_map(|p| line.strip_prefix(p));
        let Some(text) = level else {
            // A failure's trace, up to the blank line after it.
            let (_, _, output) = self.failing.as_mut()?;
            if line.trim().is_empty() {
                return Some(self.flush());
            }
            output.push_str(line);
            output.push('\n');
            return None;
        };
        let mut events = self.flush();
        let text = text.trim_end();
        if let Some(i) = text.find(" -- in ")
            && text.starts_with("Tests run:")
        {
            self.class = Some(text[i + 7..].trim().to_string());
            return (!events.is_empty()).then_some(events);
        }
        if let Some(printed) = text.strip_suffix(" skipped")
            && !printed.contains(' ')
            && let Some(name) = self.name(printed)
        {
            events.push(TestEvent::Ignored(name));
            return Some(events);
        }
        if let Some((printed, rest)) = text.split_once(" -- Time elapsed: ")
            && !printed.contains(' ')
            && let Some(name) = self.name(printed)
        {
            let secs = rest.split(' ').next().and_then(|s| s.parse::<f64>().ok());
            if rest.contains("<<< FAILURE!") || rest.contains("<<< ERROR!") {
                self.failing = Some((name, secs, String::new()));
                events.push(TestEvent::Started(self.failing.as_ref()?.0.clone()));
            } else {
                events.push(TestEvent::Passed {
                    name,
                    secs,
                    output: String::new(),
                });
            }
            return Some(events);
        }
        (!events.is_empty()).then_some(events)
    }
}

/// Maven's arguments for a runnable, in its build's folder: the module
/// (`-pl core -am`, with what it needs) and Surefire's filter.
fn maven_run(file: &Path, runnable: &Runnable) -> Option<(String, Vec<String>, PathBuf)> {
    let root = maven_root(file)?;
    let module = maven_module(file)?;
    let mut args = vec!["test".to_string()];
    let (name, filter) = match &runnable.kind {
        RunnableKind::Test { path } => {
            let [class, method] = path.as_slice() else {
                return None;
            };
            (method.clone(), format!("{class}#{method}"))
        }
        RunnableKind::TestGroup { path } => {
            let class = path.first()?;
            let short = class.rsplit(['.', '$']).next().unwrap_or(class);
            (short.to_string(), class.clone())
        }
        // An Application configuration's (milestone 5).
        RunnableKind::Main | RunnableKind::Command { .. } | RunnableKind::Entry { .. } => {
            return None;
        }
    };
    args.push(format!("-Dtest={filter}"));
    if module != root {
        let rel = module.strip_prefix(&root).ok()?;
        args.push("-pl".into());
        args.push(rel.to_string_lossy().replace('\\', "/"));
        args.push("-am".into());
        args.push("-Dsurefire.failIfNoSpecifiedTests=false".into());
    }
    Some((name, args, root))
}

/// The configurations a Maven build suggests.
fn maven_detect(root: &Path) -> Vec<(String, Values)> {
    if !root.join("pom.xml").is_file() {
        return Vec::new();
    }
    let config = |args: &str| {
        Values::from([
            ("args".to_string(), args.to_string()),
            (CWD.to_string(), String::new()),
        ])
    };
    vec![
        ("mvn package".to_string(), config("package")),
        ("mvn test".to_string(), config("test")),
    ]
}

/// Debugging a Maven configuration: Surefire's test JVM waits for the
/// debugger (`-Dmaven.surefire.debug`), and IntelliJ's attaches.
fn maven_debug(root: &Path, v: &Values) -> Result<DebugPlan, String> {
    let mut args = split_args(v.get("args").map_or("", |a| a.as_str()));
    if !maven_runs_tests(&args) {
        return Err("Debugging runs tests: these goals start no program to debug".into());
    }
    let cwd = folder(root, v.get(CWD));
    let port = free_port()?;
    let (program, mut pre, _) = maven(&cwd);
    pre.extend([
        "-B".to_string(),
        format!("-Dmaven.surefire.debug={}", jdwp_waits(port)),
        "-Dsurefire.reportFormat=plain".into(),
        "-Dsurefire.useFile=false".into(),
    ]);
    pre.append(&mut args);
    let env = java_home(&cwd)
        .map(|h| ("JAVA_HOME".to_string(), h.to_string_lossy().into_owned()))
        .into_iter()
        .collect();
    let build = RunConfig {
        name: "Maven".into(),
        program,
        args: pre,
        cwd: cwd.clone(),
        env,
        ..Default::default()
    };
    Ok(waiting_plan(build, &cwd, port))
}

// ---------------------------------------------------------- Application

/// Application runs in Gradle builds (D-467): `oxideRun`, a JavaExec task.
const RUN_SCRIPT: &str = include_str!("gradle/oxide-run.gradle");
/// Application runs in Maven builds: builds, then runs (Java's source
/// launcher runs it).
const MAVEN_LAUNCHER: &str = include_str!("maven/OxideRun.java");

/// A file written once (by content) to the temporary folder's `dir`.
fn temp_file(dir: &str, stem: &str, ext: &str, text: &str) -> Result<PathBuf, String> {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    let dir = std::env::temp_dir()
        .join(dir)
        .join(format!("{stem}-{:016x}", h.finish()));
    let path = dir.join(format!("{stem}.{ext}"));
    if !path.is_file() {
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        std::fs::write(&path, text).map_err(|e| e.to_string())?;
    }
    Ok(path)
}

/// The `java` of the project's JDK, else the one on the `PATH`.
fn java(dir: &Path) -> String {
    java_home(dir)
        .map(|h| {
            h.join(if cfg!(windows) {
                "bin/java.exe"
            } else {
                "bin/java"
            })
        })
        .filter(|j| j.is_file())
        .map_or_else(|| "java".into(), |j| j.to_string_lossy().into_owned())
}

/// A list as JSON, for the run script's properties.
fn json_list(items: &[String]) -> String {
    serde_json::Value::from(items.to_vec()).to_string()
}

/// The class a `main` at `line` (0-based) of `text` runs from: the types
/// around it (nested ones joined with `$`), in the file's package. A
/// Kotlin top-level `main` is the file's class (`AppKt`, or its
/// `@file:JvmName`); a Java compact source file's, the file's name.
pub fn main_class(file: &Path, text: &str, line: usize) -> Option<String> {
    let lines: Vec<&str> = text.lines().collect();
    let indent = |l: &str| l.len() - l.trim_start().len();
    let package = lines.iter().find_map(|l| {
        let rest = l.trim().strip_prefix("package ")?;
        Some(rest.trim_end_matches(';').trim().to_string())
    });
    let kotlin = file.extension().is_some_and(|e| e == "kt");
    let stem = file.file_stem()?.to_string_lossy().into_owned();
    // The enclosing type declarations, innermost first.
    let mut types: Vec<String> = Vec::new();
    let mut limit = indent(lines.get(line)?);
    for l in lines[..line].iter().rev() {
        if l.trim().is_empty() || indent(l) >= limit {
            continue;
        }
        let words: Vec<&str> = l
            .split(|c: char| c.is_whitespace() || c == '{' || c == '(' || c == ':' || c == '<')
            .filter(|w| !w.is_empty())
            .collect();
        let named = words.windows(2).find_map(|w| {
            matches!(w[0], "class" | "interface" | "enum" | "record" | "object")
                .then(|| w[1].to_string())
        });
        if let Some(n) = named {
            types.push(n);
        } else if words.contains(&"companion") {
            // A companion's main is its class's: the next type out.
        } else {
            continue;
        }
        limit = indent(l);
        if limit == 0 {
            break;
        }
    }
    let class = if types.is_empty() {
        if kotlin {
            lines
                .iter()
                .find_map(|l| {
                    let rest = l.trim().strip_prefix("@file:JvmName(\"")?;
                    Some(rest.split('"').next()?.to_string())
                })
                .unwrap_or_else(|| {
                    let mut c = stem.chars();
                    let first = c.next().map(|f| f.to_uppercase().collect::<String>());
                    format!("{}{}Kt", first.unwrap_or_default(), c.as_str())
                })
        } else {
            stem
        }
    } else {
        types.reverse();
        types.join("$")
    };
    Some(match package {
        Some(p) if !p.is_empty() => format!("{p}.{class}"),
        _ => class,
    })
}

/// The command for an Application configuration (`debug`: the port its
/// JVM waits on for the debugger).
fn application(root: &Path, v: &Values, debug: Option<u16>) -> Result<RunConfig, String> {
    let get = |k: &str| v.get(k).map_or("", |s| s.trim());
    let cwd = folder(root, v.get(CWD));
    let main = get("mainClass").to_string();
    let module = get("module").to_string();
    let args = split_args(get("args"));
    let mut vm = split_args(get("vmOptions"));
    let source = Some(get("source"))
        .filter(|s| !s.is_empty())
        .map(|s| root.join(s));
    let run = |program: String, args: Vec<String>, env: Vec<(String, String)>| RunConfig {
        name: String::new(),
        program,
        args,
        cwd: cwd.clone(),
        env,
        ..Default::default()
    };
    let jdk_env = || -> Vec<(String, String)> {
        java_home(&cwd)
            .map(|h| ("JAVA_HOME".to_string(), h.to_string_lossy().into_owned()))
            .into_iter()
            .collect()
    };
    if has(&cwd, SETTINGS_FILES) || has(&cwd, BUILD_FILES) {
        if main.is_empty() {
            return Err("No main class".into());
        }
        let project = if module.is_empty() {
            ":".to_string()
        } else {
            module.clone()
        };
        let task = if project == ":" {
            ":oxideRun".to_string()
        } else {
            format!("{project}:oxideRun")
        };
        let mut a = vec!["--console=plain".to_string()];
        if debug.is_none() {
            a.push("-q".into());
        }
        a.extend([
            "--no-configuration-cache".into(),
            "--init-script".into(),
            script("oxide-run", RUN_SCRIPT)?
                .to_string_lossy()
                .into_owned(),
        ]);
        if let Some(port) = debug {
            a.extend([
                "--init-script".into(),
                script("oxide-debug", DEBUG_SCRIPT)?
                    .to_string_lossy()
                    .into_owned(),
                format!("-Doxide.debugPort={port}"),
                "--no-parallel".into(),
            ]);
        }
        a.extend([
            format!("-Doxide.project={project}"),
            format!("-Doxide.mainClass={main}"),
            format!("-Doxide.args={}", json_list(&args)),
            format!("-Doxide.jvmArgs={}", json_list(&vm)),
            format!("-Doxide.workingDir={}", cwd.to_string_lossy()),
            task,
        ]);
        return Ok(run(program(&cwd), a, Vec::new()));
    }
    if let Some(p) = debug {
        vm.push(jdwp_waits(p));
    }
    let java = java(&cwd);
    if cwd.join("pom.xml").is_file() {
        if main.is_empty() {
            return Err("No main class".into());
        }
        let launcher = temp_file("oxide-maven", "OxideRun", "java", MAVEN_LAUNCHER)?;
        let key = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (&cwd, &module).hash(&mut h);
            h.finish()
        };
        let cp_file = std::env::temp_dir()
            .join("oxide-maven")
            .join(format!("classpath-{key:016x}.txt"));
        let module_dir = if module.is_empty() {
            cwd.clone()
        } else {
            cwd.join(&module)
        };
        let (mvn, mut a, _) = maven(&cwd);
        a.extend([
            "-q".to_string(),
            "-B".into(),
            "compile".into(),
            "dependency:build-classpath".into(),
            format!("-Dmdep.outputFile={}", cp_file.to_string_lossy()),
            "-Dmdep.includeScope=runtime".into(),
        ]);
        if !module.is_empty() {
            a.extend(["-pl".into(), module.clone(), "-am".into()]);
        }
        let mut all = vec![
            launcher.to_string_lossy().into_owned(),
            cp_file.to_string_lossy().into_owned(),
            module_dir
                .join("target/classes")
                .to_string_lossy()
                .into_owned(),
            mvn,
        ];
        all.append(&mut a);
        all.push("--".into());
        all.push(java.clone());
        all.extend(vm);
        all.extend(["-cp".into(), "@CP@".into(), main]);
        all.extend(args);
        return Ok(run(java, all, jdk_env()));
    }
    // A program outside a build: its source file (Java's source launcher),
    // else its class in the folder.
    let mut a = vm;
    match source {
        Some(src) => a.push(src.to_string_lossy().into_owned()),
        None if !main.is_empty() => {
            a.extend(["-cp".into(), cwd.to_string_lossy().into_owned(), main]);
        }
        None => return Err("No main class or source file".into()),
    }
    a.extend(args);
    Ok(run(java, a, jdk_env()))
}

/// An Application configuration for a `main` in `file`: in its Gradle
/// project or Maven module, else run from its source.
fn application_run(file: &Path, r: &Runnable) -> Option<(String, Values)> {
    if !matches!(r.kind, RunnableKind::Main) {
        return None;
    }
    let text = std::fs::read_to_string(file).ok()?;
    let main = main_class(file, &text, r.line)?;
    let short = main.rsplit(['.', '$']).next().unwrap_or(&main).to_string();
    let mut v = Values::from([("mainClass".to_string(), main)]);
    if let Some(root) = gradle_root(file) {
        let project = project_path(&root, file);
        v.insert(
            "module".into(),
            if project.is_empty() {
                ":".into()
            } else {
                project
            },
        );
        v.insert(CWD.into(), root.to_string_lossy().into_owned());
    } else if let (Some(root), Some(module)) = (maven_root(file), maven_module(file)) {
        let rel = module
            .strip_prefix(&root)
            .ok()?
            .to_string_lossy()
            .replace('\\', "/");
        v.insert("module".into(), rel);
        v.insert(CWD.into(), root.to_string_lossy().into_owned());
    } else {
        v.insert("source".into(), file.to_string_lossy().into_owned());
        let dir = file.parent()?.to_string_lossy().into_owned();
        v.insert(CWD.into(), dir);
    }
    Some((short, v))
}

/// The Application type (D-467), IntelliJ's: a main class with its
/// arguments and VM options, built and run by the project's build tool (a
/// Gradle JavaExec task; Maven's compile and classpath, then `java`), or a
/// program outside a build run from its source.
pub fn application_type(icon: Option<oxide_render::Icon>) -> ConfigType {
    let field = |key: &'static str, title: &'static str, placeholder: &'static str| ConfigField {
        key,
        title,
        kind: FieldKind::Text,
        default: "",
        placeholder,
        help: "",
    };
    ConfigType {
        id: "application",
        name: "Application",
        icon,
        fields: vec![
            field("mainClass", "Main class", "demo.App"),
            field(
                "module",
                "Module",
                "Gradle project (:app) or Maven module (app); empty: the root",
            ),
            field(
                "source",
                "Source file",
                "A program outside a build: its .java file",
            ),
            field("args", "Program arguments", ""),
            field("vmOptions", "VM options", "-Xmx512m -Dkey=value"),
            ConfigField {
                key: CWD,
                title: "Working directory",
                kind: FieldKind::Text,
                default: "",
                placeholder: "Project root",
                help: "",
            },
        ],
        command: Box::new(|root, v| application(root, v, None)),
        debug: Some(Box::new(|root, v| {
            let port = free_port()?;
            let build = application(root, v, Some(port))?;
            let cwd = build.cwd.clone();
            Ok(waiting_plan(build, &cwd, port))
        })),
        runnables: Some(("jvm", Box::new(application_run))),
        detect: None,
        tests: None,
        for_tests: None,
        test_id: None,
        upgrade: None,
        build: None,
        destination: None,
        coverage: None,
    }
}

/// The Maven type (D-465): goals and arguments, in the build's folder,
/// non-interactive (`-B`), on the project's JDK.
pub fn maven_type(icon: Option<oxide_render::Icon>) -> ConfigType {
    ConfigType {
        id: "maven",
        name: "Maven",
        icon,
        fields: vec![
            ConfigField {
                key: "args",
                title: "Goals and arguments",
                kind: FieldKind::Text,
                default: "package",
                placeholder: "test -Dtest=CartTest -pl core -am",
                help: "",
            },
            ConfigField {
                key: CWD,
                title: "Maven project",
                kind: FieldKind::Text,
                default: "",
                placeholder: "Project root",
                help: "",
            },
        ],
        command: Box::new(|root, v| {
            let mut args = split_args(v.get("args").map_or("", |a| a.as_str()));
            if args.is_empty() {
                return Err("No Maven goals".into());
            }
            let cwd = folder(root, v.get(CWD));
            let (program, mut pre, _) = maven(&cwd);
            pre.push("-B".into());
            if maven_runs_tests(&args) {
                pre.push("-Dsurefire.reportFormat=plain".into());
                pre.push("-Dsurefire.useFile=false".into());
            }
            pre.append(&mut args);
            let env = java_home(&cwd)
                .map(|h| ("JAVA_HOME".to_string(), h.to_string_lossy().into_owned()))
                .into_iter()
                .collect();
            Ok(RunConfig {
                name: String::new(),
                program,
                args: pre,
                cwd,
                env,
                ..Default::default()
            })
        }),
        debug: Some(Box::new(maven_debug)),
        runnables: Some((
            "jvm",
            Box::new(|file, r| {
                let (name, args, root) = maven_run(file, r)?;
                Some((
                    name,
                    Values::from([
                        ("args".to_string(), join_args(&args)),
                        (CWD.to_string(), root.to_string_lossy().into_owned()),
                    ]),
                ))
            }),
        )),
        detect: Some(maven_detect),
        tests: Some(|v| {
            maven_runs_tests(&split_args(v.get("args").map_or("", |a| a.as_str())))
                .then_some(surefire_tests as TestFormat)
        }),
        for_tests: Some(maven_for_tests),
        test_id: Some(test_id),
        upgrade: None,
        build: None,
        destination: None,
        coverage: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listener_lines_become_events() {
        let mut t = GradleTests;
        let mut ev = |l: &str| t.line(l);
        assert!(matches!(
            ev(r#"##oxide-test {"event":"started","name":"demo.AppTest::greets"}"#).unwrap()[0],
            TestEvent::Started(ref n) if n == "demo.AppTest::greets"
        ));
        let failed = ev(r#"##oxide-test {"event":"failure","name":"demo.AppTest::fails","secs":0.006,"output":"expected: <2>"}"#).unwrap();
        assert!(
            matches!(&failed[0], TestEvent::Failed { name, secs: Some(_), output } if name == "demo.AppTest::fails" && output.contains("<2>"))
        );
        let passed = ev(r#"##oxide-test {"event":"success","name":"demo.AppTest::positive::[2] 2","secs":0E+1,"output":""}"#).unwrap();
        assert!(matches!(&passed[0], TestEvent::Passed { secs: Some(s), .. } if *s == 0.0));
        assert!(
            ev("> Task :app:test FAILED").is_none(),
            "Gradle's own lines stay output"
        );
    }

    #[test]
    fn reruns_filter_the_tests() {
        let v = Values::from([(
            "args".to_string(),
            ":app:test --tests 'x.Old' --info".to_string(),
        )]);
        let got = for_tests(
            &v,
            &[
                "demo.AppTest::fails".into(),
                "demo.AppTest::positive::[1] 1".into(),
                "demo.Other".into(),
            ],
        );
        assert_eq!(
            split_args(&got["args"]),
            [
                ":app:test",
                "--tests",
                "demo.AppTest.fails",
                "--tests",
                "demo.AppTest.positive",
                "--tests",
                "demo.Other",
                "--info",
                "--rerun"
            ]
        );
    }

    fn temp(name: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let d = std::env::temp_dir().join(format!("oxide-gradle-{name}-{nanos}"));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Runnables run in the build's folder, on their Gradle project.
    #[test]
    fn runnables_and_projects() {
        let dir = temp("runnables");
        std::fs::write(
            dir.join("settings.gradle.kts"),
            "include(\"app\", \"libs:core\")\n",
        )
        .unwrap();
        std::fs::create_dir_all(dir.join("app/src/test/java/demo")).unwrap();
        std::fs::create_dir_all(dir.join("libs/core/src/main/java")).unwrap();
        std::fs::write(
            dir.join("app/build.gradle.kts"),
            "plugins {\n    application\n}\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("libs/core/build.gradle.kts"),
            "plugins { `java-library` }\n",
        )
        .unwrap();
        let test = dir.join("app/src/test/java/demo/AppTest.java");
        assert_eq!(gradle_root(&test), Some(dir.clone()));
        assert_eq!(project_path(&dir, &test), ":app");
        assert_eq!(
            project_path(&dir, &dir.join("libs/core/src/main/java/C.java")),
            ":libs:core"
        );
        let r = |kind| Runnable { line: 0, kind };
        let (name, args, cwd) = run(
            &test,
            &r(RunnableKind::Test {
                path: vec!["demo.AppTest".into(), "greets".into()],
            }),
        )
        .unwrap();
        assert_eq!(name, "greets");
        assert_eq!(
            args,
            [":app:test", "--tests", "demo.AppTest.greets", "--rerun"]
        );
        assert_eq!(cwd, dir);
        let main = run(
            &dir.join("app/src/main/java/demo/App.java"),
            &r(RunnableKind::Main),
        )
        .unwrap();
        assert_eq!(main.1, [":app:run"]);
        assert!(
            run(
                &dir.join("libs/core/src/main/java/C.java"),
                &r(RunnableKind::Main)
            )
            .is_none(),
            "no application plugin there"
        );
        let found: Vec<String> = detect(&dir).into_iter().map(|(n, _)| n).collect();
        assert_eq!(found, ["gradle build", "gradle test", "gradle run"]);
        assert!(runs_tests(&[":app:test".into()]) && runs_tests(&["integrationTest".into()]));
        assert!(!runs_tests(&["build".into(), "--tests".into()]));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Surefire's plain report, as 3.5 prints it (a nested class's tests
    /// under the outer class's name).
    #[test]
    fn surefire_lines_become_events() {
        let mut t = SurefireTests::default();
        let mut all = Vec::new();
        for l in [
            "[INFO] Running shop.CartTest",
            "[ERROR] Tests run: 4, Failures: 1, Errors: 0, Skipped: 0, Time elapsed: 0.030 s <<< FAILURE! -- in shop.CartTest",
            "[ERROR] shop.CartTest.counts(int)[1] -- Time elapsed: 0.008 s",
            "[ERROR] shop.CartTest.adds -- Time elapsed: 0 s",
            "[ERROR] shop.CartTest.fails -- Time elapsed: 0.002 s <<< FAILURE!",
            "org.opentest4j.AssertionFailedError: expected: <2> but was: <0>",
            "\tat shop.CartTest.fails(CartTest.java:19)",
            "",
            "[INFO] Tests run: 1, Failures: 0, Errors: 0, Skipped: 0, Time elapsed: 0.010 s -- in shop.OtherTest$Inner",
            "[INFO] shop.OtherTest.deep -- Time elapsed: 0.006 s",
            "[ERROR] Tests run: 3, Failures: 0, Errors: 1, Skipped: 1, Time elapsed: 0.019 s <<< FAILURE! -- in shop.OtherTest",
            "[ERROR] shop.OtherTest.later skipped",
            "[ERROR] shop.OtherTest.boom -- Time elapsed: 0.002 s <<< ERROR!",
            "java.lang.IllegalStateException: bang",
            "[INFO] Results:",
        ] {
            all.extend(t.line(l).unwrap_or_default());
        }
        let got: Vec<String> = all
            .iter()
            .map(|e| match e {
                TestEvent::Passed { name, .. } => format!("pass {name}"),
                TestEvent::Failed { name, output, .. } => {
                    format!("fail {name}: {}", output.lines().next().unwrap_or(""))
                }
                TestEvent::Ignored(n) => format!("skip {n}"),
                TestEvent::Started(n) => format!("start {n}"),
                _ => "other".into(),
            })
            .collect();
        assert_eq!(
            got,
            [
                "pass shop.CartTest::counts::[1]",
                "pass shop.CartTest::adds",
                "start shop.CartTest::fails",
                "fail shop.CartTest::fails: org.opentest4j.AssertionFailedError: expected: <2> but was: <0>",
                "pass shop.OtherTest$Inner::deep",
                "skip shop.OtherTest::later",
                "start shop.OtherTest::boom",
                "fail shop.OtherTest::boom: java.lang.IllegalStateException: bang",
            ]
        );
        assert!(
            t.line("[INFO] BUILD FAILURE").is_none(),
            "Maven's own lines stay output"
        );
    }

    #[test]
    fn maven_reruns_filter_the_tests() {
        let v = Values::from([(
            "args".to_string(),
            "test -Dtest=Old -pl core -am".to_string(),
        )]);
        let got = maven_for_tests(
            &v,
            &[
                "shop.CartTest::fails".into(),
                "shop.CartTest::counts::[1]".into(),
                "shop.OtherTest".into(),
            ],
        );
        assert_eq!(
            split_args(&got["args"]),
            [
                "test",
                "-pl",
                "core",
                "-am",
                "-Dtest=shop.CartTest#fails,shop.CartTest#counts,shop.OtherTest",
                "-Dsurefire.failIfNoSpecifiedTests=false"
            ]
        );
        let compile = Values::from([("args".to_string(), "compile".to_string())]);
        assert_eq!(
            split_args(&maven_for_tests(&compile, &["a.B".into()])["args"])[..2],
            ["test", "compile"]
        );
        assert!(maven_runs_tests(&["verify".into()]));
        assert!(!maven_runs_tests(&["install".into(), "-DskipTests".into()]));
        assert!(!maven_runs_tests(&["compile".into()]));
    }

    /// A module's tests run from the build's folder on that module (and
    /// what it needs).
    #[test]
    fn maven_runnables_and_modules() {
        let dir = temp("maven");
        std::fs::create_dir_all(dir.join("core/src/test/java/shop")).unwrap();
        std::fs::write(dir.join("pom.xml"), "<project/>").unwrap();
        std::fs::write(dir.join("core/pom.xml"), "<project/>").unwrap();
        let test = dir.join("core/src/test/java/shop/CartTest.java");
        assert_eq!(maven_root(&test), Some(dir.clone()));
        assert_eq!(maven_module(&test), Some(dir.join("core")));
        let r = |kind| Runnable { line: 0, kind };
        let (name, args, cwd) = maven_run(
            &test,
            &r(RunnableKind::Test {
                path: vec!["shop.CartTest".into(), "adds".into()],
            }),
        )
        .unwrap();
        assert_eq!(name, "adds");
        assert_eq!(
            args,
            [
                "test",
                "-Dtest=shop.CartTest#adds",
                "-pl",
                "core",
                "-am",
                "-Dsurefire.failIfNoSpecifiedTests=false"
            ]
        );
        assert_eq!(cwd, dir);
        let (name, args, _) = maven_run(
            &test,
            &r(RunnableKind::TestGroup {
                path: vec!["shop.CartTest$Inner".into()],
            }),
        )
        .unwrap();
        assert_eq!(name, "Inner");
        assert_eq!(args[1], "-Dtest=shop.CartTest$Inner");
        assert!(maven_run(&test, &r(RunnableKind::Main)).is_none());
        assert!(gradle_root(&test).is_none(), "not Gradle's");
        let found: Vec<String> = maven_detect(&dir).into_iter().map(|(n, _)| n).collect();
        assert_eq!(found, ["mvn package", "mvn test"]);
        std::fs::write(dir.join("mvnw"), "").unwrap();
        assert_eq!(maven(&dir).2, "./mvnw", "the wrapper first");
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// When the JVM to debug is starting, from each tool's output.
    #[test]
    fn jvm_starting_lines() {
        for l in [
            "Listening for transport dt_socket at address: 52345",
            "[INFO]  T E S T S",
            "> Task :app:test",
            "> Task :test",
            "> Task :app:run",
            "> Task :integrationTest",
        ] {
            assert!(jvm_starting(l).is_some(), "{l}");
        }
        for l in [
            "> Task :app:compileJava",
            "[INFO] Running shop.CartTest",
            "BUILD SUCCESSFUL",
        ] {
            assert!(jvm_starting(l).is_none(), "{l}");
        }
        assert!(jdwp_waits(5005).ends_with("suspend=y,address=127.0.0.1:5005"));
        assert!(free_port().unwrap() > 0);
    }

    /// Debugging Gradle runs a test or JavaExec task with OxIDE's debug
    /// script on a chosen port; Maven, Surefire's debug option; both started
    /// waiting, with Java's server hosting the debugger.
    #[test]
    fn debug_plans() {
        let dir = temp("debug");
        std::fs::write(dir.join("settings.gradle.kts"), "").unwrap();
        let gradle = |args: &str| {
            gradle_debug(
                &dir,
                &Values::from([
                    ("args".to_string(), args.to_string()),
                    (CWD.to_string(), String::new()),
                ]),
            )
        };
        let plan = gradle(":app:test --tests 'demo.AppTest' --rerun").unwrap();
        assert_eq!(plan.language, "jvm");
        assert_eq!(plan.hosted_by, Some(dir.join("OxIDE.java")));
        let build = plan.build.as_ref().unwrap();
        let port = build
            .args
            .iter()
            .find_map(|a| a.strip_prefix("-Doxide.debugPort="))
            .expect("a port");
        assert!(port.parse::<u16>().is_ok());
        assert_eq!(
            build.args.iter().filter(|a| *a == "--init-script").count(),
            2,
            "the debug script and the test listener"
        );
        assert!(build.args.ends_with(&[
            ":app:test".into(),
            "--tests".into(),
            "demo.AppTest".into(),
            "--rerun".into()
        ]));
        // Reload Changed Classes builds the classes again (D-480).
        let reload = plan.reload.as_ref().expect("a reload build");
        assert!(
            reload
                .args
                .ends_with(&["classes".into(), "testClasses".into()])
        );
        assert!(gradle(":app:run").is_ok());
        assert!(gradle("build").is_err(), "nothing to debug");
        // A Maven build now (the Gradle one gone).
        std::fs::remove_file(dir.join("settings.gradle.kts")).unwrap();
        std::fs::write(dir.join("pom.xml"), "<project/>").unwrap();
        let maven = |args: &str| {
            maven_debug(
                &dir,
                &Values::from([
                    ("args".to_string(), args.to_string()),
                    (CWD.to_string(), String::new()),
                ]),
            )
        };
        let plan = maven("test -Dtest=shop.CartTest#adds").unwrap();
        let build = plan.build.as_ref().unwrap();
        assert!(
            build
                .args
                .iter()
                .any(|a| a.starts_with("-Dmaven.surefire.debug=-agentlib:jdwp=")
                    && a.contains("suspend=y"))
        );
        assert!(maven("compile").is_err());
        assert!(
            plan.reload
                .as_ref()
                .is_some_and(|r| r.args.ends_with(&["compile".into(), "test-compile".into()]))
        );
        assert!(
            reload_build(&temp("plain")).is_none(),
            "no build, no reload"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A `main`'s class, from where it is in its file.
    #[test]
    fn main_classes() {
        let java = "package demo;\n\npublic class App {\n    public static void main(String[] a) {}\n\n    static class Inner {\n        public static void main(String[] a) {}\n    }\n}\n";
        assert_eq!(
            main_class(Path::new("App.java"), java, 3).as_deref(),
            Some("demo.App")
        );
        assert_eq!(
            main_class(Path::new("App.java"), java, 6).as_deref(),
            Some("demo.App$Inner")
        );
        let compact = "void main() {\n    IO.println(1);\n}\n";
        assert_eq!(
            main_class(Path::new("Hi.java"), compact, 0).as_deref(),
            Some("Hi")
        );
        let kt = "package demo\n\nfun main() {\n}\n";
        assert_eq!(
            main_class(Path::new("main.kt"), kt, 2).as_deref(),
            Some("demo.MainKt")
        );
        let named = "@file:JvmName(\"Tool\")\npackage demo\n\nfun main() {}\n";
        assert_eq!(
            main_class(Path::new("t.kt"), named, 3).as_deref(),
            Some("demo.Tool")
        );
        let object = "package demo\n\nobject Runner {\n    @JvmStatic\n    fun main(args: Array<String>) {}\n}\n";
        assert_eq!(
            main_class(Path::new("R.kt"), object, 4).as_deref(),
            Some("demo.Runner")
        );
        let companion = "class Svc {\n    companion object {\n        @JvmStatic fun main(args: Array<String>) {}\n    }\n}\n";
        assert_eq!(
            main_class(Path::new("Svc.kt"), companion, 2).as_deref(),
            Some("Svc")
        );
    }

    /// An Application runs with its build tool, else from its source.
    #[test]
    fn application_commands() {
        let dir = temp("application");
        let values = |pairs: &[(&str, &str)]| -> Values {
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect()
        };
        // Gradle: the run script's JavaExec task in the project.
        std::fs::write(dir.join("settings.gradle.kts"), "").unwrap();
        std::fs::create_dir_all(dir.join("app/src/main/java/demo")).unwrap();
        std::fs::write(dir.join("app/build.gradle.kts"), "plugins { java }\n").unwrap();
        let main = dir.join("app/src/main/java/demo/App.java");
        std::fs::write(
            &main,
            "package demo;\nclass App {\n    public static void main(String[] a) {}\n}\n",
        )
        .unwrap();
        let (name, v) = application_run(
            &main,
            &Runnable {
                line: 2,
                kind: RunnableKind::Main,
            },
        )
        .unwrap();
        assert_eq!(name, "App");
        assert_eq!(v["mainClass"], "demo.App");
        assert_eq!(v["module"], ":app");
        let mut v = v;
        v.insert("args".into(), "one 'two words'".into());
        let c = application(&dir, &v, None).unwrap();
        assert_eq!(c.args.last().unwrap(), ":app:oxideRun");
        assert!(c.args.contains(&"-q".to_string()));
        assert!(
            c.args
                .contains(&r#"-Doxide.args=["one","two words"]"#.to_string())
        );
        let d = application(&dir, &v, Some(5005)).unwrap();
        assert!(d.args.contains(&"-Doxide.debugPort=5005".to_string()));
        assert!(
            !d.args.contains(&"-q".to_string()),
            "Gradle says when the task starts"
        );
        // Maven: the launcher builds, then runs `java` on the classpath.
        let m = temp("application-maven");
        std::fs::write(m.join("pom.xml"), "<project/>").unwrap();
        let mv = values(&[("mainClass", "shop.app.Main"), ("module", "app"), (CWD, "")]);
        let c = application(&m, &mv, Some(5006)).unwrap();
        assert!(c.args[0].ends_with("OxideRun.java"));
        assert!(c.args[2].ends_with("app/target/classes"));
        let sep = c.args.iter().position(|a| a == "--").unwrap();
        assert!(c.args[..sep].contains(&"dependency:build-classpath".to_string()));
        assert!(c.args[..sep].windows(3).any(|w| w == ["-pl", "app", "-am"]));
        assert!(
            c.args[sep..]
                .iter()
                .any(|a| a.contains("address=127.0.0.1:5006"))
        );
        assert_eq!(c.args.last().unwrap(), "shop.app.Main");
        // Outside a build: Java's source launcher.
        let s = temp("application-single");
        let hello = s.join("Hello.java");
        std::fs::write(
            &hello,
            "class Hello {\n    public static void main(String[] a) {}\n}\n",
        )
        .unwrap();
        let (_, v) = application_run(
            &hello,
            &Runnable {
                line: 1,
                kind: RunnableKind::Main,
            },
        )
        .unwrap();
        assert_eq!(v["source"], hello.to_string_lossy());
        let c = application(&s, &v, None).unwrap();
        assert_eq!(c.args, [hello.to_string_lossy().into_owned()]);
        assert!(application(&s, &values(&[]), None).is_err());
        for d in [dir, m, s] {
            std::fs::remove_dir_all(d).unwrap();
        }
    }
}
