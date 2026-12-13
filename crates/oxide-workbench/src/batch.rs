//! OxIDE from the command line without a window (S21), as IntelliJ's
//! `format` and `inspect`:
//!
//! - **`oxide format [-r] [-m *.rs,*.toml] PATH…`**: each file reformatted
//!   as Code ▸ Reformat Code does (its language server or formatter, the
//!   project's settings) and saved; a folder's files with `-r`, those
//!   matching `-m`'s patterns if given. Each file's outcome is printed.
//! - **`oxide inspect PROJECT OUTPUT [-d FOLDER]`**: Inspect Code over the
//!   project (or a folder in it) with its default inspection profile, the
//!   problems written to `OUTPUT/inspections.json`, a summary printed.
//!   A run that didn't inspect everything (a check failed, files not
//!   inspected in time) says so in the file (`complete`, `incomplete`)
//!   and on stderr, and exits with status 1 (2: the file can't be
//!   written).
//!   Code ▸ View Offline Inspection Results… reads the file back.
//! - **`oxide docs export FILE`** (D-1044): the documentation as the
//!   Documentation window shows it on a fresh install (the default keys,
//!   no plugins), its placeholders filled, written as JSON
//!   ([`crate::docs::Docs::to_json`]) for OxIDE's website; the pages'
//!   screenshots into `IMAGES` (`screenshots/` beside FILE) as
//!   `NAME.light.png` and `NAME.dark.png` (D-1045).
//!
//! The app runs the project's window headless and hands it the command;
//! [`Batch`] drives it here, through the IDE's own tools, then ends the
//! process with its status.

use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;

use serde_json::{Value, json};

/// A command running.
pub enum Batch {
    Format {
        /// Files still to do; the one being done and its answer's channel.
        queue: Vec<PathBuf>,
        current: Option<(PathBuf, Receiver<Value>)>,
        failed: usize,
        done: usize,
    },
    Inspect {
        output: PathBuf,
        started: bool,
    },
    Docs {
        output: PathBuf,
        /// Where the screenshots go (D-1045).
        images: PathBuf,
        /// Frames since the docs were first built.
        frames: u32,
    },
}

/// What `{{oxide}}` says in exported docs: the installed app's binary.
pub const DOCS_EXE: &str = "/Applications/OxIDE.app/Contents/MacOS/oxide";

/// Frames `oxide docs export` waits after the docs are first built, for
/// actions registered later (tool windows', profiles').
pub const DOCS_SETTLE_FRAMES: u32 = 3;

/// `format`'s arguments: the files to reformat.
pub fn format_files(args: &[String]) -> Result<Vec<PathBuf>, String> {
    let mut recursive = false;
    let mut masks: Vec<String> = Vec::new();
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-r" | "-R" => recursive = true,
            "-m" | "-mask" => {
                if let Some(m) = it.next() {
                    masks.extend(m.split(',').map(|m| m.trim().to_string()));
                }
            }
            _ => paths.push(PathBuf::from(a)),
        }
    }
    if paths.is_empty() {
        return Err("usage: oxide format [-r] [-m *.rs,*.toml] PATH…".into());
    }
    let matches = |p: &Path| {
        masks.is_empty()
            || p.file_name().is_some_and(|n| {
                let n = n.to_string_lossy();
                masks.iter().any(|m| crate::editorconfig::glob_match(m, &n))
            })
    };
    let mut out = Vec::new();
    for p in paths {
        if p.is_dir() {
            if !recursive {
                return Err(format!("{} is a folder: add -r", p.display()));
            }
            for rel in oxide_index::walk(&p, &[]) {
                let f = p.join(rel);
                if matches(&f) {
                    out.push(f);
                }
            }
        } else if p.is_file() {
            out.push(p);
        } else {
            return Err(format!("{}: no such file", p.display()));
        }
    }
    out.sort();
    out.dedup();
    Ok(out)
}

/// Inspect Code's problems as `inspections.json` writes them: each with
/// its file (from the project), place, level, inspection and message.
pub fn results_json(root: &Path, r: &crate::inspect_code::InspectionResults) -> Value {
    let items: Vec<Value> = r
        .items
        .iter()
        .map(|i| {
            let d = &i.diagnostic;
            json!({
                "file": i.path.strip_prefix(root).unwrap_or(&i.path).to_string_lossy(),
                "line": d.range.start.line + 1,
                "column": d.range.start.character + 1,
                "endLine": d.range.end.line + 1,
                "endColumn": d.range.end.character + 1,
                "level": i.level,
                "inspection": i.id,
                "title": i.title,
                "group": i.group,
                "message": d.message,
                "source": d.source,
            })
        })
        .collect();
    let mut v = json!({
        "title": r.title,
        "complete": r.incomplete.is_none(),
        "problems": items,
    });
    if let Some(why) = &r.incomplete {
        v["incomplete"] = json!(why);
    }
    v
}

/// `inspections.json` read back (View Offline Inspection Results).
pub fn results_from_json(
    root: &Path,
    v: &Value,
) -> Result<crate::inspect_code::InspectionResults, String> {
    let problems = v["problems"]
        .as_array()
        .ok_or("not OxIDE's inspection results: no problems list")?;
    let n = |x: &Value| x.as_u64().unwrap_or(1).saturating_sub(1) as u32;
    let items = problems
        .iter()
        .map(|p| {
            let level = p["level"].as_str().unwrap_or("Warning").to_string();
            let severity = match level.as_str() {
                "Error" => oxide_lsp::Severity::Error,
                "Weak Warning" | "Information" | "Typo" => oxide_lsp::Severity::Information,
                _ => oxide_lsp::Severity::Warning,
            };
            crate::problems::InspectionItem {
                path: root.join(p["file"].as_str().unwrap_or("")),
                id: p["inspection"].as_str().unwrap_or("other").to_string(),
                title: p["title"].as_str().unwrap_or("").to_string(),
                group: p["group"]
                    .as_array()
                    .map(|g| {
                        g.iter()
                            .filter_map(|s| s.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_else(|| vec!["Other".into()]),
                level,
                diagnostic: oxide_lsp::Diagnostic {
                    range: oxide_lsp::Range {
                        start: oxide_lsp::Position {
                            line: n(&p["line"]),
                            character: n(&p["column"]),
                        },
                        end: oxide_lsp::Position {
                            line: n(&p["endLine"]),
                            character: n(&p["endColumn"]),
                        },
                    },
                    severity,
                    message: p["message"].as_str().unwrap_or("").to_string(),
                    code: None,
                    source: p["source"].as_str().map(String::from),
                    data: None,
                    unnecessary: false,
                    deprecated: false,
                    href: None,
                    related: Vec::new(),
                },
                excluded: false,
            }
        })
        .collect();
    Ok(crate::inspect_code::InspectionResults {
        title: format!("{} (offline)", v["title"].as_str().unwrap_or("Inspection")),
        items,
        incomplete: v["incomplete"].as_str().map(String::from),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_takes_files_folders_and_masks() {
        let dir = std::env::temp_dir().join(format!("oxide-batch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        for f in ["src/a.rs", "src/b.toml", "src/c.md"] {
            std::fs::write(dir.join(f), "x").unwrap();
        }
        let s = |p: &Path| p.to_string_lossy().into_owned();
        assert!(format_files(&[s(&dir)]).unwrap_err().contains("-r"));
        let all = format_files(&["-r".into(), s(&dir)]).unwrap();
        assert_eq!(all.len(), 3);
        let some =
            format_files(&["-r".into(), "-m".into(), "*.rs,*.toml".into(), s(&dir)]).unwrap();
        assert_eq!(some, [dir.join("src/a.rs"), dir.join("src/b.toml")]);
        assert!(format_files(&[]).is_err());
        assert!(format_files(&[s(&dir.join("nope.rs"))]).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn results_go_out_and_come_back() {
        let root = Path::new("/p");
        let r = crate::inspect_code::InspectionResults {
            title: "Project Default on Project 'p'".into(),
            items: vec![crate::problems::InspectionItem {
                path: root.join("src/a.rs"),
                id: "unused".into(),
                title: "Unused".into(),
                group: vec!["Rust".into()],
                level: "Warning".into(),
                diagnostic: oxide_lsp::Diagnostic {
                    range: oxide_lsp::Range {
                        start: oxide_lsp::Position {
                            line: 2,
                            character: 4,
                        },
                        end: oxide_lsp::Position {
                            line: 2,
                            character: 9,
                        },
                    },
                    severity: oxide_lsp::Severity::Warning,
                    message: "unused variable".into(),
                    code: None,
                    source: Some("rustc".into()),
                    data: None,
                    unnecessary: false,
                    deprecated: false,
                    href: None,
                    related: Vec::new(),
                },
                excluded: false,
            }],
            incomplete: None,
        };
        let v = results_json(root, &r);
        assert_eq!(v["complete"], true);
        assert_eq!(v["problems"][0]["file"], "src/a.rs");
        assert_eq!(v["problems"][0]["line"], 3);
        let back = results_from_json(root, &v).unwrap();
        assert_eq!(back.items[0].path, r.items[0].path);
        assert_eq!(back.items[0].diagnostic.range, r.items[0].diagnostic.range);
        assert_eq!(back.items[0].diagnostic.message, "unused variable");
        assert!(back.title.ends_with("(offline)"));
        assert!(results_from_json(root, &json!({})).is_err());
        // A run that didn't inspect everything says so, and why.
        let partial = crate::inspect_code::InspectionResults {
            incomplete: Some("checks failed on 1 file: plugin.p.t: trapped".into()),
            ..r.clone()
        };
        let v = results_json(root, &partial);
        assert_eq!(v["complete"], false);
        assert_eq!(
            v["incomplete"],
            "checks failed on 1 file: plugin.p.t: trapped"
        );
        assert_eq!(
            results_from_json(root, &v).unwrap().incomplete,
            partial.incomplete
        );
    }
}
