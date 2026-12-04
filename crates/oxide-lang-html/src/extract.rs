//! Refactor ▸ Extract Include File… (S25, IntelliJ's): the selected HTML
//! (whole elements and text) moved into a file of its own, and a server
//! side include of it put in its place (`<!--#include virtual="…" -->`);
//! the same fragment elsewhere in the page replaced too, if asked.

use std::path::{Path, PathBuf};

use oxide_ui::kit::Action;
use oxide_workbench::language::{CommandCx, CommandEdit, FilesAnswer, FormField};

pub const EXTRACT_INCLUDE: Action = Action::new("html.extractInclude");

/// The form: the new file's name and folder, and the duplicates.
pub fn fields(cx: &CommandCx) -> Vec<FormField> {
    let dir = cx
        .path
        .parent()
        .map(|d| {
            d.strip_prefix(cx.root)
                .unwrap_or(d)
                .to_string_lossy()
                .into_owned()
        })
        .unwrap_or_default();
    vec![
        FormField {
            label: "File name",
            value: String::new(),
            toggle: false,
        },
        FormField {
            label: "Directory",
            value: dir,
            toggle: false,
        },
        FormField {
            label: "Replace other occurrences in this file",
            value: "true".into(),
            toggle: true,
        },
    ]
}

/// Whether the selection can be extracted.
pub fn applies(cx: &CommandCx) -> bool {
    fragment(cx.text, cx.selection.clone()).is_ok()
}

/// The selection, trimmed, if it's whole elements: its range.
fn fragment(text: &str, sel: std::ops::Range<usize>) -> Result<std::ops::Range<usize>, String> {
    let s = text.get(sel.clone()).unwrap_or("");
    let lead = s.len() - s.trim_start().len();
    let r = sel.start + lead..sel.start + s.trim_end().len();
    if r.is_empty() {
        return Err("Select the HTML to extract".into());
    }
    balanced(&text[r.clone()])?;
    Ok(r)
}

/// HTML's elements that have no end tag.
const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track",
    "wbr",
];

/// Every tag opened in `s` closed in it, in order.
fn balanced(s: &str) -> Result<(), String> {
    let mut open: Vec<String> = Vec::new();
    let mut rest = s;
    while let Some(lt) = rest.find('<') {
        let after = &rest[lt + 1..];
        if let Some(c) = after.strip_prefix("!--") {
            let end = c.find("-->").ok_or("The selection cuts a comment")?;
            rest = &c[end + 3..];
            continue;
        }
        let gt = after.find('>').ok_or("The selection cuts a tag")?;
        let tag = &after[..gt];
        rest = &after[gt + 1..];
        if tag.starts_with('!') || tag.starts_with('?') {
            continue;
        }
        let closing = tag.starts_with('/');
        let name: String = tag
            .trim_start_matches('/')
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
            .collect::<String>()
            .to_ascii_lowercase();
        if name.is_empty() {
            continue;
        }
        if closing {
            match open.pop() {
                Some(o) if o == name => {}
                _ => return Err(format!("The selection isn't whole elements (</{name}>)")),
            }
        } else if !tag.ends_with('/') && !VOID.contains(&name.as_str()) {
            open.push(name.clone());
            // A script's or style's text isn't HTML.
            if name == "script" || name == "style" {
                let close = format!("</{name}");
                let at = rest
                    .to_ascii_lowercase()
                    .find(&close)
                    .ok_or("The selection isn't whole elements")?;
                rest = &rest[at..];
            }
        }
    }
    match open.last() {
        Some(o) => Err(format!(
            "The selection isn't whole elements (<{o}> isn't closed)"
        )),
        None => Ok(()),
    }
}

/// The extraction: the include in the fragment's place (and its
/// duplicates'), and the new file.
pub fn extract(cx: &CommandCx, v: &[String]) -> FilesAnswer {
    let r = fragment(cx.text, cx.selection.clone())?;
    let get = |i: usize| v.get(i).map(|s| s.trim().to_string()).unwrap_or_default();
    let mut name = get(0);
    if name.is_empty() {
        return Err("Give the file a name".into());
    }
    if Path::new(&name).extension().is_none() {
        name.push_str(".html");
    }
    let dir = get(1);
    let folder = if Path::new(&dir).is_absolute() {
        PathBuf::from(&dir)
    } else {
        cx.root.join(&dir)
    };
    let file = folder.join(&name);
    let others = get(2) == "true";
    let fragment = &cx.text[r.clone()];
    let link = oxide_workbench::language::relative_link(cx.path, &file);
    let include = format!("<!--#include virtual=\"{link}\" -->");
    // The fragment's other places (whole, not inside the selection).
    let mut ranges = vec![r.clone()];
    if others {
        let mut from = 0;
        while let Some(i) = cx.text[from..].find(fragment) {
            let at = from + i;
            if at != r.start {
                ranges.push(at..at + fragment.len());
            }
            from = at + fragment.len();
        }
    }
    ranges.sort_by_key(|r| r.start);
    let edits: Vec<_> = ranges
        .iter()
        .map(|r| (r.clone(), include.clone()))
        .collect();
    // The caret after the selection's include, in the new text.
    let shift: isize = ranges
        .iter()
        .take_while(|x| x.start < r.start)
        .map(|x| include.len() as isize - x.len() as isize)
        .sum();
    let end = (r.start as isize + shift) as usize + include.len();
    let mut body = dedent(fragment);
    body.push('\n');
    Ok((
        CommandEdit {
            edits,
            selections: std::iter::once(end..end).collect(),
        },
        vec![oxide_workbench::language::NewFile::text(file, body)],
    ))
}

/// The fragment with its lines' common indent taken off (its first line
/// started at the selection).
fn dedent(s: &str) -> String {
    let lines: Vec<&str> = s.lines().collect();
    let indent = lines
        .iter()
        .skip(1)
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.len() - l.trim_start().len())
        .min()
        .unwrap_or(0);
    lines
        .iter()
        .enumerate()
        .map(|(i, l)| {
            if i == 0 || l.len() < indent {
                l.trim_end().to_string()
            } else {
                l[indent..].trim_end().to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_whole_elements() {
        let page = "<body>\n  <nav>\n    <a href=\"/\">Home</a>\n  </nav>\n  <main>x</main>\n  <nav>\n    <a href=\"/\">Home</a>\n  </nav>\n</body>\n";
        let start = page.find("<nav>").unwrap();
        let end = page.find("</nav>").unwrap() + 6;
        let settings = oxide_workbench::settings::Settings::default();
        let root = Path::new("/p");
        let cx = CommandCx {
            path: Path::new("/p/site/index.html"),
            root,
            text: page,
            selection: start..end,
            clipboard: None,
            settings: &settings,
        };
        assert!(applies(&cx));
        assert_eq!(fields(&cx)[1].value, "site");
        let (edit, files) =
            extract(&cx, &["nav".into(), "site/parts".into(), "true".into()]).unwrap();
        assert_eq!(files[0].path, Path::new("/p/site/parts/nav.html"));
        assert_eq!(files[0].bytes, b"<nav>\n  <a href=\"/\">Home</a>\n</nav>\n");
        let inc = "<!--#include virtual=\"parts/nav.html\" -->";
        assert_eq!(edit.edits.len(), 2, "the duplicate too");
        assert!(edit.edits.iter().all(|(_, t)| t == inc));
        assert_eq!(edit.selections, vec![start + inc.len()..start + inc.len()]);
        // Only this one.
        let (edit, _) = extract(&cx, &["nav.html".into(), "site".into(), "false".into()]).unwrap();
        assert_eq!(edit.edits.len(), 1);
        // Half an element, or nothing: not.
        let at = |selection| CommandCx {
            path: Path::new("/p/site/index.html"),
            root,
            text: page,
            selection,
            clipboard: None,
            settings: &settings,
        };
        assert!(!applies(&at(start..start + 12)));
        let none = at(start..start);
        assert_eq!(
            extract(&none, &[]).unwrap_err(),
            "Select the HTML to extract"
        );
        assert!(balanced("<p>a<br>b</p><img src=x><script>if (a < b) {}</script>").is_ok());
        assert!(balanced("<p><b>x</p></b>").is_err());
    }
}
