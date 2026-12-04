//! Style sheets' refactorings (S25, IntelliJ's), in ⌥⏎:
//!
//! - **Introduce Variable**: a declaration's value (or the selected part
//!   of it) made a variable: a custom property in `:root` used through
//!   `var(--name)` in CSS, `$name` in SCSS, `@name` in LESS, declared at
//!   the top; named after the property (numbered if taken).
//! - **Inline Variable**: a variable's uses replaced by its value, its
//!   declaration removed.

use std::ops::Range;
use std::path::Path;

use oxide_workbench::language::{Intention, IntentionInfo};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Dialect {
    Css,
    Scss,
    Less,
}

fn dialect(path: &Path) -> Option<Dialect> {
    match path.extension()?.to_str()? {
        "css" => Some(Dialect::Css),
        "scss" => Some(Dialect::Scss),
        "less" => Some(Dialect::Less),
        _ => None,
    }
}

/// The declaration on the caret's line: its property and its value's
/// range (before `;`, `!important` or a comment).
fn declaration_at(text: &str, at: usize) -> Option<(String, Range<usize>)> {
    let line_start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let line_end = text[at..].find('\n').map_or(text.len(), |i| at + i);
    let line = &text[line_start..line_end];
    // The declaration the caret is in, on a line of several (`.b { a: 1; }`).
    let caret = at - line_start;
    let decl_start = line[..caret].rfind(['{', ';']).map_or(0, |i| i + 1);
    let colon = decl_start + line[decl_start..].find(':')?;
    let prop = line[decl_start..colon].trim();
    if prop.is_empty()
        || !prop.chars().all(|c| c.is_alphanumeric() || c == '-')
        || prop.starts_with("--")
    {
        return None;
    }
    let mut v_end = line[colon..]
        .find([';', '}'])
        .map_or(line.len(), |i| colon + i);
    if let Some(i) = line[..v_end].find("!important") {
        v_end = i;
    }
    let raw = &line[colon + 1..v_end];
    let lead = raw.len() - raw.trim_start().len();
    let start = line_start + colon + 1 + lead;
    let end = line_start + colon + 1 + raw.trim_end().len();
    (start < end && start <= at.max(start) && at <= line_end)
        .then(|| (prop.to_string(), start..end))
}

fn declared(text: &str, d: Dialect, name: &str) -> bool {
    let decl = match d {
        Dialect::Css => format!("--{name}:"),
        Dialect::Scss => format!("${name}:"),
        Dialect::Less => format!("@{name}:"),
    };
    text.contains(&decl)
}

/// Where declarations go at the top: after `@charset`, `@use`,
/// `@import` and `@forward` lines.
fn top(text: &str) -> usize {
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let t = line.trim_start();
        if t.starts_with("@charset")
            || t.starts_with("@use")
            || t.starts_with("@import")
            || t.starts_with("@forward")
        {
            at += line.len();
        } else if t.trim().is_empty() && at > 0 {
            at += line.len();
        } else {
            break;
        }
    }
    at
}

fn introduce(path: &Path, text: &str, sel: Range<usize>) -> Option<Intention> {
    let d = dialect(path)?;
    let (prop, value) = declaration_at(text, sel.start)?;
    let range = if sel.start < sel.end && value.start <= sel.start && sel.end <= value.end {
        sel
    } else {
        value
    };
    let v = text[range.clone()].trim().to_string();
    if v.is_empty() || v.starts_with("var(") || v.starts_with('$') || v.starts_with('@') {
        return None;
    }
    let mut name = prop.clone();
    let mut n = 2;
    while declared(text, d, &name) {
        name = format!("{prop}-{n}");
        n += 1;
    }
    let mut edits = Vec::new();
    let usage = match d {
        Dialect::Css => {
            match text
                .find(":root")
                .and_then(|r| text[r..].find('{').map(|b| r + b + 1))
            {
                Some(after) => edits.push((after..after, format!("\n  --{name}: {v};"))),
                None => {
                    let at = top(text);
                    edits.push((at..at, format!(":root {{\n  --{name}: {v};\n}}\n\n")));
                }
            }
            format!("var(--{name})")
        }
        Dialect::Scss => {
            let at = top(text);
            edits.push((at..at, format!("${name}: {v};\n")));
            format!("${name}")
        }
        Dialect::Less => {
            let at = top(text);
            edits.push((at..at, format!("@{name}: {v};\n")));
            format!("@{name}")
        }
    };
    edits.push((range, usage));
    edits.sort_by_key(|(r, _)| r.start);
    Some(Intention {
        id: "css-introduce-variable",
        title: format!("Introduce variable for '{v}'"),
        edits,
        caret: None,
    })
}

/// The variable at the caret: its name (without its sigil), and the
/// sigil's dialect.
fn variable_at(text: &str, at: usize, d: Dialect) -> Option<String> {
    let is_name = |c: char| c.is_alphanumeric() || c == '-' || c == '_';
    let start = text[..at].rfind(|c: char| !is_name(c)).map_or(0, |i| i + 1);
    let end = text[at..]
        .find(|c: char| !is_name(c))
        .map_or(text.len(), |i| at + i);
    let word = &text[start..end];
    match d {
        Dialect::Css => word.strip_prefix("--").map(str::to_string),
        Dialect::Scss => {
            (start > 0 && text.as_bytes()[start - 1] == b'$').then(|| word.to_string())
        }
        Dialect::Less => {
            (start > 0 && text.as_bytes()[start - 1] == b'@').then(|| word.to_string())
        }
    }
    .filter(|w| !w.is_empty())
}

fn inline(path: &Path, text: &str, sel: Range<usize>) -> Option<Intention> {
    let d = dialect(path)?;
    let name = variable_at(text, sel.start, d)?;
    let (decl, uses): (String, Vec<String>) = match d {
        Dialect::Css => (format!("--{name}:"), vec![format!("var(--{name})")]),
        Dialect::Scss => (format!("${name}:"), vec![format!("${name}")]),
        Dialect::Less => (format!("@{name}:"), vec![format!("@{name}")]),
    };
    let at = text.find(&decl)?;
    let after = at + decl.len();
    let end = text[after..].find(';').map(|i| after + i)?;
    let value = text[after..end].trim().to_string();
    // The declaration's whole line (a lone one), else just it.
    let line_start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let line_end = text[end..].find('\n').map_or(text.len(), |i| end + i + 1);
    let lone = text[line_start..at].trim().is_empty() && text[end + 1..line_end].trim().is_empty();
    let decl_range = if lone {
        line_start..line_end
    } else {
        at..end + 1
    };
    let mut edits = vec![(decl_range.clone(), String::new())];
    for u in &uses {
        let mut from = 0;
        while let Some(i) = text[from..].find(u.as_str()) {
            let s = from + i;
            let e = s + u.len();
            // Whole names only, and not the declaration itself.
            let next = text[e..].chars().next();
            let whole = !next.is_some_and(|c| c.is_alphanumeric() || c == '-' || c == '_');
            if whole && !(decl_range.start <= s && s < decl_range.end) {
                edits.push((s..e, value.clone()));
            }
            from = e;
        }
    }
    if edits.len() < 2 {
        return None;
    }
    edits.sort_by_key(|(r, _)| r.start);
    Some(Intention {
        id: "css-inline-variable",
        title: format!("Inline variable '{}'", &uses[0]),
        edits,
        caret: None,
    })
}

/// The intentions at the selection.
pub fn find(path: &Path, text: &str, sel: Range<usize>) -> Vec<Intention> {
    introduce(path, text, sel.clone())
        .into_iter()
        .chain(inline(path, text, sel))
        .collect()
}

pub fn catalogue() -> Vec<IntentionInfo> {
    let info =
        |id: &str, title: &str, description: &str, before: &str, after: &str| IntentionInfo {
            id: id.into(),
            title: title.into(),
            description: description.into(),
            before: before.into(),
            after: after.into(),
            language: "CSS".into(),
        };
    vec![
        info(
            "css-introduce-variable",
            "Introduce variable",
            "Makes a declaration's value a variable: a custom property in :root in CSS, $name in SCSS, @name in LESS.",
            ".a {\n  color: #336699;\n}",
            ":root {\n  --color: #336699;\n}\n\n.a {\n  color: var(--color);\n}",
        ),
        info(
            "css-inline-variable",
            "Inline variable",
            "Puts a variable's value in place of each of its uses, and removes its declaration.",
            "$gap: 8px;\n.a { margin: $gap; }",
            ".a { margin: 8px; }",
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(text: &str, i: &Intention) -> String {
        let mut out = text.to_string();
        for (r, t) in i.edits.iter().rev() {
            out.replace_range(r.clone(), t);
        }
        out
    }

    #[test]
    fn introduce_and_inline() {
        let css = ".a {\n  color: #336699;\n}\n";
        let at = css.find("#3").unwrap() + 2;
        let is = find(Path::new("a.css"), css, at..at);
        assert_eq!(is[0].id, "css-introduce-variable");
        let out = apply(css, &is[0]);
        assert_eq!(
            out,
            ":root {\n  --color: #336699;\n}\n\n.a {\n  color: var(--color);\n}\n"
        );
        // Inlined back.
        let at = out.find("var(--color)").unwrap() + 7;
        let back = find(Path::new("a.css"), &out, at..at);
        let i = back.iter().find(|i| i.id == "css-inline-variable").unwrap();
        assert_eq!(apply(&out, i), ":root {\n}\n\n.a {\n  color: #336699;\n}\n");
        // An existing :root, a name taken.
        let css2 = ":root {\n  --color: red;\n}\n.b { color: blue; }\n";
        let at = css2.find("blue").unwrap();
        let out2 = apply(css2, &find(Path::new("a.css"), css2, at..at)[0]);
        assert!(
            out2.contains("--color-2: blue;") && out2.contains("color: var(--color-2)"),
            "{out2}"
        );
        // SCSS and LESS.
        let scss = "@use 'x';\n.a {\n  margin: 8px 4px !important;\n}\n";
        let at = scss.find("8px").unwrap();
        let out3 = apply(scss, &find(Path::new("a.scss"), scss, at..at)[0]);
        assert_eq!(
            out3,
            "@use 'x';\n$margin: 8px 4px;\n.a {\n  margin: $margin !important;\n}\n"
        );
        let at = out3.rfind("$margin").unwrap() + 2;
        let i = find(Path::new("a.scss"), &out3, at..at)
            .into_iter()
            .find(|i| i.id == "css-inline-variable")
            .unwrap();
        assert_eq!(
            apply(&out3, &i),
            "@use 'x';\n.a {\n  margin: 8px 4px !important;\n}\n"
        );
        let less = ".a { width: 10px; }\n";
        let at = less.find("10").unwrap();
        assert!(
            apply(less, &find(Path::new("a.less"), less, at..at)[0]).starts_with("@width: 10px;\n")
        );
        // Not on a selector.
        assert!(find(Path::new("a.css"), css, 1..1).is_empty());
    }
}

/// The ruleset around byte `at`: from its selector's line to its `}`
/// (nested braces counted), and its text.
pub fn ruleset_at(text: &str, at: usize) -> Option<Range<usize>> {
    let b = text.as_bytes();
    // The innermost `{` open at the caret (or on the caret's line).
    let line_end = text[at..].find('\n').map_or(text.len(), |i| at + i);
    let mut depth = 0i32;
    let mut open = None;
    let mut i = line_end.min(text.len());
    while i > 0 {
        i -= 1;
        match b[i] {
            b'}' if i < at => depth += 1,
            b'{' => {
                if depth == 0 {
                    open = Some(i);
                    break;
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    let open = open?;
    let start = text[..open].rfind(['}', ';', '\n']).map_or(0, |j| j + 1);
    let start = start + (text[start..open].len() - text[start..open].trim_start().len());
    let mut depth = 0;
    let mut end = None;
    for (k, c) in text[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    end = Some(open + k + 1);
                    break;
                }
            }
            _ => {}
        }
    }
    let end = end?;
    // Its line's break too, when it's on lines of its own.
    let end = if text[end..].starts_with('\n') {
        end + 1
    } else {
        end
    };
    Some(start..end)
}

pub mod commands {
    use std::path::Path;

    use oxide_workbench::language::{
        CommandCx, CommandEdit, CommandMenu, CommandRun, CommandsContribution, EditorCommand,
        FilesAnswer, FormField, NewFile,
    };

    fn fields(cx: &CommandCx) -> Vec<FormField> {
        let ext = cx
            .path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("css");
        let to = cx.path.with_file_name(format!("moved.{ext}"));
        vec![FormField {
            label: "To file",
            value: to
                .strip_prefix(cx.root)
                .unwrap_or(&to)
                .display()
                .to_string(),
            toggle: false,
        }]
    }

    fn run(cx: &CommandCx, v: &[String]) -> FilesAnswer {
        let r = super::ruleset_at(cx.text, cx.selection.start)
            .ok_or("Put the caret in the ruleset to move")?;
        let typed = v.first().map(|s| s.trim()).unwrap_or("");
        if typed.is_empty() {
            return Err("Give the file to move it to".into());
        }
        let p = Path::new(typed);
        let to = if p.is_absolute() {
            p.to_path_buf()
        } else {
            cx.root.join(p)
        };
        if to == cx.path {
            return Err("That's this file".into());
        }
        let mut target = std::fs::read_to_string(&to).unwrap_or_default();
        if !target.is_empty() && !target.ends_with('\n') {
            target.push('\n');
        }
        if !target.is_empty() {
            target.push('\n');
        }
        let rule = cx.text[r.clone()].trim_end();
        target.push_str(rule);
        target.push('\n');
        Ok((
            CommandEdit {
                edits: vec![(r, String::new())],
                selections: Vec::new(),
            },
            vec![NewFile {
                path: to,
                bytes: target.into_bytes(),
                replace: true,
            }],
        ))
    }

    pub fn contribution() -> CommandsContribution {
        CommandsContribution {
            extensions: vec!["css", "scss", "less"],
            commands: vec![EditorCommand {
                action: oxide_ui::kit::Action::new("css.moveRuleset"),
                title: "Move Ruleset to File…",
                keys: None,
                icon: None,
                toolbar: None,
                insert: false,
                run: CommandRun::FormFiles("Move Ruleset", fields, run),
                applies: Some(|cx| super::ruleset_at(cx.text, cx.selection.start).is_some()),
                menu: CommandMenu::Refactor,
            }],
            hide_toolbar: None,
        }
    }
}

#[cfg(test)]
mod move_tests {
    use super::*;

    #[test]
    fn rulesets_found() {
        let t = ".a {\n  color: red;\n}\n@media (x) {\n  .b { margin: 0; }\n}\n";
        let at = t.find("red").unwrap();
        assert_eq!(&t[ruleset_at(t, at).unwrap()], ".a {\n  color: red;\n}\n");
        let at = t.find("margin").unwrap();
        assert_eq!(&t[ruleset_at(t, at).unwrap()], ".b { margin: 0; }\n");
        let at = t.find("@media").unwrap() + 2;
        assert_eq!(
            &t[ruleset_at(t, at).unwrap()],
            "@media (x) {\n  .b { margin: 0; }\n}\n"
        );
    }
}
