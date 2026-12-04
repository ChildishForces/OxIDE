//! Sass's indented syntax (`.sass`) and Stylus (`.styl`) (S25): style
//! sheets without braces, highlighted a line at a time (no tree-sitter
//! grammar for either is maintained): comments, strings, numbers with
//! their units and colours, variables (`$name`, Stylus's `name =`),
//! at-rules, Sass's `=mixin` and `+include`, selectors (elements, classes,
//! ids, `&`, pseudo-classes), properties and functions, in the theme's
//! colours for the same captures CSS uses.

use std::ops::Range;

use oxide_render::Color;

/// What a stretch of a line is, by its capture name, in order.
fn spans(line: &str, stylus: bool) -> Vec<(Range<usize>, &'static str)> {
    let mut out = spans_unsorted(line, stylus);
    out.sort_by_key(|(r, _)| r.start);
    out
}

fn spans_unsorted(line: &str, stylus: bool) -> Vec<(Range<usize>, &'static str)> {
    let mut out: Vec<(Range<usize>, &'static str)> = Vec::new();
    let b = line.as_bytes();
    let indent = line.len() - line.trim_start().len();
    let body = &line[indent..];
    // A comment line, or a block comment's.
    if body.starts_with("//") || body.starts_with("/*") || body.starts_with('*') {
        out.push((indent..line.len(), "comment"));
        return out;
    }
    // Where a trailing `//` comment starts (not inside a string or url()).
    let mut end = line.len();
    let mut q: Option<u8> = None;
    let mut i = indent;
    while i < b.len() {
        match (q, b[i]) {
            (None, b'"' | b'\'') => q = Some(b[i]),
            (Some(c), x) if x == c => q = None,
            (None, b'/') if b.get(i + 1) == Some(&b'/') && (i == 0 || b[i - 1] != b':') => {
                end = i;
                out.push((i..line.len(), "comment"));
                break;
            }
            _ => {}
        }
        i += 1;
    }
    let code = &line[..end];
    let rest = code[indent..].trim_end();
    // At-rules, Sass's mixin shorthands, selectors or properties.
    let first_word_end = indent
        + rest
            .find(|c: char| c.is_whitespace() || c == ':' || c == '(')
            .unwrap_or(rest.len());
    let is_property = {
        // `name: value`, Stylus's `name value` under a selector.
        let colon = rest.find(':');
        let pseudo = colon.is_some_and(|c| {
            rest[c + 1..]
                .chars()
                .next()
                .is_some_and(|n| n.is_alphabetic() || n == ':')
                && !rest[c + 1..].starts_with(' ')
                && !rest[..c].contains(' ')
                && (rest.starts_with('&')
                    || rest.starts_with('.')
                    || rest.starts_with('#')
                    || !rest[..c]
                        .chars()
                        .all(|ch| ch.is_ascii_lowercase() || ch == '-'))
        });
        (colon.is_some() && !pseudo && indent > 0)
            || (colon.is_some()
                && !pseudo
                && rest[..colon.unwrap()]
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c == '-')
                && !rest[colon.unwrap() + 1..].trim().is_empty())
            || (stylus
                && indent > 0
                && rest.contains(' ')
                && rest[..rest.find(' ').unwrap()]
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c == '-')
                && !rest.contains('{'))
    };
    let stylus_var = stylus && {
        let t = rest.trim_start_matches('$');
        let eq = t.find('=');
        eq.is_some_and(|e| {
            t[..e]
                .trim()
                .chars()
                .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
                && !t[..e].trim().is_empty()
        })
    };
    if rest.starts_with('@') {
        out.push((indent..first_word_end, "keyword"));
    } else if rest.starts_with('=') || rest.starts_with('+') {
        let name_end = indent
            + 1
            + rest[1..]
                .find(|c: char| !(c.is_alphanumeric() || c == '-' || c == '_'))
                .unwrap_or(rest.len() - 1);
        out.push((indent..name_end, "function"));
    } else if rest.starts_with('$') || stylus_var {
        let name_end = indent
            + rest
                .find(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | '_' | '$')))
                .unwrap_or(rest.len());
        out.push((indent..name_end, "variable"));
    } else if is_property {
        out.push((indent..first_word_end, "property"));
    } else if !rest.is_empty() {
        // A selector: its parts.
        let mut j = indent;
        while j < code.len() {
            let c = b[j];
            let start = j;
            let word = |j: &mut usize| {
                while *j < code.len()
                    && (b[*j].is_ascii_alphanumeric() || matches!(b[*j], b'-' | b'_'))
                {
                    *j += 1;
                }
            };
            match c {
                b'.' | b'#' => {
                    j += 1;
                    word(&mut j);
                    out.push((start..j, "attribute"));
                }
                b':' => {
                    j += 1;
                    if j < code.len() && b[j] == b':' {
                        j += 1;
                    }
                    word(&mut j);
                    out.push((start..j, "keyword"));
                }
                b'&' => {
                    j += 1;
                    out.push((start..j, "keyword"));
                }
                c if c.is_ascii_alphabetic() => {
                    word(&mut j);
                    out.push((start..j, "tag"));
                }
                _ => j += 1,
            }
        }
        return out;
    }
    // Values: strings, numbers, colours, variables, functions.
    let mut j = first_word_end;
    while j < code.len() {
        let c = b[j];
        let start = j;
        match c {
            b'"' | b'\'' => {
                j += 1;
                while j < code.len() && b[j] != c {
                    j += 1;
                }
                j = (j + 1).min(code.len());
                out.push((start..j, "string"));
            }
            b'#' if b.get(j + 1).is_some_and(u8::is_ascii_hexdigit) => {
                j += 1;
                while j < code.len() && b[j].is_ascii_hexdigit() {
                    j += 1;
                }
                out.push((start..j, "number"));
            }
            b'$' => {
                j += 1;
                while j < code.len()
                    && (b[j].is_ascii_alphanumeric() || matches!(b[j], b'-' | b'_'))
                {
                    j += 1;
                }
                out.push((start..j, "variable"));
            }
            c if c.is_ascii_digit()
                || (c == b'.' && b.get(j + 1).is_some_and(u8::is_ascii_digit)) =>
            {
                while j < code.len() && (b[j].is_ascii_digit() || b[j] == b'.') {
                    j += 1;
                }
                while j < code.len() && (b[j].is_ascii_alphabetic() || b[j] == b'%') {
                    j += 1;
                }
                out.push((start..j, "number"));
            }
            c if c.is_ascii_alphabetic() => {
                while j < code.len()
                    && (b[j].is_ascii_alphanumeric() || matches!(b[j], b'-' | b'_'))
                {
                    j += 1;
                }
                if b.get(j) == Some(&b'(') {
                    out.push((start..j, "function"));
                } else if &code[start..j] == "!important"
                    || matches!(
                        &code[start..j],
                        "and" | "or" | "not" | "if" | "else" | "for" | "in" | "return"
                    )
                {
                    out.push((start..j, "keyword"));
                }
            }
            b'!' => {
                j += 1;
                while j < code.len() && b[j].is_ascii_alphabetic() {
                    j += 1;
                }
                out.push((start..j, "keyword"));
            }
            _ => j += 1,
        }
    }
    out
}

/// The highlighter for `.sass` or `.styl` files.
pub fn highlighter(stylus: bool) -> oxide_editor::Highlighter {
    Box::new(move |line: &str| -> Vec<(Range<usize>, Color)> {
        spans(line, stylus)
            .into_iter()
            .filter_map(|(r, cap)| Some((r, oxide_workbench::syntax_theme::capture_color(cap)?)))
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(line: &str, stylus: bool) -> Vec<(String, &'static str)> {
        spans(line, stylus)
            .into_iter()
            .map(|(r, c)| (line[r].to_string(), c))
            .collect()
    }

    #[test]
    fn sass_lines() {
        assert_eq!(
            names("$primary: #336699", false),
            [
                ("$primary".into(), "variable"),
                ("#336699".into(), "number")
            ]
        );
        assert_eq!(
            names("nav ul.menu", false),
            [
                ("nav".into(), "tag"),
                ("ul".into(), "tag"),
                (".menu".into(), "attribute")
            ]
        );
        assert_eq!(
            names("  margin: 0 auto 10px", false),
            [
                ("margin".into(), "property"),
                ("0".into(), "number"),
                ("10px".into(), "number")
            ]
        );
        assert_eq!(
            names("=rounded($r)", false)[0],
            ("=rounded".into(), "function")
        );
        assert_eq!(
            names("  +rounded(4px)", false)[0],
            ("+rounded".into(), "function")
        );
        assert_eq!(
            names("@import 'base'", false),
            [("@import".into(), "keyword"), ("'base'".into(), "string")]
        );
        assert_eq!(
            names("  &:hover", false),
            [("&".into(), "keyword"), (":hover".into(), "keyword")]
        );
        assert_eq!(names("// note", false), [("// note".into(), "comment")]);
        assert_eq!(
            names("  color: red // why", false).last().unwrap(),
            &("// why".into(), "comment")
        );
        assert_eq!(
            names("  background: url(\"a.png\")", false)[1],
            ("url".into(), "function")
        );
    }

    #[test]
    fn stylus_lines() {
        assert_eq!(names("brand = #f00", true)[0], ("brand".into(), "variable"));
        assert_eq!(
            names("  padding 4px 8px", true),
            [
                ("padding".into(), "property"),
                ("4px".into(), "number"),
                ("8px".into(), "number")
            ]
        );
        assert_eq!(names("body", true), [("body".into(), "tag")]);
    }
}
