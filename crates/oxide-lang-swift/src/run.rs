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
                ..Default::default()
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
                    RunnableKind::Command { .. } | RunnableKind::Entry { .. } => return None,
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
                RunnableKind::Main | RunnableKind::Command { .. } | RunnableKind::Entry { .. } => {
                    None
                }
            }
        }),
        upgrade: None,
        build: None,
        destination: None,
        coverage: None,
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
                    ..Default::default()
                }),
                waits: None,
                hosted_by: None,
                reload: None,
                adapter: None,
                download: None,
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
                    ..Default::default()
                }),
                waits: None,
                hosted_by: None,
                reload: None,
                adapter: None,
                download: None,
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

// ── Xcode (ADR 0016, D-338) ─────────────────────────────────────────────

/// Where a destination runs (`macos`, or `sim:<udid>`), as `xcodebuild
/// -destination` names it.
fn destination_arg(d: &str) -> String {
    match d.strip_prefix("sim:") {
        Some(udid) => format!("id={udid}"),
        None => "platform=macOS".into(),
    }
}

/// A project's own DerivedData, out of the project folder (nothing to
/// ignore in Git; products where the run script finds them).
pub fn derived_data(root: &Path) -> PathBuf {
    use std::hash::{Hash, Hasher};
    // One folder whatever the path's spelling (`/tmp` is `/private/tmp`):
    // Run and the build server (D-341) share it.
    let root = &std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let mut h = std::collections::hash_map::DefaultHasher::new();
    root.hash(&mut h);
    let name = root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default()
        .join("Library/Caches/OxIDE/DerivedData")
        .join(format!("{name}-{:08x}", h.finish() as u32))
}

/// `-workspace X` or `-project X` for a container in `root` (its path
/// there, else the active one).
fn container_args(root: &Path, values: &Values) -> Result<Vec<String>, String> {
    let rel = values.get("container").map_or("", |c| c.trim());
    let path = if rel.is_empty() {
        crate::xcode::active_now(root)
            .ok_or("No Xcode workspace or project in this folder")?
            .path
    } else {
        root.join(rel)
    };
    let flag = if path.extension().is_some_and(|x| x == "xcworkspace") {
        "-workspace"
    } else {
        "-project"
    };
    Ok(vec![flag.into(), path.to_string_lossy().into_owned()])
}

/// A shell word, quoted.
fn sh(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// The shell script that builds (and runs, or tests) a configuration.
fn xcode_script(root: &Path, values: &Values) -> Result<String, String> {
    let get = |k: &str| values.get(k).map_or("", |v| v.trim()).to_string();
    let scheme = get("scheme");
    if scheme.is_empty() {
        return Err("No scheme".into());
    }
    let conf = match get("configuration").as_str() {
        "" => "Debug".to_string(),
        c => c.to_string(),
    };
    let dest = get("destination");
    let dd = derived_data(root);
    let mut base: Vec<String> = vec!["xcodebuild".into()];
    base.extend(container_args(root, values)?);
    base.extend([
        "-scheme".into(),
        scheme.clone(),
        "-configuration".into(),
        conf.clone(),
        "-destination".into(),
        destination_arg(&dest),
        "-derivedDataPath".into(),
        dd.to_string_lossy().into_owned(),
    ]);
    let cmd = |extra: &[&str]| {
        base.iter()
            .map(|a| sh(a))
            .chain(extra.iter().map(|a| sh(a)))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let action = get("action");
    if action == "test" {
        let only = get("tests");
        let mut extra = vec!["test"];
        let only_arg = format!("-only-testing:{only}");
        if !only.is_empty() {
            extra.push(&only_arg);
        }
        return Ok(format!("exec {}", cmd(&extra)));
    }
    if action == "build" {
        return Ok(format!("exec {}", cmd(&["build"])));
    }
    let products = dd
        .join("Build/Products")
        .join(match dest.starts_with("sim:") {
            true => format!("{conf}-iphonesimulator"),
            false => conf.clone(),
        });
    // The scheme's app (or the only app built).
    let find_app = format!(
        "APP={dir}/{s}.app; [ -d \"$APP\" ] || APP=$(ls -d {dir}/*.app 2>/dev/null | head -1); \
         [ -d \"$APP\" ] || {{ echo 'No app was built' >&2; exit 1; }}",
        dir = sh(&products.to_string_lossy()),
        s = scheme.replace('\'', "")
    );
    let plist = "/usr/libexec/PlistBuddy -c";
    let launch = match dest.strip_prefix("sim:") {
        None => format!(
            "exec \"$APP/Contents/MacOS/$({plist} 'Print CFBundleExecutable' \"$APP/Contents/Info.plist\")\""
        ),
        Some(udid) => format!(
            "ID=$({plist} 'Print CFBundleIdentifier' \"$APP/Info.plist\"); \
             xcrun simctl boot {u} 2>/dev/null; open -a Simulator --args -CurrentDeviceUDID {u}; \
             xcrun simctl install {u} \"$APP\" && \
             exec xcrun simctl launch --console-pty --terminate-running-process {u} \"$ID\"",
            u = sh(udid)
        ),
    };
    Ok(format!(
        "{} -quiet build && {find_app} && {launch}",
        cmd(&[])
    ))
}

/// The project's folder for an Xcode configuration: its working
/// directory.
pub fn xcode_config_type(icon: Option<oxide_render::Icon>) -> ConfigType {
    ConfigType {
        id: "xcode",
        name: "Xcode",
        icon,
        fields: vec![
            ConfigField {
                key: "scheme",
                title: "Scheme",
                kind: FieldKind::Text,
                default: "",
                placeholder: "Notes",
                help: "",
            },
            ConfigField {
                key: "action",
                title: "Action",
                kind: FieldKind::Choice(vec![("run", "Run"), ("test", "Test"), ("build", "Build")]),
                default: "run",
                placeholder: "",
                help: "",
            },
            ConfigField {
                key: "configuration",
                title: "Configuration",
                kind: FieldKind::Choice(vec![("Debug", "Debug"), ("Release", "Release")]),
                default: "Debug",
                placeholder: "",
                help: "",
            },
            ConfigField {
                key: "destination",
                title: "Destination",
                kind: FieldKind::Text,
                default: "macos",
                placeholder: "macos",
                help: "My Mac (macos) or a simulator (sim:<udid>); also chosen in the title bar",
            },
            ConfigField {
                key: "tests",
                title: "Only tests",
                kind: FieldKind::Text,
                default: "",
                placeholder: "NotesTests/NotesTests/testBullet",
                help: "For Test: -only-testing (target, class, method)",
            },
            ConfigField {
                key: "container",
                title: "Workspace or project",
                kind: FieldKind::Text,
                default: "",
                placeholder: "The active one",
                help: "",
            },
        ],
        command: Box::new(|root, v| {
            let script = xcode_script(root, v)?;
            let tests = v.get("action").is_some_and(|a| a == "test");
            Ok(RunConfig {
                name: String::new(),
                program: "/bin/sh".into(),
                args: vec!["-c".into(), script],
                cwd: root.to_path_buf(),
                env: if tests {
                    vec![("SWT_SF_SYMBOLS_ENABLED".into(), "0".into())]
                } else {
                    Vec::new()
                },
                ..Default::default()
            })
        }),
        debug: Some(Box::new(xcode_debug)),
        runnables: Some(("swift", Box::new(xcode_runnable))),
        detect: Some(xcode_detect),
        tests: Some(|v| {
            v.get("action")
                .is_some_and(|a| a == "test")
                .then_some(swift_tests as TestFormat)
        }),
        for_tests: Some(|v, tests| {
            let mut out = v.clone();
            out.insert("action".into(), "test".into());
            let only: Vec<String> = tests.iter().map(|t| t.replace("::", "/")).collect();
            out.insert("tests".into(), only.join(" -only-testing:"));
            out
        }),
        test_id: Some(|file, r| {
            let (_, folder) = xcode_place(file)?;
            match &r.kind {
                RunnableKind::Test { path } | RunnableKind::TestGroup { path } => Some(
                    std::iter::once(folder)
                        .chain(path.iter().cloned())
                        .collect::<Vec<_>>()
                        .join("::"),
                ),
                RunnableKind::Main | RunnableKind::Command { .. } | RunnableKind::Entry { .. } => {
                    None
                }
            }
        }),
        upgrade: None,
        build: None,
        destination: Some(oxide_workbench::run_configs::Destinations {
            key: "destination",
            options: destinations,
        }),
        coverage: None,
    }
}

/// A file in an Xcode project (not in a package): the project's folder
/// and the folder under it the file is in (a synchronized folder, named
/// as its target usually is).
fn xcode_place(file: &Path) -> Option<(PathBuf, String)> {
    if locate(file).is_some() {
        return None;
    }
    let root = crate::xcode::project_root(file)?;
    let container = crate::xcode::active_now(&root)?;
    let dir = container.path.parent()?.to_path_buf();
    let folder = file
        .strip_prefix(&dir)
        .ok()?
        .components()
        .next()?
        .as_os_str()
        .to_string_lossy()
        .into_owned();
    Some((root, folder))
}

/// The ▶ in an Xcode project: `@main` runs the scheme named as its
/// folder; a test runs the container's scheme, only it.
fn xcode_runnable(
    file: &Path,
    r: &oxide_workbench::language::Runnable,
) -> Option<(String, Values)> {
    let (root, folder) = xcode_place(file)?;
    let container = crate::xcode::active_now(&root)?;
    let rel = container
        .path
        .strip_prefix(&root)
        .unwrap_or(&container.path)
        .to_string_lossy()
        .into_owned();
    let stem = container
        .path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut v = Values::from([
        ("container".to_string(), rel),
        ("configuration".to_string(), "Debug".to_string()),
        ("destination".to_string(), "macos".to_string()),
    ]);
    let name = match &r.kind {
        RunnableKind::Main => {
            v.insert("scheme".into(), folder.clone());
            v.insert("action".into(), "run".into());
            folder
        }
        RunnableKind::Test { path } | RunnableKind::TestGroup { path } => {
            v.insert("scheme".into(), stem);
            v.insert("action".into(), "test".into());
            let only = std::iter::once(folder)
                .chain(path.iter().map(|p| p.trim_end_matches("()").to_string()))
                .collect::<Vec<_>>()
                .join("/");
            v.insert("tests".into(), only.clone());
            format!("Test {}", only.replace('/', "."))
        }
        RunnableKind::Command { .. } | RunnableKind::Entry { .. } => return None,
    };
    Some((name, v))
}

/// Each scheme of the active container, run on My Mac.
fn xcode_detect(root: &Path) -> Vec<(String, Values)> {
    let Some(container) = crate::xcode::active_now(root) else {
        return Vec::new();
    };
    let Ok(args) = container_args(root, &Values::new()) else {
        return Vec::new();
    };
    let Ok(out) = std::process::Command::new("xcodebuild")
        .arg("-list")
        .arg("-json")
        .args(&args)
        .current_dir(root)
        .stderr(std::process::Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    xcode_detected(
        &serde_json::from_slice(&out.stdout).unwrap_or_default(),
        &container
            .path
            .strip_prefix(root)
            .unwrap_or(&container.path)
            .to_string_lossy(),
    )
}

/// `xcode_detect`'s configurations from `xcodebuild -list -json`.
pub fn xcode_detected(list: &serde_json::Value, container: &str) -> Vec<(String, Values)> {
    let schemes = list["workspace"]["schemes"]
        .as_array()
        .or_else(|| list["project"]["schemes"].as_array());
    schemes
        .into_iter()
        .flatten()
        .filter_map(|s| s.as_str())
        .map(|s| {
            (
                s.to_string(),
                Values::from([
                    ("container".to_string(), container.to_string()),
                    ("scheme".to_string(), s.to_string()),
                    ("action".to_string(), "run".to_string()),
                    ("configuration".to_string(), "Debug".to_string()),
                    ("destination".to_string(), "macos".to_string()),
                ]),
            )
        })
        .collect()
}

/// Debugging an Xcode configuration on My Mac: build, then launch its
/// app's executable under lldb-dap.
fn xcode_debug(root: &Path, values: &Values) -> Result<DebugPlan, String> {
    if values
        .get("destination")
        .is_some_and(|d| d.starts_with("sim:"))
    {
        return Err("Debugging on a simulator isn't there yet: choose My Mac".into());
    }
    if values.get("action").is_some_and(|a| a != "run") {
        return Err("Debugging runs an app: choose Run as the action".into());
    }
    let script = xcode_script(root, values)?;
    // The build, then where its app is (the script's `exec` replaced by
    // a line naming it).
    let build = script
        .rsplit_once(" && exec ")
        .map(|(b, _)| b.to_string())
        .ok_or("No app to debug")?;
    let build = format!("{build} && echo \"OXIDE_APP=$APP\"");
    let cwd = root.to_path_buf();
    Ok(DebugPlan {
        name: String::new(),
        language: "swift",
        build: Some(RunConfig {
            name: "Build".into(),
            program: "/bin/sh".into(),
            args: vec!["-c".into(), build],
            cwd: cwd.clone(),
            env: Vec::new(),
            ..Default::default()
        }),
        waits: None,
        hosted_by: None,
        reload: None,
        adapter: None,
        download: None,
        launch: Box::new(move |stdout: &str| {
            let app = stdout
                .lines()
                .rev()
                .find_map(|l| l.strip_prefix("OXIDE_APP="))
                .ok_or("The build didn't make an app")?;
            let exe = std::process::Command::new("/usr/libexec/PlistBuddy")
                .args(["-c", "Print CFBundleExecutable"])
                .arg(format!("{app}/Contents/Info.plist"))
                .output()
                .map_err(|e| e.to_string())?;
            let exe = String::from_utf8_lossy(&exe.stdout).trim().to_string();
            Ok(serde_json::json!({
                "program": format!("{app}/Contents/MacOS/{exe}"),
                "args": [],
                "cwd": cwd,
            }))
        }),
    })
}

/// Simulators, read once in the background (`simctl list` takes a moment
/// and the title bar asks on the UI thread).
static SIMULATORS: std::sync::Mutex<Option<Vec<(String, String)>>> = std::sync::Mutex::new(None);

/// The destinations: My Mac, then the iOS simulators (newest OS first).
pub fn destinations(_: &Path) -> Vec<(String, String)> {
    let mut out = vec![("macos".to_string(), "My Mac".to_string())];
    let mut cached = SIMULATORS.lock().unwrap();
    match cached.as_ref() {
        Some(sims) => out.extend(sims.iter().cloned()),
        None => {
            *cached = Some(Vec::new());
            std::thread::spawn(|| {
                let sims = std::process::Command::new("xcrun")
                    .args(["simctl", "list", "devices", "available", "--json"])
                    .output()
                    .ok()
                    .and_then(|o| serde_json::from_slice(&o.stdout).ok())
                    .map(|v: serde_json::Value| simulators(&v))
                    .unwrap_or_default();
                *SIMULATORS.lock().unwrap() = Some(sims);
            });
        }
    }
    out
}

/// iOS simulators from `simctl list devices --json`, newest runtime first:
/// (`sim:<udid>`, "iPhone 18 Pro (iOS 27.2)").
pub fn simulators(v: &serde_json::Value) -> Vec<(String, String)> {
    let mut runtimes: Vec<(&String, &serde_json::Value)> = v["devices"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(rt, _)| rt.contains(".iOS-"))
        .collect();
    let version = |rt: &str| -> Vec<u32> {
        rt.rsplit(".iOS-")
            .next()
            .unwrap_or("")
            .split('-')
            .take(2)
            .filter_map(|n| n.parse().ok())
            .collect()
    };
    runtimes.sort_by(|a, b| version(b.0).cmp(&version(a.0)).then(a.0.cmp(b.0)));
    let mut out = Vec::new();
    for (rt, devices) in runtimes {
        let os = version(rt)
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(".");
        for d in devices.as_array().into_iter().flatten() {
            let (Some(name), Some(udid)) = (d["name"].as_str(), d["udid"].as_str()) else {
                continue;
            };
            out.push((format!("sim:{udid}"), format!("{name} (iOS {os})")));
        }
    }
    out
}

#[cfg(test)]
mod xcode_tests {
    use super::*;

    fn fixture() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/xcode-app")
            .canonicalize()
            .unwrap()
    }

    #[test]
    fn schemes_become_configurations() {
        let list = serde_json::json!({ "workspace": { "name": "Notes", "schemes": ["Notes", "NotesKit"] } });
        let found = xcode_detected(&list, "Notes.xcworkspace");
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].0, "Notes");
        assert_eq!(found[0].1["container"], "Notes.xcworkspace");
        assert_eq!(found[1].1["scheme"], "NotesKit");
    }

    #[test]
    fn scripts_build_then_run_or_test() {
        let root = fixture();
        let v = |pairs: &[(&str, &str)]| {
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect::<Values>()
        };
        let run = xcode_script(
            &root,
            &v(&[
                ("container", "Notes.xcworkspace"),
                ("scheme", "Notes"),
                ("destination", "macos"),
            ]),
        )
        .unwrap();
        assert!(run.starts_with("'xcodebuild' '-workspace' "), "{run}");
        assert!(run.contains("'-destination' 'platform=macOS'"));
        assert!(run.contains("'Notes'.app") || run.contains("/Notes.app"));
        assert!(run.contains("Contents/MacOS"));
        let sim = xcode_script(
            &root,
            &v(&[
                ("container", "Notes.xcodeproj"),
                ("scheme", "Notes"),
                ("destination", "sim:ABC"),
            ]),
        )
        .unwrap();
        assert!(sim.contains("'-project' ") && sim.contains("'id=ABC'"));
        assert!(sim.contains("Debug-iphonesimulator") && sim.contains("simctl launch"));
        let test = xcode_script(
            &root,
            &v(&[
                ("container", "Notes.xcworkspace"),
                ("scheme", "Notes"),
                ("action", "test"),
                ("tests", "NotesTests/NotesTests/testBullet"),
            ]),
        )
        .unwrap();
        assert!(
            test.ends_with("'test' '-only-testing:NotesTests/NotesTests/testBullet'"),
            "{test}"
        );
        assert!(xcode_script(&root, &v(&[])).is_err());
    }

    #[test]
    fn simulators_newest_os_first() {
        let v = serde_json::json!({ "devices": {
            "com.apple.CoreSimulator.SimRuntime.iOS-18-6": [ { "name": "iPhone 16", "udid": "A" } ],
            "com.apple.CoreSimulator.SimRuntime.iOS-27-2": [ { "name": "iPhone 18 Pro", "udid": "B" } ],
            "com.apple.CoreSimulator.SimRuntime.watchOS-12-0": [ { "name": "Watch", "udid": "C" } ]
        } });
        assert_eq!(
            simulators(&v),
            [
                ("sim:B".to_string(), "iPhone 18 Pro (iOS 27.2)".to_string()),
                ("sim:A".to_string(), "iPhone 16 (iOS 18.6)".to_string()),
            ]
        );
    }

    #[test]
    fn markers_in_the_fixture() {
        let root = fixture();
        crate::xcode::set_setting("auto");
        let test = oxide_workbench::language::Runnable {
            line: 3,
            kind: RunnableKind::Test {
                path: vec!["NotesTests".into(), "testBullet".into()],
            },
        };
        let (name, v) = xcode_runnable(&root.join("NotesTests/NotesTests.swift"), &test).unwrap();
        assert_eq!(name, "Test NotesTests.NotesTests.testBullet");
        assert_eq!(v["tests"], "NotesTests/NotesTests/testBullet");
        assert_eq!(v["scheme"], "Notes");
        let main = oxide_workbench::language::Runnable {
            line: 2,
            kind: RunnableKind::Main,
        };
        let (name, v) = xcode_runnable(&root.join("Notes/NotesApp.swift"), &main).unwrap();
        assert_eq!((name.as_str(), v["scheme"].as_str()), ("Notes", "Notes"));
    }
}
