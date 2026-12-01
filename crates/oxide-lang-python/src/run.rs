//! Python's run configuration types (D-521, ADR 0011), PyCharm's:
//!
//! - **Python:** a script, or a module (`-m`), with its parameters, on the
//!   project's interpreter. The ▶ on `if __name__ == "__main__":` makes one
//!   for the file, in its folder (as PyCharm does).
//! - **Python Tests:** pytest or unittest (Automatic: pytest where the
//!   project uses it, else unittest), for a file or folder, some of its
//!   tests, or all. The ▶ on a test function, class or method makes one,
//!   in the project's folder.
//!   - **Results:** OxIDE's reporters stream `##oxide-test {json}` lines
//!     (`reporters/`): a pytest plugin (`-p oxide_pytest`, on
//!     `PYTHONPATH`), and a unittest runner that takes the same names.
//!   - **Names:** `file::Class::test`, the file relative to the working
//!     folder, as pytest's node ids.
//!
//! **The interpreter:** the configuration's, else the project's virtual
//! environment (`.venv`, `venv` or `env` at its folder or above, as uv,
//! Poetry's in-project setting and `python -m venv` make them), else
//! `python3` (`python` on Windows).
//!
//! The only file of the language that runs Python (D-174).

use std::path::{Path, PathBuf};

use oxide_workbench::language::RunnableKind;
use oxide_workbench::profile::{DebugPlan, RunConfig};
use oxide_workbench::run_configs::{
    CWD, ConfigField, ConfigType, FieldKind, Values, folder, split_args,
};
use oxide_workbench::test_runner::{TestEvent, TestFormat, TestOutput};

const INTERPRETER: &str = "interpreter";
const RUNNER: &str = "runner";

fn get<'a>(v: &'a Values, key: &str) -> &'a str {
    v.get(key).map_or("", |s| s.trim())
}

/// The interpreter of a virtual environment at `dir` or above.
pub fn venv_python(dir: &Path) -> Option<PathBuf> {
    let exe = if cfg!(windows) {
        "Scripts/python.exe"
    } else {
        "bin/python"
    };
    dir.ancestors()
        .flat_map(|d| [".venv", "venv", "env"].map(|v| d.join(v).join(exe)))
        .find(|p| p.is_file())
}

/// The project's interpreter, when the profile knows it (D-524): chosen in
/// Settings, or Poetry's environment outside the project. Empty: found
/// from the folder.
static PROJECT_INTERPRETER: std::sync::RwLock<String> = std::sync::RwLock::new(String::new());

/// Set the project's interpreter (the Python profile, D-524); empty for
/// the folder's own.
pub fn set_project_interpreter(path: &str) {
    if let Ok(mut p) = PROJECT_INTERPRETER.write() {
        *p = path.to_string();
    }
}

/// The project's interpreter, if the profile set one.
pub fn project_interpreter() -> Option<PathBuf> {
    let p = PROJECT_INTERPRETER.read().ok()?;
    (!p.is_empty()).then(|| PathBuf::from(p.as_str()))
}

/// The interpreter to run with in `dir`: `chosen`, else the project's
/// (D-524), else the folder's virtual environment's, else the system's.
pub fn interpreter(dir: &Path, chosen: &str) -> String {
    if !chosen.is_empty() {
        return chosen.to_string();
    }
    if let Some(p) = project_interpreter() {
        return p.to_string_lossy().into_owned();
    }
    venv_python(dir).map_or_else(
        || if cfg!(windows) { "python" } else { "python3" }.to_string(),
        |p| p.to_string_lossy().into_owned(),
    )
}

/// The project folder of a Python file: the nearest folder above it with a
/// project file (`pyproject.toml`, `setup.py`, …), else its own folder.
pub fn project_dir(file: &Path) -> Option<PathBuf> {
    const MARKERS: &[&str] = &[
        "pyproject.toml",
        "setup.py",
        "setup.cfg",
        "pytest.ini",
        "tox.ini",
        "requirements.txt",
        ".git",
    ];
    let dir = file.parent()?;
    Some(
        dir.ancestors()
            .find(|d| MARKERS.iter().any(|m| d.join(m).exists()))
            .unwrap_or(dir)
            .to_path_buf(),
    )
}

/// A test runner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Runner {
    Pytest,
    Unittest,
}

/// Automatic: pytest where the project uses it (its configuration, a
/// `conftest.py`, a dependency on it, or installed in its environment),
/// else unittest, which comes with Python.
pub fn detect_runner(dir: &Path) -> Runner {
    let mentions = |f: &str| {
        std::fs::read_to_string(dir.join(f)).is_ok_and(|t| t.to_lowercase().contains("pytest"))
    };
    let installed = venv_python(dir).is_some_and(|p| {
        p.parent().is_some_and(|bin| {
            bin.join(if cfg!(windows) {
                "pytest.exe"
            } else {
                "pytest"
            })
            .is_file()
        })
    });
    let uses = ["pytest.ini", "conftest.py"]
        .iter()
        .any(|f| dir.join(f).is_file())
        || [
            "pyproject.toml",
            "setup.cfg",
            "tox.ini",
            "requirements.txt",
            "requirements-dev.txt",
            "dev-requirements.txt",
        ]
        .iter()
        .any(|f| mentions(f))
        || installed;
    if uses {
        Runner::Pytest
    } else {
        Runner::Unittest
    }
}

/// Where OxIDE's reporters are written for Python to load: a folder of the
/// temporary directory, by version, written once.
fn reporter_dir() -> Result<PathBuf, String> {
    let sources = [
        ("oxide_pytest.py", PYTEST_PLUGIN),
        ("oxide_unittest.py", UNITTEST_RUNNER),
    ];
    let dir = std::env::temp_dir().join(format!(
        "oxide-python-reporters-{}",
        hash(PYTEST_PLUGIN) ^ hash(UNITTEST_RUNNER)
    ));
    for (name, source) in sources {
        let path = dir.join(name);
        if std::fs::read_to_string(&path).ok().as_deref() != Some(source) {
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            std::fs::write(&path, source).map_err(|e| e.to_string())?;
        }
    }
    Ok(dir)
}

fn hash(s: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

const PYTEST_PLUGIN: &str = include_str!("reporters/oxide_pytest.py");
const UNITTEST_RUNNER: &str = include_str!("reporters/oxide_unittest.py");

fn field(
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

fn interpreter_field() -> ConfigField {
    field(
        INTERPRETER,
        "Interpreter",
        "The project's (.venv), else python3",
        "A Python to run with; empty: the project's virtual environment's, else the system's",
    )
}

fn cwd_field() -> ConfigField {
    field(CWD, "Working directory", "Project root", "")
}

/// The Python configuration type: a script or a module.
pub fn script_type(icon: Option<oxide_render::Icon>) -> ConfigType {
    ConfigType {
        id: "python",
        name: "Python",
        icon,
        fields: vec![
            ConfigField {
                key: "kind",
                title: "Run",
                kind: FieldKind::Choice(vec![("script", "Script path"), ("module", "Module name")]),
                default: "script",
                placeholder: "",
                help: "",
            },
            field(
                "target",
                "Script or module",
                "main.py",
                "A script, or a module for `-m`",
            ),
            field("args", "Parameters", "", "Passed to the script"),
            interpreter_field(),
            field(
                "options",
                "Interpreter options",
                "",
                "Before the script (`-X dev`, `-O`)",
            ),
            cwd_field(),
        ],
        command: Box::new(script_command),
        debug: Some(Box::new(|root, v| debug_plan(script_command(root, v)?))),
        runnables: Some((
            "python",
            Box::new(|file, r| {
                if !matches!(r.kind, RunnableKind::Main) {
                    return None;
                }
                let dir = file.parent()?;
                let name = file.file_name()?.to_string_lossy().into_owned();
                Some((
                    name.trim_end_matches(".py").to_string(),
                    Values::from([
                        ("kind".to_string(), "script".to_string()),
                        ("target".to_string(), name),
                        ("args".to_string(), String::new()),
                        (INTERPRETER.to_string(), String::new()),
                        ("options".to_string(), String::new()),
                        (CWD.to_string(), dir.to_string_lossy().into_owned()),
                    ]),
                ))
            }),
        )),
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

/// The Python type's command: the interpreter running a script or module.
fn script_command(root: &Path, v: &Values) -> Result<RunConfig, String> {
    let cwd = folder(root, v.get(CWD));
    let target = get(v, "target");
    if target.is_empty() {
        return Err("No script or module to run".into());
    }
    let mut args = split_args(get(v, "options"));
    if get(v, "kind") == "module" {
        args.extend(["-m".to_string(), target.to_string()]);
    } else {
        args.push(target.to_string());
    }
    args.extend(split_args(get(v, "args")));
    Ok(RunConfig {
        name: String::new(),
        program: interpreter(&cwd, get(v, INTERPRETER)),
        args,
        cwd,
        env: vec![("PYTHONUNBUFFERED".into(), "1".into())],
        ..Default::default()
    })
}

/// The test names to run: each line of `tests` under `target` (or alone
/// without one), else `target`, else nothing (all of them).
fn test_targets(target: &str, tests: &str) -> Vec<String> {
    let lines: Vec<&str> = tests
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    match (target.is_empty(), lines.is_empty()) {
        (_, false) if !target.is_empty() => {
            lines.iter().map(|l| format!("{target}::{l}")).collect()
        }
        (_, false) => lines.iter().map(|l| l.to_string()).collect(),
        (false, true) => vec![target.to_string()],
        (true, true) => Vec::new(),
    }
}

/// The command running tests: the runner on the interpreter, with OxIDE's
/// reporter.
fn test_command(cwd: &Path, v: &Values) -> Result<RunConfig, String> {
    let runner = match get(v, RUNNER) {
        "pytest" => Runner::Pytest,
        "unittest" => Runner::Unittest,
        _ => detect_runner(cwd),
    };
    let reporters = reporter_dir()?;
    let targets = test_targets(get(v, "target"), get(v, "tests"));
    let extra = split_args(get(v, "args"));
    let mut env = vec![("PYTHONUNBUFFERED".to_string(), "1".to_string())];
    let args: Vec<String> = match runner {
        Runner::Pytest => {
            // The plugin from OxIDE's folder, before the project's path.
            let sep = if cfg!(windows) { ";" } else { ":" };
            let path = match std::env::var("PYTHONPATH") {
                Ok(p) if !p.is_empty() => format!("{}{sep}{p}", reporters.display()),
                _ => reporters.display().to_string(),
            };
            env.push(("PYTHONPATH".into(), path));
            ["-m", "pytest", "-p", "oxide_pytest"]
                .into_iter()
                .map(String::from)
                .chain(extra)
                .chain(targets)
                .collect()
        }
        Runner::Unittest => std::iter::once(
            reporters
                .join("oxide_unittest.py")
                .to_string_lossy()
                .into_owned(),
        )
        .chain(targets)
        .collect(),
    };
    Ok(RunConfig {
        name: String::new(),
        program: interpreter(cwd, get(v, INTERPRETER)),
        args,
        cwd: cwd.to_path_buf(),
        env,
        ..Default::default()
    })
}

/// The Python Tests configuration type.
pub fn tests_type(icon: Option<oxide_render::Icon>) -> ConfigType {
    ConfigType {
        id: "python-tests",
        name: "Python Tests",
        icon,
        fields: vec![
            ConfigField {
                key: RUNNER,
                title: "Test runner",
                kind: FieldKind::Choice(vec![
                    ("auto", "Automatic"),
                    ("pytest", "pytest"),
                    ("unittest", "unittest"),
                ]),
                default: "auto",
                placeholder: "",
                help: "Automatic: pytest where the project uses it, else unittest",
            },
            field(
                "target",
                "Tests",
                "tests/test_app.py",
                "A test file or folder; empty: all of them",
            ),
            field(
                "tests",
                "Test",
                "",
                "Class::test, a class, or a function; empty: every test in Tests",
            ),
            field("args", "Arguments", "", "Passed to pytest"),
            interpreter_field(),
            cwd_field(),
        ],
        command: Box::new(|root, v| test_command(&folder(root, v.get(CWD)), v)),
        debug: Some(Box::new(|root, v| {
            debug_plan(test_command(&folder(root, v.get(CWD)), v)?)
        })),
        runnables: Some((
            "python",
            Box::new(|file, r| {
                let path = match &r.kind {
                    RunnableKind::Test { path } | RunnableKind::TestGroup { path } => path,
                    RunnableKind::Main
                    | RunnableKind::Command { .. }
                    | RunnableKind::Entry { .. } => return None,
                };
                let dir = project_dir(file)?;
                let rel = file
                    .strip_prefix(&dir)
                    .ok()?
                    .to_string_lossy()
                    .replace('\\', "/");
                Some((
                    path.join("."),
                    Values::from([
                        (RUNNER.to_string(), "auto".to_string()),
                        ("target".to_string(), rel),
                        ("tests".to_string(), path.join("::")),
                        ("args".to_string(), String::new()),
                        (INTERPRETER.to_string(), String::new()),
                        (CWD.to_string(), dir.to_string_lossy().into_owned()),
                    ]),
                ))
            }),
        )),
        upgrade: None,
        detect: Some(detect),
        tests: Some(|_| Some(py_tests as TestFormat)),
        // Tests by their full names, with no target.
        for_tests: Some(|v, tests| {
            let mut out = v.clone();
            out.insert("target".into(), String::new());
            out.insert("tests".into(), tests.join("\n"));
            out
        }),
        test_id: Some(|file, r| {
            let path = match &r.kind {
                RunnableKind::Test { path } | RunnableKind::TestGroup { path } => path,
                RunnableKind::Main | RunnableKind::Command { .. } | RunnableKind::Entry { .. } => {
                    return None;
                }
            };
            let dir = project_dir(file)?;
            let rel = file
                .strip_prefix(&dir)
                .ok()?
                .to_string_lossy()
                .replace('\\', "/");
            Some(
                std::iter::once(rel)
                    .chain(path.iter().cloned())
                    .collect::<Vec<_>>()
                    .join("::"),
            )
        }),
        build: None,
        destination: None,
        coverage: None,
    }
}

/// The configurations a Python project suggests: its tests, if it has a
/// `tests` folder or test files at its root.
fn detect(root: &Path) -> Vec<(String, Values)> {
    let has_tests = root.join("tests").is_dir()
        || root.join("test").is_dir()
        || std::fs::read_dir(root).is_ok_and(|d| {
            d.flatten()
                .any(|e| crate::runnables::is_test_file(&e.path()))
        });
    let python = [
        "pyproject.toml",
        "setup.py",
        "setup.cfg",
        "requirements.txt",
    ]
    .iter()
    .any(|f| root.join(f).is_file());
    if !(has_tests && python) {
        return Vec::new();
    }
    let name = match detect_runner(root) {
        Runner::Pytest => "pytest",
        Runner::Unittest => "unittest",
    };
    vec![(
        format!(
            "{name} in {}",
            root.file_name()
                .map_or(String::new(), |n| n.to_string_lossy().into_owned())
        ),
        Values::from([
            (RUNNER.to_string(), "auto".to_string()),
            ("target".to_string(), String::new()),
            ("tests".to_string(), String::new()),
            ("args".to_string(), String::new()),
            (INTERPRETER.to_string(), String::new()),
            (CWD.to_string(), String::new()),
        ]),
    )]
}

/// debugpy, for projects whose environment hasn't got it (D-525): PyPI's
/// universal wheel (MIT; pure Python, without the optional speed-ups).
pub fn debugpy_download() -> oxide_workbench::language::ServerDownload {
    oxide_workbench::language::ServerDownload {
        what: "debugpy 1.8.22",
        folder: "debugpy-1.8.22",
        files: vec![oxide_workbench::language::DownloadFile {
            os: "any",
            arch: "any",
            url: "https://files.pythonhosted.org/packages/56/3d/c7dc9f35bc9e22cdb53679f844bee40fd5cff871862f60595869a433400d/debugpy-1.8.22-py2.py3-none-any.whl",
            checksum: "a9e9d3550e15ca479c59333e90845029190531f0cacfedab3b815a57bd913947",
            bytes: 5_374_857,
        }],
        prune: Vec::new(),
    }
}

/// Whether the interpreter's virtual environment has debugpy; `None` when
/// it isn't one (a system Python: it may, or may not).
fn has_debugpy(interpreter: &str) -> Option<bool> {
    let env = Path::new(interpreter).parent()?.parent()?;
    if !env.join("pyvenv.cfg").is_file() {
        return None;
    }
    let windows = env.join("Lib/site-packages/debugpy").is_dir();
    let unix = std::fs::read_dir(env.join("lib")).is_ok_and(|d| {
        d.flatten()
            .any(|e| e.path().join("site-packages/debugpy").is_dir())
    });
    Some(windows || unix)
}

/// Debugging a command (D-522): debugpy's adapter on the same interpreter,
/// launching what the command runs (a script or `-m module`, its options
/// and arguments) in the same folder and environment. Test reporters stay
/// quiet: a debug session's output isn't the test runner's.
fn debug_plan(c: RunConfig) -> Result<DebugPlan, String> {
    // The environment's own debugpy, else OxIDE's (D-525), downloaded once
    // and run by its path, as VS Code runs the one it bundles; it puts
    // itself into the program it launches.
    let (adapter_args, download) = if has_debugpy(&c.program) == Some(true) {
        (vec!["-m".to_string(), "debugpy.adapter".to_string()], None)
    } else {
        let d = debugpy_download();
        let dir = d.dir().ok_or("There's no data folder to keep debugpy in")?;
        (
            vec![dir.join("debugpy/adapter").to_string_lossy().into_owned()],
            Some(d),
        )
    };
    let mut python_args = Vec::new();
    let mut i = 0;
    while i < c.args.len() && c.args[i].starts_with('-') && c.args[i] != "-m" {
        python_args.push(c.args[i].clone());
        // `-X dev`, `-W error`: the option's value.
        if matches!(c.args[i].as_str(), "-X" | "-W" | "-Q") && i + 1 < c.args.len() {
            python_args.push(c.args[i + 1].clone());
            i += 1;
        }
        i += 1;
    }
    let mut launch = serde_json::json!({
        "request": "launch",
        "python": [c.program],
        "pythonArgs": python_args,
        "cwd": c.cwd,
        "console": "internalConsole",
        "justMyCode": true,
        "showReturnValue": true,
    });
    let rest: Vec<String> = match c.args.get(i).map(String::as_str) {
        Some("-m") => {
            let module = c.args.get(i + 1).ok_or("No module to debug")?;
            launch["module"] = module.clone().into();
            c.args[i + 2..].to_vec()
        }
        Some(script) => {
            launch["program"] = c.cwd.join(script).to_string_lossy().into_owned().into();
            c.args[i + 1..].to_vec()
        }
        None => return Err("No script or module to debug".into()),
    };
    // OxIDE's pytest plugin stays loaded (its names), but quiet.
    launch["args"] = rest.into();
    let mut env: serde_json::Map<String, serde_json::Value> = c
        .env
        .iter()
        .map(|(k, v)| (k.clone(), v.clone().into()))
        .collect();
    env.insert("OXIDE_TEST_EVENTS".into(), "0".into());
    launch["env"] = env.into();
    Ok(DebugPlan {
        name: String::new(),
        language: "python",
        build: None,
        waits: None,
        hosted_by: None,
        reload: None,
        adapter: Some((c.program, adapter_args)),
        download,
        launch: Box::new(move |_| Ok(launch)),
    })
}

/// Reads OxIDE's reporters' `##oxide-test` lines; anything else is the
/// program's.
struct PyTests;

fn py_tests() -> Box<dyn TestOutput> {
    Box::new(PyTests)
}

impl TestOutput for PyTests {
    fn line(&mut self, line: &str) -> Option<Vec<TestEvent>> {
        let json = line.trim().strip_prefix("##oxide-test ")?;
        let v: serde_json::Value = serde_json::from_str(json).ok()?;
        let name = v["name"].as_str().unwrap_or("").to_string();
        let secs = v["duration"].as_f64();
        let output = v["message"].as_str().unwrap_or("").to_string();
        Some(vec![match v["event"].as_str()? {
            "suite" => TestEvent::SuiteStarted(v["count"].as_u64().unwrap_or(0) as usize),
            "started" => TestEvent::Started(name),
            "passed" => TestEvent::Passed { name, secs, output },
            "failed" => TestEvent::Failed { name, secs, output },
            _ => TestEvent::Ignored(name),
        }])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxide_workbench::language::Runnable;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("oxide-python-run-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_projects_interpreter_and_runner() {
        let dir = scratch("interp");
        std::fs::create_dir_all(dir.join("src/app")).unwrap();
        assert_eq!(
            interpreter(&dir.join("src/app"), ""),
            if cfg!(windows) { "python" } else { "python3" }
        );
        assert_eq!(
            interpreter(&dir, "/usr/bin/python3.12"),
            "/usr/bin/python3.12"
        );
        let bin = dir
            .join(".venv")
            .join(if cfg!(windows) { "Scripts" } else { "bin" });
        std::fs::create_dir_all(&bin).unwrap();
        let py = bin.join(if cfg!(windows) {
            "python.exe"
        } else {
            "python"
        });
        std::fs::write(&py, "").unwrap();
        assert_eq!(interpreter(&dir.join("src/app"), ""), py.to_string_lossy());
        assert_eq!(detect_runner(&dir), Runner::Unittest);
        std::fs::write(
            dir.join("pyproject.toml"),
            "[dependency-groups]\ndev = [\"pytest>=8\"]\n",
        )
        .unwrap();
        assert_eq!(detect_runner(&dir), Runner::Pytest);
        std::fs::write(dir.join("pyproject.toml"), "[project]\nname = \"a\"\n").unwrap();
        std::fs::write(
            bin.join(if cfg!(windows) {
                "pytest.exe"
            } else {
                "pytest"
            }),
            "",
        )
        .unwrap();
        assert_eq!(detect_runner(&dir), Runner::Pytest, "installed");
    }

    #[test]
    fn runnables_make_commands() {
        let dir = scratch("runnables");
        std::fs::create_dir_all(dir.join("tests")).unwrap();
        std::fs::write(dir.join("pyproject.toml"), "[tool.pytest.ini_options]\n").unwrap();
        let file = dir.join("tests/test_math.py");
        let t = tests_type(None);
        let (_, make) = t.runnables.as_ref().unwrap();
        let r = Runnable {
            line: 3,
            kind: RunnableKind::Test {
                path: vec!["TestMath".into(), "test_mul".into()],
            },
        };
        let (name, values) = make(&file, &r).unwrap();
        assert_eq!(name, "TestMath.test_mul");
        assert_eq!(values["target"], "tests/test_math.py");
        assert_eq!(values["tests"], "TestMath::test_mul");
        let c = (t.command)(&dir, &values).unwrap();
        assert_eq!(c.cwd, dir);
        assert_eq!(
            &c.args[..4],
            ["-m", "pytest", "-p", "oxide_pytest"].map(String::from)
        );
        assert_eq!(c.args[4], "tests/test_math.py::TestMath::test_mul");
        let path = c.env.iter().find(|(k, _)| k == "PYTHONPATH").unwrap();
        assert!(
            Path::new(path.1.split([':', ';']).next().unwrap())
                .join("oxide_pytest.py")
                .is_file()
        );
        assert_eq!(
            (t.test_id.unwrap())(&file, &r).as_deref(),
            Some("tests/test_math.py::TestMath::test_mul"),
            "as the reporter names it"
        );
        // Unittest: OxIDE's runner, the same names.
        let mut u = values.clone();
        u.insert(RUNNER.into(), "unittest".into());
        let c = (t.command)(&dir, &u).unwrap();
        assert!(c.args[0].ends_with("oxide_unittest.py"));
        assert_eq!(c.args[1], "tests/test_math.py::TestMath::test_mul");
        // Rerunning chosen tests: by their full names.
        let again = (t.for_tests.unwrap())(
            &values,
            &["tests/a.py::t1".into(), "tests/b.py::C::t2".into()],
        );
        assert_eq!(
            test_targets(&again["target"], &again["tests"]),
            ["tests/a.py::t1", "tests/b.py::C::t2"]
        );
        // The script's ▶: the file, in its folder.
        let s = script_type(None);
        let (_, make) = s.runnables.as_ref().unwrap();
        let main = Runnable {
            line: 9,
            kind: RunnableKind::Main,
        };
        let (name, values) = make(&dir.join("app/serve.py"), &main).unwrap();
        assert_eq!(name, "serve");
        let c = (s.command)(&dir, &values).unwrap();
        assert_eq!(c.args, ["serve.py"]);
        assert_eq!(c.cwd, dir.join("app"));
        let mut m = values.clone();
        m.insert("kind".into(), "module".into());
        m.insert("target".into(), "http.server".into());
        m.insert("args".into(), "8000".into());
        assert_eq!(
            (s.command)(&dir, &m).unwrap().args,
            ["-m", "http.server", "8000"]
        );
    }

    /// debugpy's launch from each command (D-522): a script with options,
    /// a module, the tests' pytest; refused where the project's environment
    /// lacks debugpy.
    #[test]
    fn debugging_launches_what_runs() {
        let launch = |c: RunConfig| {
            let plan = debug_plan(c).unwrap();
            (plan.launch)("").unwrap()
        };
        let c = |args: &[&str]| RunConfig {
            name: String::new(),
            program: "python3".into(),
            args: args.iter().map(|a| a.to_string()).collect(),
            cwd: PathBuf::from("/p/app"),
            env: vec![("PYTHONUNBUFFERED".into(), "1".into())],
            ..Default::default()
        };
        let l = launch(c(&["-X", "dev", "serve.py", "--port", "8000"]));
        assert_eq!(l["program"], "/p/app/serve.py");
        assert_eq!(l["pythonArgs"], serde_json::json!(["-X", "dev"]));
        assert_eq!(l["args"], serde_json::json!(["--port", "8000"]));
        assert_eq!(l["python"], serde_json::json!(["python3"]));
        assert_eq!(l["console"], "internalConsole");
        assert_eq!(l["env"]["OXIDE_TEST_EVENTS"], "0");
        let l = launch(c(&[
            "-m",
            "pytest",
            "-p",
            "oxide_pytest",
            "tests/t.py::test_a",
        ]));
        assert_eq!(l["module"], "pytest");
        assert_eq!(
            l["args"],
            serde_json::json!(["-p", "oxide_pytest", "tests/t.py::test_a"])
        );
        // A virtual environment without debugpy: OxIDE's, downloaded.
        let dir = scratch("debugpy");
        let bin = dir.join(if cfg!(windows) { "Scripts" } else { "bin" });
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(dir.join("pyvenv.cfg"), "").unwrap();
        let py = bin.join("python").to_string_lossy().into_owned();
        let mut no = c(&["a.py"]);
        no.program = py.clone();
        let plan = debug_plan(no).unwrap();
        assert_eq!(plan.download.as_ref().unwrap().folder, "debugpy-1.8.22");
        assert!(plan.adapter.as_ref().unwrap().1[0].ends_with("debugpy/adapter"));
        std::fs::create_dir_all(dir.join("lib/python3.13/site-packages/debugpy")).unwrap();
        let mut yes = c(&["a.py"]);
        yes.program = py;
        let plan = debug_plan(yes).unwrap();
        assert!(plan.download.is_none(), "the environment's own");
        assert_eq!(plan.adapter.unwrap().1, ["-m", "debugpy.adapter"]);
    }

    #[test]
    fn reporter_lines_are_events() {
        let mut r = PyTests;
        assert_eq!(
            r.line("##oxide-test {\"event\":\"suite\",\"count\":3}"),
            Some(vec![TestEvent::SuiteStarted(3)])
        );
        assert_eq!(
            r.line("##oxide-test {\"event\":\"started\",\"name\":\"t.py::A::b\"}"),
            Some(vec![TestEvent::Started("t.py::A::b".into())])
        );
        assert_eq!(
            r.line("##oxide-test {\"event\":\"failed\",\"name\":\"t.py::c\",\"duration\":0.5,\"message\":\"assert 1 == 2\"}"),
            Some(vec![TestEvent::Failed {
                name: "t.py::c".into(),
                secs: Some(0.5),
                output: "assert 1 == 2".into()
            }])
        );
        assert_eq!(r.line("collected 3 items"), None, "the runner's own");
    }
}
