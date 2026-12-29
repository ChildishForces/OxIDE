//! External diff and merge tools (S21), IntelliJ's Settings ▸ Tools ▸
//! Diff & Merge ▸ External Diff Tools: a program of your own instead of
//! OxIDE's diff viewer and merge view.
//!
//! - **Diff:** every comparison (a file's changes, a commit's file,
//!   Compare with…) writes both sides to temporary files and runs the
//!   program with them; OxIDE doesn't wait.
//! - **Merge:** resolving a conflicted file writes your version, theirs
//!   and the common base to temporary files, and runs the program with
//!   them and the file itself as the output. When it ends, OxIDE asks
//!   whether the conflict is resolved and marks the file so.
//!
//! The parameters are split as a shell would (quotes keep spaces) and
//! `%1`… are replaced: for a diff, `%1` the left file, `%2` the right,
//! `%3` and `%4` their titles; for a merge, `%1` yours, `%2` theirs, `%3`
//! the base and `%4` the output.

use std::path::{Path, PathBuf};

use crate::settings::{SettingDef, Settings};

pub const DIFF_ON: &str = "diff.external.enabled";
pub const DIFF_PATH: &str = "diff.external.path";
pub const DIFF_ARGS: &str = "diff.external.args";
pub const MERGE_ON: &str = "merge.external.enabled";
pub const MERGE_PATH: &str = "merge.external.path";
pub const MERGE_ARGS: &str = "merge.external.args";

const PAGE: &str = "Tools/Diff & Merge/External Diff Tools";

pub fn settings() -> Vec<SettingDef> {
    vec![
        SettingDef::bool(DIFF_ON, "Use external diff tool", PAGE, false)
            .section("Diff")
            .help("Comparisons open in this program instead of OxIDE's diff viewer."),
        SettingDef::text(DIFF_PATH, "Path to executable", PAGE, "")
            .section("Diff")
            .help("For example `/usr/bin/opendiff`, or `code` for VS Code (found on your PATH)."),
        SettingDef::text(DIFF_ARGS, "Parameters", PAGE, "%1 %2")
            .section("Diff")
            .help("%1 the left file, %2 the right, %3 and %4 their titles. Quote one that may hold spaces: \"%3\". VS Code: --wait --diff %1 %2."),
        SettingDef::bool(MERGE_ON, "Use external merge tool", PAGE, false)
            .section("Merge")
            .help("Conflicts are resolved in this program instead of OxIDE's merge view."),
        SettingDef::text(MERGE_PATH, "Path to executable", PAGE, "")
            .section("Merge"),
        SettingDef::text(MERGE_ARGS, "Parameters", PAGE, "%1 %2 %3 %4")
            .section("Merge")
            .help("%1 your version, %2 theirs, %3 the common base, %4 the file to write the result to. FileMerge: -left %1 -right %2 -ancestor %3 -merge %4. VS Code: --wait --merge %1 %2 %3 %4."),
    ]
}

/// The program and its parameters, `%N` replaced by `subs[N - 1]`: split
/// as a shell would (single or double quotes keep spaces; a backslash
/// keeps the next character).
pub fn command(program: &str, template: &str, subs: &[&str]) -> (String, Vec<String>) {
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut started = false;
    let mut quote: Option<char> = None;
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (None, ' ' | '\t' | '\n') => {
                if started {
                    args.push(std::mem::take(&mut cur));
                    started = false;
                }
            }
            (None, '"' | '\'') => {
                quote = Some(c);
                started = true;
            }
            (Some(q), _) if c == q => quote = None,
            (_, '\\') if quote != Some('\'') => {
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
                started = true;
            }
            (_, '%') if chars.peek().is_some_and(|d| d.is_ascii_digit()) => {
                let d = chars.next().and_then(|d| d.to_digit(10)).unwrap_or(0) as usize;
                if let Some(s) = d.checked_sub(1).and_then(|i| subs.get(i)) {
                    cur.push_str(s);
                }
                started = true;
            }
            _ => {
                cur.push(c);
                started = true;
            }
        }
    }
    if started {
        args.push(cur);
    }
    (program.trim().to_string(), args)
}

/// Whether the diff tool is on and named.
pub fn diff_tool(s: &Settings) -> Option<(String, String)> {
    (s.bool(DIFF_ON) && !s.text(DIFF_PATH).trim().is_empty())
        .then(|| (s.text(DIFF_PATH), s.text(DIFF_ARGS)))
}

/// Whether the merge tool is on and named.
pub fn merge_tool(s: &Settings) -> Option<(String, String)> {
    (s.bool(MERGE_ON) && !s.text(MERGE_PATH).trim().is_empty())
        .then(|| (s.text(MERGE_PATH), s.text(MERGE_ARGS)))
}

/// A folder of this run's for the sides written out, a new one each
/// time (a tool may still have the last ones open).
fn scratch() -> std::io::Result<PathBuf> {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let d = std::env::temp_dir().join(format!(
        "oxide-diff-{}-{}",
        std::process::id(),
        N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&d)?;
    Ok(d)
}

/// A side's file: `label`'s words then the file's name, so the tool shows
/// which is which and highlights by the extension.
fn side_file(dir: &Path, label: &str, name: &str, text: &str) -> std::io::Result<PathBuf> {
    let label: String = label
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .collect();
    let p = dir.join(format!("{label}_{name}"));
    std::fs::write(&p, text)?;
    Ok(p)
}

/// Open `old` and `new` (of the file `name`) in the diff tool; it isn't
/// waited for.
pub fn open_diff(
    tool: &(String, String),
    name: &str,
    old: (&str, &str),
    new: (&str, &str),
) -> Result<(), String> {
    let dir = scratch().map_err(|e| e.to_string())?;
    let left = side_file(&dir, old.0, name, old.1).map_err(|e| e.to_string())?;
    let right = side_file(&dir, new.0, name, new.1).map_err(|e| e.to_string())?;
    let (l, r) = (left.to_string_lossy(), right.to_string_lossy());
    let (program, args) = command(&tool.0, &tool.1, &[&l, &r, old.0, new.0]);
    std::process::Command::new(&program)
        .args(&args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("can't run {program}: {e}"))
}

/// Run the merge tool on `sides` with `output` the result, and wait for
/// it (on a worker): whether it ended well.
pub fn run_merge(
    tool: &(String, String),
    output: &Path,
    sides: &oxide_vcs::merge::Sides,
) -> Result<bool, String> {
    let name = output
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let dir = scratch().map_err(|e| e.to_string())?;
    let yours = side_file(&dir, "yours", &name, &sides.ours).map_err(|e| e.to_string())?;
    let theirs = side_file(&dir, "theirs", &name, &sides.theirs).map_err(|e| e.to_string())?;
    let base = side_file(&dir, "base", &name, &sides.base).map_err(|e| e.to_string())?;
    let (y, t, b, o) = (
        yours.to_string_lossy(),
        theirs.to_string_lossy(),
        base.to_string_lossy(),
        output.to_string_lossy(),
    );
    let (program, args) = command(&tool.0, &tool.1, &[&y, &t, &b, &o]);
    let status = std::process::Command::new(&program)
        .args(&args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map_err(|e| format!("can't run {program}: {e}"))?;
    let _ = std::fs::remove_dir_all(&dir);
    Ok(status.success())
}

/// The same for a file that isn't on disk: what the tool wrote, `None` if
/// nothing or if it failed.
pub fn run_merge_apart(
    tool: &(String, String),
    path: &Path,
    sides: &oxide_vcs::merge::Sides,
) -> Result<Option<String>, String> {
    let dir = scratch().map_err(|e| e.to_string())?;
    let output = dir.join(path.file_name().unwrap_or_default());
    let ended = std::fs::write(&output, "")
        .map_err(|e| e.to_string())
        .and_then(|()| run_merge(tool, &output, sides));
    let text = std::fs::read_to_string(&output).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    let ended = ended?;
    Ok(Some(text).filter(|text| ended && !text.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parameters_split_and_fill() {
        let (p, a) = command(
            " /usr/bin/opendiff ",
            "-left %1 -right \"%2\" --title='%3 vs %4' 100%",
            &["/t/a b.rs", "/t/c.rs", "HEAD", "Local"],
        );
        assert_eq!(p, "/usr/bin/opendiff");
        assert_eq!(
            a,
            [
                "-left",
                "/t/a b.rs",
                "-right",
                "/t/c.rs",
                "--title=HEAD vs Local",
                "100%"
            ]
        );
        // An empty quoted argument stays; a missing %N is empty.
        let (_, a) = command("x", "'' %9 a\\ b", &[]);
        assert_eq!(a, ["", "", "a b"]);
    }

    #[test]
    fn diff_and_merge_run_the_tool() {
        let mut s = Settings::new(settings());
        assert!(diff_tool(&s).is_none());
        s.set(DIFF_ON, Some(true.into()), crate::settings::Scope::Global);
        assert!(diff_tool(&s).is_none(), "no program named");
        #[cfg(unix)]
        {
            // A merge tool that copies "theirs" into the output.
            let out =
                std::env::temp_dir().join(format!("oxide-merge-out-{}.txt", std::process::id()));
            std::fs::write(&out, "<<<<<<<").unwrap();
            let sides = oxide_vcs::merge::Sides {
                base: "a".into(),
                ours: "b".into(),
                theirs: "c".into(),
            };
            let tool = ("/bin/cp".to_string(), "%2 %4".to_string());
            assert_eq!(run_merge(&tool, &out, &sides), Ok(true));
            assert_eq!(std::fs::read_to_string(&out).unwrap(), "c");
            // A failing tool says so.
            let tool = ("/usr/bin/false".to_string(), String::new());
            assert_eq!(run_merge(&tool, &out, &sides), Ok(false));
            let _ = std::fs::remove_file(&out);
            // The diff tool gets both sides' files.
            let log =
                std::env::temp_dir().join(format!("oxide-diff-log-{}.txt", std::process::id()));
            let tool = (
                "/bin/sh".to_string(),
                format!("-c 'cat \"$0\" \"$1\" > {}' %1 %2", log.display()),
            );
            open_diff(&tool, "a.rs", ("HEAD", "old\n"), ("Local", "new\n")).unwrap();
            for _ in 0..100 {
                if std::fs::read_to_string(&log).is_ok_and(|t| t == "old\nnew\n") {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            assert_eq!(std::fs::read_to_string(&log).unwrap(), "old\nnew\n");
            let _ = std::fs::remove_file(&log);
        }
    }
}
