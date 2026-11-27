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
//! The only file of the language that runs build tools (D-174).

use std::path::{Path, PathBuf};

use oxide_workbench::language::{Runnable, RunnableKind};
use oxide_workbench::profile::RunConfig;
use oxide_workbench::run_configs::{
    CWD, ConfigField, ConfigType, FieldKind, Values, folder, join_args, split_args,
};
use oxide_workbench::test_runner::{TestEvent, TestFormat, TestOutput};

/// The test listener's init script.
const TESTS_SCRIPT: &str = include_str!("gradle/oxide-tests.gradle");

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
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    TESTS_SCRIPT.hash(&mut h);
    let dir = std::env::temp_dir().join("oxide-gradle");
    let path = dir.join(format!("oxide-tests-{:016x}.gradle", h.finish()));
    if !path.is_file() {
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        std::fs::write(&path, TESTS_SCRIPT).map_err(|e| e.to_string())?;
    }
    Ok(path)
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
    }
}

fn test_id(_file: &Path, runnable: &Runnable) -> Option<String> {
    match &runnable.kind {
        RunnableKind::Test { path } => Some(path.join("::")),
        RunnableKind::TestGroup { path } => path.first().cloned(),
        RunnableKind::Main => None,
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
            })
        }),
        debug: None,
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
        destination: None,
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
}
