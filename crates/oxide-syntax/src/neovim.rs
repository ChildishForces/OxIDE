//! Queries written for Neovim (ADR 0018, D-378): most published
//! tree-sitter queries are. Two differences matter here:
//! - **precedence:** in Neovim the *last* pattern that captures a node wins;
//!   tree-sitter's highlighter (and OxIDE's built-in queries) let the first
//!   win. [`Grammar::with_last_pattern_wins`](crate::Grammar) switches;
//! - **`#lua-match?`:** a Lua pattern, which tree-sitter's query engine
//!   doesn't know (it would match everything). [`translate`] makes it a
//!   `#match?` with the equivalent regex.

/// `source` with `#lua-match?` / `#not-lua-match?` as `#match?` /
/// `#not-match?`, their Lua patterns as regexes.
pub fn translate(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(i) = rest.find("lua-match?") {
        out.push_str(&rest[..i]);
        out.push_str("match?");
        rest = &rest[i + "lua-match?".len()..];
        // The capture, then the pattern's string.
        let Some(q) = rest.find('"') else { break };
        out.push_str(&rest[..q + 1]);
        rest = &rest[q + 1..];
        let mut end = 0;
        let b = rest.as_bytes();
        while end < b.len() && b[end] != b'"' {
            if b[end] == b'\\' {
                end += 1;
            }
            end += 1;
        }
        let end = end.min(rest.len());
        out.push_str(&lua_to_regex(&rest[..end]));
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// A Lua pattern as a regex (in a query string: backslashes doubled).
pub fn lua_to_regex(pattern: &str) -> String {
    let mut out = String::new();
    let mut chars = pattern.chars().peekable();
    // Inside `[…]`, where `-` is a range.
    let mut in_class = false;
    while let Some(c) = chars.next() {
        match c {
            '[' if !in_class => {
                in_class = true;
                out.push(c);
            }
            ']' if in_class => {
                in_class = false;
                out.push(c);
            }
            '%' => match chars.next() {
                Some('a') => out.push_str("[A-Za-z]"),
                Some('d') => out.push_str("[0-9]"),
                Some('l') => out.push_str("[a-z]"),
                Some('u') => out.push_str("[A-Z]"),
                Some('w') => out.push_str("[A-Za-z0-9]"),
                Some('x') => out.push_str("[0-9A-Fa-f]"),
                Some('s') => out.push_str("\\\\s"),
                Some('p') => out.push_str("[[:punct:]]"),
                Some('A') => out.push_str("[^A-Za-z]"),
                Some('D') => out.push_str("[^0-9]"),
                Some('S') => out.push_str("\\\\S"),
                Some('W') => out.push_str("[^A-Za-z0-9]"),
                Some(o) if o.is_ascii_alphanumeric() => out.push(o),
                Some(o) => {
                    out.push_str("\\\\");
                    out.push(o);
                }
                None => {}
            },
            // Lua's lazy `-` after an item: `*?`.
            '-' if !in_class && !out.is_empty() => out.push_str("*?"),
            '\\' => {
                // Already an escape in the query string: keep it.
                out.push('\\');
                if let Some(n) = chars.next() {
                    out.push(n);
                }
            }
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lua_patterns_become_regexes() {
        assert_eq!(lua_to_regex("^[A-Z_][a-zA-Z0-9_]*"), "^[A-Z_][a-zA-Z0-9_]*");
        assert_eq!(lua_to_regex("^%u%w*$"), "^[A-Z][A-Za-z0-9]*$");
        assert_eq!(lua_to_regex("^//!"), "^//!");
        assert_eq!(lua_to_regex("%.%d"), "\\\\.[0-9]");
        let q = translate(r#"((identifier) @type (#lua-match? @type "^%u"))"#);
        assert_eq!(q, r#"((identifier) @type (#match? @type "^[A-Z]"))"#);
        let q = translate(r#"(#not-lua-match? @x "^_") (#eq? @y "z")"#);
        assert_eq!(q, r#"(#not-match? @x "^_") (#eq? @y "z")"#);
    }
}
