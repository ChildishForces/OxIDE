//! Test coverage on pull requests (D-1154): `cargo llvm-cov` runs the tests
//! and writes an lcov file; these tasks read it.
//!
//! - `coverage report` writes the pull request's comment: the workspace's
//!   totals against the floor, and how much of the lines the pull request
//!   changed the tests run, file by file.
//! - `coverage comment` posts it on the pull request, or edits the one it
//!   posted before (one comment per pull request, kept current).
//! - `coverage check` fails when the workspace's line coverage is under the
//!   floor.

use crate::{Args, Result, output, root};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::process::Command;

/// The least line coverage of the workspace, in percent, that passes
/// `coverage check`: set a little under what `main` measured when it was
/// introduced (D-1154), so a pull request that drops it by more fails. Raise
/// it as coverage grows; never lower it to let a pull request through.
pub const FLOOR: f64 = 74.0;

/// Marks the comment as ours, so a later run edits it instead of adding one.
const MARKER: &str = "<!-- oxide-coverage-report -->";

/// Files shown in the comment's table, at most: GitHub cuts comments at
/// 65,536 characters.
const MAX_FILES: usize = 60;

/// One source file's coverage: each instrumented line's hit count, and its
/// functions found and hit.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct FileCoverage {
    pub lines: BTreeMap<u32, u64>,
    pub functions: u32,
    pub functions_hit: u32,
}

impl FileCoverage {
    fn lines_hit(&self) -> usize {
        self.lines.values().filter(|&&n| n > 0).count()
    }
}

/// `coverage report|comment|check …`.
pub fn run(args: &[String]) -> Result {
    let Some((sub, rest)) = args.split_first() else {
        return Err("coverage takes report, comment or check: `cargo xtask help`".into());
    };
    match sub.as_str() {
        "report" => report(rest),
        "comment" => comment(rest),
        "check" => check(rest),
        other => Err(format!(
            "no coverage task {other:?}: report, comment or check"
        )),
    }
}

/// `coverage report --lcov FILE [--base REV] [--out FILE] [--run-url URL]`.
fn report(args: &[String]) -> Result {
    let a = Args::parse(args, &["lcov", "base", "out", "run-url"], &[])?;
    let files = read_lcov(a.need("lcov")?)?;
    let changed = match a.get("base") {
        Some(base) => changed_lines(base)?,
        None => BTreeMap::new(),
    };
    let head = output(Command::new("git").args(["rev-parse", "--short", "HEAD"]))
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let md = render(&files, &changed, &head, a.get("run-url"));
    match a.get("out") {
        Some(out) => std::fs::write(out, &md).map_err(|e| format!("{out}: {e}"))?,
        None => print!("{md}"),
    }
    Ok(())
}

/// `coverage comment --pr N --file FILE`: through `gh api`, which takes the
/// repository from `GH_REPO` or the checkout's remote, and its token from
/// `GH_TOKEN`.
fn comment(args: &[String]) -> Result {
    let a = Args::parse(args, &["pr", "file"], &[])?;
    let pr = a.need("pr")?;
    let file = a.need("file")?;
    if pr.parse::<u64>().is_err() {
        return Err(format!("--pr {pr:?} isn't a pull request's number"));
    }
    let ids = output(Command::new("gh").args([
        "api",
        "--paginate",
        &format!("repos/{{owner}}/{{repo}}/issues/{pr}/comments"),
        "--jq",
        &format!(".[] | select(.body | contains(\"{MARKER}\")) | .id"),
    ]))?;
    let body = format!("body=@{file}");
    let mut gh = Command::new("gh");
    match ids.split_whitespace().next() {
        Some(id) => gh.args([
            "api",
            "--method",
            "PATCH",
            &format!("repos/{{owner}}/{{repo}}/issues/comments/{id}"),
            "-F",
            &body,
            "--silent",
        ]),
        None => gh.args([
            "api",
            "--method",
            "POST",
            &format!("repos/{{owner}}/{{repo}}/issues/{pr}/comments"),
            "-F",
            &body,
            "--silent",
        ]),
    };
    output(&mut gh)?;
    println!("Coverage comment on #{pr} is current");
    Ok(())
}

/// `coverage check --lcov FILE`.
fn check(args: &[String]) -> Result {
    let a = Args::parse(args, &["lcov"], &[])?;
    let files = read_lcov(a.need("lcov")?)?;
    let (hit, found) = line_totals(&files);
    let pct = percent(hit, found);
    if pct + 1e-9 < FLOOR {
        return Err(format!(
            "line coverage is {pct:.2}% ({hit} of {found} lines), under the floor of {FLOOR}% \
             (xtask/src/coverage.rs): add tests for what the pull request changed"
        ));
    }
    println!("Line coverage {pct:.2}% ({hit} of {found} lines), floor {FLOOR}%");
    Ok(())
}

fn read_lcov(path: &str) -> Result<BTreeMap<String, FileCoverage>> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let root = root().to_string_lossy().into_owned();
    Ok(parse_lcov(&text, &root))
}

/// Reads an lcov tracefile, its paths made relative to `root`. A file met
/// twice is merged (the most hits of each line).
pub fn parse_lcov(text: &str, root: &str) -> BTreeMap<String, FileCoverage> {
    let mut files: BTreeMap<String, FileCoverage> = BTreeMap::new();
    let mut current: Option<(String, FileCoverage)> = None;
    let relative = |p: &str| {
        p.strip_prefix(root)
            .map(|r| r.trim_start_matches('/'))
            .unwrap_or(p)
            .to_string()
    };
    for line in text.lines() {
        let line = line.trim_end();
        if let Some(path) = line.strip_prefix("SF:") {
            current = Some((relative(path), FileCoverage::default()));
        } else if line == "end_of_record" {
            if let Some((path, cov)) = current.take() {
                let entry = files.entry(path).or_default();
                for (l, n) in cov.lines {
                    let e = entry.lines.entry(l).or_insert(0);
                    *e = (*e).max(n);
                }
                entry.functions = entry.functions.max(cov.functions);
                entry.functions_hit = entry.functions_hit.max(cov.functions_hit);
            }
        } else if let Some((_, cov)) = current.as_mut() {
            if let Some(da) = line.strip_prefix("DA:") {
                let mut parts = da.split(',');
                let (Some(l), Some(n)) = (parts.next(), parts.next()) else {
                    continue;
                };
                if let (Ok(l), Ok(n)) = (l.parse::<u32>(), n.parse::<u64>()) {
                    let e = cov.lines.entry(l).or_insert(0);
                    *e = (*e).max(n);
                }
            } else if let Some(n) = line.strip_prefix("FNF:") {
                cov.functions = n.parse().unwrap_or(0);
            } else if let Some(n) = line.strip_prefix("FNH:") {
                cov.functions_hit = n.parse().unwrap_or(0);
            }
        }
    }
    files
}

/// The lines each file has that `base` (through its merge base with `HEAD`)
/// doesn't: added or changed.
fn changed_lines(base: &str) -> Result<BTreeMap<String, BTreeSet<u32>>> {
    let merge_base = output(Command::new("git").args(["merge-base", base, "HEAD"]))?;
    let diff = output(Command::new("git").args([
        "diff",
        "--unified=0",
        "--no-color",
        "--no-ext-diff",
        merge_base.trim(),
        "HEAD",
    ]))?;
    Ok(parse_diff(&diff))
}

/// The new side's lines of a `--unified=0` diff, by file.
pub fn parse_diff(diff: &str) -> BTreeMap<String, BTreeSet<u32>> {
    let mut out: BTreeMap<String, BTreeSet<u32>> = BTreeMap::new();
    let mut file: Option<String> = None;
    for line in diff.lines() {
        if let Some(path) = line.strip_prefix("+++ ") {
            file = path.strip_prefix("b/").map(str::to_string);
        } else if let Some(hunk) = line.strip_prefix("@@ ") {
            let Some(path) = &file else { continue };
            // @@ -a[,b] +c[,d] @@
            let Some(new) = hunk.split(' ').find_map(|p| p.strip_prefix('+')) else {
                continue;
            };
            let (start, count) = match new.split_once(',') {
                Some((s, c)) => (s.parse::<u32>(), c.parse::<u32>()),
                None => (new.parse::<u32>(), Ok(1)),
            };
            if let (Ok(start), Ok(count)) = (start, count) {
                out.entry(path.clone())
                    .or_default()
                    .extend(start..start + count);
            }
        }
    }
    out.retain(|_, lines| !lines.is_empty());
    out
}

fn line_totals(files: &BTreeMap<String, FileCoverage>) -> (usize, usize) {
    files.values().fold((0, 0), |(hit, found), f| {
        (hit + f.lines_hit(), found + f.lines.len())
    })
}

fn percent(hit: usize, found: usize) -> f64 {
    if found == 0 {
        100.0
    } else {
        hit as f64 * 100.0 / found as f64
    }
}

/// Runs of consecutive lines, as `12-15, 20`.
fn ranges(lines: &[u32]) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let start = lines[i];
        let mut end = start;
        while i + 1 < lines.len() && lines[i + 1] == end + 1 {
            i += 1;
            end = lines[i];
        }
        out.push(if start == end {
            start.to_string()
        } else {
            format!("{start}-{end}")
        });
        i += 1;
    }
    out.join(", ")
}

/// The pull request's comment, in GitHub's Markdown.
pub fn render(
    files: &BTreeMap<String, FileCoverage>,
    changed: &BTreeMap<String, BTreeSet<u32>>,
    head: &str,
    run_url: Option<&str>,
) -> String {
    let mut md = String::new();
    let (hit, found) = line_totals(files);
    let pct = percent(hit, found);
    let (fn_hit, fn_found) = files.values().fold((0u64, 0u64), |(h, f), c| {
        (h + c.functions_hit as u64, f + c.functions as u64)
    });
    let mark = if pct + 1e-9 < FLOOR { "❌" } else { "✅" };
    let _ = writeln!(md, "{MARKER}\n## Coverage\n");
    let _ = writeln!(
        md,
        "{mark} **{pct:.2}%** of the workspace's lines run in tests ({hit} of {found}); the \
         floor is {FLOOR}%. Functions: {:.2}% ({fn_hit} of {fn_found}).\n",
        percent(fn_hit as usize, fn_found as usize)
    );

    // Of the changed lines, those the instrumentation knows: blank lines,
    // comments and declarations aren't counted.
    let mut rows: Vec<(String, usize, usize, f64, Vec<u32>)> = Vec::new();
    let (mut ch_hit, mut ch_found) = (0, 0);
    for (path, lines) in changed {
        let Some(cov) = files.get(path) else { continue };
        let measured: Vec<(u32, u64)> = lines
            .iter()
            .filter_map(|l| cov.lines.get(l).map(|&n| (*l, n)))
            .collect();
        if measured.is_empty() {
            continue;
        }
        let covered = measured.iter().filter(|(_, n)| *n > 0).count();
        let missed: Vec<u32> = measured
            .iter()
            .filter(|(_, n)| *n == 0)
            .map(|(l, _)| *l)
            .collect();
        ch_hit += covered;
        ch_found += measured.len();
        rows.push((
            path.clone(),
            covered,
            measured.len(),
            percent(cov.lines_hit(), cov.lines.len()),
            missed,
        ));
    }
    if ch_found == 0 {
        let _ = writeln!(
            md,
            "The pull request changes no lines the tests measure (no Rust code, or only \
             declarations and comments).\n"
        );
    } else {
        let _ = writeln!(
            md,
            "**{:.2}%** of the lines this pull request changes run in tests ({ch_hit} of \
             {ch_found}).\n",
            percent(ch_hit, ch_found)
        );
        // The least covered first.
        rows.sort_by(|a, b| {
            let ra = a.1 as f64 / a.2 as f64;
            let rb = b.1 as f64 / b.2 as f64;
            ra.total_cmp(&rb).then_with(|| a.0.cmp(&b.0))
        });
        let _ = writeln!(
            md,
            "| File | Changed lines run | The file | Changed lines not run |\n|---|---:|---:|---|"
        );
        for (path, covered, measured, file_pct, missed) in rows.iter().take(MAX_FILES) {
            let mut missed = ranges(missed);
            if missed.len() > 120 {
                let cut = missed[..120].rfind(", ").unwrap_or(120);
                missed.truncate(cut);
                missed.push_str(", …");
            }
            let _ = writeln!(
                md,
                "| `{path}` | {covered} / {measured} | {file_pct:.1}% | {missed} |"
            );
        }
        if rows.len() > MAX_FILES {
            let _ = writeln!(md, "\n…and {} more files.", rows.len() - MAX_FILES);
        }
        md.push('\n');
    }
    let mut footer = format!("<sub>At {head}");
    if let Some(url) = run_url {
        let _ = write!(
            footer,
            " · [the run, with the HTML report as its artifact]({url})"
        );
    }
    footer.push_str(" · `cargo llvm-cov`, `cargo xtask coverage` (D-1154)</sub>");
    md.push_str(&footer);
    md.push('\n');
    md
}

#[cfg(test)]
mod tests {
    use super::*;

    const LCOV: &str = "\
SF:/repo/crates/a/src/lib.rs
FN:1,f
FNDA:1,f
FNF:2
FNH:1
DA:1,3
DA:2,0
DA:3,1
DA:4,0
LF:4
LH:2
end_of_record
SF:/repo/crates/b/src/lib.rs
FNF:1
FNH:1
DA:10,1
end_of_record
";

    const DIFF: &str = "\
diff --git a/crates/a/src/lib.rs b/crates/a/src/lib.rs
--- a/crates/a/src/lib.rs
+++ b/crates/a/src/lib.rs
@@ -1,0 +2,3 @@ fn f() {
+x
+y
+z
@@ -9 +11 @@
-old
+new
diff --git a/gone.rs b/gone.rs
--- a/gone.rs
+++ /dev/null
@@ -1,2 +0,0 @@
-a
-b
";

    #[test]
    fn lcov_is_read_relative_to_the_root() {
        let files = parse_lcov(LCOV, "/repo");
        let a = &files["crates/a/src/lib.rs"];
        assert_eq!(a.lines.len(), 4);
        assert_eq!(a.lines_hit(), 2);
        assert_eq!((a.functions, a.functions_hit), (2, 1));
        assert_eq!(line_totals(&files), (3, 5));
    }

    #[test]
    fn a_file_met_twice_is_merged() {
        let twice =
            format!("{LCOV}SF:/repo/crates/b/src/lib.rs\nDA:10,0\nDA:11,0\nend_of_record\n");
        let b = &parse_lcov(&twice, "/repo")["crates/b/src/lib.rs"];
        assert_eq!(b.lines.get(&10), Some(&1));
        assert_eq!(b.lines.len(), 2);
    }

    #[test]
    fn a_diff_gives_the_new_sides_lines() {
        let changed = parse_diff(DIFF);
        assert_eq!(
            changed["crates/a/src/lib.rs"]
                .iter()
                .copied()
                .collect::<Vec<_>>(),
            vec![2, 3, 4, 11]
        );
        assert!(!changed.contains_key("gone.rs"));
    }

    #[test]
    fn ranges_join_runs() {
        assert_eq!(ranges(&[1, 2, 3, 5, 7, 8]), "1-3, 5, 7-8");
        assert_eq!(ranges(&[]), "");
    }

    #[test]
    fn the_comment_counts_changed_lines_the_tests_measure() {
        let files = parse_lcov(LCOV, "/repo");
        let md = render(&files, &parse_diff(DIFF), "abc1234", Some("https://run"));
        assert!(md.starts_with(MARKER));
        assert!(md.contains("**60.00%** of the workspace's lines"), "{md}");
        // Lines 2, 3 and 4 measured (11 isn't), 3 of them run: 1 of 3.
        assert!(md.contains("(1 of 3)"), "{md}");
        assert!(
            md.contains("| `crates/a/src/lib.rs` | 1 / 3 | 50.0% | 2, 4 |"),
            "{md}"
        );
        assert!(md.contains("abc1234") && md.contains("https://run"));
    }

    #[test]
    fn no_measured_changes_say_so() {
        let files = parse_lcov(LCOV, "/repo");
        let md = render(&files, &BTreeMap::new(), "abc", None);
        assert!(md.contains("changes no lines the tests measure"));
    }
}
