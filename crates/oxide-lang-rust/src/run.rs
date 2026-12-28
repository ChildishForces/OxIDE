//! Cargo commands for the Rust language's runnables (D-142, ADR 0006), as
//! RustRover's gutter ▶: `fn main` in a binary or example runs it (`cargo
//! run`), a test runs that test, and a test module runs them all (`cargo
//! test`).
//!
//! The language finds the runnables and their paths within the file
//! (`oxide_lang_rust::runnables`); here the target comes from where the
//! file sits in its package (`src/main.rs`, `src/bin/*`, `src/lib.rs`,
//! `tests/*`, `examples/*`), and the module path from its place under
//! `src/`.

use std::path::{Path, PathBuf};

use oxide_workbench::builds::{
    BuildCommand, BuildFix, BuildLine, BuildMessage, BuildOutput, FixEdit, MakeReader, Severity,
};
use oxide_workbench::language::{Runnable, RunnableKind};
use oxide_workbench::profile::{DebugPlan, RunConfig};
use oxide_workbench::run_configs::{
    CWD, ConfigField, ConfigType, FieldKind, Values, folder, join_args, split_args,
};
use oxide_workbench::test_runner::{Failure, Frame, TestEvent, TestFormat, TestOutput};

/// What `cargo` calls the target a file belongs to.
#[derive(Clone, Debug, PartialEq)]
enum Target {
    Lib,
    Bin(String),
    Test(String),
    Example(String),
}

impl Target {
    fn args(&self) -> Vec<String> {
        match self {
            Target::Lib => vec!["--lib".into()],
            Target::Bin(b) => vec!["--bin".into(), b.clone()],
            Target::Test(t) => vec!["--test".into(), t.clone()],
            Target::Example(e) => vec!["--example".into(), e.clone()],
        }
    }
}

/// The package a file is in: its folder and name. Each of a file's
/// runnables asks, twice, so the last answer is kept for a second rather
/// than reading `Cargo.toml` thousands of times for a file with many
/// tests (D-207).
fn package(file: &Path) -> Option<(PathBuf, String)> {
    type Last = Option<(PathBuf, std::time::Instant, Option<(PathBuf, String)>)>;
    thread_local! {
        static LAST: std::cell::RefCell<Last> = const { std::cell::RefCell::new(None) };
    }
    if let Some(found) = LAST.with_borrow(|last| match last {
        Some((f, at, found)) if f == file && at.elapsed() < std::time::Duration::from_secs(1) => {
            Some(found.clone())
        }
        _ => None,
    }) {
        return found;
    }
    let found = read_package(file);
    LAST.set(Some((
        file.to_path_buf(),
        std::time::Instant::now(),
        found.clone(),
    )));
    found
}

fn read_package(file: &Path) -> Option<(PathBuf, String)> {
    let mut dir = file.parent();
    while let Some(d) = dir {
        if let Ok(toml) = std::fs::read_to_string(d.join("Cargo.toml")) {
            let mut in_package = false;
            for line in toml.lines() {
                let l = line.trim();
                if l.starts_with('[') {
                    in_package = l == "[package]";
                } else if in_package
                    && let Some(v) = l.strip_prefix("name")
                    && let Some(v) = v.trim_start().strip_prefix('=')
                {
                    return Some((d.to_path_buf(), v.trim().trim_matches('"').to_string()));
                }
            }
        }
        dir = d.parent();
    }
    None
}

/// The file's target and its module path within it.
fn locate(pkg_dir: &Path, pkg: &str, file: &Path) -> Option<(Target, Vec<String>)> {
    let rel = file.strip_prefix(pkg_dir).ok()?;
    let parts: Vec<String> = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    let stem = |s: &str| s.trim_end_matches(".rs").to_string();
    let module = |rest: &[String]| -> Vec<String> {
        let mut m: Vec<String> = rest.iter().map(|s| stem(s)).collect();
        if m.last().is_some_and(|l| l == "mod") {
            m.pop();
        }
        m
    };
    match parts
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["src", "main.rs"] => Some((Target::Bin(pkg.into()), Vec::new())),
        ["src", "lib.rs"] => Some((Target::Lib, Vec::new())),
        ["src", "bin", f] if f.ends_with(".rs") => Some((Target::Bin(stem(f)), Vec::new())),
        ["src", "bin", b, "main.rs"] => Some((Target::Bin((*b).into()), Vec::new())),
        ["tests", f] if f.ends_with(".rs") => Some((Target::Test(stem(f)), Vec::new())),
        ["examples", f] if f.ends_with(".rs") => Some((Target::Example(stem(f)), Vec::new())),
        ["src", ..] => {
            let target = if has_lib(pkg_dir) {
                Target::Lib
            } else {
                Target::Bin(pkg.into())
            };
            Some((target, module(&parts[1..])))
        }
        _ => None,
    }
}

/// The package has a library target (`src/lib.rs`), as last looked
/// within a second (see [`package`]).
fn has_lib(pkg_dir: &Path) -> bool {
    type Last = Option<(PathBuf, std::time::Instant, bool)>;
    thread_local! {
        static LAST: std::cell::RefCell<Last> = const { std::cell::RefCell::new(None) };
    }
    if let Some(lib) = LAST.with_borrow(|last| match last {
        Some((d, at, lib)) if d == pkg_dir && at.elapsed() < std::time::Duration::from_secs(1) => {
            Some(*lib)
        }
        _ => None,
    }) {
        return lib;
    }
    let lib = pkg_dir.join("src/lib.rs").exists();
    LAST.set(Some((
        pkg_dir.to_path_buf(),
        std::time::Instant::now(),
        lib,
    )));
    lib
}

/// The workspace a package is in: the nearest folder above (or its own)
/// whose `Cargo.toml` has `[workspace]`, else the package's. Rustdoc
/// names doctests by their file from there (D-624).
fn workspace_root(pkg_dir: &Path) -> PathBuf {
    pkg_dir
        .ancestors()
        .find(|d| {
            std::fs::read_to_string(d.join("Cargo.toml"))
                .is_ok_and(|t| t.lines().any(|l| l.trim() == "[workspace]"))
        })
        .unwrap_or(pkg_dir)
        .to_path_buf()
}

/// A doctest's name as rustdoc gives it (D-624): `FILE - ITEM (line N)`,
/// the file from the workspace's folder, the item's path from the
/// library's root (`inner::Point::origin`; none for the root's own
/// `//!`). `None` for anything but a doctest, or outside a library.
fn doctest_name(file: &Path, runnable: &Runnable) -> Option<String> {
    let RunnableKind::Test { path } = &runnable.kind else {
        return None;
    };
    let [mark, line, item @ ..] = path.as_slice() else {
        return None;
    };
    if mark != crate::runnables::DOCTEST {
        return None;
    }
    let (pkg_dir, pkg) = package(file)?;
    let (target, base) = locate(&pkg_dir, &pkg, file)?;
    if target != Target::Lib {
        return None;
    }
    let rel = file.strip_prefix(workspace_root(&pkg_dir)).ok()?;
    let rel = rel.to_string_lossy().replace('\\', "/");
    let item: Vec<String> = base.iter().chain(item).cloned().collect();
    let item = if item.is_empty() {
        String::new()
    } else {
        format!("{} ", item.join("::"))
    };
    Some(format!("{rel} - {item}(line {line})"))
}

/// A runnable's test name as libtest reports it (`module::tests::adds`),
/// or its module's for a group of tests.
fn test_name(file: &Path, runnable: &Runnable) -> Option<String> {
    if let RunnableKind::Test { path } = &runnable.kind
        && path.first().is_some_and(|p| p == crate::runnables::DOCTEST)
    {
        return doctest_name(file, runnable);
    }
    let (pkg_dir, pkg) = package(file)?;
    let (_, base) = locate(&pkg_dir, &pkg, file)?;
    let path = match &runnable.kind {
        RunnableKind::Test { path } | RunnableKind::TestGroup { path } => path,
        RunnableKind::Main | RunnableKind::Command { .. } | RunnableKind::Entry { .. } => {
            return None;
        }
    };
    Some(
        base.iter()
            .chain(path)
            .cloned()
            .collect::<Vec<_>>()
            .join("::"),
    )
}

/// Whether Cargo's arguments run tests (`test`, `t`).
fn runs_tests(args: &[String]) -> bool {
    args.first().is_some_and(|a| a == "test" || a == "t")
}

/// libtest's JSON events for the test runner (D-185): after `--`,
/// `-Z unstable-options --format json --report-time --show-output`
/// (`RUSTC_BOOTSTRAP=1` lets stable accept them, as intellij-rust does).
/// Unless the command chose a format itself.
fn with_json_tests(args: &mut Vec<String>) {
    if args.iter().any(|a| a.starts_with("--format")) {
        return;
    }
    if !args.iter().any(|a| a == "--") {
        args.push("--".into());
    }
    args.extend(
        [
            "-Z",
            "unstable-options",
            "--format",
            "json",
            "--report-time",
            "--show-output",
        ]
        .map(String::from),
    );
}

/// The configuration's values running just `tests` (exactly): Cargo's
/// arguments up to `--`, then the names.
fn for_tests(values: &Values, tests: &[String]) -> Values {
    let (program, args) = cargo_command(values);
    let mut cargo: Vec<String> = args.iter().take_while(|a| *a != "--").cloned().collect();
    cargo.push("--".into());
    // A doctest by its item's path (rustdoc splits its arguments at
    // spaces, D-624), and then none exactly.
    let mut doctests = false;
    for t in tests {
        match doctest_parts(t) {
            Some((file, rest)) => {
                doctests = true;
                let filter = rest.rsplit_once(" (line ").map_or(file, |(item, _)| item);
                let filter = if filter.is_empty() { file } else { filter };
                if !cargo.iter().any(|c| c == filter) {
                    cargo.push(filter.to_string());
                }
            }
            None => cargo.push(t.clone()),
        }
    }
    if !doctests {
        cargo.push("--exact".into());
    }
    let mut v = values.clone();
    v.insert("command".into(), program);
    v.insert("args".into(), join_args(&cargo));
    v
}

/// Reads libtest's JSON events (and, should a line not be JSON, its
/// plain `test name ... ok` lines, so a run without the JSON format still
/// fills the tree).
#[derive(Default)]
struct Libtest;

fn libtest() -> Box<dyn TestOutput> {
    Box::new(Libtest)
}

impl TestOutput for Libtest {
    fn failure(&self, name: &str, output: &str, cwd: &Path) -> Option<Failure> {
        let mut f = libtest_failure(name, output)?;
        // A doctest's place is in the program rustdoc made of it: in its
        // example, in the source (D-631).
        if doctest_parts(name).is_some() {
            f.at = f.at.take().and_then(|at| doctest_place(name, &at, cwd));
        }
        Some(f)
    }

    /// A doctest (`src/lib.rs - Point::origin (line 18)`) under its file;
    /// others by their module path.
    fn segments(&self, name: &str) -> Vec<String> {
        match doctest_parts(name) {
            Some((file, rest)) => vec![file.to_string(), rest.to_string()],
            None => name.split("::").map(str::to_string).collect(),
        }
    }

    fn line(&mut self, line: &str) -> Option<Vec<TestEvent>> {
        let l = line.trim_end();
        if l.starts_with('{') {
            let v: serde_json::Value = serde_json::from_str(l).ok()?;
            // Nextest's names lead with their binary (`app::bin/app$x::y`,
            // D-626): the test's own is libtest's.
            let name = v["name"].as_str().unwrap_or("");
            let name = name.split_once('$').map_or(name, |(_, n)| n).to_string();
            let secs = v["exec_time"].as_f64();
            let output = v["stdout"].as_str().unwrap_or("").to_string();
            let e = match (v["type"].as_str()?, v["event"].as_str()?) {
                ("suite", "started") => {
                    TestEvent::SuiteStarted(v["test_count"].as_u64().unwrap_or(0) as usize)
                }
                ("suite", _) => return Some(Vec::new()),
                ("test", "started") => TestEvent::Started(name),
                ("test", "ok") => TestEvent::Passed { name, secs, output },
                ("test", "failed") => TestEvent::Failed { name, secs, output },
                ("test", "ignored") => TestEvent::Ignored(name),
                _ => return Some(Vec::new()),
            };
            return Some(vec![e]);
        }
        // The plain format: `test models::tests::adds ... ok`.
        let rest = l.strip_prefix("test ")?;
        let (name, result) = rest.rsplit_once(" ... ")?;
        let (name, output) = (name.to_string(), String::new());
        Some(vec![match result {
            "ok" => TestEvent::Passed {
                name,
                secs: None,
                output,
            },
            "FAILED" => TestEvent::Failed {
                name,
                secs: None,
                output,
            },
            r if r.starts_with("ignored") => TestEvent::Ignored(name),
            _ => return None,
        }])
    }
}

/// A doctest's name, libtest's `FILE - ITEM (line N)`: the file and the
/// rest.
fn doctest_parts(name: &str) -> Option<(&str, &str)> {
    let (file, rest) = name.split_once(" - ")?;
    (file.ends_with(".rs") && rest.ends_with(')') && rest.contains("(line "))
        .then_some((file, rest))
}

/// What a failed test's output says (D-622, D-623): the panic's place
/// (`panicked at src/lib.rs:39:9:`, or before Rust 1.73 `panicked at
/// 'message', src/lib.rs:39:9`), its message, an `assert_eq!`'s two
/// sides (`left` as actual, `right` as expected, as intellij-rust has
/// them: D-629), and its backtrace's frames (D-631; `RUST_BACKTRACE` is
/// the configuration's, Short by default). A doctest's place is in the
/// program rustdoc made, as printed (see [`doctest_place`]); its frames
/// have no places of ours.
fn libtest_failure(name: &str, output: &str) -> Option<Failure> {
    let lines: Vec<&str> = output.lines().collect();
    let at = lines.iter().position(|l| l.contains(" panicked at "))?;
    let after = &lines[at][lines[at].find(" panicked at ")? + " panicked at ".len()..];
    // The place: `FILE:LINE:COL` (a trailing `:` in the new format).
    let place = |s: &str| -> Option<(String, usize, usize)> {
        let s = s.trim().trim_end_matches(':');
        let mut parts = s.rsplitn(3, ':');
        let col = parts.next()?.parse().ok()?;
        let line = parts.next()?.parse().ok()?;
        Some((parts.next()?.to_string(), line, col))
    };
    let mut rest: Vec<&str> = Vec::new();
    for l in &lines[at + 1..] {
        if l.starts_with("note:") || l.starts_with("stack backtrace:") || l.is_empty() {
            break;
        }
        rest.push(l);
    }
    let (place, message) = if let Some(old) = after.strip_prefix('\'') {
        // The old format: `'message', file:line:col`, the message over
        // lines.
        let text = std::iter::once(old)
            .chain(rest.iter().copied())
            .collect::<Vec<_>>()
            .join("\n");
        let (msg, loc) = text.rsplit_once("', ")?;
        (place(loc), msg.to_string())
    } else {
        (place(after), rest.join("\n"))
    };
    // `assert_eq!`'s sides: `  left: V` and ` right: V` (old: `left: `V`,`).
    let side = |key: &str| {
        message.lines().find_map(|l| {
            let v = l.trim_start().strip_prefix(key)?.trim();
            let v = v.strip_suffix(',').unwrap_or(v);
            let v = v
                .strip_prefix('`')
                .and_then(|v| v.strip_suffix('`'))
                .unwrap_or(v);
            Some(v.to_string())
        })
    };
    let equal = message.contains("left == right");
    let (compare, printed) = match (equal, side("left:"), side("right:")) {
        (true, Some(l), Some(r)) => (
            Some((pretty_debug(&r), pretty_debug(&l))),
            Some((r.clone(), l.clone())),
        ),
        _ => (None, None),
    };
    let stack = if doctest_parts(name).is_some() {
        Vec::new()
    } else {
        backtrace_frames(&lines[at + 1..], name)
    };
    Some(Failure {
        at: place,
        message,
        compare,
        printed,
        stack,
    })
}

/// A backtrace's frames with places (D-631), innermost first: each
/// `  N: function` (`N: 0x… - function::h…` with `RUST_BACKTRACE=full`)
/// and the `at FILE:LINE:COL` under it (an inlined call has a name and a
/// place of its own). A frame is the test's own when its function, past
/// closures and async blocks (`{closure#0}`), is the test (`crate::` and
/// the test's path).
fn backtrace_frames(lines: &[&str], test: &str) -> Vec<Frame> {
    let Some(start) = lines.iter().position(|l| l.starts_with("stack backtrace:")) else {
        return Vec::new();
    };
    let own = |function: &str| {
        let mut f = function;
        // A full backtrace's hash.
        if let Some((head, hash)) = f.rsplit_once("::h")
            && hash.len() == 16
            && hash.chars().all(|c| c.is_ascii_hexdigit())
        {
            f = head;
        }
        while let Some((head, last)) = f.rsplit_once("::") {
            if !last.starts_with('{') {
                break;
            }
            f = head;
        }
        !f.starts_with('<') && (f == test || f.ends_with(&format!("::{test}")))
    };
    let mut out = Vec::new();
    let mut function: Option<&str> = None;
    for l in &lines[start + 1..] {
        let t = l.trim();
        if let Some(place) = t.strip_prefix("at ") {
            let mut parts = place.rsplitn(3, ':');
            let (Some(a), Some(b), Some(c)) = (parts.next(), parts.next(), parts.next()) else {
                continue;
            };
            let (file, line, column) = match (b.parse::<usize>(), a.parse::<usize>()) {
                (Ok(line), Ok(col)) => (c.to_string(), line, col),
                // `FILE:LINE` without a column.
                (Err(_), Ok(line)) => (format!("{c}:{b}"), line, 1),
                _ => continue,
            };
            let file = file.strip_prefix("./").unwrap_or(&file).to_string();
            out.push(Frame {
                file,
                line,
                column,
                test: function.is_some_and(own),
            });
            continue;
        }
        let Some((n, rest)) = t.split_once(':') else {
            break;
        };
        if n.is_empty() || !n.chars().all(|c| c.is_ascii_digit()) {
            break;
        }
        let rest = rest.trim();
        // `0x… - function` in a full backtrace.
        let rest = match rest.split_once(" - ") {
            Some((addr, f)) if addr.starts_with("0x") => f,
            _ => rest,
        };
        function = Some(rest);
    }
    out
}

/// Where a doctest failed in its source (D-631): rustdoc runs each
/// example as a program of its own (its place: the example's file and
/// its line in that program) or, from edition 2024, many in one bundle
/// (the bundle's file and line). Either way the line is found in the
/// example, then in the file: the opening fence is rustdoc's `(line N)`,
/// and the example's lines follow it. `None` when it can't be told.
fn doctest_place(
    name: &str,
    (file, line, col): &(String, usize, usize),
    cwd: &Path,
) -> Option<(String, usize, usize)> {
    let (source, rest) = doctest_parts(name)?;
    let fence: usize = rest
        .rsplit_once("(line ")?
        .1
        .trim_end_matches(')')
        .parse()
        .ok()?;
    let path = cwd
        .ancestors()
        .map(|d| d.join(source))
        .find(|p| p.is_file())?;
    let text = std::fs::read_to_string(&path).ok()?;
    // The fence in the file (a block's may be a line below rustdoc's).
    let (fence, example) = crate::runnables::example_lines(&text, fence)?;
    let fence = fence + 1;
    // rustdoc's unindent: the least indentation of the example and its
    // fence goes.
    let indent = |s: &str| s.chars().take_while(|c| *c == ' ').count();
    let fence_indent = {
        let mut scan = crate::runnables::DocScan::default();
        let mut last = None;
        for l in text.lines().take(fence) {
            last = scan.line(l);
        }
        indent(&last?.text)
    };
    let unindent = example
        .iter()
        .filter(|d| !d.text.trim().is_empty())
        .map(|d| indent(&d.text))
        .chain([fence_indent])
        .min()
        .unwrap_or(0);
    // Each line as rustdoc puts it in the program: unindented, a hidden
    // line's `# ` dropped; and how many chars that drops.
    let code: Vec<(String, usize)> = example
        .iter()
        .map(|d| {
            let t: String = d.text.chars().skip(unindent).collect();
            match t.strip_prefix("# ") {
                Some(h) => (h.to_string(), unindent + 2),
                None if t == "#" => (String::new(), unindent + 1),
                None => (t, unindent),
            }
        })
        .collect();
    let index = if file.contains("doctest_bundle_") {
        bundle_index(Path::new(file), *line, &code)?
    } else {
        let lib = path
            .ancestors()
            .find(|d| d.join("Cargo.toml").is_file())
            .and_then(lib_name)
            .unwrap_or_default();
        let header = doctest_header(&text_of_root(&path), &lib, &code);
        line.checked_sub(header + 1)?
    };
    let d = example.get(index)?;
    let (_, dropped) = &code[index];
    Some((
        source.to_string(),
        fence + 1 + index,
        d.start + dropped + col,
    ))
}

/// The library's crate root's text (`src/lib.rs`, found above `file`),
/// for its `#![doc(test(…))]` options.
fn text_of_root(file: &Path) -> String {
    file.ancestors()
        .find(|d| d.join("Cargo.toml").is_file())
        .and_then(|d| std::fs::read_to_string(d.join("src/lib.rs")).ok())
        .unwrap_or_default()
}

/// A package's library's crate name: its `[lib]`'s `name`, else the
/// package's, `-` as `_`.
fn lib_name(pkg_dir: &Path) -> Option<String> {
    let toml = std::fs::read_to_string(pkg_dir.join("Cargo.toml")).ok()?;
    let mut section = "";
    let mut names: (Option<String>, Option<String>) = (None, None);
    for line in toml.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            section = if l == "[lib]" {
                "lib"
            } else if l == "[package]" {
                "package"
            } else {
                ""
            };
        } else if let Some(v) = l.strip_prefix("name")
            && let Some(v) = v.trim_start().strip_prefix('=')
        {
            let v = Some(v.trim().trim_matches('"').to_string());
            match section {
                "lib" => names.0 = v,
                "package" => names.1 = v,
                _ => {}
            }
        }
    }
    names.0.or(names.1).map(|n| n.replace('-', "_"))
}

/// How many lines rustdoc puts before an example's first in the program
/// it makes of it (`make_test`): `#![allow(unused)]`, or instead the
/// crate root's `#![doc(test(attr(…)))]` attributes, a line each; the
/// crate's own `extern crate` (two lines) when the example names the
/// crate and doesn't declare it itself (unless `no_crate_inject`); and
/// `fn main() {` unless the example has its own `main`. Crate attributes
/// and `extern crate`s in the example move above `main` with it, so they
/// don't change the count.
fn doctest_header(root: &str, lib: &str, code: &[(String, usize)]) -> usize {
    let test_opts = root
        .find("#![doc(test(")
        .map(|i| {
            let rest = &root[i + "#![doc(test(".len()..];
            let mut depth = 1;
            let end = rest
                .char_indices()
                .find(|&(_, c)| {
                    match c {
                        '(' => depth += 1,
                        ')' => depth -= 1,
                        _ => {}
                    }
                    depth == 0
                })
                .map_or(rest.len(), |(i, _)| i);
            rest[..end].to_string()
        })
        .unwrap_or_default();
    let no_inject = test_opts.contains("no_crate_inject");
    let attrs = test_opts
        .find("attr(")
        .map(|i| {
            // The attributes in `attr(…)`, split at top-level commas.
            let inner = &test_opts[i + 5..];
            let (mut depth, mut count, mut any) = (1, 1, false);
            for c in inner.chars() {
                match c {
                    '(' | '[' => depth += 1,
                    ')' | ']' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    ',' if depth == 1 => count += 1,
                    c if !c.is_whitespace() => any = true,
                    _ => {}
                }
            }
            if any { count } else { 0 }
        })
        .unwrap_or(0);
    let all: String = code
        .iter()
        .map(|(l, _)| l.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let mut header = if attrs == 0 { 1 } else { attrs };
    let declared = all.contains(&format!("extern crate {lib}"));
    if !no_inject && !lib.is_empty() && lib != "std" && !declared && all.contains(lib) {
        header += 2;
    }
    let has_main = code.iter().any(|(l, _)| {
        let mut t = l.trim_start();
        for q in ["pub ", "async ", "unsafe ", "const "] {
            t = t.strip_prefix(q).unwrap_or(t);
        }
        t.strip_prefix("fn main")
            .is_some_and(|r| r.trim_start().starts_with('(') || r.trim_start().starts_with('<'))
    });
    if !has_main {
        header += 1;
    }
    header
}

/// An example's line (0-based) for a 1-based line of rustdoc's bundle of
/// merged doctests (edition 2024): the bundle's module around it holds
/// the example's lines in order; where they line up gives the offset.
/// `None` if the bundle is gone (rustdoc deletes it unless asked to keep
/// it, see [`persist_doctests`]) or doesn't hold this example.
fn bundle_index(bundle: &Path, line: usize, code: &[(String, usize)]) -> Option<usize> {
    let text = std::fs::read_to_string(bundle).ok()?;
    let lines: Vec<&str> = text.lines().collect();
    let at = line.checked_sub(1)?;
    let start = (0..=at.min(lines.len().checked_sub(1)?))
        .rev()
        .find(|&i| lines[i].starts_with("pub mod __doctest_"))?;
    let end = (start + 1..lines.len())
        .find(|&i| lines[i].starts_with("pub mod __doctest_"))
        .unwrap_or(lines.len());
    let module = &lines[start..end];
    let fits = |j: usize| {
        code.iter().enumerate().all(|(k, (c, _))| {
            module
                .get(j + k)
                .is_some_and(|m| m.trim_end() == c.trim_end())
        })
    };
    let first = (0..module.len()).find(|&j| fits(j))?;
    (at - start).checked_sub(first).filter(|&k| k < code.len())
}

/// A value's `Debug` text laid out as `{:#?}` would (D-623), so a diff
/// of two shows the fields that differ: a line per element or field,
/// indented by four spaces a level. Strings and chars are left whole.
pub fn pretty_debug(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    if !chars.iter().any(|c| matches!(c, '{' | '[' | '(')) {
        return s.to_string();
    }
    let mut out = String::new();
    let mut depth = 0usize;
    let newline = |out: &mut String, depth: usize| {
        let trimmed = out.trim_end_matches(' ').len();
        out.truncate(trimmed);
        out.push('\n');
        out.push_str(&"    ".repeat(depth));
    };
    let closing = |c: char| match c {
        '{' => '}',
        '[' => ']',
        _ => ')',
    };
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '"' => {
                // A string, escapes and all.
                out.push(c);
                i += 1;
                while i < chars.len() {
                    out.push(chars[i]);
                    if chars[i] == '\\' && i + 1 < chars.len() {
                        out.push(chars[i + 1]);
                        i += 1;
                    } else if chars[i] == '"' {
                        break;
                    }
                    i += 1;
                }
            }
            '\'' if i + 2 < chars.len() && (chars[i + 2] == '\'' || chars[i + 1] == '\\') => {
                // A char: `'a'`, `'\n'`, `','`.
                let end = (i + 1..chars.len())
                    .skip(1)
                    .find(|&j| chars[j] == '\'')
                    .unwrap_or(chars.len() - 1);
                out.extend(&chars[i..=end]);
                i = end;
            }
            '{' | '[' | '(' => {
                // Empty stays as it is: `[]`, `()`, `{}`.
                let next = chars[i + 1..].iter().find(|c| **c != ' ');
                if next == Some(&closing(c)) {
                    out.push(c);
                } else {
                    out.push(c);
                    depth += 1;
                    newline(&mut out, depth);
                }
                // `{ x` has a space after the brace.
                while chars.get(i + 1) == Some(&' ') && next != Some(&closing(c)) {
                    i += 1;
                }
            }
            '}' | ']' | ')' => {
                let empty = out.trim_end_matches(' ').ends_with(['{', '[', '(']);
                if empty {
                    let t = out.trim_end_matches(' ').len();
                    out.truncate(t);
                } else {
                    out.truncate(out.trim_end_matches(' ').len());
                    if !out.ends_with(',') && !out.ends_with('\n') {
                        out.push(',');
                    }
                    depth = depth.saturating_sub(1);
                    newline(&mut out, depth);
                }
                out.push(c);
            }
            ',' => {
                out.push(',');
                while chars.get(i + 1) == Some(&' ') {
                    i += 1;
                }
                newline(&mut out, depth);
            }
            _ => out.push(c),
        }
        i += 1;
    }
    out
}

/// The Cargo command for `runnable` in `file`, if Cargo can run it.
fn run(file: &Path, runnable: &Runnable) -> Option<RunConfig> {
    let (pkg_dir, pkg) = package(file)?;
    let (target, base) = locate(&pkg_dir, &pkg, file)?;
    let full = |path: &[String]| -> String {
        base.iter()
            .chain(path)
            .cloned()
            .collect::<Vec<_>>()
            .join("::")
    };
    let (name, args) = match &runnable.kind {
        // A doctest (D-624): just it, `cargo test --doc`.
        RunnableKind::Test { path }
            if path.first().is_some_and(|p| p == crate::runnables::DOCTEST) =>
        {
            let name = doctest_name(file, runnable)?;
            let (file_part, title) = name.split_once(" - ")?;
            // Rustdoc splits its test arguments at spaces, so the whole
            // name can't be a filter: the item's path is (its examples;
            // the file's for its own `//!` ones).
            let filter = match title.rsplit_once(" (line ") {
                Some((item, _)) => item,
                None => file_part,
            };
            let args = vec![
                "test".into(),
                "--doc".into(),
                "--package".into(),
                pkg.clone(),
                "--".into(),
                filter.to_string(),
            ];
            (format!("Doctest {title}"), args)
        }
        RunnableKind::Main => {
            let (title, which) = match &target {
                Target::Bin(b) => (format!("Run {b}"), vec!["--bin".into(), b.clone()]),
                Target::Example(e) => (format!("Run {e}"), vec!["--example".into(), e.clone()]),
                _ => return None,
            };
            let mut args = vec!["run".into(), "--package".into(), pkg.clone()];
            args.extend(which);
            (title, args)
        }
        RunnableKind::Test { path } => {
            let mut args = vec!["test".into(), "--package".into(), pkg.clone()];
            args.extend(target.args());
            args.extend(["--".into(), full(path), "--exact".into()]);
            (format!("Test {}", path.last()?), args)
        }
        RunnableKind::TestGroup { path } => {
            let mut args = vec!["test".into(), "--package".into(), pkg.clone()];
            args.extend(target.args());
            args.extend(["--".into(), full(path)]);
            (format!("Tests in {}", full(path)), args)
        }
        // A command line is the Markdown's (D-678).
        RunnableKind::Command { .. } | RunnableKind::Entry { .. } => return None,
    };
    Some(RunConfig {
        name,
        program: "cargo".into(),
        args,
        cwd: pkg_dir,
        env: Vec::new(),
        ..Default::default()
    })
}

/// The Cargo configuration type (ADR 0010), RustRover's: a Cargo command
/// line and a working directory. The ▶ makes one for a runnable; Debug
/// derives the build and the launch from the same command line.
/// RustRover's wasm-pack configuration (S19): `wasm-pack <command>`
/// (build, test, pack or publish) with its arguments, in a folder.
pub fn wasm_pack_type(icon: Option<oxide_render::Icon>) -> ConfigType {
    ConfigType {
        id: "wasm-pack",
        name: "wasm-pack",
        icon,
        fields: vec![
            ConfigField {
                key: "command",
                title: "Command",
                kind: FieldKind::Choice(vec![
                    ("build", "build"),
                    ("test", "test"),
                    ("pack", "pack"),
                    ("publish", "publish"),
                ]),
                default: "build",
                placeholder: "",
                help: "",
            },
            ConfigField {
                key: "args",
                title: "Arguments",
                kind: FieldKind::Text,
                default: "",
                placeholder: "--target web",
                help: "",
            },
            ConfigField {
                key: CWD,
                title: "Working directory",
                kind: FieldKind::Text,
                default: "",
                placeholder: "Project root",
                help: "The crate's folder (its Cargo.toml).",
            },
        ],
        command: Box::new(wasm_pack_run),
        debug: None,
        runnables: None,
        upgrade: None,
        detect: None,
        tests: None,
        for_tests: None,
        test_id: None,
        destination: None,
        build: None,
        coverage: None,
    }
}

/// CLion's and RustRover's Remote Debug configuration (S22): a program
/// running elsewhere under gdbserver, lldb-server or debugserver,
/// debugged through it. It doesn't run, only debugs.
pub fn remote_debug_type(icon: Option<oxide_render::Icon>) -> ConfigType {
    let field = |key, title, placeholder, help| ConfigField {
        key,
        title,
        kind: FieldKind::Text,
        default: "",
        placeholder,
        help,
    };
    ConfigType {
        id: "rust-remote",
        name: "Remote Debug",
        icon,
        fields: vec![
            field(
                REMOTE,
                "'target remote' args",
                "host:port",
                "Where the debug server listens (gdbserver :1234 prog, lldb-server gdbserver :1234 -- prog, debugserver :1234 prog).",
            ),
            field(
                SYMBOLS,
                "Symbol file",
                "target/debug/app",
                "The program built with debug information, on this computer.",
            ),
            ConfigField {
                key: PLATFORM,
                title: "Remote platform",
                kind: FieldKind::Choice(vec![
                    ("", "As the symbol file says"),
                    ("remote-linux", "Linux"),
                    ("remote-android", "Android"),
                    ("remote-macosx", "macOS"),
                ]),
                default: "",
                placeholder: "",
                help: "LLDB's platform for the remote machine, needed for a sysroot.",
            },
            field(
                SYSROOT,
                "Sysroot",
                "/path/to/the/target's/root",
                "A copy of the remote machine's root here, where its shared libraries are found (LLDB, with a remote platform).",
            ),
            field(
                MAPPINGS,
                "Path mappings",
                "/remote/src=/local/src",
                "Where the program was built, and where its sources are here: remote=local, separated by semicolons.",
            ),
        ],
        command: Box::new(|_, _| Err("A Remote Debug configuration only debugs: use Debug".into())),
        debug: Some(Box::new(remote_debug)),
        runnables: None,
        upgrade: None,
        detect: None,
        tests: None,
        for_tests: None,
        test_id: None,
        destination: None,
        build: None,
        coverage: None,
    }
}

const REMOTE: &str = "remote";
const SYMBOLS: &str = "symbols";
const PLATFORM: &str = "platform";
const SYSROOT: &str = "sysroot";
const MAPPINGS: &str = "mappings";

/// `host:port` read: the host (`localhost` when only `:port`) and port.
fn remote_address(text: &str) -> Result<(String, u16), String> {
    let t = text.trim();
    let (host, port) = t
        .rsplit_once(':')
        .ok_or_else(|| format!("Write the debug server's address as host:port, not {t:?}"))?;
    let port: u16 = port
        .trim()
        .parse()
        .map_err(|_| format!("{port:?} isn't a port number"))?;
    let host = host.trim().trim_start_matches('[').trim_end_matches(']');
    Ok((
        if host.is_empty() {
            "localhost".into()
        } else {
            host.into()
        },
        port,
    ))
}

/// The path mappings: `remote=local` pairs, separated by semicolons.
fn path_mappings(text: &str) -> Vec<(String, String)> {
    text.split(';')
        .filter_map(|m| {
            let (r, l) = m.split_once('=')?;
            let (r, l) = (r.trim(), l.trim());
            (!r.is_empty() && !l.is_empty()).then(|| (r.to_string(), l.to_string()))
        })
        .collect()
}

/// The Remote Debug configuration's session: `attach` to the server, for
/// lldb-dap (`gdb-remote-hostname`/`port`, `sourceMap`, the platform and
/// sysroot, the toolchain's pretty-printers) and GDB (`target`, its
/// `target remote` argument) alike: each takes its own keys.
pub fn remote_debug(root: &Path, v: &Values) -> Result<DebugPlan, String> {
    let get = |k: &str| v.get(k).map(|s| s.trim().to_string()).unwrap_or_default();
    let (host, port) = remote_address(&get(REMOTE))?;
    let symbols = get(SYMBOLS);
    if symbols.is_empty() {
        return Err("Choose the symbol file: the program built with debug information".into());
    }
    let symbols = folder(root, Some(&symbols));
    if !symbols.is_file() {
        return Err(format!("{} isn't there", symbols.display()));
    }
    let mappings = path_mappings(&get(MAPPINGS));
    let (platform, sysroot) = (get(PLATFORM), get(SYSROOT));
    let cwd = root.to_path_buf();
    Ok(DebugPlan {
        name: format!("Remote {host}:{port}"),
        language: "rust",
        build: None,
        waits: None,
        hosted_by: None,
        reload: None,
        adapter: None,
        download: None,
        launch: Box::new(move |_| {
            let mut init = if debug_renderers() {
                pretty_printers(&cwd)
            } else {
                Vec::new()
            };
            if !platform.is_empty() {
                init.push(if sysroot.is_empty() {
                    format!("platform select {platform}")
                } else {
                    format!("platform select {platform} --sysroot \"{sysroot}\"")
                });
            }
            Ok(serde_json::json!({
                "request": "attach",
                "program": symbols.display().to_string(),
                "gdb-remote-hostname": host,
                "gdb-remote-port": port,
                "target": format!("{host}:{port}"),
                "sourceMap": mappings.iter().map(|(r, l)| [r, l]).collect::<Vec<_>>(),
                "initCommands": init,
            }))
        }),
    })
}

/// A wasm-pack configuration's command.
fn wasm_pack_run(root: &Path, v: &Values) -> Result<RunConfig, String> {
    let command = v.get("command").map_or("build", |c| c.trim());
    if command.is_empty() {
        return Err("No wasm-pack command".into());
    }
    let cwd = folder(root, v.get(CWD));
    if !cwd.join("Cargo.toml").is_file() {
        return Err(format!("{} has no Cargo.toml", cwd.display()));
    }
    let mut args = vec![command.to_string()];
    args.extend(split_args(v.get("args").map_or("", String::as_str)));
    Ok(RunConfig {
        name: format!("wasm-pack {command}"),
        program: "wasm-pack".into(),
        args,
        cwd,
        env: Vec::new(),
        ..Default::default()
    })
}

pub fn config_type(icon: Option<oxide_render::Icon>) -> ConfigType {
    ConfigType {
        id: "cargo",
        name: "Cargo",
        icon,
        fields: vec![
            ConfigField {
                key: "command",
                title: "Command",
                kind: FieldKind::Text,
                default: "cargo",
                placeholder: "cargo",
                help: "",
            },
            ConfigField {
                key: "args",
                title: "Arguments",
                kind: FieldKind::Text,
                default: "run",
                placeholder: "run --bin app",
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
            // RustRover's options (D-616).
            ConfigField {
                key: CHANNEL,
                title: "Channel",
                kind: FieldKind::Choice(vec![
                    ("", "Default"),
                    ("stable", "Stable"),
                    ("beta", "Beta"),
                    ("nightly", "Nightly"),
                    ("dev", "Dev"),
                ]),
                default: "",
                placeholder: "",
                help: "The toolchain to run with (`cargo +nightly …`); Default: the project's.",
            },
            ConfigField {
                key: BACKTRACE,
                title: "Backtrace",
                kind: FieldKind::Choice(vec![("short", "Short"), ("full", "Full"), ("no", "No")]),
                default: "short",
                placeholder: "",
                help: "RUST_BACKTRACE for the program, unless the environment variables set it.",
            },
            // RustRover's further options (D-638), in its order.
            ConfigField {
                key: REQUIRED_FEATURES,
                title: "Implicitly add required features if possible",
                kind: FieldKind::Toggle,
                default: "true",
                placeholder: "",
                help: "",
            },
            ConfigField {
                key: ALL_FEATURES,
                title: "Use all features in tests",
                kind: FieldKind::Toggle,
                default: "false",
                placeholder: "",
                help: "",
            },
            ConfigField {
                key: EMULATE_TERMINAL,
                title: "Emulate terminal in output console",
                kind: FieldKind::Toggle,
                default: "false",
                placeholder: "",
                help: "",
            },
            ConfigField {
                key: WITH_SUDO,
                title: if cfg!(windows) {
                    "Run with Administrator privileges"
                } else {
                    "Run with root privileges"
                },
                kind: FieldKind::Toggle,
                default: "false",
                placeholder: "",
                help: "",
            },
            // S19: RustRover's test tool window, or plain output.
            ConfigField {
                key: STRUCTURED_TESTS,
                title: "Show test results in the test runner",
                kind: FieldKind::Toggle,
                default: "true",
                placeholder: "",
                help: "Tests report to the test runner through libtest's JSON output (stable Rust accepts it with RUSTC_BOOTSTRAP=1, as RustRover sets). Off, they run as plain cargo test, their output in the console.",
            },
            ConfigField {
                key: REDIRECT_INPUT,
                title: "Redirect input from",
                kind: FieldKind::Text,
                default: "",
                placeholder: "None (typed in the Run window)",
                help: "A file for its standard input; relative to the working directory.",
            },
        ],
        command: Box::new(cargo_run),
        debug: Some(Box::new(debug)),
        // Building without running (D-614): Build Selected Configuration,
        // and the Build step before each launch.
        build: Some(Box::new(build_command)),
        runnables: Some((
            "rust",
            Box::new(|file, r| {
                let c = run(file, r)?;
                let values = Values::from([
                    ("command".to_string(), "cargo".to_string()),
                    ("args".to_string(), join_args(&c.args)),
                    (CWD.to_string(), c.cwd.to_string_lossy().into_owned()),
                ]);
                Some((c.name, values))
            }),
        )),
        // The workspace's binaries and test suites (D-175).
        detect: Some(detect),
        tests: Some(|v| {
            (runs_tests(&cargo_command(v).1) && structured_tests(v))
                .then_some(libtest as TestFormat)
        }),
        for_tests: Some(for_tests),
        test_id: Some(test_name),
        // The first version kept Cargo's arguments in `command`.
        upgrade: Some(|v| {
            if !v.contains_key("args")
                && let Some(c) = v.insert("command".into(), "cargo".into())
            {
                v.insert("args".into(), c);
            }
        }),
        destination: None,
        // Run with Coverage (S14): through cargo-llvm-cov.
        coverage: Some(Box::new(coverage_command)),
    }
}

/// A Cargo configuration's command.
fn cargo_run(root: &Path, v: &Values) -> Result<RunConfig, String> {
    let (program, mut args) = cargo_command(v);
    if args.is_empty() {
        return Err("No Cargo arguments".into());
    }
    // Tests report to the test runner as RustRover's do (D-185),
    // through nextest when it's the project's runner (D-626).
    let mut env = Vec::new();
    let structured = structured_tests(v);
    let nextest =
        structured && runs_tests(&args) && nextest_for(root) && !args.iter().any(|a| a == "--doc");
    if structured && runs_tests(&args) && !nextest {
        with_json_tests(&mut args);
        env.push(("RUSTC_BOOTSTRAP".to_string(), "1".to_string()));
    }
    env.push(("RUST_BACKTRACE".to_string(), backtrace(v).to_string()));
    let cwd = folder(root, v.get(CWD));
    // Edition 2024's merged doctests fail in a bundle rustdoc
    // deletes: kept, so their failed lines can be found (D-631).
    if runs_tests(&args)
        && !nextest
        && let Some(flags) = persist_doctests(&args, &cwd)
    {
        env.push(("RUSTDOCFLAGS".to_string(), flags));
    }
    let mut args = with_options(root, v, args);
    if nextest {
        args = nextest_args(args);
        env.push((
            "NEXTEST_EXPERIMENTAL_LIBTEST_JSON".to_string(),
            "1".to_string(),
        ));
    }
    // RustRover's terminal emulation and redirected input (D-638);
    // the Run window runs tests on pipes whatever this says.
    let terminal = v.get(EMULATE_TERMINAL).is_some_and(|t| t == "true");
    let input = v
        .get(REDIRECT_INPUT)
        .map(|p| p.trim())
        .filter(|p| !p.is_empty())
        .map(|p| cwd.join(p));
    // Root privileges (D-638), as intellij-rust: what `run`
    // runs (built as the user, through Cargo's runner), or Cargo
    // itself for other commands; never tests (intellij-rust:
    // "Running tests with root privileges is not yet supported").
    let (program, args) = if v.get(WITH_SUDO).is_some_and(|t| t == "true") && !runs_tests(&args) {
        with_sudo(program, args, &env)?
    } else {
        (program, args)
    };
    Ok(RunConfig {
        name: String::new(),
        program,
        args,
        cwd,
        env,
        terminal,
        input,
        task: None,
    })
}

/// Run with Coverage (S14): the configuration's Cargo command through
/// cargo-llvm-cov (`cargo llvm-cov run|test|nextest … --lcov
/// --output-path REPORT`), which builds it instrumented and writes the
/// LCOV report the Coverage window reads. Only Cargo's own `run`, `test`
/// and nextest runs can be measured so.
fn coverage_command(root: &Path, v: &Values, report: &Path) -> Result<RunConfig, String> {
    // OxIDE's copy (Settings ▸ Components), else one on the PATH.
    let ours = oxide_workbench::components::program("cargo-llvm-cov");
    if ours.is_none() && !installed("cargo-llvm-cov") {
        return Err("Run with Coverage needs cargo-llvm-cov: install it in Settings ▸ Components (Rust), or with `cargo install cargo-llvm-cov`".into());
    }
    if crate::llvm_tools().is_none() {
        return Err("Run with Coverage needs rustup's llvm-tools-preview: install it in Settings ▸ Components (Rust), or with `rustup component add llvm-tools-preview`".into());
    }
    let mut c = cargo_run(root, v)?;
    if c.program != "cargo" {
        return Err(
            "Run with Coverage runs Cargo itself: not a custom command, nor with root privileges"
                .into(),
        );
    }
    let (sub, rest): (Vec<String>, Vec<String>) = match c.args.first().map(String::as_str) {
        Some("run") | Some("test") => (vec![c.args[0].clone()], c.args[1..].to_vec()),
        // `cargo nextest run …`: cargo-llvm-cov's `nextest` runs it.
        Some("nextest") => (
            vec!["nextest".into()],
            c.args
                .iter()
                .skip(1)
                .skip_while(|a| *a == "run")
                .cloned()
                .collect(),
        ),
        _ => {
            return Err(
                "Run with Coverage measures `cargo run` and `cargo test` configurations".into(),
            );
        }
    };
    // Cargo's subcommand, or OxIDE's copy run as Cargo runs it (its first
    // argument the subcommand's name).
    if let Some(p) = ours {
        c.program = p.to_string_lossy().into_owned();
    }
    let mut args = vec!["llvm-cov".to_string()];
    args.extend(sub);
    args.extend([
        "--lcov".to_string(),
        "--output-path".to_string(),
        report.to_string_lossy().into_owned(),
    ]);
    args.extend(rest);
    c.args = args;
    // cargo-llvm-cov sets rustdoc's flags itself.
    c.env.retain(|(k, _)| k != "RUSTDOCFLAGS");
    if let Some(dir) = report.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    Ok(c)
}

/// Whether `name` is on the `PATH` (or in Cargo's own bin folder).
fn installed(name: &str) -> bool {
    let cargo_bin = std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cargo")))
        .map(|d| d.join("bin"));
    std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .chain(cargo_bin)
        .any(|d| d.join(name).is_file() || d.join(format!("{name}.exe")).is_file())
}

/// `RUSTDOCFLAGS` keeping rustdoc's merged doctests (D-631): a test run
/// that runs doctests (`--doc`, or no target chosen) in an edition 2024
/// package (or workspace) has rustdoc keep what it builds
/// (`-Zunstable-options --persist-doctests DIR`; test runs already have
/// `RUSTC_BOOTSTRAP=1`), in a folder of the temporary directory emptied
/// first, so a merged doctest's place, in its bundle, can be read. Not
/// when the user's own rustdoc flags would be replaced (`RUSTDOCFLAGS`,
/// `CARGO_ENCODED_RUSTDOCFLAGS`, or `rustdocflags` in a Cargo config).
fn persist_doctests(args: &[String], cwd: &Path) -> Option<String> {
    let cargo: Vec<&String> = args.iter().take_while(|a| *a != "--").collect();
    let targets = [
        "--lib",
        "--bin",
        "--bins",
        "--test",
        "--tests",
        "--example",
        "--examples",
        "--bench",
        "--benches",
        "--all-targets",
    ];
    let doc = cargo.iter().any(|a| *a == "--doc");
    if !doc && cargo.iter().any(|a| targets.contains(&a.as_str())) {
        return None;
    }
    if std::env::var_os("RUSTDOCFLAGS").is_some()
        || std::env::var_os("CARGO_ENCODED_RUSTDOCFLAGS").is_some()
    {
        return None;
    }
    let edition_2024 = |dir: &Path| {
        std::fs::read_to_string(dir.join("Cargo.toml")).is_ok_and(|t| {
            t.lines().any(|l| {
                let l: String = l.chars().filter(|c| !c.is_whitespace()).collect();
                l == "edition=\"2024\""
            })
        })
    };
    let pkg = cwd.ancestors().find(|d| d.join("Cargo.toml").is_file())?;
    if !edition_2024(pkg) && !edition_2024(&workspace_root(pkg)) {
        return None;
    }
    let home = std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cargo")));
    let configs = cwd
        .ancestors()
        .map(|d| d.join(".cargo"))
        .chain(home)
        .flat_map(|d| [d.join("config.toml"), d.join("config")]);
    for c in configs {
        if std::fs::read_to_string(c).is_ok_and(|t| t.contains("rustdocflags")) {
            return None;
        }
    }
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    cwd.hash(&mut h);
    let dir = std::env::temp_dir()
        .join("oxide-doctests")
        .join(format!("{:016x}", h.finish()));
    let _ = std::fs::remove_dir_all(&dir);
    if dir.to_str()?.contains(' ') {
        // RUSTDOCFLAGS splits at spaces.
        return None;
    }
    Some(format!(
        "-Zunstable-options --persist-doctests {}",
        dir.display()
    ))
}

/// The configurations a Cargo workspace suggests (D-175), as RustRover's
/// detected ones: `cargo run <bin>` for each binary of each member, then
/// `cargo test <package>` for each member, by name. From `cargo metadata --no-deps`
/// (about 20 ms; nothing is fetched).
fn detect(root: &Path) -> Vec<(String, Values)> {
    let Ok(out) = std::process::Command::new("cargo")
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .current_dir(root)
        .stderr(std::process::Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    serde_json::from_slice(&out.stdout)
        .map(|m| detected(&m))
        .unwrap_or_default()
}

/// `detect`'s configurations from `cargo metadata`'s JSON.
fn detected(metadata: &serde_json::Value) -> Vec<(String, Values)> {
    let members: Vec<&str> = metadata["workspace_members"]
        .as_array()
        .map(|a| a.iter().filter_map(|m| m.as_str()).collect())
        .unwrap_or_default();
    let packages: Vec<&serde_json::Value> = metadata["packages"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|p| p["id"].as_str().is_some_and(|id| members.contains(&id)))
                .collect()
        })
        .unwrap_or_default();
    let config = |args: String| {
        Values::from([
            ("command".to_string(), "cargo".to_string()),
            ("args".to_string(), args),
            (CWD.to_string(), String::new()),
        ])
    };
    let mut runs = Vec::new();
    let mut tests = Vec::new();
    for p in packages {
        let Some(pkg) = p["name"].as_str() else {
            continue;
        };
        for t in p["targets"].as_array().into_iter().flatten() {
            let is_bin = t["kind"]
                .as_array()
                .is_some_and(|k| k.iter().any(|k| k == "bin"));
            if is_bin && let Some(bin) = t["name"].as_str() {
                runs.push((
                    format!("cargo run {bin}"),
                    config(join_args(&[
                        "run".into(),
                        "-p".into(),
                        pkg.into(),
                        "--bin".into(),
                        bin.into(),
                    ])),
                ));
            }
        }
        tests.push((
            format!("cargo test {pkg}"),
            config(join_args(&["test".into(), "-p".into(), pkg.into()])),
        ));
    }
    // Tests by package name, as RustRover lists them, after all of the
    // workspace's (S19: RustRover's "Run all tests" configuration).
    tests.sort_by(|a, b| a.0.cmp(&b.0));
    if !tests.is_empty() {
        runs.push((
            "All Tests".to_string(),
            config(join_args(&["test".into(), "--workspace".into()])),
        ));
    }
    runs.extend(tests);
    runs
}

/// How to debug a Cargo configuration (D-167, ADR 0010): build what its
/// command runs (`run` → `build`, `test` → `test --no-run`; JSON messages
/// on standard output, cargo's own on standard error for the Debug
/// console), then launch the executable with what came after `--` and the
/// toolchain's Rust pretty-printers loaded.
pub fn debug(root: &Path, values: &Values) -> Result<DebugPlan, String> {
    let (program, all) = cargo_command(values);
    let (cargo, rest) = match all.iter().position(|a| a == "--") {
        Some(i) => (&all[..i], all[i + 1..].to_vec()),
        None => (&all[..], Vec::new()),
    };
    let (sub, opts) = cargo.split_first().ok_or("No Cargo command")?;
    let (mut args, test, program_args) = match sub.as_str() {
        "run" | "r" => {
            let mut a = vec!["build".to_string()];
            a.extend(opts.iter().cloned());
            (a, false, rest)
        }
        "test" | "t" if opts.iter().any(|o| o == "--doc") => {
            // Rustdoc builds and runs each example itself (D-624).
            return Err("Doctests can't be debugged: rustdoc builds and runs them".into());
        }
        "test" | "t" => {
            let mut a = vec!["test".to_string(), "--no-run".into()];
            a.extend(opts.iter().cloned());
            let mut r = rest;
            if !r.iter().any(|x| x == "--nocapture") {
                r.push("--nocapture".into());
            }
            (a, true, r)
        }
        other => {
            return Err(format!(
                "Debugging needs a program: `cargo {other}` runs none (use run or test)"
            ));
        }
    };
    if !args.iter().any(|a| a.starts_with("--message-format")) {
        args.push("--message-format=json-render-diagnostics".into());
    }
    let args = with_options(root, values, args);
    let backtrace = backtrace(values);
    let cwd = folder(root, values.get(CWD));
    let launch_cwd = cwd.clone();
    Ok(DebugPlan {
        name: String::new(),
        language: "rust",
        build: Some(RunConfig {
            name: "Build".into(),
            program,
            args,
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
            let program = executable(stdout, test)?;
            Ok(serde_json::json!({
                "program": program,
                "args": program_args,
                "cwd": launch_cwd,
                "env": [format!("RUST_BACKTRACE={backtrace}")],
                "initCommands": if debug_renderers() { pretty_printers(&launch_cwd) } else { Vec::new() },
            }))
        }),
    })
}

/// The Cargo configuration's options (D-616): its toolchain channel,
/// `RUST_BACKTRACE`, and all features for tests; and (D-638) targets'
/// required features, terminal emulation, root privileges and input from
/// a file.
const CHANNEL: &str = "channel";
const BACKTRACE: &str = "backtrace";
const ALL_FEATURES: &str = "all_features";
const REQUIRED_FEATURES: &str = "required_features";
const EMULATE_TERMINAL: &str = "emulate_terminal";
const WITH_SUDO: &str = "with_sudo";
const REDIRECT_INPUT: &str = "redirect_input";
/// Tests through the test runner (S19).
const STRUCTURED_TESTS: &str = "structured_tests";

/// A workspace member as the last sync found it (D-638): its name, folder
/// and targets (kind, name, required features).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WorkspacePackage {
    pub name: String,
    pub dir: PathBuf,
    pub targets: Vec<(String, String, Vec<String>)>,
}

/// Each project's members, by folder; the tooling sets them after each
/// sync (configuration types are made without the project).
static WORKSPACES: std::sync::Mutex<Vec<(PathBuf, Vec<WorkspacePackage>)>> =
    std::sync::Mutex::new(Vec::new());

/// The members of the project at `root`, as synced.
pub fn set_workspace(root: &Path, packages: Vec<WorkspacePackage>) {
    let mut w = WORKSPACES.lock().unwrap_or_else(|e| e.into_inner());
    w.retain(|(r, _)| r != root);
    w.push((root.to_path_buf(), packages));
}

/// The members of the project holding `dir`.
fn workspace_for(dir: &Path) -> Vec<WorkspacePackage> {
    let w = WORKSPACES.lock().unwrap_or_else(|e| e.into_inner());
    w.iter()
        .filter(|(r, _)| dir.starts_with(r))
        .max_by_key(|(r, _)| r.as_os_str().len())
        .map(|(_, p)| p.clone())
        .unwrap_or_default()
}

/// The commands that take `--features` (intellij-rust's
/// `FEATURES_ACCEPTING_COMMANDS`).
const FEATURES_ACCEPTING: &[&str] = &[
    "bench", "build", "check", "doc", "fix", "run", "rustc", "rustdoc", "test", "metadata", "tree",
    "install", "package", "publish",
];

/// "Implicitly add required features if possible" (D-638), as
/// intellij-rust's `patchArgs`: the package the command is for (the only
/// member, the one `--package` names, or the one whose folder it runs
/// in), its targets the command names (`--bin NAME`, `--lib`…), and their
/// `required-features` as `--features=a,b`. Run from another folder,
/// `--package NAME` becomes `--manifest-path` (as intellij-rust does, for
/// a feature of a package that isn't the folder's).
fn with_required_features(
    packages: &[WorkspacePackage],
    cwd: &Path,
    mut args: Vec<String>,
) -> Vec<String> {
    let at = args.iter().position(|a| a == "--").unwrap_or(args.len());
    let pre: Vec<String> = args[..at].to_vec();
    if !pre
        .first()
        .is_some_and(|s| FEATURES_ACCEPTING.contains(&s.as_str()))
    {
        return args;
    }
    let named = |flag: &str, short: Option<&str>| -> Option<(usize, String)> {
        pre.iter().enumerate().find_map(|(i, a)| {
            if let Some(v) = a.strip_prefix(&format!("{flag}=")) {
                return Some((i, v.to_string()));
            }
            (a == flag || Some(a.as_str()) == short)
                .then(|| pre.get(i + 1).map(|v| (i, v.clone())))
                .flatten()
        })
    };
    let package = named("--package", Some("-p"));
    let pkg = if let [only] = packages {
        Some(only)
    } else if let Some((_, name)) = &package {
        packages.iter().find(|p| p.name == *name)
    } else {
        packages.iter().find(|p| p.dir == cwd)
    };
    let Some(pkg) = pkg else {
        return args;
    };
    let has = |flag: &str, name: &str| {
        pre.iter().any(|a| *a == format!("{flag}={name}"))
            || pre.windows(2).any(|w| w[0] == flag && w[1] == name)
    };
    let mut features: Vec<String> = Vec::new();
    for (kind, name, required) in &pkg.targets {
        let chosen = match kind.as_str() {
            "bin" => has("--bin", name),
            "test" => has("--test", name),
            "example" => has("--example", name),
            "bench" => has("--bench", name),
            "lib" | "rlib" | "dylib" | "cdylib" | "staticlib" | "proc-macro" => {
                pre.iter().any(|a| a == "--lib")
            }
            _ => false,
        };
        if chosen {
            for f in required {
                if !features.contains(f) {
                    features.push(f.clone());
                }
            }
        }
    }
    let mut pre = pre;
    if pkg.dir != cwd
        && !pre.iter().any(|a| a.starts_with("--manifest-path"))
        && let Some((i, _)) = package
    {
        let joined = pre[i].contains('=');
        pre.drain(i..if joined { i + 1 } else { i + 2 });
        pre.push("--manifest-path".into());
        pre.push(pkg.dir.join("Cargo.toml").to_string_lossy().into_owned());
    }
    if !features.is_empty() {
        pre.push(format!("--features={}", features.join(",")));
    }
    let rest = args.split_off(at);
    pre.extend(rest);
    pre
}

/// The helper that runs a program with root privileges (D-638), as
/// IntelliJ's `LocalSudoCommandProvider`: on macOS `osascript`'s `do shell
/// script … with administrator privileges` (the system's password
/// prompt), elsewhere `pkexec`. It's given `K=V` pairs, then `--`, then
/// the program and its arguments, and runs them in its folder. Written
/// once to the temporary folder.
fn sudo_script() -> Result<PathBuf, String> {
    const MAC: &str = r#"#!/bin/sh
# OxIDE (D-638): run a program with root privileges, as IntelliJ does on
# macOS: osascript's do shell script, with the system's password prompt.
# Arguments: K=V pairs, --, the program and its arguments.
q() { printf "'"; printf '%s' "$1" | sed "s/'/'\\\\''/g"; printf "'"; }
cmd="cd $(q "$PWD") && env"
while [ "$#" -gt 0 ] && [ "$1" != "--" ]; do cmd="$cmd $(q "$1")"; shift; done
[ "$1" = "--" ] && shift
for a in "$@"; do cmd="$cmd $(q "$a")"; done
esc=$(printf '%s' "$cmd" | sed 's/\\/\\\\/g; s/"/\\"/g')
exec /usr/bin/osascript -e 'tell current application' -e 'activate' \
  -e "do shell script \"$esc\" with prompt \"OxIDE wants to run a program with root privileges.\" with administrator privileges without altering line endings" \
  -e 'end tell'
"#;
    const UNIX: &str = r#"#!/bin/sh
# OxIDE (D-638): run a program with root privileges, as IntelliJ does on
# Linux: pkexec, the environment passed with env, in this folder.
# Arguments: K=V pairs, --, the program and its arguments.
q() { printf "'"; printf '%s' "$1" | sed "s/'/'\\\\''/g"; printf "'"; }
envs=""
while [ "$#" -gt 0 ] && [ "$1" != "--" ]; do envs="$envs $(q "$1")"; shift; done
[ "$1" = "--" ] && shift
eval "exec pkexec env $envs sh -c 'cd \"\$0\" && exec \"\$@\"' $(q "$PWD") \"\$@\""
"#;
    if cfg!(windows) {
        return Err("Running with Administrator privileges isn't available on Windows yet".into());
    }
    let text = if cfg!(target_os = "macos") { MAC } else { UNIX };
    let path = std::env::temp_dir()
        .join("oxide-sudo")
        .join("run-as-root.sh");
    if std::fs::read_to_string(&path).ok().as_deref() != Some(text) {
        std::fs::create_dir_all(path.parent().expect("a folder")).map_err(|e| e.to_string())?;
        std::fs::write(&path, text).map_err(|e| e.to_string())?;
    }
    Ok(path)
}

/// A Cargo command with root privileges (D-638), as intellij-rust runs
/// it: for `run`, Cargo builds as the user and runs the program through
/// the helper (its runner, `--config target.'cfg(all())'.runner`); any
/// other command is Cargo itself through the helper.
fn with_sudo(
    program: String,
    mut args: Vec<String>,
    env: &[(String, String)],
) -> Result<(String, Vec<String>), String> {
    let script = sudo_script()?;
    let script = script.to_string_lossy().into_owned();
    let pairs: Vec<String> = env.iter().map(|(k, v)| format!("{k}={v}")).collect();
    let sub = args.iter().find(|a| !a.starts_with('+')).cloned();
    if matches!(sub.as_deref(), Some("run" | "r")) {
        let toml = |s: &str| format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""));
        let mut runner = vec![toml("/bin/sh"), toml(&script)];
        runner.extend(pairs.iter().map(|p| toml(p)));
        runner.push(toml("--"));
        let at = args.iter().position(|a| a == "--").unwrap_or(args.len());
        args.splice(
            at..at,
            [
                "--config".to_string(),
                format!("target.'cfg(all())'.runner = [{}]", runner.join(", ")),
            ],
        );
        return Ok((program, args));
    }
    let mut all = vec![script];
    all.extend(pairs);
    all.push("--".into());
    all.push(program);
    all.extend(args);
    Ok(("/bin/sh".into(), all))
}

/// `RUST_BACKTRACE`'s value for the Backtrace option (RustRover's: Short
/// by default).
/// Tests report to the test runner (S19: the option, on unless turned
/// off).
fn structured_tests(values: &Values) -> bool {
    values.get(STRUCTURED_TESTS).is_none_or(|v| v != "false")
}

fn backtrace(values: &Values) -> &'static str {
    match values.get(BACKTRACE).map(String::as_str) {
        Some("full") => "full",
        Some("no") => "0",
        _ => "short",
    }
}

/// Cargo's subcommands that take `--profile` and `--release` (D-616).
fn takes_profile(sub: &str) -> bool {
    matches!(
        sub,
        "build"
            | "b"
            | "run"
            | "r"
            | "test"
            | "t"
            | "bench"
            | "check"
            | "c"
            | "clippy"
            | "doc"
            | "d"
            | "rustc"
            | "rustdoc"
    )
}

/// The Cargo profile chosen for each project (D-616: the profile
/// switcher), by its folder; the tooling sets it from the settings.
static PROFILES: std::sync::Mutex<Vec<(PathBuf, String)>> = std::sync::Mutex::new(Vec::new());

/// Choose `profile` for the project at `root` (`dev`: Cargo's default).
pub fn set_profile(root: &Path, profile: &str) {
    let mut p = PROFILES.lock().unwrap_or_else(|e| e.into_inner());
    p.retain(|(r, _)| r != root);
    p.push((root.to_path_buf(), profile.to_string()));
}

/// The profile chosen for the project holding `dir`.
fn profile_for(dir: &Path) -> String {
    let p = PROFILES.lock().unwrap_or_else(|e| e.into_inner());
    p.iter()
        .filter(|(r, _)| dir.starts_with(r))
        .max_by_key(|(r, _)| r.as_os_str().len())
        .map(|(_, p)| p.clone())
        .unwrap_or_default()
}

/// The projects whose tests run with cargo-nextest (D-626: Settings ▸
/// Cargo ▸ Test runner), by folder; the tooling sets it.
static NEXTEST: std::sync::Mutex<Vec<(PathBuf, bool)>> = std::sync::Mutex::new(Vec::new());

/// Run the tests of the project at `root` with nextest (or Cargo's own).
pub fn set_test_runner(root: &Path, nextest: bool) {
    let mut p = NEXTEST.lock().unwrap_or_else(|e| e.into_inner());
    p.retain(|(r, _)| r != root);
    p.push((root.to_path_buf(), nextest));
}

/// Whether the project holding `dir` runs its tests with nextest.
fn nextest_for(dir: &Path) -> bool {
    let p = NEXTEST.lock().unwrap_or_else(|e| e.into_inner());
    p.iter()
        .filter(|(r, _)| dir.starts_with(r))
        .max_by_key(|(r, _)| r.as_os_str().len())
        .is_some_and(|(_, n)| *n)
}

/// A `cargo test` command line as nextest's (D-626), as RustRover runs
/// it: `nextest run` with the same packages, targets and features, the
/// profile as `--cargo-profile` (nextest's `--profile` is its own),
/// every test run (`--no-fail-fast`, as libtest runs a binary's all), and
/// libtest's JSON events (`--message-format libtest-json-plus`); the
/// filters and `--exact` after `--` as they are.
pub fn nextest_args(args: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    let mut it = args.into_iter().peekable();
    if let Some(ch) = it.next_if(|a| a.starts_with('+')) {
        out.push(ch);
    }
    if it.next_if(|a| a == "test" || a == "t").is_none() {
        out.extend(it);
        return out;
    }
    out.extend(["nextest".to_string(), "run".into()]);
    let mut rest = Vec::new();
    let mut after = false;
    while let Some(a) = it.next() {
        if after {
            rest.push(a);
        } else if a == "--" {
            after = true;
        } else if a == "--profile" {
            out.push("--cargo-profile".into());
            out.extend(it.next());
        } else if let Some(p) = a.strip_prefix("--profile=") {
            out.push(format!("--cargo-profile={p}"));
        } else {
            out.push(a);
        }
    }
    if !out
        .iter()
        .any(|a| a == "--no-fail-fast" || a.starts_with("--fail-fast"))
    {
        out.push("--no-fail-fast".into());
    }
    if !out.iter().any(|a| a.starts_with("--message-format")) {
        out.extend(["--message-format".to_string(), "libtest-json-plus".into()]);
    }
    if !rest.is_empty() {
        out.push("--".into());
        out.extend(rest);
    }
    out
}

/// `args` with a profile, where the command takes one and doesn't name
/// one itself (`--release`, `--profile`), as RustRover's switcher does:
/// `release` is `--release`, `dev` nothing, another `--profile NAME`.
/// Options go before `--`.
pub fn with_profile(mut args: Vec<String>, profile: &str) -> Vec<String> {
    let profile = profile.trim();
    let named = args
        .iter()
        .take_while(|a| *a != "--")
        .any(|a| a == "--release" || a == "-r" || a.starts_with("--profile"));
    if profile.is_empty()
        || profile == "dev"
        || named
        || !args.first().is_some_and(|s| takes_profile(s))
    {
        return args;
    }
    let at = args.iter().position(|a| a == "--").unwrap_or(args.len());
    let add: Vec<String> = if profile == "release" {
        vec!["--release".into()]
    } else {
        vec!["--profile".into(), profile.into()]
    };
    args.splice(at..at, add);
    args
}

/// A configuration's Cargo arguments with its options (D-616): all
/// features for tests, the project's profile, then the channel first
/// (`+nightly`).
fn with_options(root: &Path, values: &Values, mut args: Vec<String>) -> Vec<String> {
    // Targets' required features (D-638), on unless turned off.
    if values.get(REQUIRED_FEATURES).is_none_or(|v| v != "false") {
        let cwd = folder(root, values.get(CWD));
        args = with_required_features(&workspace_for(root), &cwd, args);
    }
    let cargo_part = |a: &[String]| {
        a.iter()
            .take_while(|x| *x != "--")
            .cloned()
            .collect::<Vec<_>>()
    };
    if values.get(ALL_FEATURES).is_some_and(|v| v == "true")
        && args
            .first()
            .is_some_and(|s| ["test", "t", "bench"].contains(&s.as_str()))
        && !cargo_part(&args).iter().any(|a| a == "--all-features")
    {
        let at = args.iter().position(|a| a == "--").unwrap_or(args.len());
        args.insert(at, "--all-features".into());
    }
    let mut args = with_profile(args, &profile_for(root));
    if let Some(ch) = values
        .get(CHANNEL)
        .map(|c| c.trim())
        .filter(|c| !c.is_empty())
        && !args.first().is_some_and(|a| a.starts_with('+'))
    {
        args.insert(0, format!("+{ch}"));
    }
    args
}

/// The Cargo profiles a project's manifest defines besides Cargo's own
/// (`[profile.NAME]`), for the switcher (D-616).
pub fn custom_profiles(manifest: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in manifest.lines() {
        let l = line.trim();
        if let Some(name) = l
            .strip_prefix("[profile.")
            .and_then(|r| r.strip_suffix(']'))
            .filter(|n| !n.contains('.'))
        {
            let name = name.trim().trim_matches('"').to_string();
            if !["dev", "release", "test", "bench"].contains(&name.as_str()) && !out.contains(&name)
            {
                out.push(name);
            }
        }
    }
    out
}

/// Cargo's messages as JSON, rendered with colours (D-614).
const JSON_MESSAGES: &str = "--message-format=json-diagnostic-rendered-ansi";

/// The Cargo arguments that build what `args` runs without running it
/// (D-614), as RustRover's Build: `run` → `build`, `test` → `test
/// --no-run`, `bench` → `bench --no-run`; `build`, `check` and `clippy` as
/// they are. Arguments after `--` go (they're the program's); Cargo's
/// messages come as JSON for the Build window.
pub fn build_args(args: &[String]) -> Result<Vec<String>, String> {
    let cargo: Vec<String> = args.iter().take_while(|a| *a != "--").cloned().collect();
    let (sub, opts) = cargo.split_first().ok_or("No Cargo command")?;
    // Doctests (D-624): rustdoc builds the examples; Cargo can't skip
    // running them (`--no-run`), so the library builds instead.
    let doc = opts.iter().any(|o| o == "--doc");
    let opts: Vec<String> = opts.iter().filter(|o| *o != "--doc").cloned().collect();
    let mut out: Vec<String> = match sub.as_str() {
        "run" | "r" => vec!["build".into()],
        "test" | "t" if doc => vec!["build".into(), "--lib".into()],
        "test" | "t" => vec!["test".into(), "--no-run".into()],
        "bench" => vec!["bench".into(), "--no-run".into()],
        "build" | "b" | "check" | "c" | "clippy" => vec![sub.clone()],
        other => return Err(format!("`cargo {other}` doesn't build anything")),
    };
    out.extend(opts.iter().cloned());
    if !out.iter().any(|a| a.starts_with("--message-format")) {
        out.push(JSON_MESSAGES.into());
    }
    Ok(out)
}

/// A Cargo configuration built without running (D-614): its build
/// arguments in its working directory, Cargo's messages read into the
/// Build window.
pub fn build_command(root: &Path, values: &Values) -> Result<BuildCommand, String> {
    let (program, args) = cargo_command(values);
    let args = with_options(root, values, build_args(&args)?);
    let name = root
        .file_name()
        .map_or_else(|| "project".into(), |n| n.to_string_lossy().into_owned());
    Ok(BuildCommand {
        title: format!("Build {name}"),
        config: RunConfig {
            name: String::new(),
            program,
            args,
            cwd: folder(root, values.get(CWD)),
            env: Vec::new(),
            ..Default::default()
        },
        reader: Some(messages_reader(root.to_path_buf())),
        steps: Vec::new(),
    })
}

/// Build ▸ Build Project (D-614), as RustRover's: `cargo build` of the
/// whole workspace, all its targets (tests, examples and benches too, as
/// its "Compile all project targets" does by default).
pub fn project_build(root: &Path, profile: &str) -> BuildCommand {
    let name = root
        .file_name()
        .map_or_else(|| "project".into(), |n| n.to_string_lossy().into_owned());
    BuildCommand {
        title: format!("Build {name}"),
        config: RunConfig {
            name: String::new(),
            program: "cargo".into(),
            args: with_profile(
                ["build", "--workspace", "--all-targets", JSON_MESSAGES]
                    .map(String::from)
                    .into(),
                profile,
            ),
            cwd: root.to_path_buf(),
            env: Vec::new(),
            ..Default::default()
        },
        reader: Some(messages_reader(root.to_path_buf())),
        steps: Vec::new(),
    }
}

/// The Cargo window's Run External Linter (D-619), RustRover's: Clippy
/// (or `cargo check`) over the workspace, all targets, with the External
/// Linters page's arguments and environment (D-711), its messages in the
/// Build window.
pub fn lint_build(
    root: &Path,
    profile: &str,
    linter: &crate::tooling::rust::linter::Linter,
) -> BuildCommand {
    let tool = if linter.clippy { "clippy" } else { "check" };
    let mut args: Vec<String> = with_profile(
        [tool, "--workspace", "--all-targets", JSON_MESSAGES]
            .map(String::from)
            .into(),
        profile,
    );
    // Its own arguments before `--`, the compiler's after.
    let split = linter.args.iter().position(|a| a == "--");
    let (mine, rest) = linter.args.split_at(split.unwrap_or(linter.args.len()));
    args.extend(mine.iter().cloned());
    args.extend(rest.iter().cloned());
    BuildCommand {
        title: linter.name().into(),
        config: RunConfig {
            name: String::new(),
            program: "cargo".into(),
            args,
            cwd: root.to_path_buf(),
            env: linter.env.clone(),
            ..Default::default()
        },
        reader: Some(messages_reader(root.to_path_buf())),
        steps: Vec::new(),
    }
}

/// A Cargo configuration's values for `cargo ARGS` in the project root.
fn cargo_values(args: &str) -> Values {
    Values::from([
        ("command".to_string(), "cargo".to_string()),
        ("args".to_string(), args.to_string()),
        (CWD.to_string(), String::new()),
    ])
}

/// Run Anything's Cargo commands (D-618): `cargo ARGS` as a temporary
/// Cargo configuration named for the command line.
pub fn anything(line: &str) -> Option<oxide_workbench::profile::RunRequest> {
    let args = line.trim().strip_prefix("cargo")?;
    if !(args.is_empty() || args.starts_with(char::is_whitespace)) {
        return None;
    }
    let args = args.trim();
    if args.is_empty() {
        return None;
    }
    Some(oxide_workbench::profile::RunRequest {
        kind: "cargo".into(),
        name: format!("cargo {args}"),
        values: cargo_values(args),
    })
}

/// Running a file's or folder's tests from the Project tree (D-621), as
/// intellij-rust's test producer does (`CargoTestRunConfigurationProducer`):
/// a file is its module (`Test routes`: the target, then the module path
/// as a filter; a target's own root, `tests/api.rs` or `src/lib.rs`, the
/// whole target); several files their targets, whole (`Test multiple
/// selected files`, D-633; only within one package); a folder under a
/// package's `tests` the test targets in it (`Tests in 'tests'`), the
/// project's own folder all its tests (`All Tests`, `cargo test` there),
/// and a package's folder its package's (`Tests in 'NAME'`, `test
/// --package`). The platform asks about files only when they have tests.
pub fn tests_in(paths: &[PathBuf]) -> Option<oxide_workbench::profile::RunRequest> {
    let request = |name: String, args: Vec<String>, cwd: &Path| {
        let mut values = cargo_values(&join_args(&args));
        values.insert(CWD.into(), cwd.to_string_lossy().into_owned());
        Some(oxide_workbench::profile::RunRequest {
            kind: "cargo".into(),
            name,
            values,
        })
    };
    let path = match paths {
        [one] => one.as_path(),
        [] => return None,
        several => {
            // Their targets, in one package.
            let mut pkg_dir: Option<PathBuf> = None;
            let mut pkg = String::new();
            let mut targets: Vec<Target> = Vec::new();
            for p in several {
                let (dir, name) = read_package(p)?;
                if pkg_dir.as_ref().is_some_and(|d| *d != dir) {
                    return None;
                }
                let (target, _) = locate(&dir, &name, p)?;
                if !targets.contains(&target) {
                    targets.push(target);
                }
                (pkg_dir, pkg) = (Some(dir), name);
            }
            let pkg_dir = pkg_dir?;
            let mut args = vec!["test".to_string(), "--package".into(), pkg];
            for t in targets {
                args.extend(t.args());
            }
            return request("Test multiple selected files".into(), args, &pkg_dir);
        }
    };
    if path.is_dir() {
        // The project's folder: all its tests; a member's: its own.
        if path.join("Cargo.toml").is_file() {
            let root = workspace_root(path);
            if root == path {
                return request("All Tests".into(), vec!["test".into()], path);
            }
            let (pkg_dir, pkg) = read_package(&path.join("Cargo.toml"))?;
            if pkg_dir != path {
                return None;
            }
            let dir = path.file_name()?.to_string_lossy().into_owned();
            return request(
                format!("Tests in '{dir}'"),
                vec!["test".into(), "--package".into(), pkg],
                &root,
            );
        }
        // The package the folder is in.
        let (pkg_dir, pkg) = read_package(&path.join("Cargo.toml"))?;
        let tests = pkg_dir.join("tests");
        if !path.starts_with(&tests) {
            return None;
        }
        let mut targets: Vec<String> = Vec::new();
        for e in std::fs::read_dir(&tests).ok()?.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if p.is_file() && name.ends_with(".rs") && path == tests {
                targets.push(name.trim_end_matches(".rs").to_string());
            } else if p.is_dir() && p.join("main.rs").is_file() && p.starts_with(path) {
                targets.push(name);
            }
        }
        if targets.is_empty() {
            return None;
        }
        targets.sort();
        let mut args = vec!["test".to_string(), "--package".into(), pkg];
        for t in targets {
            args.extend(["--test".to_string(), t]);
        }
        let dir = path.file_name()?.to_string_lossy().into_owned();
        return request(format!("Tests in '{dir}'"), args, &pkg_dir);
    }
    let (pkg_dir, pkg) = read_package(path)?;
    let (target, module) = locate(&pkg_dir, &pkg, path)?;
    let mut args = vec!["test".to_string(), "--package".into(), pkg.clone()];
    args.extend(target.args());
    let name = match module.as_slice() {
        [] => match &target {
            Target::Lib => pkg,
            Target::Bin(n) | Target::Test(n) | Target::Example(n) => n.clone(),
        },
        // `tests` modules by their parent too, as intellij-rust names them.
        [.., parent, last] if last == "tests" || last == "test" => format!("{parent}::{last}"),
        [.., last] => last.clone(),
    };
    if !module.is_empty() {
        args.extend(["--".to_string(), module.join("::")]);
    }
    request(format!("Test {name}"), args, &pkg_dir)
}

/// Cargo's commands Run Anything suggests (D-618), before the project's
/// own (its targets').
pub const COMMANDS: &[&str] = &[
    "build", "check", "clippy", "run", "test", "bench", "doc", "fmt", "update", "clean", "tree",
];

/// What running a Cargo window's target does (D-619), RustRover's: a
/// binary or example runs, a test or bench target runs its tests or
/// benches, anything else (a library) builds. `None` for a build script.
pub fn target_run(
    package: &str,
    kind: &str,
    target: &str,
) -> Option<oxide_workbench::profile::RunRequest> {
    let (verb, sub, flag) = match kind {
        "bin" => ("Run", "run", "--bin"),
        "example" => ("Run", "run", "--example"),
        "test" => ("Test", "test", "--test"),
        "bench" => ("Bench", "bench", "--bench"),
        "custom-build" => return None,
        _ => ("Build", "build", "--lib"),
    };
    let args = if flag == "--lib" {
        join_args(&[sub.into(), "--package".into(), package.into(), flag.into()])
    } else {
        join_args(&[
            sub.into(),
            "--package".into(),
            package.into(),
            flag.into(),
            target.into(),
        ])
    };
    Some(oxide_workbench::profile::RunRequest {
        kind: "cargo".into(),
        name: format!("{verb} {target}"),
        values: cargo_values(&args),
    })
}

/// Reads Cargo's JSON messages (D-614): the compiler's errors and
/// warnings as messages (where they point, their text, their fixes);
/// its other notes as text; the rest (artifacts, build scripts' results)
/// left out. A line that isn't JSON (a build script's output) is shown.
pub fn messages_reader(root: PathBuf) -> MakeReader {
    std::rc::Rc::new(move || Box::new(CargoMessages { root: root.clone() }) as Box<dyn BuildOutput>)
}

struct CargoMessages {
    /// The workspace's folder: the compiler's paths are relative to it.
    root: PathBuf,
}

impl BuildOutput for CargoMessages {
    fn line(&mut self, line: &str) -> Vec<BuildLine> {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line.trim_end()) else {
            return vec![BuildLine::Text(line.to_string())];
        };
        if v["reason"] != "compiler-message" {
            return Vec::new();
        }
        let m = &v["message"];
        match compiler_message(&self.root, m) {
            Some(msg) => vec![BuildLine::Message(msg)],
            None => m["rendered"]
                .as_str()
                .map(|r| vec![BuildLine::Text(r.to_string())])
                .unwrap_or_default(),
        }
    }
}

/// An error or warning from rustc's JSON (`message`), where its primary
/// span points; with a fix for each suggestion its children make, as
/// intellij-rust's Apply Fix (whatever their applicability). Notes, and
/// the "aborting due to…" and "N warnings emitted" summaries, are `None`.
fn compiler_message(root: &Path, m: &serde_json::Value) -> Option<BuildMessage> {
    let severity = match m["level"].as_str()? {
        "error" | "error: internal compiler error" => Severity::Error,
        "warning" => Severity::Warning,
        _ => return None,
    };
    let text = m["message"].as_str()?;
    let spans = m["spans"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    if spans.is_empty()
        && (text.starts_with("aborting due to")
            || text.ends_with("warning emitted")
            || text.ends_with("warnings emitted"))
    {
        return None;
    }
    let path = |s: &serde_json::Value| -> Option<PathBuf> {
        let f = Path::new(s["file_name"].as_str()?);
        Some(if f.is_absolute() {
            f.to_path_buf()
        } else {
            root.join(f)
        })
    };
    let primary = spans.iter().find(|s| s["is_primary"] == true);
    let num = |s: &serde_json::Value, k: &str| s[k].as_u64().unwrap_or(1).max(1) as usize - 1;
    let level = if severity == Severity::Error {
        "error"
    } else {
        "warning"
    };
    let title = match m["code"]["code"].as_str() {
        Some(code) => format!("{level}[{code}]: {text}"),
        None => format!("{level}: {text}"),
    };
    let fixes = m["children"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| {
            let edits: Vec<FixEdit> = c["spans"]
                .as_array()?
                .iter()
                .filter_map(|s| {
                    s["suggestion_applicability"].as_str()?;
                    Some(FixEdit {
                        file: path(s)?,
                        bytes: s["byte_start"].as_u64()? as usize..s["byte_end"].as_u64()? as usize,
                        text: s["suggested_replacement"].as_str()?.to_string(),
                    })
                })
                .collect();
            (!edits.is_empty()).then(|| BuildFix {
                title: c["message"].as_str().unwrap_or("Apply fix").to_string(),
                edits,
            })
        })
        .collect();
    Some(BuildMessage {
        severity,
        title,
        file: primary.and_then(path),
        line: primary.map_or(0, |s| num(s, "line_start")),
        col: primary.map_or(0, |s| num(s, "column_start")),
        rendered: m["rendered"].as_str().unwrap_or(text).to_string(),
        fixes,
    })
}

/// The program (`command`, Cargo by default) and its arguments (`args`).
/// Before `args` existed, `command` held the arguments: read that too.
fn cargo_command(values: &Values) -> (String, Vec<String>) {
    let command = values.get("command").map_or("", |c| c.trim());
    match values.get("args") {
        Some(args) => (
            if command.is_empty() { "cargo" } else { command }.to_string(),
            split_args(args),
        ),
        None => ("cargo".to_string(), split_args(command)),
    }
}

/// The executable cargo built (a test harness when `test`), from its
/// JSON messages. Several (a folder's test targets, a package's binaries)
/// can't be debugged as one: RustRover's message then (D-633).
fn executable(stdout: &str, test: bool) -> Result<String, String> {
    let mut found: Vec<String> = stdout
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|v| v["reason"] == "compiler-artifact")
        .filter(|v| !test || v["profile"]["test"] == true)
        .filter_map(|v| v["executable"].as_str().map(str::to_string))
        .collect();
    found.dedup();
    match found.len() {
        0 => Err("Cargo built no executable to debug".into()),
        1 => Ok(found.remove(0)),
        _ => Err("More than one artifact was produced. Please specify `--bin`, `--lib`, `--test` or `--example` flag explicitly.".into()),
    }
}

/// LLDB commands loading the toolchain's Rust formatters (what
/// `rust-lldb` does), so values read as Rust (`vec![1, 2]`, not raw
/// pointers). The toolchain is the one `rustc` resolves to in `dir`
/// (`rust-toolchain.toml` respected). None if it can't be found.
/// Rust's type renderers on (S22: Debugger ▸ Rust ▸ Type renderers), as
/// the session being started was told.
static RENDERERS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub fn set_debug_renderers(on: bool) {
    RENDERERS.store(on, std::sync::atomic::Ordering::Relaxed);
}

fn debug_renderers() -> bool {
    RENDERERS.load(std::sync::atomic::Ordering::Relaxed)
}

#[cfg(test)]
pub fn debug_renderers_for_tests() -> bool {
    debug_renderers()
}

/// GDB's arguments (S22): its DAP mode; the toolchain's pretty-printers
/// found and allowed to load, as `rust-gdb` does; and std's sources
/// skipped when stepping, as asked.
pub fn gdb_args(renderers: bool, skip_stdlib: bool) -> Vec<String> {
    let mut a = vec!["-i".to_string(), "dap".into()];
    if renderers && let Some(etc) = rustlib_etc(Path::new(".")) {
        let etc = etc.display().to_string();
        a.push(format!("--directory={etc}"));
        a.extend(["-iex".into(), format!("add-auto-load-safe-path {etc}")]);
    }
    if skip_stdlib {
        a.extend(["-iex".into(), "skip -gfi /rustc/*".into()]);
    }
    a
}

/// The toolchain's `lib/rustlib/etc`, where its debugger scripts are.
fn rustlib_etc(dir: &Path) -> Option<PathBuf> {
    let out = std::process::Command::new("rustc")
        .args(["--print", "sysroot"])
        .current_dir(dir)
        .output()
        .ok()?;
    let sysroot = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let etc = PathBuf::from(sysroot).join("lib/rustlib/etc");
    etc.is_dir().then_some(etc)
}

fn pretty_printers(dir: &Path) -> Vec<String> {
    let Some(etc) = rustlib_etc(dir).filter(|e| e.join("lldb_lookup.py").is_file()) else {
        return Vec::new();
    };
    let mut v = vec![format!(
        "command script import \"{}\"",
        etc.join("lldb_lookup.py").display()
    )];
    // Older toolchains register the printers in a separate file; newer
    // ones' `lldb_lookup.py` does it when imported.
    if etc.join("lldb_commands").is_file() {
        v.push(format!(
            "command source -s 0 \"{}\"",
            etc.join("lldb_commands").display()
        ));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    /// cargo-llvm-cov from its real releases (S14; the network): this
    /// machine's archive, checked against GitHub's digest, unpacked into a
    /// temporary folder, and run. `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn cargo_llvm_cov_installs_from_its_releases() {
        let c = oxide_workbench::language::Language::contributions(&crate::Rust)
            .components
            .into_iter()
            .find(|c| c.id == "cargo-llvm-cov")
            .unwrap();
        let r = oxide_workbench::components::latest(&c).expect("a release for this machine");
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let root = std::env::temp_dir().join(format!("oxide-components-{stamp}"));
        let got = oxide_workbench::components::install(&c, &r, &root, &|_| {}).expect("installed");
        assert!(
            got.program.ends_with("cargo-llvm-cov"),
            "{}",
            got.program.display()
        );
        assert!(got.program.is_file());
        // Run as Run with Coverage runs it: its subcommand's name first.
        let out = std::process::Command::new(&got.program)
            .args(["llvm-cov", "--version"])
            .output()
            .unwrap();
        let _ = std::fs::remove_dir_all(&root);
        assert!(String::from_utf8_lossy(&out.stdout).starts_with("cargo-llvm-cov"));
    }

    /// Run with Coverage (S14): Cargo's `run` and `test` through
    /// cargo-llvm-cov, writing the report asked for; other commands, and
    /// custom ones, can't be measured.
    #[test]
    fn coverage_runs_through_cargo_llvm_cov() {
        if !installed("cargo-llvm-cov") {
            eprintln!("no cargo-llvm-cov here: skipped");
            return;
        }
        let dir = std::env::temp_dir();
        let report = dir.join("oxide-cov-test.lcov");
        let v = |args: &str| {
            Values::from([
                ("command".to_string(), "cargo".to_string()),
                ("args".to_string(), args.to_string()),
            ])
        };
        let c = coverage_command(&dir, &v("run --bin app -- --port 80"), &report).unwrap();
        assert_eq!(c.program, "cargo");
        assert_eq!(
            c.args[..5],
            [
                "llvm-cov",
                "run",
                "--lcov",
                "--output-path",
                report.to_str().unwrap()
            ]
        );
        assert!(
            c.args
                .ends_with(&["--".to_string(), "--port".into(), "80".into()])
        );
        let t = coverage_command(&dir, &v("test --lib"), &report).unwrap();
        assert_eq!(t.args[..2], ["llvm-cov", "test"]);
        assert!(t.args.contains(&"--lib".to_string()));
        assert!(!t.env.iter().any(|(k, _)| k == "RUSTDOCFLAGS"));
        assert!(coverage_command(&dir, &v("fmt"), &report).is_err());
        let custom = Values::from([
            ("command".to_string(), "my-cargo".to_string()),
            ("args".to_string(), "run".to_string()),
        ]);
        assert!(coverage_command(&dir, &custom, &report).is_err());
    }

    #[test]
    fn debugging_builds_then_launches_the_executable() {
        let dir = package_dir(true);
        let t = |path: &[&str]| Runnable {
            line: 0,
            kind: RunnableKind::Test {
                path: path.iter().map(|s| s.to_string()).collect(),
            },
        };
        // The ▶'s configuration, as the Edit Configurations dialog shows it.
        let cargo = config_type(None);
        let (make_lang, make) = cargo.runnables.as_ref().unwrap();
        assert_eq!(*make_lang, "rust");
        let file = dir.join("src/routes/mod.rs");
        let (name, values) = make(&file, &t(&["tests", "adds"])).unwrap();
        assert_eq!(name, "Test adds");
        assert_eq!(values["command"], "cargo");
        assert_eq!(
            values["args"],
            "test --package svc --lib -- routes::tests::adds --exact"
        );
        let run = (cargo.command)(&dir, &values).unwrap();
        assert_eq!(run.args[..2], ["test", "--package"]);
        let plan = debug(&dir, &values).unwrap();
        let b = plan.build.as_ref().unwrap();
        assert_eq!(b.program, "cargo");
        assert_eq!(
            b.args,
            [
                "test",
                "--no-run",
                "--package",
                "svc",
                "--lib",
                "--message-format=json-render-diagnostics"
            ]
        );
        // The test harness from cargo's messages; its filter as arguments.
        let out = r#"{"reason":"compiler-artifact","profile":{"test":false},"executable":null}
{"reason":"compiler-artifact","profile":{"test":true},"executable":"/t/svc-123"}
{"reason":"build-finished","success":true}"#;
        let launch = (plan.launch)(out).unwrap();
        assert_eq!(launch["program"], "/t/svc-123");
        assert_eq!(
            launch["args"],
            serde_json::json!(["routes::tests::adds", "--exact", "--nocapture"])
        );
        assert!(
            (debug(&dir, &values).unwrap().launch)("").is_err(),
            "nothing built"
        );
        // Several test binaries (a folder's targets): RustRover's message
        // (D-633).
        let two = r#"{"reason":"compiler-artifact","profile":{"test":true},"executable":"/t/a-1"}
{"reason":"compiler-artifact","profile":{"test":true},"executable":"/t/b-2"}"#;
        let err = (debug(&dir, &values).unwrap().launch)(two).unwrap_err();
        assert!(
            err.starts_with("More than one artifact was produced"),
            "{err}"
        );
        // `run` builds; what follows `--` goes to the program.
        let v = Values::from([
            ("command".to_string(), "cargo".to_string()),
            ("args".to_string(), "run --bin app -- --port 80".to_string()),
        ]);
        let plan = debug(&dir, &v).unwrap();
        assert_eq!(
            plan.build.unwrap().args,
            [
                "build",
                "--bin",
                "app",
                "--message-format=json-render-diagnostics"
            ]
        );
        let out =
            r#"{"reason":"compiler-artifact","profile":{"test":false},"executable":"/t/app"}"#;
        let launch = (plan.launch)(out).unwrap();
        assert_eq!(launch["program"], "/t/app");
        assert_eq!(launch["args"], serde_json::json!(["--port", "80"]));
        let v = Values::from([("args".to_string(), "fmt".to_string())]);
        assert!(debug(&dir, &v).is_err(), "nothing to launch");
        // The first version kept the arguments in `command`.
        let old = Values::from([("command".to_string(), "test --lib".to_string())]);
        let run = (cargo.command)(&dir, &old).unwrap();
        assert_eq!(run.program, "cargo");
        assert_eq!(
            run.args[..2],
            ["test", "--lib"],
            "then the test runner's flags"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Building without running (D-614): the build each command makes,
    /// and Cargo's messages read (where they point, their fixes).
    #[test]
    fn configurations_build_and_cargo_messages_read() {
        let a = |s: &str| split_args(s);
        assert_eq!(
            build_args(&a("run --bin app -- --port 80")).unwrap(),
            a("build --bin app --message-format=json-diagnostic-rendered-ansi")
        );
        assert_eq!(
            build_args(&a("test -p svc --lib -- x --exact")).unwrap()[..4],
            a("test --no-run -p svc")[..]
        );
        assert!(build_args(&a("fmt")).is_err());
        // Doctests (D-624): the library builds.
        assert_eq!(
            build_args(&a("test --doc --package svc -- x --exact")).unwrap(),
            a("build --lib --package svc --message-format=json-diagnostic-rendered-ansi")
        );
        let line = r#"{"reason":"compiler-message","message":{"message":"cannot find value `y` in this scope","code":{"code":"E0425"},"level":"error","spans":[{"file_name":"src/main.rs","byte_start":76,"byte_end":77,"line_start":4,"line_end":4,"column_start":20,"column_end":21,"is_primary":true,"suggested_replacement":null,"suggestion_applicability":null}],"children":[{"message":"a local variable with a similar name exists","level":"help","spans":[{"file_name":"src/main.rs","byte_start":76,"byte_end":77,"line_start":4,"column_start":20,"is_primary":true,"suggested_replacement":"s","suggestion_applicability":"MaybeIncorrect"}]}],"rendered":"error[E0425]: cannot find value `y` in this scope\n"}}"#;
        let mut r = (messages_reader(PathBuf::from("/w")))();
        let out = r.line(line);
        let [BuildLine::Message(m)] = out.as_slice() else {
            panic!("{out:?}")
        };
        assert_eq!(m.severity, Severity::Error);
        assert_eq!(m.title, "error[E0425]: cannot find value `y` in this scope");
        assert_eq!(m.file.as_deref(), Some(Path::new("/w/src/main.rs")));
        assert_eq!((m.line, m.col), (3, 19));
        assert_eq!(m.fixes.len(), 1);
        assert_eq!(
            m.fixes[0].title,
            "a local variable with a similar name exists"
        );
        assert_eq!(m.fixes[0].edits[0].bytes, 76..77);
        assert_eq!(m.fixes[0].edits[0].text, "s");
        // Notes are text; artifacts are left out; other lines shown.
        let note = r#"{"reason":"compiler-message","message":{"message":"For more information","level":"failure-note","spans":[],"children":[],"rendered":"For more information\n"}}"#;
        assert_eq!(
            r.line(note),
            [BuildLine::Text("For more information\n".into())]
        );
        assert!(r.line(r#"{"reason":"compiler-artifact"}"#).is_empty());
        assert_eq!(r.line("hello\n"), [BuildLine::Text("hello\n".into())]);
        let abort = r#"{"reason":"compiler-message","message":{"message":"aborting due to 2 previous errors","level":"error","spans":[],"children":[],"rendered":"error: aborting\n"}}"#;
        assert_eq!(r.line(abort), [BuildLine::Text("error: aborting\n".into())]);
    }

    /// RustRover's options (D-616): the channel first, all features for
    /// tests, the backtrace in the environment, and the project's profile
    /// unless the command names one.
    #[test]
    fn options_and_the_profile_shape_the_command() {
        let a = |s: &str| split_args(s);
        assert_eq!(
            with_profile(a("run --bin app -- x"), "release"),
            a("run --bin app --release -- x")
        );
        assert_eq!(
            with_profile(a("test --release"), "fast"),
            a("test --release")
        );
        assert_eq!(with_profile(a("build"), "fast"), a("build --profile fast"));
        assert_eq!(with_profile(a("fmt"), "release"), a("fmt"));
        assert_eq!(with_profile(a("build"), "dev"), a("build"));
        assert_eq!(
            custom_profiles(
                "[profile.release]\nlto = true\n[profile.fast]\ninherits = \"release\"\n[profile.dev.package.foo]\n"
            ),
            ["fast"]
        );
        let root = std::env::temp_dir().join(format!("oxide-profile-{}", std::process::id()));
        set_profile(&root, "release");
        let cargo = config_type(None);
        let mut v = Values::from([
            ("command".to_string(), "cargo".to_string()),
            ("args".to_string(), "test -p core -- adds".to_string()),
            (CHANNEL.to_string(), "nightly".to_string()),
            (ALL_FEATURES.to_string(), "true".to_string()),
            (BACKTRACE.to_string(), "full".to_string()),
        ]);
        let run = (cargo.command)(&root, &v).unwrap();
        assert_eq!(
            run.args[..6],
            a("+nightly test -p core --all-features --release --")[..6]
        );
        assert!(
            run.env
                .contains(&("RUST_BACKTRACE".to_string(), "full".to_string()))
        );
        let b = build_command(&root, &v).unwrap();
        assert_eq!(b.config.args[..3], a("+nightly test --no-run")[..]);
        assert!(b.config.args.contains(&"--release".to_string()));
        v.insert(BACKTRACE.into(), "no".into());
        v.insert(CHANNEL.into(), String::new());
        let run = (cargo.command)(&root, &v).unwrap();
        assert_eq!(run.args[0], "test");
        assert!(
            run.env
                .contains(&("RUST_BACKTRACE".to_string(), "0".to_string()))
        );
        set_profile(&root, "dev");
        assert!(
            !(cargo.command)(&root, &v)
                .unwrap()
                .args
                .contains(&"--release".to_string())
        );
    }

    /// RustRover's further options (D-638): targets' required features
    /// added (intellij-rust's `patchArgs`), terminal emulation and input
    /// from a file passed on, and root privileges through the helper.
    #[test]
    fn required_features_terminal_input_and_root_privileges() {
        let a = |s: &str| split_args(s);
        let pkg = |name: &str, dir: &str| WorkspacePackage {
            name: name.into(),
            dir: PathBuf::from(dir),
            targets: vec![
                ("lib".into(), name.into(), vec!["core".into()]),
                (
                    "bin".into(),
                    "tool".into(),
                    vec!["cli".into(), "core".into()],
                ),
                ("example".into(), "demo".into(), vec!["demo".into()]),
                ("bin".into(), "plain".into(), Vec::new()),
            ],
        };
        let one = [pkg("app", "/w")];
        let w = Path::new("/w");
        assert_eq!(
            with_required_features(&one, w, a("run --bin tool -- x")),
            a("run --bin tool --features=cli,core -- x")
        );
        assert_eq!(
            with_required_features(&one, w, a("build --example=demo --lib")),
            a("build --example=demo --lib --features=core,demo")
        );
        assert_eq!(
            with_required_features(&one, w, a("run --bin plain")),
            a("run --bin plain")
        );
        assert_eq!(with_required_features(&one, w, a("fmt")), a("fmt"));
        // Two members: by `--package` (then its manifest, run from the
        // root), or by the folder.
        let two = [pkg("app", "/w/app"), pkg("lib2", "/w/lib2")];
        assert_eq!(
            with_required_features(&two, w, a("run -p app --bin tool")),
            a("run --bin tool --manifest-path /w/app/Cargo.toml --features=cli,core")
        );
        assert_eq!(
            with_required_features(&two, Path::new("/w/lib2"), a("test --lib")),
            a("test --lib --features=core")
        );
        assert_eq!(
            with_required_features(&two, w, a("run --bin tool")),
            a("run --bin tool"),
            "no package to tell"
        );
        // Through the configuration, unless turned off.
        let root = std::env::temp_dir().join(format!("oxide-required-{}", std::process::id()));
        set_workspace(&root, vec![pkg("app", root.to_str().unwrap())]);
        let cargo = config_type(None);
        let mut v = Values::from([
            ("command".to_string(), "cargo".to_string()),
            ("args".to_string(), "run --bin tool".to_string()),
        ]);
        let run = (cargo.command)(&root, &v).unwrap();
        assert!(run.args.contains(&"--features=cli,core".to_string()));
        assert!(!run.terminal && run.input.is_none());
        assert!(
            build_command(&root, &v)
                .unwrap()
                .config
                .args
                .contains(&"--features=cli,core".to_string())
        );
        v.insert(REQUIRED_FEATURES.into(), "false".into());
        v.insert(EMULATE_TERMINAL.into(), "true".into());
        v.insert(REDIRECT_INPUT.into(), "input.txt".into());
        let run = (cargo.command)(&root, &v).unwrap();
        assert!(!run.args.iter().any(|x| x.starts_with("--features")));
        assert!(run.terminal);
        assert_eq!(run.input, Some(root.join("input.txt")));
        // Root privileges: `run` through Cargo's runner, the program built
        // as the user; other commands are Cargo itself through the helper;
        // tests never.
        if cfg!(unix) {
            v.insert(WITH_SUDO.into(), "true".into());
            let run = (cargo.command)(&root, &v).unwrap();
            assert_eq!(run.program, "cargo");
            let i = run.args.iter().position(|x| x == "--config").unwrap();
            let script = std::env::temp_dir()
                .join("oxide-sudo")
                .join("run-as-root.sh");
            assert_eq!(
                run.args[i + 1],
                format!(
                    "target.'cfg(all())'.runner = [\"/bin/sh\", \"{}\", \"RUST_BACKTRACE=short\", \"--\"]",
                    script.display()
                )
            );
            assert!(script.is_file());
            v.insert("args".into(), "install --path .".into());
            let run = (cargo.command)(&root, &v).unwrap();
            assert_eq!(run.program, "/bin/sh");
            assert_eq!(
                run.args,
                [
                    script.to_string_lossy().into_owned(),
                    "RUST_BACKTRACE=short".into(),
                    "--".into(),
                    "cargo".into(),
                    "install".into(),
                    "--path".into(),
                    ".".into()
                ]
            );
            v.insert("args".into(), "test".into());
            assert_eq!((cargo.command)(&root, &v).unwrap().program, "cargo");
        }
    }

    /// The Cargo window's targets run as RustRover's (D-619), and Run
    /// Anything's `cargo …` lines become Cargo configurations (D-618).
    #[test]
    fn targets_and_typed_commands_run_as_cargo_configurations() {
        let r = target_run("app", "bin", "serve").unwrap();
        assert_eq!((r.kind.as_str(), r.name.as_str()), ("cargo", "Run serve"));
        assert_eq!(r.values["args"], "run --package app --bin serve");
        assert_eq!(
            target_run("app", "test", "smoke").unwrap().values["args"],
            "test --package app --test smoke"
        );
        assert_eq!(target_run("app", "bench", "b").unwrap().name, "Bench b");
        assert_eq!(
            target_run("core", "lib", "core").unwrap().values["args"],
            "build --package core --lib"
        );
        assert!(target_run("app", "custom-build", "build-script-build").is_none());
        let r = anything("cargo build --release").unwrap();
        assert_eq!(
            (r.name.as_str(), r.values["args"].as_str()),
            ("cargo build --release", "build --release")
        );
        assert!(anything("cargo").is_none());
        assert!(anything("cargofmt").is_none());
        assert!(anything("make all").is_none());
        let linter = crate::tooling::rust::linter::Linter {
            clippy: true,
            args: ["--all-features", "--", "-W", "clippy::unwrap_used"]
                .map(String::from)
                .into(),
            env: vec![("RUSTUP_TOOLCHAIN".into(), "nightly".into())],
            on_the_fly: true,
        };
        let lint = lint_build(Path::new("/w"), "release", &linter);
        assert_eq!(
            lint.config.args[..3],
            ["clippy", "--workspace", "--all-targets"]
        );
        let release = lint.config.args.iter().position(|a| a == "--release");
        let dashes = lint.config.args.iter().position(|a| a == "--");
        assert!(release.is_some() && release < dashes);
        assert!(
            lint.config
                .args
                .ends_with(&["-W".into(), "clippy::unwrap_used".into()])
        );
        assert_eq!(lint.config.env, linter.env);
    }

    #[test]
    fn a_workspace_suggests_its_binaries_then_its_tests() {
        let m = serde_json::json!({
            "workspace_members": ["path+file:///w/app#0.1.0", "path+file:///w/core#0.1.0"],
            "packages": [
                { "id": "path+file:///w/app#0.1.0", "name": "app", "targets": [
                    { "name": "app", "kind": ["bin"] },
                    { "name": "tool", "kind": ["bin"] },
                    { "name": "bench", "kind": ["bench"] },
                ]},
                { "id": "path+file:///w/core#0.1.0", "name": "core", "targets": [
                    { "name": "core", "kind": ["lib"] },
                ]},
                { "id": "registry+serde#1.0.0", "name": "serde", "targets": [] },
            ]
        });
        let found = detected(&m);
        let names: Vec<&str> = found.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(
            names,
            [
                "cargo run app",
                "cargo run tool",
                "All Tests",
                "cargo test app",
                "cargo test core"
            ]
        );
        assert_eq!(found[1].1["args"], "run -p app --bin tool");
        assert_eq!(found[2].1["args"], "test --workspace");
        assert_eq!(found[4].1["args"], "test -p core");
        // Structured test output (S19): on by default; off, plain tests.
        let mut v = found[2].1.clone();
        let root = Path::new("/w");
        let on = cargo_run(root, &v).unwrap();
        assert!(
            on.args.iter().any(|a| a == "json")
                && on.env.iter().any(|(k, _)| k == "RUSTC_BOOTSTRAP")
        );
        v.insert(STRUCTURED_TESTS.into(), "false".into());
        let off = cargo_run(root, &v).unwrap();
        assert!(!off.args.iter().any(|a| a == "json"));
        assert!(!off.env.iter().any(|(k, _)| k == "RUSTC_BOOTSTRAP"));
        assert_eq!(found[0].1[CWD], "", "the project root");
    }

    /// wasm-pack's configuration (S19): its command, arguments and folder;
    /// a folder without a Cargo.toml can't run.
    #[test]
    fn wasm_pack_runs_in_its_crate() {
        let dir = std::env::temp_dir().join(format!("oxide-wasm-pack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("web")).unwrap();
        let mut v = Values::from([
            ("command".to_string(), "build".to_string()),
            ("args".to_string(), "--target web --release".to_string()),
            (CWD.to_string(), "web".to_string()),
        ]);
        assert!(
            wasm_pack_run(&dir, &v)
                .unwrap_err()
                .contains("no Cargo.toml")
        );
        std::fs::write(dir.join("web/Cargo.toml"), "[package]\nname = \"w\"\n").unwrap();
        let c = wasm_pack_run(&dir, &v).unwrap();
        assert_eq!(
            (c.program.as_str(), c.args.join(" ")),
            ("wasm-pack", "build --target web --release".to_string())
        );
        assert_eq!(c.cwd, dir.join("web"));
        v.insert("command".into(), "test".into());
        assert_eq!(wasm_pack_run(&dir, &v).unwrap().name, "wasm-pack test");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// cargo-nextest as the test runner (D-626): `nextest run` with the
    /// same selection, its profile option, every test and libtest's
    /// JSON; doctests and other commands stay Cargo's; names lose their
    /// binary.
    #[test]
    fn nextest_runs_tests_as_libtest_reports_them() {
        let a = |s: &str| split_args(s);
        assert_eq!(
            nextest_args(a(
                "+nightly test -p app --lib --profile fast -- tests::adds --exact"
            )),
            a(
                "+nightly nextest run -p app --lib --cargo-profile fast --no-fail-fast --message-format libtest-json-plus -- tests::adds --exact"
            )
        );
        assert_eq!(
            nextest_args(a("test --release")),
            a("nextest run --release --no-fail-fast --message-format libtest-json-plus")
        );
        assert_eq!(nextest_args(a("build")), a("build"));
        let root = std::env::temp_dir().join(format!("oxide-nextest-{}", std::process::id()));
        set_test_runner(&root, true);
        let cargo = config_type(None);
        let values = |args: &str| {
            Values::from([
                ("command".to_string(), "cargo".to_string()),
                ("args".to_string(), args.to_string()),
            ])
        };
        let run = (cargo.command)(&root, &values("test -p app")).unwrap();
        assert_eq!(
            run.args,
            a("nextest run -p app --no-fail-fast --message-format libtest-json-plus")
        );
        assert!(run.env.contains(&(
            "NEXTEST_EXPERIMENTAL_LIBTEST_JSON".to_string(),
            "1".to_string()
        )));
        let doc = (cargo.command)(&root, &values("test --doc -p app")).unwrap();
        assert_eq!(
            doc.args[..3],
            a("test --doc -p")[..],
            "doctests stay Cargo's"
        );
        set_test_runner(&root, false);
        let run = (cargo.command)(&root, &values("test -p app")).unwrap();
        assert_eq!(run.args[0], "test");
        let mut p = Libtest;
        assert_eq!(
            p.line(
                r#"{"type":"test","event":"ok","name":"app::bin/app$tests::adds","exec_time":0.1}"#
            ),
            Some(vec![TestEvent::Passed {
                name: "tests::adds".into(),
                secs: Some(0.1),
                output: String::new()
            }])
        );
    }

    #[test]
    fn test_runs_report_json_and_rerun_failed_runs_just_those() {
        let cargo = config_type(None);
        let v = Values::from([
            ("command".to_string(), "cargo".to_string()),
            (
                "args".to_string(),
                "test -p app -- tests::adds --exact".to_string(),
            ),
        ]);
        let run = (cargo.command)(Path::new("/p"), &v).unwrap();
        assert_eq!(
            run.args,
            [
                "test",
                "-p",
                "app",
                "--",
                "tests::adds",
                "--exact",
                "-Z",
                "unstable-options",
                "--format",
                "json",
                "--report-time",
                "--show-output"
            ]
        );
        assert_eq!(
            run.env,
            [
                ("RUSTC_BOOTSTRAP".to_string(), "1".to_string()),
                ("RUST_BACKTRACE".to_string(), "short".to_string())
            ]
        );
        assert!((cargo.tests.unwrap())(&v).is_some());
        let r = Values::from([("args".to_string(), "run --bin app".to_string())]);
        assert!(
            (cargo.tests.unwrap())(&r).is_none(),
            "a run isn't a test run"
        );
        assert_eq!(
            (cargo.command)(Path::new("/p"), &r).unwrap().env,
            [("RUST_BACKTRACE".to_string(), "short".to_string())],
            "no test runner's switch"
        );
        let failed = (cargo.for_tests.unwrap())(&v, &["a::one".into(), "b::two".into()]);
        assert_eq!(failed["args"], "test -p app -- a::one b::two --exact");
        // Doctests by their items' paths, none exactly (D-624).
        let failed = (cargo.for_tests.unwrap())(
            &v,
            &[
                "a::one".into(),
                "src/lib.rs - P::o (line 3)".into(),
                "src/lib.rs - (line 1)".into(),
            ],
        );
        assert_eq!(failed["args"], "test -p app -- a::one P::o src/lib.rs");
    }

    #[test]
    fn libtest_json_and_plain_lines_become_events() {
        let mut p = Libtest;
        let ev = |p: &mut Libtest, l: &str| p.line(l);
        assert_eq!(
            ev(
                &mut p,
                r#"{ "type": "suite", "event": "started", "test_count": 2 }"#
            ),
            Some(vec![TestEvent::SuiteStarted(2)])
        );
        assert_eq!(
            ev(
                &mut p,
                r#"{ "type": "test", "event": "started", "name": "a::b" }"#
            ),
            Some(vec![TestEvent::Started("a::b".into())])
        );
        assert_eq!(
            ev(
                &mut p,
                r#"{ "type": "test", "name": "a::b", "event": "failed", "exec_time": 0.002, "stdout": "boom\n" }"#
            ),
            Some(vec![TestEvent::Failed {
                name: "a::b".into(),
                secs: Some(0.002),
                output: "boom\n".into()
            }])
        );
        assert_eq!(
            ev(&mut p, r#"{ "type": "suite", "event": "ok", "passed": 1 }"#),
            Some(vec![])
        );
        assert_eq!(
            ev(&mut p, "test x::y ... ignored, slow"),
            Some(vec![TestEvent::Ignored("x::y".into())])
        );
        assert_eq!(
            ev(&mut p, "   Compiling app v0.1.0"),
            None,
            "not the tool's: output"
        );
    }

    #[test]
    fn a_tests_name_is_its_module_path() {
        let dir = package_dir(true);
        let t = |kind| Runnable { line: 0, kind };
        let file = dir.join("src/routes/mod.rs");
        assert_eq!(
            test_name(
                &file,
                &t(RunnableKind::Test {
                    path: vec!["tests".into(), "adds".into()]
                })
            ),
            Some("routes::tests::adds".into())
        );
        assert_eq!(
            test_name(
                &file,
                &t(RunnableKind::TestGroup {
                    path: vec!["tests".into()]
                })
            ),
            Some("routes::tests".into())
        );
        assert_eq!(test_name(&file, &t(RunnableKind::Main)), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The Rust language's runnables, as Cargo runs them.
    fn markers(file: &Path, text: &str) -> Vec<(usize, RunConfig)> {
        crate::runnables::find(file, text)
            .iter()
            .filter_map(|r| Some((r.line, run(file, r)?)))
            .collect()
    }

    fn package_dir(lib: bool) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "oxide-run-markers-{}-{lib}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src/routes")).unwrap();
        std::fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"svc\"\nversion = \"0.1.0\"\n\n[dependencies]\nname = \"not this\"\n",
        )
        .unwrap();
        if lib {
            std::fs::write(dir.join("src/lib.rs"), "").unwrap();
        }
        dir
    }

    #[test]
    fn main_in_a_binary_runs_it() {
        let dir = package_dir(false);
        let m = markers(
            &dir.join("src/main.rs"),
            "use x;\n\nfn main() {\n    run();\n}\n",
        );
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].0, 2);
        assert_eq!(m[0].1.name, "Run svc");
        assert_eq!(m[0].1.args, ["run", "--package", "svc", "--bin", "svc"]);
        assert_eq!(m[0].1.cwd, dir);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tests_and_their_module_by_full_path() {
        let dir = package_dir(true);
        let src = "pub fn add() {}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn adds() {\n        assert!(true);\n    }\n\n    #[tokio::test]\n    async fn later() {}\n}\n";
        let m = markers(&dir.join("src/routes/mod.rs"), src);
        let names: Vec<(usize, &str)> = m.iter().map(|(l, c)| (*l, c.name.as_str())).collect();
        assert_eq!(
            names,
            [
                (3, "Tests in routes::tests"),
                (7, "Test adds"),
                (12, "Test later")
            ]
        );
        assert_eq!(
            m[1].1.args,
            [
                "test",
                "--package",
                "svc",
                "--lib",
                "--",
                "routes::tests::adds",
                "--exact"
            ]
        );
        assert_eq!(
            m[0].1.args,
            ["test", "--package", "svc", "--lib", "--", "routes::tests"]
        );
        // A plain fn isn't a marker; neither is `main` inside a module.
        assert!(markers(&dir.join("src/routes/mod.rs"), "fn main() {}\n").is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A failure's place, message and `assert_eq!` sides (D-622, D-623),
    /// in today's format and before Rust 1.73's; a doctest's has no place.
    #[test]
    fn failures_read_their_place_and_sides() {
        let out = "\nthread 'tests::adds_wrong' (33134262) panicked at src/lib.rs:39:9:\nassertion `left == right` failed\n  left: [3, 4]\n right: [3, 5]\nnote: run with `RUST_BACKTRACE=1` environment variable to display a backtrace\n";
        let f = libtest_failure("tests::adds_wrong", out).unwrap();
        assert_eq!(f.at, Some(("src/lib.rs".into(), 39, 9)));
        assert_eq!(
            f.message,
            "assertion `left == right` failed\n  left: [3, 4]\n right: [3, 5]"
        );
        assert_eq!(
            f.compare,
            Some(("[\n    3,\n    5,\n]".into(), "[\n    3,\n    4,\n]".into()))
        );
        let old = "thread 'a' panicked at 'assertion failed: `(left == right)`\n  left: `1`,\n right: `2`', src/main.rs:4:5\n";
        let f = libtest_failure("a", old).unwrap();
        assert_eq!(f.at, Some(("src/main.rs".into(), 4, 5)));
        assert_eq!(f.compare, Some(("2".into(), "1".into())));
        let plain = "thread 'b' panicked at crates/x/src/lib.rs:3:1:\nboom\n";
        let f = libtest_failure("b", plain).unwrap();
        assert_eq!((f.message.as_str(), f.compare), ("boom", None));
        let doc = "thread 'main' (1) panicked at src/lib.rs:6:1:\nassertion `left == right` failed\n  left: 0\n right: 1\n";
        let f = libtest_failure("src/lib.rs - Point::origin (line 18)", doc).unwrap();
        assert_eq!(
            f.at,
            Some(("src/lib.rs".into(), 6, 1)),
            "in rustdoc's program"
        );
        assert_eq!(f.compare, Some(("1".into(), "0".into())));
        assert_eq!(f.printed, Some(("1".into(), "0".into())));
        assert!(libtest_failure("c", "no panic here").is_none());
    }

    /// The backtrace's frames (D-631): their places, innermost first, the
    /// test's own marked (past its closures), a full backtrace's
    /// addresses and hashes read too.
    #[test]
    fn backtraces_give_frames_and_the_tests_own() {
        let out = "\nthread 'deeper::finds_key' (35091972) panicked at src/lib.rs:46:10:\nno entry found for key\nstack backtrace:\n   0: __rustc::rust_begin_unwind\n             at /rustc/88d9/library/std/src/panicking.rs:679:5\n   1: core::panicking::panic_fmt\n             at /rustc/88d9/library/core/src/panicking.rs:80:14\n   2: core::panicking::assert_failed_inner\n   5: <std::collections::hash::map::HashMap<&str, i32> as core::ops::index::Index<&str>>::index\n             at /Users/u/.rustup/toolchains/stable/lib/rustlib/src/rust/library/std/src/collections/hash/map.rs:1517:23\n   6: s5b::deeper::lookup\n             at ./src/lib.rs:46:10\n   7: s5b::deeper::finds_key\n             at ./src/lib.rs:52:20\n   8: s5b::deeper::finds_key::{closure#0}\n             at ./src/lib.rs:50:19\n   9: <s5b::deeper::finds_key::{closure#0} as core::ops::function::FnOnce<()>>::call_once\n             at /rustc/88d9/library/core/src/ops/function.rs:250:5\nnote: Some details are omitted, run with `RUST_BACKTRACE=full` for a verbose backtrace.\n";
        let f = libtest_failure("deeper::finds_key", out).unwrap();
        let frames: Vec<(&str, usize, usize, bool)> = f
            .stack
            .iter()
            .map(|fr| (fr.file.as_str(), fr.line, fr.column, fr.test))
            .collect();
        assert_eq!(
            frames,
            [
                ("/rustc/88d9/library/std/src/panicking.rs", 679, 5, false),
                ("/rustc/88d9/library/core/src/panicking.rs", 80, 14, false),
                (
                    "/Users/u/.rustup/toolchains/stable/lib/rustlib/src/rust/library/std/src/collections/hash/map.rs",
                    1517,
                    23,
                    false
                ),
                ("src/lib.rs", 46, 10, false),
                ("src/lib.rs", 52, 20, true),
                ("src/lib.rs", 50, 19, true),
                (
                    "/rustc/88d9/library/core/src/ops/function.rs",
                    250,
                    5,
                    false
                ),
            ]
        );
        let full = "thread 'tests::t' panicked at /dep/src/lib.rs:3:5:\nboom\nstack backtrace:\n   0:        0x1000 - dep::helper::h0123456789abcdef\n                               at /dep/src/lib.rs:3:5\n   1:        0x1004 - api::tests::t::h0123456789abcdef\n                               at ./tests/api.rs:9:5\n";
        let f = libtest_failure("tests::t", full).unwrap();
        assert_eq!(f.stack.len(), 2);
        assert!(!f.stack[0].test && f.stack[1].test);
        assert_eq!(f.stack[1].file, "tests/api.rs");
        // Without a backtrace: none.
        let plain =
            "thread 'b' panicked at src/lib.rs:3:1:\nboom\nnote: run with `RUST_BACKTRACE=1`\n";
        assert!(libtest_failure("b", plain).unwrap().stack.is_empty());
    }

    /// A doctest's place in rustdoc's program, found in its example
    /// (D-631): `///`, `#[doc]` and block examples, hidden lines, an own
    /// `main` and the crate's injected `extern crate`; and in a bundle of
    /// merged doctests.
    #[test]
    fn doctest_failures_land_in_their_examples() {
        let dir = package_dir(true);
        std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"dt\"\n").unwrap();
        let src = r#"//! Crate docs.
//!
//! ```
//! assert_eq!(1, 2);
//! ```

/// One.
///
/// ```
/// let a = dt::one();
/// let b = 2;
/// assert_eq!(a, b);
/// ```
pub fn one() {}

/// Hidden.
///
/// ```
/// # use std::collections::HashMap;
/// # fn helper() -> i32 { 3 }
/// let m: HashMap<i32, i32> = HashMap::new();
///
/// assert_eq!(helper(), 4);
/// ```
pub fn two() {}

/// Main.
///
/// ```
/// fn main() {
///     let x = 5;
///     assert!(x == 6, "x is {x}");
/// }
/// ```
pub fn three() {}

#[doc = "Attr."]
#[doc = ""]
#[doc = "```"]
#[doc = "assert_eq!(7, 8);"]
#[doc = "```"]
pub fn four() {}

/**
 * Block.
 *
 * ```
 * let v = vec![1];
 * assert_eq!(v[0], 9);
 * ```
 */
pub fn five() {}
"#;
        std::fs::write(dir.join("src/lib.rs"), src).unwrap();
        let place = |name: &str, line: usize, col: usize| {
            doctest_place(name, &("src/lib.rs".into(), line, col), &dir)
        };
        let at = |line: usize, col: usize| Some(("src/lib.rs".to_string(), line, col));
        assert_eq!(place("src/lib.rs - (line 3)", 3, 1), at(4, 5));
        // `dt` named: `extern crate dt;` and its `allow` go first.
        assert_eq!(place("src/lib.rs - one (line 9)", 7, 1), at(12, 5));
        assert_eq!(place("src/lib.rs - two (line 18)", 7, 1), at(23, 5));
        assert_eq!(place("src/lib.rs - three (line 29)", 4, 5), at(32, 9));
        assert_eq!(place("src/lib.rs - four (line 39)", 3, 1), at(40, 10));
        // A block whose `/**` is alone: rustdoc counts a line fewer.
        assert_eq!(place("src/lib.rs - five (line 46)", 4, 1), at(49, 4));
        assert_eq!(place("src/lib.rs - five (line 46)", 9, 1), None, "past it");
        // Edition 2024's bundle: the example's lines in their module.
        let bundle = dir.join("doctest_bundle_2024.rs");
        std::fs::write(
            &bundle,
            "\n#![allow(unused)]\npub mod __doctest_0 {\n\nfn main()  {\nassert_eq!(1, 2);\n}\n}\n\npub mod __doctest_1 {\n\nfn main()  {\nlet v = vec![1];\nassert_eq!(v[0], 9);\n}\npub fn __main_fn() -> impl std::process::Termination { main() } \n}\n",
        )
        .unwrap();
        let b = bundle.to_string_lossy().into_owned();
        assert_eq!(
            doctest_place("src/lib.rs - five (line 46)", &(b.clone(), 14, 1), &dir),
            at(49, 4)
        );
        assert_eq!(
            doctest_place("src/lib.rs - one (line 9)", &(b, 14, 1), &dir),
            None,
            "not its module"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `Debug` text laid out as `{:#?}` (D-623).
    #[test]
    fn debug_text_is_laid_out_as_pretty_debug() {
        assert_eq!(pretty_debug("42"), "42");
        assert_eq!(pretty_debug("\"a, b\""), "\"a, b\"");
        assert_eq!(pretty_debug("[]"), "[]");
        assert_eq!(
            pretty_debug("Point { x: 1, y: [2, 3], s: \"{,}\", c: ',' }"),
            "Point {\n    x: 1,\n    y: [\n        2,\n        3,\n    ],\n    s: \"{,}\",\n    c: ',',\n}"
        );
        assert_eq!(pretty_debug("Some(1)"), "Some(\n    1,\n)");
    }

    /// The Project tree's tests (D-621): a module file, a target's root,
    /// the `tests` folder; not `src` or `examples`.
    #[test]
    fn a_files_or_folders_tests() {
        let dir = package_dir(true);
        std::fs::create_dir_all(dir.join("tests/big")).unwrap();
        std::fs::write(dir.join("tests/api.rs"), "").unwrap();
        std::fs::write(dir.join("tests/big/main.rs"), "").unwrap();
        std::fs::write(dir.join("tests/helper.txt"), "").unwrap();
        let args = |r: &oxide_workbench::profile::RunRequest| r.values["args"].clone();
        let one = |p: &Path| tests_in(&[p.to_path_buf()]);
        let r = one(&dir.join("src/routes/mod.rs")).unwrap();
        assert_eq!(r.name, "Test routes");
        assert_eq!(args(&r), "test --package svc --lib -- routes");
        assert_eq!(r.values[CWD], dir.to_string_lossy());
        let r = one(&dir.join("src/routes/tests.rs")).unwrap();
        assert_eq!(r.name, "Test routes::tests");
        let r = one(&dir.join("src/lib.rs")).unwrap();
        assert_eq!(
            (r.name.as_str(), args(&r).as_str()),
            ("Test svc", "test --package svc --lib")
        );
        let r = one(&dir.join("tests/api.rs")).unwrap();
        assert_eq!(args(&r), "test --package svc --test api");
        let r = one(&dir.join("tests")).unwrap();
        assert_eq!(r.name, "Tests in 'tests'");
        assert_eq!(args(&r), "test --package svc --test api --test big");
        let r = one(&dir.join("tests/big")).unwrap();
        assert_eq!(args(&r), "test --package svc --test big");
        assert!(one(&dir.join("src")).is_none());
        // The project's folder: all its tests (D-633).
        let r = one(&dir).unwrap();
        assert_eq!((r.name.as_str(), args(&r).as_str()), ("All Tests", "test"));
        // Several files: their targets, whole (D-633).
        let r = tests_in(&[dir.join("src/routes/mod.rs"), dir.join("tests/api.rs")]).unwrap();
        assert_eq!(r.name, "Test multiple selected files");
        assert_eq!(args(&r), "test --package svc --lib --test api");
        let r = tests_in(&[dir.join("src/routes/mod.rs"), dir.join("src/lib.rs")]).unwrap();
        assert_eq!(args(&r), "test --package svc --lib");
        // A workspace: its folder all, a member's folder its package's.
        let ws = dir.join("ws");
        std::fs::create_dir_all(ws.join("m/src")).unwrap();
        std::fs::create_dir_all(ws.join("n/src")).unwrap();
        std::fs::write(
            ws.join("Cargo.toml"),
            "[workspace]\nmembers = [\"m\", \"n\"]\n",
        )
        .unwrap();
        std::fs::write(ws.join("m/Cargo.toml"), "[package]\nname = \"m\"\n").unwrap();
        std::fs::write(ws.join("n/Cargo.toml"), "[package]\nname = \"n\"\n").unwrap();
        std::fs::write(ws.join("m/src/lib.rs"), "").unwrap();
        std::fs::write(ws.join("n/src/lib.rs"), "").unwrap();
        let r = one(&ws.join("m")).unwrap();
        assert_eq!(
            (r.name.as_str(), args(&r).as_str()),
            ("Tests in 'm'", "test --package m")
        );
        assert_eq!(r.values[CWD], ws.to_string_lossy());
        assert_eq!(one(&ws).unwrap().name, "All Tests");
        // Across packages: none, as intellij-rust.
        assert!(tests_in(&[ws.join("m/src/lib.rs"), ws.join("n/src/lib.rs")]).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A doc example's ▶ (D-624): `cargo test --doc` for just it, by
    /// rustdoc's name, the file from the workspace's folder; none in a
    /// binary.
    #[test]
    fn doc_examples_run_as_doctests() {
        let dir = package_dir(true);
        let src = "/// ```\n/// assert!(true);\n/// ```\npub fn f() {}\n";
        let file = dir.join("src/routes/mod.rs");
        let m = markers(&file, src);
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].0, 0);
        assert_eq!(m[0].1.name, "Doctest routes::f (line 1)");
        assert_eq!(
            m[0].1.args,
            ["test", "--doc", "--package", "svc", "--", "routes::f"]
        );
        let r = crate::runnables::find(&file, src).remove(0);
        assert_eq!(
            test_name(&file, &r).as_deref(),
            Some("src/routes/mod.rs - routes::f (line 1)")
        );
        // A workspace's member: the file from the workspace's folder.
        let ws = dir.join("ws");
        std::fs::create_dir_all(ws.join("m/src")).unwrap();
        std::fs::write(ws.join("Cargo.toml"), "[workspace]\nmembers = [\"m\"]\n").unwrap();
        std::fs::write(ws.join("m/Cargo.toml"), "[package]\nname = \"m\"\n").unwrap();
        std::fs::write(ws.join("m/src/lib.rs"), "").unwrap();
        let lib = ws.join("m/src/lib.rs");
        let r = crate::runnables::find(&lib, "//! ```\n//! x();\n//! ```\n").remove(0);
        assert_eq!(
            test_name(&lib, &r).as_deref(),
            Some("m/src/lib.rs - (line 1)")
        );
        // A binary has none.
        let main = dir.join("src/main.rs");
        assert!(markers(&main, src).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The repository's own shared configuration, the UI kitchen sink
    /// (`.oxide/run.toml`), reads as a Cargo configuration.
    #[test]
    fn the_repositorys_kitchen_sink_configuration_reads() {
        let root = std::path::Path::new("../..");
        let text = std::fs::read_to_string(root.join(".oxide/run.toml")).unwrap();
        let configs = oxide_workbench::run_configs::RunConfigs::parse_shared(&text, root).unwrap();
        let sink = configs
            .iter()
            .find(|c| c.name == "UI Kitchen Sink")
            .expect("the kitchen sink's configuration");
        assert_eq!(sink.kind, "cargo");
        assert_eq!(sink.values["command"], "cargo");
        assert_eq!(
            sink.values["args"],
            "run --release -p oxide-ui --example kitchen-sink"
        );
        // Working directories are kept relative to the project: none is
        // its root.
        assert_eq!(
            oxide_workbench::run_configs::folder(root, sink.values.get(CWD)),
            root
        );
    }

    /// Remote Debug (S22): the server's address, the path mappings, and
    /// `attach` for lldb-dap and GDB alike; it doesn't run.
    #[test]
    fn remote_debug_attaches_to_the_server() {
        assert_eq!(remote_address("box:1234").unwrap(), ("box".into(), 1234));
        assert_eq!(remote_address(":9").unwrap(), ("localhost".into(), 9));
        assert_eq!(remote_address("[::1]:7").unwrap(), ("::1".into(), 7));
        assert!(remote_address("box").is_err() && remote_address("box:x").is_err());
        assert_eq!(
            path_mappings("/build/src=/home/me/src; bad; /a = /b"),
            [
                ("/build/src".to_string(), "/home/me/src".to_string()),
                ("/a".into(), "/b".into())
            ]
        );
        let dir = std::env::temp_dir().join(format!(
            "oxide-remote-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("app"), "").unwrap();
        let values: Values = [
            (REMOTE.to_string(), "box:1234".to_string()),
            (SYMBOLS.to_string(), "app".to_string()),
            (PLATFORM.to_string(), "remote-linux".to_string()),
            (SYSROOT.to_string(), "/sr".to_string()),
            (MAPPINGS.to_string(), "/b=/l".to_string()),
        ]
        .into();
        let plan = remote_debug(&dir, &values).unwrap();
        assert_eq!(plan.name, "Remote box:1234");
        assert!(plan.build.is_none());
        let v = (plan.launch)("").unwrap();
        assert_eq!(v["request"], "attach");
        assert_eq!(v["gdb-remote-hostname"], "box");
        assert_eq!(v["gdb-remote-port"], 1234);
        assert_eq!(v["target"], "box:1234");
        assert_eq!(v["program"], dir.join("app").display().to_string());
        assert_eq!(v["sourceMap"], serde_json::json!([["/b", "/l"]]));
        // After the pretty-printers, if any.
        let init = v["initCommands"].as_array().unwrap();
        assert_eq!(
            init.last().unwrap(),
            "platform select remote-linux --sysroot \"/sr\""
        );
        let t = remote_debug_type(None);
        assert!((t.command)(&dir, &values).is_err(), "it only debugs");
        let mut missing = values.clone();
        missing.insert(SYMBOLS.into(), "nowhere".into());
        assert!(remote_debug(&dir, &missing).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
