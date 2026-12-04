//! Move HTTP Requests (S26, IntelliJ's refactoring): the requests the
//! selection touches (or the one at the caret) moved to another request
//! file, new or there already (added at its end), with the in-place
//! variables they use copied when the other file doesn't define them.

use std::path::{Path, PathBuf};

use oxide_workbench::language::{CommandCx, CommandEdit, FilesAnswer, FormField, NewFile};

use crate::client::parse::{HttpFile, parse};
use crate::client::vars::Resolver;

/// The requests to move: the indices of those the selection's lines
/// touch.
pub fn chosen(file: &HttpFile, text: &str, sel: &std::ops::Range<usize>) -> Vec<usize> {
    let line = |b: usize| text[..b.min(text.len())].matches('\n').count();
    let (a, b) = (line(sel.start), line(sel.end.max(sel.start)));
    file.requests
        .iter()
        .filter(|r| r.start_line <= b && a < r.end_line.max(r.start_line + 1))
        .map(|r| r.index)
        .collect()
}

/// A request's lines to move: its section, but for the first request
/// only from its leading comments (the file's variables stay).
fn section(file: &HttpFile, lines: &[&str], i: usize) -> std::ops::Range<usize> {
    let r = &file.requests[i];
    let end = r.end_line.min(lines.len());
    if lines
        .get(r.start_line)
        .is_some_and(|l| l.trim_start().starts_with("###"))
    {
        return r.start_line..end;
    }
    let mut s = r.method_line.min(end);
    while s > r.start_line {
        let t = lines[s - 1].trim_start();
        if t.starts_with('#') || t.starts_with("//") {
            s -= 1;
        } else {
            break;
        }
    }
    s..end
}

fn byte_of_line(text: &str, line: usize) -> usize {
    if line == 0 {
        return 0;
    }
    text.match_indices('\n')
        .nth(line - 1)
        .map_or(text.len(), |(i, _)| i + 1)
}

pub fn fields(cx: &CommandCx) -> Vec<FormField> {
    let stem = cx
        .path
        .file_stem()
        .map_or("requests".into(), |s| s.to_string_lossy().into_owned());
    vec![FormField {
        label: "To file",
        value: format!("{stem}-moved.http"),
        toggle: false,
    }]
}

/// Where the answer's file goes: beside this one unless absolute.
fn target(cx: &CommandCx, name: &str) -> PathBuf {
    let p = Path::new(name.trim());
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        cx.path.parent().unwrap_or(cx.root).join(p)
    }
}

pub fn run(cx: &CommandCx, values: &[String]) -> FilesAnswer {
    let name = values.first().map(|s| s.trim()).unwrap_or("");
    if name.is_empty() {
        return Err("Name the file to move the requests to".into());
    }
    let to = target(cx, name);
    if !matches!(
        to.extension().and_then(|e| e.to_str()),
        Some("http" | "rest")
    ) {
        return Err("Move them to a request file (.http or .rest)".into());
    }
    if to == cx.path {
        return Err("That's this file".into());
    }
    let existing = std::fs::read_to_string(&to).ok();
    let (edit, text) = moved(cx.text, &cx.selection, existing.as_deref())?;
    let file = NewFile {
        replace: existing.is_some(),
        ..NewFile::text(to, text)
    };
    Ok((edit, vec![file]))
}

/// The edit to this file and the other file's text after the move.
pub fn moved(
    text: &str,
    sel: &std::ops::Range<usize>,
    other: Option<&str>,
) -> Result<(CommandEdit, String), String> {
    let file = parse(text);
    let picked = chosen(&file, text, sel);
    if picked.is_empty() {
        return Err("Put the caret in a request, or select the requests to move".into());
    }
    let lines: Vec<&str> = text.split('\n').collect();
    let ranges: Vec<std::ops::Range<usize>> =
        picked.iter().map(|&i| section(&file, &lines, i)).collect();
    // The moved text, each request after a `###`.
    let mut moved = String::new();
    for r in &ranges {
        let mut chunk = lines[r.clone()].join("\n");
        chunk = chunk.trim_end().to_string();
        if !chunk.trim_start().starts_with("###") {
            chunk = format!("###\n{chunk}");
        }
        moved.push_str(&chunk);
        moved.push_str("\n\n");
    }
    // In-place variables they use that the other file lacks.
    let other_file = parse(other.unwrap_or(""));
    let mut wanted: Vec<String> = Resolver::names_in(&moved);
    let mut vars = String::new();
    let mut k = 0;
    while k < wanted.len() {
        let n = wanted[k].clone();
        k += 1;
        if other_file.vars.iter().any(|v| v.name == n) {
            continue;
        }
        if let Some(v) = file.vars.iter().rev().find(|v| v.name == n) {
            vars.push_str(&format!("@{} = {}\n", v.name, v.value));
            // Variables its value uses, too.
            for m in Resolver::names_in(&v.value) {
                if !wanted.contains(&m) {
                    wanted.push(m);
                }
            }
        }
    }
    let new_other = match other {
        Some(o) if !o.trim().is_empty() => {
            let head = if vars.is_empty() {
                String::new()
            } else {
                format!("{vars}\n")
            };
            format!("{head}{}\n\n{}", o.trim_end(), moved.trim_end()) + "\n"
        }
        _ => {
            let head = if vars.is_empty() {
                String::new()
            } else {
                format!("{vars}\n")
            };
            format!("{head}{}\n", moved.trim_end())
        }
    };
    // This file without them (whole lines).
    let mut edits = Vec::new();
    for r in &ranges {
        let s = byte_of_line(text, r.start);
        let e = byte_of_line(text, r.end);
        edits.push((s..e, String::new()));
    }
    Ok((
        CommandEdit {
            edits,
            selections: Vec::new(),
        },
        new_other,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "@host = http://x\n@api = {{host}}/api\n\n### One\nGET {{api}}/1\n\n### Two\nGET {{host}}/2\n\n### Three\nGET http://y/3\n";

    fn apply(text: &str, e: &CommandEdit) -> String {
        let mut out = text.to_string();
        let mut edits = e.edits.clone();
        edits.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
        for (r, t) in edits {
            out.replace_range(r, &t);
        }
        out
    }

    #[test]
    fn moves_the_request_at_the_caret_with_its_variables() {
        let at = TEXT.find("GET {{api}}").unwrap();
        let (edit, other) = moved(TEXT, &(at..at), None).unwrap();
        assert_eq!(
            other,
            "@api = {{host}}/api\n@host = http://x\n\n### One\nGET {{api}}/1\n"
        );
        assert_eq!(
            apply(TEXT, &edit),
            "@host = http://x\n@api = {{host}}/api\n\n### Two\nGET {{host}}/2\n\n### Three\nGET http://y/3\n"
        );
    }

    #[test]
    fn moves_selected_requests_to_the_end_of_another() {
        let a = TEXT.find("GET {{host}}/2").unwrap();
        let b = TEXT.find("http://y").unwrap();
        let (edit, other) = moved(
            TEXT,
            &(a..b),
            Some("@host = http://z\n\n### Old\nGET {{host}}\n"),
        )
        .unwrap();
        assert_eq!(
            other,
            "@host = http://z\n\n### Old\nGET {{host}}\n\n### Two\nGET {{host}}/2\n\n### Three\nGET http://y/3\n"
        );
        assert!(!apply(TEXT, &edit).contains("### Two"));
        assert!(apply(TEXT, &edit).contains("### One"));
    }

    #[test]
    fn a_first_request_without_a_separator() {
        let text = "@h = 1\n# Get it\nGET http://x/{{h}}\n";
        let at = text.find("GET").unwrap();
        let (edit, other) = moved(text, &(at..at), None).unwrap();
        assert_eq!(other, "@h = 1\n\n###\n# Get it\nGET http://x/{{h}}\n");
        assert_eq!(apply(text, &edit), "@h = 1\n");
    }
}
