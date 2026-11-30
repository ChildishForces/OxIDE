//! LSP snippets (D-083): the text a completion inserts, with tab stops.
//!
//! Syntax (LSP 3.17 / TextMate): `$1`, `${1}`, `${1:placeholder}`
//! (placeholders may nest), `${1|one,two|}` (inserts the first choice),
//! `$0` (where the caret ends), variables `$name` / `${name:default}`
//! (their default, if any), and `\$`, `\}`, `\\` escapes.

use std::ops::Range;

/// Snippet text with its tab stops expanded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expanded {
    pub text: String,
    /// Char ranges in `text`, in the order Tab visits them: 1, 2, …, then
    /// 0 (the end; the text's end if the snippet has no `$0`).
    pub stops: Vec<Range<usize>>,
}

struct Parser<'a> {
    chars: std::iter::Peekable<std::str::Chars<'a>>,
    out: String,
    len: usize,
    /// (index, range); the first occurrence of each index wins.
    stops: Vec<(u32, Range<usize>)>,
}

impl Parser<'_> {
    fn push(&mut self, c: char) {
        self.out.push(c);
        self.len += 1;
    }

    /// Parse until `end` (a closing `}` of a placeholder) or the input ends.
    fn body(&mut self, end: Option<char>) {
        while let Some(&c) = self.chars.peek() {
            if Some(c) == end {
                return;
            }
            self.chars.next();
            match c {
                '\\' => match self.chars.peek() {
                    Some(&e @ ('$' | '}' | '\\' | ',' | '|')) => {
                        self.chars.next();
                        self.push(e);
                    }
                    _ => self.push('\\'),
                },
                '$' => self.dollar(),
                _ => self.push(c),
            }
        }
    }

    fn number(&mut self) -> Option<u32> {
        let mut s = String::new();
        while let Some(&c) = self.chars.peek() {
            if !c.is_ascii_digit() {
                break;
            }
            s.push(c);
            self.chars.next();
        }
        s.parse().ok()
    }

    fn name(&mut self) -> String {
        let mut s = String::new();
        while let Some(&c) = self.chars.peek() {
            if !(c.is_alphanumeric() || c == '_') {
                break;
            }
            s.push(c);
            self.chars.next();
        }
        s
    }

    fn stop(&mut self, index: u32, range: Range<usize>) {
        if !self.stops.iter().any(|(i, _)| *i == index) {
            self.stops.push((index, range));
        }
    }

    fn dollar(&mut self) {
        match self.chars.peek() {
            Some(c) if c.is_ascii_digit() => {
                let n = self.number().unwrap_or(0);
                self.stop(n, self.len..self.len);
            }
            Some('{') => {
                self.chars.next();
                if self.chars.peek().is_some_and(|c| c.is_ascii_digit()) {
                    let n = self.number().unwrap_or(0);
                    let start = self.len;
                    match self.chars.next() {
                        Some(':') => {
                            self.body(Some('}'));
                            self.chars.next();
                        }
                        Some('|') => {
                            // A choice: insert the first option.
                            let mut first = true;
                            while let Some(c) = self.chars.next() {
                                match c {
                                    '|' => {
                                        self.chars.next(); // the `}`
                                        break;
                                    }
                                    ',' => first = false,
                                    '\\' => {
                                        if let Some(e) = self.chars.next()
                                            && first
                                        {
                                            self.push(e);
                                        }
                                    }
                                    _ if first => self.push(c),
                                    _ => {}
                                }
                            }
                        }
                        _ => {} // `${1}`
                    }
                    self.stop(n, start..self.len);
                } else {
                    // A variable: its default, if any.
                    self.name();
                    if self.chars.peek() == Some(&':') {
                        self.chars.next();
                        self.body(Some('}'));
                    }
                    self.chars.next(); // the `}`
                }
            }
            Some(c) if c.is_alphabetic() || *c == '_' => {
                self.name(); // `$name`: no default
            }
            _ => self.push('$'),
        }
    }
}

/// Expand an LSP snippet.
pub fn expand(snippet: &str) -> Expanded {
    let mut p = Parser {
        chars: snippet.chars().peekable(),
        out: String::new(),
        len: 0,
        stops: Vec::new(),
    };
    p.body(None);
    let end = p.len;
    let mut stops = p.stops;
    let has_final = stops.iter().any(|(i, _)| *i == 0);
    stops.sort_by_key(|(i, _)| if *i == 0 { u32::MAX } else { *i });
    let mut ranges: Vec<Range<usize>> = stops.into_iter().map(|(_, r)| r).collect();
    if !has_final {
        ranges.push(end..end);
    }
    Expanded {
        text: p.out,
        stops: ranges,
    }
}

/// What a field's value follows (D-627): given the other fields' values
/// by name, its own, or `None` to keep what it has.
pub type Compute = std::rc::Rc<dyn Fn(&dyn Fn(&str) -> Option<String>) -> Option<String>>;

/// A live template's field (D-627): a variable, at each place it occurs.
#[derive(Clone)]
pub struct TemplateField {
    pub name: String,
    /// Char ranges in [`TemplateText::text`]; the first is the one typed
    /// in, the others follow it.
    pub ranges: Vec<Range<usize>>,
    /// Tab stops here (else it's filled in and skipped).
    pub stop: bool,
    /// Completion opens on reaching it (`complete()`).
    pub complete: bool,
    /// What it may be (`enum(…)`, D-644): a list to choose from opens on
    /// reaching it.
    pub choices: Vec<String>,
    /// Its value follows other fields' until it's typed in.
    pub compute: Option<Compute>,
}

impl std::fmt::Debug for TemplateField {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TemplateField")
            .field("name", &self.name)
            .field("ranges", &self.ranges)
            .field("stop", &self.stop)
            .field("complete", &self.complete)
            .field("choices", &self.choices)
            .field("compute", &self.compute.is_some())
            .finish()
    }
}

/// A live template's text to insert (D-627): its fields in Tab order,
/// and where the caret ends (`$END$`; chars).
#[derive(Clone, Debug)]
pub struct TemplateText {
    pub text: String,
    pub fields: Vec<TemplateField>,
    pub end: usize,
}

/// `e` with `indent` after each line break, its stops moved with the
/// text (a multi-line item indented as the line it goes on, D-599).
pub fn indent_lines(e: Expanded, indent: &str) -> Expanded {
    if indent.is_empty() || !e.text.contains('\n') {
        return e;
    }
    let step = indent.chars().count();
    // Each char's new offset: shifted by the breaks before it.
    let mut breaks_before = Vec::with_capacity(e.text.len() + 1);
    let mut n = 0;
    let mut text = String::with_capacity(e.text.len());
    for c in e.text.chars() {
        breaks_before.push(n);
        text.push(c);
        if c == '\n' {
            n += 1;
            text.push_str(indent);
        }
    }
    breaks_before.push(n);
    let at = |i: usize| i + step * breaks_before[i.min(breaks_before.len() - 1)];
    Expanded {
        text,
        stops: e
            .stops
            .into_iter()
            .map(|r| at(r.start)..at(r.end))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Later lines take the line's indent; stops move with them (D-599).
    #[test]
    fn indent_lines_moves_stops() {
        let e = indent_lines(expand("if true {\n    $0\n}"), "    ");
        assert_eq!(e.text, "if true {\n        \n    }");
        assert_eq!(e.stops, vec![18..18]);
        let e = indent_lines(expand("match ${1:x} {}"), "  ");
        assert_eq!(
            (e.text.as_str(), e.stops.clone()),
            ("match x {}", vec![6..7, 10..10])
        );
        assert_eq!(indent_lines(expand("a\nb"), "").text, "a\nb");
    }

    fn stops(e: &Expanded) -> Vec<&str> {
        e.stops
            .iter()
            .map(|r| {
                let a = e
                    .text
                    .char_indices()
                    .nth(r.start)
                    .map_or(e.text.len(), |(b, _)| b);
                let b = e
                    .text
                    .char_indices()
                    .nth(r.end)
                    .map_or(e.text.len(), |(b, _)| b);
                &e.text[a..b]
            })
            .collect()
    }

    #[test]
    fn expands_tab_stops_and_placeholders() {
        let e = expand("push(${1:value})$0");
        assert_eq!(e.text, "push(value)");
        assert_eq!(e.stops, vec![5..10, 11..11]);
        assert_eq!(stops(&e), ["value", ""]);

        let e = expand("fn ${1:name}(${2:args}) {\n    $0\n}");
        assert_eq!(e.text, "fn name(args) {\n    \n}");
        assert_eq!(stops(&e), ["name", "args", ""]);
        assert_eq!(e.stops[2], 20..20, "$0 last");
    }

    #[test]
    fn without_a_final_stop_the_end_is_last() {
        let e = expand("map(|$1| $2)");
        assert_eq!(e.text, "map(|| )");
        assert_eq!(e.stops, vec![5..5, 7..7, 8..8]);
    }

    #[test]
    fn choices_variables_escapes_and_nesting() {
        assert_eq!(expand("${1|ref,mut|}").text, "ref");
        assert_eq!(expand("${TM_SELECTED_TEXT:x} $HOME").text, "x ");
        assert_eq!(expand(r"cost \$5 \} \\").text, r"cost $5 } \");
        let e = expand("${1:Vec<${2:T}>}");
        assert_eq!(e.text, "Vec<T>");
        assert_eq!(stops(&e), ["Vec<T>", "T", ""]);
        // Non-ASCII: ranges are chars.
        let e = expand("é${1:ü}");
        assert_eq!(e.stops[0], 1..2);
    }
}
