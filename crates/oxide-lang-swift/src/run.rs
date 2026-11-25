//! The Swift Package run configuration type (D-332, ADR 0011): a `swift`
//! command line (`run greet`, `test --filter …`) in the package's folder,
//! with the chosen toolchain's `swift`.
//! - **The ▶:** `@main`/`main.swift` runs its target (`swift run T`); a
//!   test or test class/suite runs `swift test --filter` for it.
//! - **Tests** report to the test runner: XCTest's console lines
//!   (`Test Case '-[Mod.Class test]' passed (0.001 seconds).`) and
//!   swift-testing's JSON event stream (`--experimental-event-stream-output
//!   /dev/stdout`), each test named `Target::Type::test`.
//! - **Detected:** `swift run <product>` for each executable product and
//!   `swift test`, from `swift package describe --type json`.
//! - **Debug:** `swift build` the product (or the tests), then lldb-dap
//!   launches it (XCTest's through `xctest`).

use std::path::{Path, PathBuf};

use oxide_workbench::language::RunnableKind;
use oxide_workbench::profile::{DebugPlan, RunConfig};
use oxide_workbench::run_configs::{
    CWD, ConfigField, ConfigType, FieldKind, Values, folder, join_args, split_args,
};
use oxide_workbench::test_runner::{TestEvent, TestFormat, TestOutput};

/// The package folder a file is in (nearest `Package.swift`), and the
/// target its place there names: `Sources/<T>/…` or `Tests/<T>/…`.
pub fn locate(file: &Path) -> Option<(PathBuf, String)> {
    let mut dir = file.parent();
    while let Some(d) = dir {
        if d.join("Package.swift").is_file() {
            let rel = file.strip_prefix(d).ok()?;
            let mut parts = rel.components().map(|c| c.as_os_str().to_string_lossy());
            let (top, target) = (parts.next()?, parts.next()?);
            return matches!(top.as_ref(), "Sources" | "Tests" | "Source" | "src")
                .then(|| (d.to_path_buf(), target.into_owned()));
        }
        dir = d.parent();
    }
    None
}

/// The `swift` to run for a package: the chosen toolchain's, else (for
/// Automatic) swiftly's when the package has a `.swift-version`, else the
/// PATH's.
pub fn swift_program(root: &Path) -> String {
    crate::tool_for("swift", root)
}

/// swift-testing's event stream on standard output, for the test runner.
const EVENTS: [&str; 4] = [
    "--experimental-event-stream-output",
    "/dev/stdout",
    "--experimental-event-stream-version",
    "0",
];

pub fn config_type(icon: Option<oxide_render::Icon>) -> ConfigType {
    ConfigType {
        id: "swift-package",
        name: "Swift Package",
        icon,
        fields: vec![
            ConfigField {
                key: "args",
                title: "Arguments",
                kind: FieldKind::Text,
                default: "run",
                placeholder: "run greet",
                help: "After swift: run, build or test, and their options",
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
            let mut args = split_args(v.get("args").map_or("", |a| a.as_str()));
            if args.is_empty() {
                return Err("No swift arguments".into());
            }
            let cwd = folder(root, v.get(CWD));
            let mut env = Vec::new();
            if runs_tests(&args) {
                if !args.iter().any(|a| a == EVENTS[0]) {
                    args.extend(EVENTS.iter().map(|s| s.to_string()));
                }
                // Plain symbols in its console lines: SF Symbols' private
                // characters need Apple's SF fonts.
                env.push(("SWT_SF_SYMBOLS_ENABLED".to_string(), "0".to_string()));
            }
            Ok(RunConfig {
                name: String::new(),
                program: swift_program(&cwd),
                args,
                cwd,
                env,
            })
        }),
        debug: Some(Box::new(debug)),
        runnables: Some((
            "swift",
            Box::new(|file, r| {
                let (dir, target) = locate(file)?;
                let (name, args) = match &r.kind {
                    RunnableKind::Main => {
                        (format!("swift run {target}"), vec!["run".into(), target])
                    }
                    RunnableKind::Test { path } | RunnableKind::TestGroup { path } => {
                        let filter = filter(&target, path);
                        (
                            format!("swift test {}", path.join(".")),
                            vec!["test".into(), "--filter".into(), filter],
                        )
                    }
                };
                Some((
                    name,
                    Values::from([
                        ("args".to_string(), join_args(&args)),
                        (CWD.to_string(), dir.to_string_lossy().into_owned()),
                    ]),
                ))
            }),
        )),
        detect: Some(detect),
        tests: Some(|v| {
            runs_tests(&split_args(v.get("args").map_or("", |a| a.as_str())))
                .then_some(swift_tests as TestFormat)
        }),
        for_tests: Some(|v, tests| {
            let mut args: Vec<String> = vec!["test".into()];
            for t in tests {
                let mut parts = t.split("::");
                let target = parts.next().unwrap_or("");
                let rest: Vec<String> = parts.map(str::to_string).collect();
                args.push("--filter".into());
                args.push(filter(target, &rest));
            }
            let mut out = v.clone();
            out.insert("args".into(), join_args(&args));
            out
        }),
        test_id: Some(|file, r| {
            let (_, target) = locate(file)?;
            match &r.kind {
                RunnableKind::Test { path } | RunnableKind::TestGroup { path } => Some(
                    std::iter::once(target)
                        .chain(path.iter().cloned())
                        .collect::<Vec<_>>()
                        .join("::"),
                ),
                RunnableKind::Main => None,
            }
        }),
        upgrade: None,
    }
}

/// `swift test --filter`'s pattern (a regular expression over
/// `Target.Type/test`) for a test or group: exactly it, or everything in
/// it.
fn filter(target: &str, path: &[String]) -> String {
    let esc = |s: &str| {
        s.chars().fold(String::new(), |mut o, c| {
            if "\\.+*?()|[]{}^$".contains(c) {
                o.push('\\');
            }
            o.push(c);
            o
        })
    };
    let mut f = format!("^{}", esc(target));
    if let Some((first, rest)) = path.split_first() {
        f.push_str(&format!("\\.{}", esc(first)));
        for p in rest {
            f.push_str(&format!("/{}", esc(p)));
        }
    }
    f.push_str("($|/)");
    f
}

fn runs_tests(args: &[String]) -> bool {
    args.first().is_some_and(|a| a == "test")
}

/// The package's suggested configurations.
fn detect(root: &Path) -> Vec<(String, Values)> {
    if !root.join("Package.swift").is_file() {
        return Vec::new();
    }
    let Ok(out) = std::process::Command::new(swift_program(root))
        .args(["package", "describe", "--type", "json"])
        .current_dir(root)
        .stderr(std::process::Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    serde_json::from_slice(&out.stdout)
        .map(|v| detected(&v))
        .unwrap_or_default()
}

/// `detect`'s configurations from `describe`'s JSON: each executable
/// product, then the tests.
pub fn detected(describe: &serde_json::Value) -> Vec<(String, Values)> {
    let config = |args: &[&str]| {
        Values::from([
            (
                "args".to_string(),
                join_args(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>()),
            ),
            (CWD.to_string(), String::new()),
        ])
    };
    let mut out: Vec<(String, Values)> = describe["products"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| p["type"].get("executable").is_some())
        .filter_map(|p| p["name"].as_str())
        .map(|name| (format!("swift run {name}"), config(&["run", name])))
        .collect();
    let has_tests = describe["targets"]
        .as_array()
        .is_some_and(|t| t.iter().any(|t| t["type"] == "test"));
    if has_tests {
        out.push(("swift test".into(), config(&["test"])));
    }
    out
}

/// Debugging a configuration: `run X` builds product X and launches it;
/// `test` builds the tests and launches XCTest's runner on the bundle
/// (macOS), with the filter's test.
pub fn debug(root: &Path, values: &Values) -> Result<DebugPlan, String> {
    let args = split_args(values.get("args").map_or("", |a| a.as_str()));
    let cwd = folder(root, values.get(CWD));
    let swift = swift_program(&cwd);
    let (sub, rest) = args.split_first().ok_or("No swift command")?;
    let program_args: Vec<String> = match rest.iter().position(|a| a == "--") {
        Some(i) => rest[i + 1..].to_vec(),
        None => Vec::new(),
    };
    let launch_cwd = cwd.clone();
    let bin_path = {
        let (swift, cwd) = (swift.clone(), cwd.clone());
        move || -> Result<PathBuf, String> {
            let out = std::process::Command::new(&swift)
                .args(["build", "--show-bin-path"])
                .current_dir(&cwd)
                .output()
                .map_err(|e| format!("can't run swift: {e}"))?;
            let p = String::from_utf8_lossy(&out.stdout).trim().to_string();
            (!p.is_empty())
                .then(|| PathBuf::from(p))
                .ok_or("swift didn't say where it builds".into())
        }
    };
    match sub.as_str() {
        "run" => {
            let product = rest
                .iter()
                .take_while(|a| *a != "--")
                .find(|a| !a.starts_with('-'))
                .cloned();
            let mut build = vec!["build".to_string()];
            if let Some(p) = &product {
                build.extend(["--product".into(), p.clone()]);
            }
            Ok(DebugPlan {
                name: String::new(),
                language: "swift",
                build: Some(RunConfig {
                    name: "Build".into(),
                    program: swift,
                    args: build,
                    cwd,
                    env: Vec::new(),
                }),
                launch: Box::new(move |_| {
                    let product = product.ok_or("Name the product to debug: run <product>")?;
                    let program = bin_path()?.join(&product);
                    Ok(serde_json::json!({
                        "program": program,
                        "args": program_args,
                        "cwd": launch_cwd,
                    }))
                }),
            })
        }
        "test" => {
            let filter = rest
                .windows(2)
                .find(|w| w[0] == "--filter")
                .map(|w| xctest_name(&w[1]));
            Ok(DebugPlan {
                name: String::new(),
                language: "swift",
                build: Some(RunConfig {
                    name: "Build".into(),
                    program: swift,
                    args: vec!["build".into(), "--build-tests".into()],
                    cwd,
                    env: Vec::new(),
                }),
                launch: Box::new(move |_| {
                    let bin = bin_path()?;
                    let bundle = std::fs::read_dir(&bin)
                        .map_err(|e| e.to_string())?
                        .flatten()
                        .map(|e| e.path())
                        .find(|p| p.extension().is_some_and(|x| x == "xctest"))
                        .ok_or("No test bundle was built")?;
                    let xctest = std::process::Command::new("xcrun")
                        .args(["--find", "xctest"])
                        .output()
                        .ok()
                        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                        .filter(|p| !p.is_empty())
                        .ok_or("Debugging tests needs Xcode's xctest")?;
                    let mut args = Vec::new();
                    if let Some(f) = filter {
                        args.extend(["-XCTest".to_string(), f]);
                    }
                    args.push(bundle.to_string_lossy().into_owned());
                    Ok(serde_json::json!({
                        "program": xctest,
                        "args": args,
                        "cwd": launch_cwd,
                    }))
                }),
            })
        }
        other => Err(format!(
            "Debugging needs a program: `swift {other}` runs none (use run or test)"
        )),
    }
}

/// XCTest's `-XCTest Mod.Class/test` from a `--filter` pattern.
fn xctest_name(filter: &str) -> String {
    filter
        .trim_start_matches('^')
        .trim_end_matches("($|/)")
        .replace('\\', "")
}

/// Reads XCTest's console lines and swift-testing's JSON events.
#[derive(Default)]
struct SwiftTests {
    /// swift-testing's tests (functions, not suites) by id.
    functions: std::collections::HashSet<String>,
    /// Each running test's failure messages so far.
    issues: std::collections::HashMap<String, String>,
}

fn swift_tests() -> Box<dyn TestOutput> {
    Box::new(SwiftTests::default())
}

/// swift-testing's id (`Mod.Suite/test()/File.swift:5:6`) as the tree
/// names it: `Mod::Suite::test()`.
fn testing_name(id: &str) -> String {
    let mut parts: Vec<&str> = id.split('/').collect();
    if parts.len() > 1 && parts.last().is_some_and(|p| p.contains(".swift:")) {
        parts.pop();
    }
    let mut out: Vec<String> = Vec::new();
    for (i, p) in parts.iter().enumerate() {
        if i == 0 {
            match p.split_once('.') {
                Some((module, ty)) => out.extend([module.to_string(), ty.to_string()]),
                None => out.push(p.to_string()),
            }
        } else {
            out.push(p.to_string());
        }
    }
    out.join("::")
}

/// XCTest's `-[Mod.Class test]` (macOS) or `Mod.Class.test` as
/// `Mod::Class::test`.
fn xctest_name_of(s: &str) -> String {
    let s = s.trim_start_matches("-[").trim_end_matches(']');
    let (class, test) = s
        .split_once(' ')
        .or_else(|| s.rsplit_once('.'))
        .unwrap_or((s, ""));
    format!("{}::{test}", class.replace('.', "::"))
}

impl TestOutput for SwiftTests {
    fn line(&mut self, line: &str) -> Option<Vec<TestEvent>> {
        let l = line.trim_end();
        if l.starts_with('{') {
            let v: serde_json::Value = serde_json::from_str(l).ok()?;
            let p = &v["payload"];
            if v["kind"] == "test" {
                if p["kind"] == "function"
                    && let Some(id) = p["id"].as_str()
                {
                    self.functions.insert(id.to_string());
                }
                return Some(Vec::new());
            }
            let id = p["testID"].as_str().unwrap_or("");
            if !self.functions.contains(id) {
                return Some(Vec::new());
            }
            let name = testing_name(id);
            let text = |p: &serde_json::Value| {
                p["messages"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|m| m["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            let e = match p["kind"].as_str()? {
                "testStarted" => TestEvent::Started(name),
                "issueRecorded" => {
                    let entry = self.issues.entry(id.to_string()).or_default();
                    entry.push_str(&text(p));
                    entry.push('\n');
                    return Some(Vec::new());
                }
                "testSkipped" => TestEvent::Ignored(name),
                "testEnded" => {
                    let symbol = p["messages"][0]["symbol"].as_str().unwrap_or("");
                    let output = self.issues.remove(id).unwrap_or_default();
                    match symbol {
                        "fail" => TestEvent::Failed {
                            name,
                            secs: None,
                            output,
                        },
                        "skip" => TestEvent::Ignored(name),
                        _ => TestEvent::Passed {
                            name,
                            secs: None,
                            output,
                        },
                    }
                }
                _ => return Some(Vec::new()),
            };
            return Some(vec![e]);
        }
        // XCTest: `Test Case '-[Mod.Class test]' started.` / passed / failed.
        if let Some(rest) = l.strip_prefix("Test Case '") {
            let (name, result) = rest.split_once("' ")?;
            let name = xctest_name_of(name);
            let secs = result
                .split_once('(')
                .and_then(|(_, s)| s.split_whitespace().next())
                .and_then(|s| s.parse().ok());
            return Some(vec![if result.starts_with("started") {
                TestEvent::Started(name)
            } else if result.starts_with("passed") {
                let output = self.issues.remove(&name).unwrap_or_default();
                TestEvent::Passed { name, secs, output }
            } else if result.starts_with("failed") {
                let output = self.issues.remove(&name).unwrap_or_default();
                TestEvent::Failed { name, secs, output }
            } else if result.starts_with("skipped") {
                TestEvent::Ignored(name)
            } else {
                return None;
            }]);
        }
        // An XCTest failure: `file:line: error: -[Mod.Class test] : message`.
        if let Some((_, rest)) = l.split_once(": error: ")
            && let Some((who, message)) = rest.split_once(" : ")
        {
            let entry = self.issues.entry(xctest_name_of(who)).or_default();
            entry.push_str(l);
            entry.push('\n');
            let _ = message;
            return None;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_match_a_test_or_its_group() {
        assert_eq!(
            filter(
                "GreeterTests",
                &["GreeterXCTests".into(), "testPolite".into()]
            ),
            "^GreeterTests\\.GreeterXCTests/testPolite($|/)"
        );
        assert_eq!(
            filter("GreeterTests", &["GreeterTests".into(), "polite()".into()]),
            "^GreeterTests\\.GreeterTests/polite\\(\\)($|/)"
        );
        assert_eq!(
            xctest_name("^GreeterTests\\.GreeterXCTests/testPolite($|/)"),
            "GreeterTests.GreeterXCTests/testPolite"
        );
    }

    #[test]
    fn locates_targets() {
        let root = std::env::temp_dir().join(format!(
            "oxide-swift-run-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(root.join("Tests/GreeterTests")).unwrap();
        std::fs::write(root.join("Package.swift"), "").unwrap();
        assert_eq!(
            locate(&root.join("Tests/GreeterTests/A.swift")),
            Some((root.clone(), "GreeterTests".into()))
        );
        assert_eq!(locate(&root.join("Package.swift")), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn reads_xctest_and_swift_testing() {
        let mut t = SwiftTests::default();
        let mut events = Vec::new();
        for l in [
            "Test Case '-[GreeterTests.GreeterXCTests testCasual]' started.",
            "/p/GreeterXCTests.swift:10: error: -[GreeterTests.GreeterXCTests testCasual] : XCTAssertEqual failed",
            "Test Case '-[GreeterTests.GreeterXCTests testCasual]' failed (0.055 seconds).",
            "Test Case '-[GreeterTests.GreeterXCTests testPolite]' passed (0.000 seconds).",
            r#"{"kind":"test","payload":{"id":"GreeterTests.GreeterTests","kind":"suite","name":"GreeterTests"},"version":0}"#,
            r#"{"kind":"test","payload":{"id":"GreeterTests.GreeterTests/casual()/GreeterTests.swift:9:6","kind":"function","name":"casual()"},"version":0}"#,
            r#"{"kind":"event","payload":{"kind":"testStarted","messages":[],"testID":"GreeterTests.GreeterTests"},"version":0}"#,
            r#"{"kind":"event","payload":{"kind":"testStarted","messages":[],"testID":"GreeterTests.GreeterTests/casual()/GreeterTests.swift:9:6"},"version":0}"#,
            r#"{"kind":"event","payload":{"kind":"issueRecorded","messages":[{"symbol":"fail","text":"Expectation failed"}],"testID":"GreeterTests.GreeterTests/casual()/GreeterTests.swift:9:6"},"version":0}"#,
            r#"{"kind":"event","payload":{"kind":"testEnded","messages":[{"symbol":"fail","text":"Test casual() failed"}],"testID":"GreeterTests.GreeterTests/casual()/GreeterTests.swift:9:6"},"version":0}"#,
        ] {
            events.extend(t.line(l).unwrap_or_default());
        }
        assert_eq!(
            events,
            [
                TestEvent::Started("GreeterTests::GreeterXCTests::testCasual".into()),
                TestEvent::Failed {
                    name: "GreeterTests::GreeterXCTests::testCasual".into(),
                    secs: Some(0.055),
                    output: "/p/GreeterXCTests.swift:10: error: -[GreeterTests.GreeterXCTests testCasual] : XCTAssertEqual failed\n".into(),
                },
                TestEvent::Passed {
                    name: "GreeterTests::GreeterXCTests::testPolite".into(),
                    secs: Some(0.0),
                    output: String::new(),
                },
                TestEvent::Started("GreeterTests::GreeterTests::casual()".into()),
                TestEvent::Failed {
                    name: "GreeterTests::GreeterTests::casual()".into(),
                    secs: None,
                    output: "Expectation failed\n".into(),
                },
            ]
        );
    }

    #[test]
    fn detects_products_and_tests() {
        let v: serde_json::Value = serde_json::from_str(
            r#"{"products":[{"name":"Greeter","type":{"library":["automatic"]}},{"name":"greet","type":{"executable":null}}],
                "targets":[{"name":"GreeterTests","type":"test"}]}"#,
        )
        .unwrap();
        let names: Vec<String> = detected(&v).into_iter().map(|(n, _)| n).collect();
        assert_eq!(names, ["swift run greet", "swift test"]);
    }
}
