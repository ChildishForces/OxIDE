//! Python's own intentions beside the shared ones (D-516), PyCharm's:
//! - **Convert to f-string**: a `+` chain with a plain string among its
//!   first two operands (`str(x)` becomes `{x}`), or `"…".format(…)` with
//!   `{}`, `{0}` and `{name}` fields;
//! - **Convert dict literal to dict constructor**: `{"a": 1}` with string
//!   keys that are identifiers → `dict(a=1)`, and back.
//!
//! An f-string isn't offered where an expression contains the quote or a
//! backslash (f-strings before Python 3.12 can't hold them).

use std::ops::Range;

use oxide_syntax::tree_sitter::{Language, Node};
use oxide_workbench::language::Intention;

pub fn find(language: &Language, text: &str, at: Range<usize>) -> Vec<Intention> {
    let mut parser = oxide_syntax::parser_for(language);
    let Some(tree) = parser.parse(text, None) else {
        return Vec::new();
    };
    let last = if at.is_empty() { at.end } else { at.end - 1 };
    let Some(here) = tree.root_node().descendant_for_byte_range(at.start, last) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let (mut concat, mut format, mut dict) = (false, false, false);
    let mut node = Some(here);
    while let Some(n) = node {
        match n.kind() {
            "binary_operator" if !concat && op(n, text) == "+" => {
                concat = true;
                concat_to_fstring(n, text, &mut out);
            }
            "call" if !format => {
                if format_to_fstring(n, text, &mut out) {
                    format = true;
                } else if !dict && dict_call_to_literal(n, text, &mut out) {
                    dict = true;
                }
            }
            "dictionary" if !dict => {
                dict = true;
                literal_to_dict_call(n, text, &mut out);
            }
            _ => {}
        }
        node = n.parent();
    }
    crate::rewrites::find(tree.root_node(), here, text, at.start, &mut out);
    out
}

pub(crate) fn src<'a>(n: Node, text: &'a str) -> &'a str {
    &text[n.byte_range()]
}

pub(crate) fn op<'a>(n: Node, text: &'a str) -> &'a str {
    n.child_by_field_name("operator")
        .map_or("", |o| src(o, text))
}

/// A plain one-line string's quote and content (no prefix, not triple
/// quoted, no interpolation).
pub(crate) fn plain_string<'a>(n: Node, text: &'a str) -> Option<(char, &'a str)> {
    if n.kind() != "string" {
        return None;
    }
    let s = src(n, text);
    let q = s.chars().next()?;
    if !matches!(q, '"' | '\'') || s.starts_with("\"\"\"") || s.starts_with("'''") || s.len() < 2 {
        return None;
    }
    Some((q, &s[1..s.len() - 1]))
}

/// An expression as an f-string field: `str(x)` is `x`; `None` if it
/// can't go in one (the quote, a backslash).
pub(crate) fn field(n: Node, text: &str, quote: char) -> Option<String> {
    let mut e = src(n, text);
    if n.kind() == "call"
        && n.child_by_field_name("function").map(|f| src(f, text)) == Some("str")
        && let Some(args) = n.child_by_field_name("arguments")
    {
        let mut c = args.walk();
        let a: Vec<Node> = args.named_children(&mut c).collect();
        if let [one] = a.as_slice()
            && one.kind() != "keyword_argument"
        {
            e = src(*one, text);
        }
    }
    (!e.contains(quote) && !e.contains('\\')).then(|| e.to_string())
}

/// `"a" + str(x) + "b"` → `f"a{x}b"`.
fn concat_to_fstring(n: Node, text: &str, out: &mut Vec<Intention>) {
    let mut top = n;
    while let Some(p) = top.parent() {
        if p.kind() == "binary_operator" && op(p, text) == "+" {
            top = p;
        } else {
            break;
        }
    }
    let mut operands = Vec::new();
    let mut x = top;
    loop {
        let (Some(l), Some(r)) = (
            x.child_by_field_name("left"),
            x.child_by_field_name("right"),
        ) else {
            return;
        };
        operands.push(r);
        if l.kind() == "binary_operator" && op(l, text) == "+" {
            x = l;
        } else {
            operands.push(l);
            break;
        }
    }
    operands.reverse();
    let Some(quote) = operands
        .iter()
        .take(2)
        .find_map(|o| plain_string(*o, text))
        .map(|s| s.0)
    else {
        return;
    };
    let mut body = String::new();
    for o in &operands {
        match plain_string(*o, text) {
            Some((q, s)) => {
                // Another quote's string: its quotes may need escaping.
                if q != quote && s.contains(quote) {
                    return;
                }
                body.push_str(&s.replace('{', "{{").replace('}', "}}"));
            }
            None => match field(*o, text, quote) {
                Some(e) => body.push_str(&format!("{{{e}}}")),
                None => return,
            },
        }
    }
    out.push(Intention {
        id: "to-fstring",
        title: "Convert to f-string".into(),
        edits: vec![(top.byte_range(), format!("f{quote}{body}{quote}"))],
        caret: None,
    });
}

/// `"{} is {:.2f}".format(a, b)` → `f"{a} is {b:.2f}"`.
fn format_to_fstring(call: Node, text: &str, out: &mut Vec<Intention>) -> bool {
    let (Some(f), Some(args)) = (
        call.child_by_field_name("function"),
        call.child_by_field_name("arguments"),
    ) else {
        return false;
    };
    if f.kind() != "attribute"
        || f.child_by_field_name("attribute").map(|a| src(a, text)) != Some("format")
    {
        return false;
    }
    let Some((quote, fmt)) = f
        .child_by_field_name("object")
        .and_then(|o| plain_string(o, text))
    else {
        return false;
    };
    let mut c = args.walk();
    let mut positional = Vec::new();
    let mut named = Vec::new();
    for a in args.named_children(&mut c) {
        match a.kind() {
            "keyword_argument" => {
                let (Some(k), Some(v)) = (
                    a.child_by_field_name("name"),
                    a.child_by_field_name("value"),
                ) else {
                    return false;
                };
                let Some(v) = field(v, text, quote) else {
                    return false;
                };
                named.push((src(k, text).to_string(), v));
            }
            "list_splat" | "dictionary_splat" => return false,
            _ => match field(a, text, quote) {
                Some(v) => positional.push(v),
                None => return false,
            },
        }
    }
    let mut body = String::new();
    let mut next = 0;
    let mut chars = fmt.char_indices().peekable();
    while let Some((i, ch)) = chars.next() {
        match ch {
            '{' if chars.peek().map(|p| p.1) == Some('{') => {
                chars.next();
                body.push_str("{{");
            }
            '}' if chars.peek().map(|p| p.1) == Some('}') => {
                chars.next();
                body.push_str("}}");
            }
            '{' => {
                let Some(end) = fmt[i..].find('}') else {
                    return false;
                };
                let inner = &fmt[i + 1..i + end];
                let (name, rest) = match inner.find([':', '!']) {
                    Some(k) => (&inner[..k], &inner[k..]),
                    None => (inner, ""),
                };
                let value = if name.is_empty() {
                    next += 1;
                    positional.get(next - 1)
                } else if let Ok(k) = name.parse::<usize>() {
                    positional.get(k)
                } else {
                    named.iter().find(|(n, _)| n == name).map(|(_, v)| v)
                };
                let Some(v) = value else { return false };
                body.push_str(&format!("{{{v}{rest}}}"));
                // Past the field.
                while chars.peek().is_some_and(|p| p.0 < i + end + 1) {
                    chars.next();
                }
            }
            _ => body.push(ch),
        }
    }
    out.push(Intention {
        id: "to-fstring",
        title: "Convert to f-string".into(),
        edits: vec![(call.byte_range(), format!("f{quote}{body}{quote}"))],
        caret: None,
    });
    true
}

/// Whether `s` is a Python identifier (a keyword argument's name).
fn identifier(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with(|c: char| c.is_ascii_digit())
        && s.chars().all(|c| c.is_alphanumeric() || c == '_')
        && !matches!(
            s,
            "None"
                | "True"
                | "False"
                | "and"
                | "or"
                | "not"
                | "in"
                | "is"
                | "if"
                | "else"
                | "for"
                | "class"
                | "def"
                | "lambda"
                | "return"
                | "import"
                | "from"
                | "as"
                | "with"
                | "while"
                | "pass"
                | "break"
                | "continue"
                | "global"
                | "nonlocal"
                | "del"
                | "try"
                | "except"
                | "finally"
                | "raise"
                | "assert"
                | "yield"
                | "await"
                | "async"
                | "elif"
        )
}

/// `{"a": 1, "b": x}` → `dict(a=1, b=x)`.
fn literal_to_dict_call(d: Node, text: &str, out: &mut Vec<Intention>) {
    let mut c = d.walk();
    let mut parts = Vec::new();
    for p in d.named_children(&mut c) {
        if p.kind() == "comment" {
            return;
        }
        let (Some(k), Some(v)) = (p.child_by_field_name("key"), p.child_by_field_name("value"))
        else {
            return;
        };
        let Some((_, key)) = plain_string(k, text) else {
            return;
        };
        if !identifier(key) {
            return;
        }
        parts.push(format!("{key}={}", src(v, text)));
    }
    out.push(Intention {
        id: "dict-literal-to-call",
        title: "Convert dict literal to dict constructor".into(),
        edits: vec![(d.byte_range(), format!("dict({})", parts.join(", ")))],
        caret: None,
    });
}

/// `dict(a=1, b=x)` → `{"a": 1, "b": x}`.
fn dict_call_to_literal(call: Node, text: &str, out: &mut Vec<Intention>) -> bool {
    let (Some(f), Some(args)) = (
        call.child_by_field_name("function"),
        call.child_by_field_name("arguments"),
    ) else {
        return false;
    };
    if src(f, text) != "dict" {
        return false;
    }
    let mut c = args.walk();
    let mut parts = Vec::new();
    for a in args.named_children(&mut c) {
        let (Some(k), Some(v)) = (
            a.child_by_field_name("name"),
            a.child_by_field_name("value"),
        ) else {
            return false;
        };
        if a.kind() != "keyword_argument" {
            return false;
        }
        parts.push(format!("\"{}\": {}", src(k, text), src(v, text)));
    }
    out.push(Intention {
        id: "dict-call-to-literal",
        title: "Convert dict constructor to dict literal".into(),
        edits: vec![(call.byte_range(), format!("{{{}}}", parts.join(", ")))],
        caret: None,
    });
    true
}
