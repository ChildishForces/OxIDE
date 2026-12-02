//! JSDoc comments (S19, IntelliJ's): `/**` and Enter over a function
//! writes its stub (`@param` for each parameter, `@returns` when it
//! returns something), and Fix Doc Comment brings a comment's `@param`s
//! back in line with the function's parameters.

use std::ops::Range;

use oxide_syntax::Rope;
use oxide_text::{Key, KeyHook, Typed};
use oxide_workbench::language::Intention;

/// A function's parameters' names and whether it returns something, from
/// the declaration starting `text` (its first lines): `function f(a, b)`,
/// `f(a: T, b = 1): R {` (a method), `const f = (a, b) =>`, `f = async
/// ({ a }) =>`.
pub fn signature(text: &str) -> Option<(Vec<String>, bool)> {
    let head: String = text.lines().take(8).collect::<Vec<_>>().join("\n");
    let open = head.find('(')?;
    let before = head[..open].trim_end();
    // A declaration, not a call: a keyword, an assignment or a method's
    // name at the line's start.
    let word = before
        .rsplit(|c: char| !c.is_alphanumeric() && c != '_' && c != '$')
        .next()?;
    let declares = before.contains("function")
        || before.ends_with('=')
        || before.ends_with("= async")
        || (!word.is_empty()
            && !matches!(word, "if" | "for" | "while" | "switch" | "catch" | "return")
            && before
                .trim_start()
                .trim_start_matches(|c: char| c.is_whitespace())
                .split_whitespace()
                .all(|w| {
                    matches!(
                        w,
                        "public"
                            | "private"
                            | "protected"
                            | "static"
                            | "async"
                            | "export"
                            | "default"
                            | "readonly"
                            | "abstract"
                            | "override"
                            | "get"
                            | "set"
                    ) || w == word
                }));
    if !declares {
        return None;
    }
    // The parameters, to the matching `)`.
    let mut depth = 0;
    let mut close = None;
    for (i, c) in head[open..].char_indices() {
        match c {
            '(' | '[' | '{' | '<' => depth += 1,
            ')' | ']' | '}' | '>' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(open + i);
                    break;
                }
            }
            _ => {}
        }
    }
    let close = close?;
    let inner = &head[open + 1..close];
    let mut params = Vec::new();
    let (mut depth, mut start) = (0, 0);
    let mut parts = Vec::new();
    for (i, c) in inner.char_indices() {
        match c {
            '(' | '[' | '{' | '<' => depth += 1,
            ')' | ']' | '}' | '>' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(&inner[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&inner[start..]);
    for (n, p) in parts.iter().enumerate() {
        let p = p.trim();
        if p.is_empty() {
            continue;
        }
        let p = p.trim_start_matches("...");
        let name: String = if p.starts_with('{') || p.starts_with('[') {
            // Destructured: JSDoc's convention, a name of its own.
            format!("param{n}")
        } else {
            p.split([':', '=', '?'])
                .next()
                .unwrap_or("")
                .split_whitespace()
                .last()
                .unwrap_or("")
                .to_string()
        };
        if !name.is_empty() {
            params.push(name);
        }
    }
    // What it returns: a return type that isn't `void`, else a `return`
    // with a value in its body.
    let after = head[close + 1..].trim_start();
    let returns = if let Some(t) = after.strip_prefix(':') {
        let t = t.trim_start();
        !(t.starts_with("void") || t.starts_with("Promise<void>") || t.starts_with("never"))
    } else {
        let body: String = text.lines().take(200).collect::<Vec<_>>().join("\n");
        body.match_indices("return").any(|(i, _)| {
            let rest = &body[i + 6..];
            rest.starts_with([' ', '('])
                && !rest.trim_start().starts_with(';')
                && !rest.trim_start().starts_with('}')
        }) || (before.ends_with('=') || before.ends_with("= async"))
            && after.starts_with("=>")
            && !after[2..].trim_start().starts_with('{')
    };
    Some((params, returns))
}

/// The stub's lines between `/**` and ` */`, each after `indent`.
fn stub_lines(params: &[String], returns: bool) -> Vec<String> {
    let mut lines = vec![" * ".to_string()];
    for p in params {
        lines.push(format!(" * @param {p}"));
    }
    if returns {
        lines.push(" * @returns".into());
    }
    lines
}

/// Enter after `/**` (S19): the stub for the function below, the caret
/// on its first line; a plain comment's lines when there's none.
pub fn keys(_settings: &oxide_workbench::settings::Settings) -> Option<KeyHook> {
    Some(std::sync::Arc::new(
        |rope: &Rope, sel: Range<usize>, key| {
            if key != Key::Enter || sel.start != sel.end || sel.start > rope.len_chars() {
                return None;
            }
            // Only on a line that's `/**` up to the caret (cheap to ask).
            let l = rope.char_to_line(sel.start);
            let col = sel.start - rope.line_to_char(l);
            let line: String = rope.line(l).chars().take(col).collect();
            if line.trim() != "/**" {
                return None;
            }
            enter_after_doc_open(&rope.to_string(), sel.start)
        },
    ))
}

/// What Enter does at char `at` in `text` (a whole file).
pub fn enter_after_doc_open(text: &str, at: usize) -> Option<Typed> {
    let byte = text.char_indices().nth(at).map_or(text.len(), |(i, _)| i);
    let line_start = text[..byte].rfind('\n').map_or(0, |i| i + 1);
    let line_end = text[byte..].find('\n').map_or(text.len(), |i| byte + i);
    let line = &text[line_start..line_end];
    let before = &text[line_start..byte];
    if before.trim() != "/**" || !text[byte..line_end].trim().is_empty() {
        return None;
    }
    // Not already a comment: the next line doesn't carry it on.
    let next = text[line_end..].trim_start_matches('\n');
    if next.trim_start().starts_with('*') {
        return None;
    }
    let indent: String = line.chars().take_while(|c| c.is_whitespace()).collect();
    let lines = match signature(next) {
        Some((params, returns)) => stub_lines(&params, returns),
        None => vec![" * ".to_string()],
    };
    let mut insert = String::new();
    for l in &lines {
        insert.push('\n');
        insert.push_str(&indent);
        insert.push_str(l);
    }
    insert.push('\n');
    insert.push_str(&indent);
    insert.push_str(" */");
    // The caret after the first line's ` * `.
    let caret_chars = at + 1 + indent.chars().count() + 3;
    let at_end = text[..line_end].chars().count();
    Some(Typed {
        edits: vec![(at..at_end, insert)],
        caret: caret_chars,
    })
}

/// Fix Doc Comment (S19): on a `/** … */` over a function whose
/// `@param`s don't match its parameters, the comment's `@param` lines
/// written again (descriptions kept for names still there), and
/// `@returns` added when it returns something.
pub fn fix_intentions(text: &str, sel: Range<usize>) -> Vec<Intention> {
    let at = sel.start.min(text.len());
    let Some(open) = text[..at + 3.min(text.len() - at)].rfind("/**") else {
        return Vec::new();
    };
    let Some(close) = text[open..].find("*/").map(|i| open + i + 2) else {
        return Vec::new();
    };
    if at > close {
        return Vec::new();
    }
    let rest = text[close..].trim_start_matches([' ', '\t', '\r', '\n']);
    let Some((params, returns)) = signature(rest) else {
        return Vec::new();
    };
    let comment = &text[open..close];
    let line_start = text[..open].rfind('\n').map_or(0, |i| i + 1);
    let indent: String = text[line_start..open]
        .chars()
        .take_while(|c| c.is_whitespace())
        .collect();
    // Its lines (the `*` and a space taken off), minus the delimiters.
    let body: Vec<String> = comment
        .trim_start_matches("/**")
        .trim_end_matches("*/")
        .lines()
        .map(|l| {
            let t = l.trim_start();
            t.strip_prefix('*')
                .map_or(t, |r| r.strip_prefix(' ').unwrap_or(r))
                .trim_end()
                .to_string()
        })
        .collect();
    let old: Vec<(String, String)> = body
        .iter()
        .filter_map(|l| {
            let r = l.strip_prefix("@param")?.trim_start();
            // `{Type} name description`.
            let r = match r.strip_prefix('{') {
                Some(t) => t.split_once('}').map_or("", |(_, b)| b).trim_start(),
                None => r,
            };
            let (name, desc) = r.split_once(' ').unwrap_or((r, ""));
            Some((
                name.trim_matches(['[', ']']).to_string(),
                desc.trim().to_string(),
            ))
        })
        .collect();
    let has_returns = body
        .iter()
        .any(|l| l.starts_with("@returns") || l.starts_with("@return "));
    let names: Vec<&str> = old.iter().map(|(n, _)| n.as_str()).collect();
    if names == params.iter().map(String::as_str).collect::<Vec<_>>() && has_returns >= returns {
        return Vec::new();
    }
    // The text kept: everything but the old `@param`s; the new ones
    // before the first other tag, else at the end.
    let mut kept: Vec<String> = body
        .into_iter()
        .filter(|l| !l.starts_with("@param"))
        .collect();
    while kept.first().is_some_and(|l| l.is_empty()) && kept.len() > 1 {
        kept.remove(0);
    }
    while kept.last().is_some_and(|l| l.is_empty()) {
        kept.pop();
    }
    let at_tag = kept
        .iter()
        .position(|l| l.starts_with('@'))
        .unwrap_or(kept.len());
    let new_params: Vec<String> = params
        .iter()
        .map(|p| match old.iter().find(|(n, _)| n == p) {
            Some((_, d)) if !d.is_empty() => format!("@param {p} {d}"),
            _ => format!("@param {p}"),
        })
        .collect();
    let mut lines: Vec<String> = kept[..at_tag].to_vec();
    lines.extend(new_params);
    lines.extend(kept[at_tag..].iter().cloned());
    if returns && !has_returns {
        lines.push("@returns".into());
    }
    let mut out = String::from("/**");
    for l in &lines {
        out.push('\n');
        out.push_str(&indent);
        if l.is_empty() {
            out.push_str(" *");
        } else {
            out.push_str(" * ");
            out.push_str(l);
        }
    }
    out.push('\n');
    out.push_str(&indent);
    out.push_str(" */");
    vec![Intention {
        id: "jsdoc-fix",
        title: "Fix doc comment".into(),
        edits: vec![(open..close, out)],
        caret: None,
    }]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signatures_name_parameters_and_returns() {
        assert_eq!(
            signature("function add(a, b = 1, ...rest) {\n  return a + b;\n}"),
            Some((vec!["a".into(), "b".into(), "rest".into()], true))
        );
        assert_eq!(
            signature("  async load(url: string, { cache }: Opts): Promise<void> {"),
            Some((vec!["url".into(), "param1".into()], false))
        );
        assert_eq!(
            signature("export const twice = (n: number) => n * 2;"),
            Some((vec!["n".into()], true))
        );
        assert_eq!(signature("if (ready) {"), None);
        assert_eq!(signature("console.log(x);"), None);
    }

    /// `/**` and Enter over a function: its stub, the caret on its first
    /// line; over nothing, a plain comment.
    #[test]
    fn enter_writes_the_stub() {
        let text = "  /**\n  function f(a, b) {\n    return a;\n  }\n";
        let t = enter_after_doc_open(text, 5).unwrap();
        let mut s: Vec<char> = text.chars().collect();
        let (r, ins) = &t.edits[0];
        s.splice(r.clone(), ins.chars());
        let s: String = s.into_iter().collect();
        assert_eq!(
            s,
            "  /**\n   * \n   * @param a\n   * @param b\n   * @returns\n   */\n  function f(a, b) {\n    return a;\n  }\n"
        );
        assert_eq!(&s.chars().skip(t.caret).take(1).collect::<String>(), "\n");
        let t = enter_after_doc_open("/**\nlet x = 1;\n", 3).unwrap();
        assert_eq!(t.edits[0].1, "\n * \n */");
        assert!(enter_after_doc_open("/** a */\n", 3).is_none());
        assert!(enter_after_doc_open("/**\n * already\n */\n", 3).is_none());
    }

    /// Fix Doc Comment: the `@param`s follow the parameters, descriptions
    /// kept; `@returns` added; nothing when they match.
    #[test]
    fn fix_doc_comment_matches_the_parameters() {
        let text = "/**\n * Adds.\n * @param a the first\n * @param old gone\n */\nfunction add(a, b) {\n  return a + b;\n}\n";
        let f = fix_intentions(text, 5..5);
        assert_eq!(f.len(), 1);
        let (r, new) = &f[0].edits[0];
        assert_eq!(r.start, 0);
        assert_eq!(
            new,
            "/**\n * Adds.\n * @param a the first\n * @param b\n * @returns\n */"
        );
        let fixed = format!("{new}{}", &text[r.end..]);
        assert!(fix_intentions(&fixed, 5..5).is_empty());
    }
}
