//! Postfix completion (S25, IntelliJ's): after an expression and a dot,
//! a template's key (`items.for`, `x.log`, `cond.if`) completes to code
//! around the expression; the expression's own text is taken away. A
//! language contributes its templates; the platform finds the expression
//! (a name, member accesses, calls and indexing with their brackets, a
//! string or a number) and indents the result as the line is.

use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::profile::SourceItem;

/// One template: its key, what it does, and the code it makes from the
/// expression (`$expr` where it goes; `$0` where the caret ends; `$1`…
/// stops), its lines `\n`-separated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PostfixTemplate {
    pub key: &'static str,
    pub description: &'static str,
    pub template: &'static str,
}

/// A language's templates, for files of `extensions`.
#[derive(Clone, Debug)]
pub struct PostfixContribution {
    pub extensions: Vec<&'static str>,
    pub templates: Vec<PostfixTemplate>,
}

/// On or off (Settings ▸ Editor ▸ General ▸ Postfix Completion).
pub const ENABLED: &str = "editor.postfix_completion";
/// Templates turned off, by key (`.log`, or `log`).
pub const DISABLED: &str = "editor.postfix_disabled";
static ON: AtomicBool = AtomicBool::new(true);
static OFF: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

pub fn set_enabled(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

/// The templates turned off.
pub fn set_disabled(keys: Vec<String>) {
    if let Ok(mut off) = OFF.lock() {
        *off = keys
            .into_iter()
            .map(|k| k.trim().trim_start_matches('.').to_string())
            .filter(|k| !k.is_empty())
            .collect();
    }
}

fn is_off(key: &str) -> bool {
    OFF.lock().is_ok_and(|off| off.iter().any(|k| k == key))
}

pub fn settings() -> Vec<crate::settings::SettingDef> {
    vec![crate::settings::SettingDef::bool(
        ENABLED,
        "Enable postfix completion",
        "Editor/General/Postfix Completion",
        true,
    )
    .help("After an expression and a dot, templates such as `.if`, `.for`, `.log` and `.return` complete to code around it."),
    crate::settings::SettingDef::list(
        DISABLED,
        "Templates turned off",
        "Editor/General/Postfix Completion",
        oxide_ui::kit::widgets::ListItems::Text,
    )
    .help("A template's key a row (`log`, `var`): it isn't offered.")]
}

/// The expression ending at byte `end` (just before a dot).
pub fn expression_before(text: &str, end: usize) -> Option<Range<usize>> {
    let b = text.as_bytes();
    let mut i = end;
    loop {
        if i == 0 {
            break;
        }
        let c = b[i - 1];
        match c {
            b')' | b']' | b'}' => {
                // Back over the bracketed part.
                let open = match c {
                    b')' => b'(',
                    b']' => b'[',
                    _ => b'{',
                };
                let mut depth = 0;
                let mut j = i;
                loop {
                    if j == 0 {
                        return None;
                    }
                    j -= 1;
                    if b[j] == c {
                        depth += 1;
                    } else if b[j] == open {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                }
                i = j;
                // What it's called or indexed on, before it.
                if i > 0
                    && (b[i - 1].is_ascii_alphanumeric()
                        || matches!(b[i - 1], b'_' | b'$' | b')' | b']'))
                {
                    continue;
                }
            }
            b'"' | b'\'' | b'`' => {
                let j = text[..i - 1].rfind(c as char)?;
                i = j;
            }
            c if c.is_ascii_alphanumeric() || c == b'_' || c == b'$' || c >= 0x80 => {
                while i > 0
                    && (b[i - 1].is_ascii_alphanumeric()
                        || b[i - 1] == b'_'
                        || b[i - 1] == b'$'
                        || b[i - 1] >= 0x80)
                {
                    i -= 1;
                }
            }
            _ => break,
        }
        // Another link of a chain: `a.b`, `a?.b`, `a!.b`.
        if i > 0 && b[i - 1] == b'.' {
            i -= 1;
            if i > 0 && (b[i - 1] == b'?' || b[i - 1] == b'!') {
                i -= 1;
            }
            continue;
        }
        // A call or index right after a name: keep going back.
        if i > 0 && matches!(b[i - 1], b')' | b']') {
            continue;
        }
        break;
    }
    // `new X()`, `await x`: kept with the expression.
    for kw in ["new ", "await "] {
        if text[..i].ends_with(kw) {
            i -= kw.len();
        }
    }
    (i < end && !text[i..end].trim().is_empty()).then_some(i..end)
}

/// The items at byte `at`: `expr.key` typed (or `expr.` and part of a
/// key).
pub fn complete(templates: &[PostfixTemplate], text: &str, at: usize) -> Option<Vec<SourceItem>> {
    if !ON.load(Ordering::Relaxed) {
        return None;
    }
    let at = at.min(text.len());
    let word_start = text[..at]
        .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .map_or(0, |i| i + 1);
    if word_start == 0 || text.as_bytes()[word_start - 1] != b'.' {
        return None;
    }
    let word = &text[word_start..at];
    let dot = word_start - 1;
    let expr = expression_before(text, dot)?;
    // A number's decimal point isn't a postfix dot.
    if text[expr.clone()].chars().all(|c| c.is_ascii_digit())
        && word.chars().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let expr_text = &text[expr.clone()];
    let line_start = text[..expr.start].rfind('\n').map_or(0, |i| i + 1);
    let indent: String = text[line_start..]
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect();
    let items: Vec<SourceItem> = templates
        .iter()
        .filter(|t| t.key.starts_with(word) && !is_off(t.key))
        .enumerate()
        .map(|(i, t)| {
            let code = t
                .template
                .replace("$expr", &expr_text.replace('$', "\\$"))
                .replace('\n', &format!("\n{indent}"));
            SourceItem {
                label: format!(".{}", t.key),
                detail: t.description.to_string(),
                documentation: Some(format!(
                    "```\n{}\n```",
                    t.template
                        .replace("$expr", expr_text)
                        .replace(['$', '0', '1', '2'], "")
                )),
                insert: code,
                replace: word_start..at,
                kind: Some(15),
                sort: format!("~{i:03}"),
                snippet: true,
                additional: vec![(expr.start..word_start, String::new())],
                ..Default::default()
            }
        })
        .collect();
    (!items.is_empty()).then_some(items)
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: &[PostfixTemplate] = &[
        PostfixTemplate {
            key: "if",
            description: "if (expr)",
            template: "if ($expr) {\n\t$0\n}",
        },
        PostfixTemplate {
            key: "log",
            description: "console.log(expr)",
            template: "console.log($expr);$0",
        },
    ];

    #[test]
    fn expressions_found() {
        let e = |t: &str| expression_before(t, t.len()).map(|r| t[r].to_string());
        assert_eq!(e("  x = items"), Some("items".into()));
        assert_eq!(e("foo(a, b).bar[0]"), Some("foo(a, b).bar[0]".into()));
        assert_eq!(e("if (a && user?.name"), Some("user?.name".into()));
        assert_eq!(e("await fetch(url)"), Some("await fetch(url)".into()));
        assert_eq!(e("'hi'"), Some("'hi'".into()));
        assert_eq!(e("x + "), None);
    }

    #[test]
    fn templates_complete() {
        let t = "function f() {\n    ready.i";
        let items = complete(T, t, t.len()).unwrap();
        assert_eq!(items.len(), 1);
        let it = &items[0];
        assert_eq!(it.label, ".if");
        assert_eq!(it.insert, "if (ready) {\n    \t$0\n    }");
        let t = "    user.name.l";
        let items = complete(T, t, t.len()).unwrap();
        assert_eq!(items[0].insert, "console.log(user.name);$0");
        assert_eq!(items[0].additional, vec![(4..14, String::new())]);
        assert_eq!(items[0].replace, 14..15);
        assert!(complete(T, "x", 1).is_none());
        assert!(complete(T, "1.5", 3).is_none(), "a number");
        set_enabled(false);
        assert!(complete(T, "a.l", 3).is_none());
        set_enabled(true);
        set_disabled(vec![".log".into()]);
        assert!(complete(T, "a.l", 3).is_none(), "turned off");
        set_disabled(Vec::new());
    }
}
