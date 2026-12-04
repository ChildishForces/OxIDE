//! Emmet's markup abbreviations (S23, IntelliJ's Emmet): `ul>li.item*3`
//! expanded with Tab into HTML (or JSX), and Surround with Emmet. The
//! syntax: elements (a name, `#id`, `.class`, `[attr=value …]`,
//! `{text}`), `>` a child, `+` a sibling, `^` back up a level, `(…)`
//! groups, `*N` repeats (`$` numbers them, `$$` padded), names left out
//! taken from the parent (`li` in a list, `td` in a row, `div` else).
//! The result is an LSP snippet: each empty attribute value and empty
//! element a tab stop, its later lines indented relative to the first.

/// Elements without a closing tag.
const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track",
    "wbr",
];

/// Attributes an element gets when none are written (Emmet's defaults).
const DEFAULT_ATTRS: &[(&str, &[(&str, &str)])] = &[
    ("a", &[("href", "")]),
    ("img", &[("src", ""), ("alt", "")]),
    ("input", &[("type", "text")]),
    ("form", &[("action", "")]),
    ("label", &[("for", "")]),
    ("link", &[("rel", "stylesheet"), ("href", "")]),
    ("iframe", &[("src", "")]),
    ("script", &[]),
    ("source", &[("src", "")]),
    (
        "area",
        &[("shape", ""), ("coords", ""), ("href", ""), ("alt", "")],
    ),
    ("meta", &[]),
];

/// HTML's elements: a name in JSX expands only if it's one of these (or
/// the abbreviation has more than a name), so an identifier doesn't.
const KNOWN: &[&str] = &[
    "a",
    "abbr",
    "address",
    "area",
    "article",
    "aside",
    "audio",
    "b",
    "blockquote",
    "body",
    "br",
    "button",
    "canvas",
    "caption",
    "code",
    "col",
    "colgroup",
    "dd",
    "details",
    "dialog",
    "div",
    "dl",
    "dt",
    "em",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "head",
    "header",
    "hr",
    "html",
    "i",
    "iframe",
    "img",
    "input",
    "label",
    "legend",
    "li",
    "link",
    "main",
    "mark",
    "meta",
    "nav",
    "noscript",
    "ol",
    "optgroup",
    "option",
    "p",
    "picture",
    "pre",
    "progress",
    "q",
    "s",
    "section",
    "select",
    "small",
    "source",
    "span",
    "strong",
    "sub",
    "summary",
    "sup",
    "table",
    "tbody",
    "td",
    "template",
    "textarea",
    "tfoot",
    "th",
    "thead",
    "time",
    "title",
    "tr",
    "u",
    "ul",
    "video",
];

/// Inline elements: an element without a name inside one is a `span`.
const INLINE: &[&str] = &[
    "a", "abbr", "b", "button", "code", "em", "i", "label", "mark", "q", "s", "small", "span",
    "strong", "sub", "sup", "u",
];

#[derive(Clone, Debug, Default)]
struct Node {
    name: String,
    id: Option<String>,
    classes: Vec<String>,
    attrs: Vec<(String, Option<String>)>,
    text: Option<String>,
    children: Vec<usize>,
    /// How many times (`*N`); 0: once per wrapped line (`*` alone).
    repeat: usize,
    group: bool,
}

struct Parser<'a> {
    s: &'a [char],
    at: usize,
    nodes: Vec<Node>,
}

impl Parser<'_> {
    fn peek(&self) -> Option<char> {
        self.s.get(self.at).copied()
    }

    fn word(&mut self, extra: &[char]) -> String {
        let start = self.at;
        while let Some(c) = self.peek() {
            if c.is_alphanumeric() || c == '$' || c == '@' || extra.contains(&c) {
                self.at += 1;
            } else {
                break;
            }
        }
        self.s[start..self.at].iter().collect()
    }

    /// Up to the closing `close` (`}`, `]`), which is taken.
    fn until(&mut self, close: char) -> Option<String> {
        let start = self.at;
        while let Some(c) = self.peek() {
            if c == close {
                let s: String = self.s[start..self.at].iter().collect();
                self.at += 1;
                return Some(s);
            }
            self.at += 1;
        }
        None
    }

    fn attrs(&mut self, n: &mut Node) -> Option<()> {
        // After `[`.
        loop {
            while self.peek() == Some(' ') {
                self.at += 1;
            }
            match self.peek()? {
                ']' => {
                    self.at += 1;
                    return Some(());
                }
                _ => {
                    let key = self.word(&['-', '_', ':', '.']);
                    if key.is_empty() {
                        return None;
                    }
                    let value = if self.peek() == Some('=') {
                        self.at += 1;
                        match self.peek()? {
                            q @ ('"' | '\'') => {
                                self.at += 1;
                                Some(self.until(q)?)
                            }
                            _ => Some(self.word(&['-', '_', ':', '.', '/', '#', '%'])),
                        }
                    } else {
                        None
                    };
                    n.attrs.push((key, value));
                }
            }
        }
    }

    fn element(&mut self) -> Option<usize> {
        let mut n = Node {
            repeat: 1,
            ..Default::default()
        };
        n.name = self.word(&['-', ':', '!']);
        let mut any = !n.name.is_empty();
        loop {
            match self.peek() {
                Some('#') => {
                    self.at += 1;
                    n.id = Some(self.word(&['-', '_']));
                }
                Some('.') => {
                    self.at += 1;
                    let c = self.word(&['-', '_']);
                    if c.is_empty() {
                        return None;
                    }
                    n.classes.push(c);
                }
                Some('[') => {
                    self.at += 1;
                    self.attrs(&mut n)?;
                }
                Some('{') => {
                    self.at += 1;
                    n.text = Some(self.until('}')?);
                }
                _ => break,
            }
            any = true;
        }
        if !any {
            return None;
        }
        self.nodes.push(n);
        Some(self.nodes.len() - 1)
    }

    fn term(&mut self) -> Option<usize> {
        let id = if self.peek() == Some('(') {
            self.at += 1;
            let kids = self.seq()?;
            if self.peek() != Some(')') {
                return None;
            }
            self.at += 1;
            self.nodes.push(Node {
                group: true,
                children: kids,
                repeat: 1,
                ..Default::default()
            });
            self.nodes.len() - 1
        } else {
            self.element()?
        };
        if self.peek() == Some('*') {
            self.at += 1;
            let digits = self.word(&[]);
            self.nodes[id].repeat = if digits.is_empty() {
                0
            } else {
                digits.parse().ok()?
            };
        }
        Some(id)
    }

    /// A sequence: its top-level ids.
    fn seq(&mut self) -> Option<Vec<usize>> {
        let mut tops = Vec::new();
        let mut parents: Vec<usize> = Vec::new();
        loop {
            let id = self.term()?;
            match parents.last() {
                Some(&p) => self.nodes[p].children.push(id),
                None => tops.push(id),
            }
            match self.peek() {
                Some('>') => {
                    self.at += 1;
                    parents.push(id);
                }
                Some('+') => self.at += 1,
                Some('^') => {
                    while self.peek() == Some('^') {
                        self.at += 1;
                        parents.pop();
                    }
                }
                _ => return Some(tops),
            }
        }
    }
}

fn parse(abbr: &str) -> Option<(Vec<Node>, Vec<usize>)> {
    let chars: Vec<char> = abbr.chars().collect();
    let mut p = Parser {
        s: &chars,
        at: 0,
        nodes: Vec::new(),
    };
    let tops = p.seq()?;
    (p.at == chars.len()).then_some((p.nodes, tops))
}

/// `$` numbers with `i` (`$$` padded to two places).
fn numbered(s: &str, i: usize) -> String {
    let mut out = String::new();
    let chars: Vec<char> = s.chars().collect();
    let mut k = 0;
    while k < chars.len() {
        if chars[k] == '$' {
            let mut n = 0;
            while k < chars.len() && chars[k] == '$' {
                n += 1;
                k += 1;
            }
            out.push_str(&format!("{i:0n$}"));
        } else {
            out.push(chars[k]);
            k += 1;
        }
    }
    out
}

/// Text for a snippet: `$`, `}` and `\` escaped.
fn esc(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('$', "\\$")
        .replace('}', "\\}")
}

struct Out<'a> {
    nodes: &'a [Node],
    unit: &'a str,
    jsx: bool,
    stop: usize,
    /// Text wrapped (Surround with Emmet), and the node it goes in.
    wrap: Option<(&'a [String], usize)>,
}

impl Out<'_> {
    fn next_stop(&mut self) -> String {
        self.stop += 1;
        format!("${}", self.stop)
    }

    fn implicit(parent: &str) -> &'static str {
        match parent {
            "ul" | "ol" => "li",
            "table" | "tbody" | "thead" | "tfoot" => "tr",
            "tr" => "td",
            "select" | "optgroup" => "option",
            "dl" => "dt",
            p if INLINE.contains(&p) => "span",
            _ => "div",
        }
    }

    /// Node `id` (each of its repeats), at `depth`, under `parent`.
    fn node(
        &mut self,
        id: usize,
        depth: usize,
        parent: &str,
        index: usize,
        lines: &mut Vec<String>,
    ) {
        let n = &self.nodes[id];
        let reps = match (n.repeat, self.wrap) {
            (0, Some((text, w))) if w == id => text.len(),
            (0, _) => 1,
            (r, _) => r,
        };
        for k in 0..reps {
            let i = if reps > 1 { k + 1 } else { index };
            if n.group {
                for &c in &n.children.clone() {
                    self.node(c, depth, parent, i, lines);
                }
                continue;
            }
            self.element(id, depth, parent, i, k, lines);
        }
    }

    fn element(
        &mut self,
        id: usize,
        depth: usize,
        parent: &str,
        i: usize,
        rep: usize,
        lines: &mut Vec<String>,
    ) {
        let n = self.nodes[id].clone();
        let indent = self.unit.repeat(depth);
        let name = if n.name.is_empty() {
            Self::implicit(parent).to_string()
        } else {
            numbered(&n.name, i)
        };
        let mut open = format!("<{name}");
        if let Some(idv) = &n.id {
            open.push_str(&format!(" id=\"{}\"", esc(&numbered(idv, i))));
        }
        if !n.classes.is_empty() {
            let key = if self.jsx { "className" } else { "class" };
            let cs: Vec<String> = n.classes.iter().map(|c| esc(&numbered(c, i))).collect();
            open.push_str(&format!(" {key}=\"{}\"", cs.join(" ")));
        }
        let defaults: Vec<(String, Option<String>)> = if n.attrs.is_empty() {
            DEFAULT_ATTRS
                .iter()
                .find(|(t, _)| *t == name)
                .map(|(_, a)| {
                    a.iter()
                        .map(|(k, v)| (k.to_string(), Some(v.to_string())))
                        .collect()
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        for (k, v) in n.attrs.iter().chain(&defaults) {
            let k = match (self.jsx, k.as_str()) {
                (true, "class") => "className",
                (true, "for") => "htmlFor",
                (_, k) => k,
            };
            let v = match v {
                Some(v) if !v.is_empty() => esc(&numbered(v, i)),
                _ => self.next_stop(),
            };
            open.push_str(&format!(" {k}=\"{v}\""));
        }
        let wrapped = self.wrap.filter(|(_, w)| *w == id).map(|(t, _)| t);
        if VOID.contains(&name.as_str()) {
            let close = if self.jsx { " />" } else { ">" };
            lines.push(format!("{indent}{open}{close}"));
            return;
        }
        open.push('>');
        let close = format!("</{name}>");
        if let Some(text) = wrapped {
            // One line per repeat (`li*`), else all of it inside.
            if n.repeat == 0 {
                let line = text.get(rep).map(String::as_str).unwrap_or("");
                lines.push(format!("{indent}{open}{}{close}", esc(line.trim())));
            } else if text.len() == 1 {
                lines.push(format!("{indent}{open}{}{close}", esc(text[0].trim())));
            } else {
                lines.push(format!("{indent}{open}"));
                for l in text {
                    lines.push(format!("{indent}{}{}", self.unit, esc(l)));
                }
                lines.push(format!("{indent}{close}"));
            }
            return;
        }
        if n.children.is_empty() {
            let inner = match &n.text {
                Some(t) => esc(&numbered(t, i)),
                None => self.next_stop(),
            };
            lines.push(format!("{indent}{open}{inner}{close}"));
            return;
        }
        let text = n.text.as_ref().map(|t| esc(&numbered(t, i)));
        lines.push(format!("{indent}{open}{}", text.unwrap_or_default()));
        for &c in &n.children {
            self.node(c, depth + 1, &name, i, lines);
        }
        lines.push(format!("{indent}{close}"));
    }
}

/// The deepest, last element: where Surround with Emmet's text goes.
fn innermost(nodes: &[Node], tops: &[usize]) -> Option<usize> {
    let mut at = *tops.last()?;
    loop {
        match nodes[at].children.last() {
            Some(&c) => at = c,
            None => return Some(at),
        }
    }
}

fn render(abbr: &str, unit: &str, jsx: bool, wrap: Option<&[String]>) -> Option<String> {
    let (nodes, tops) = parse(abbr)?;
    let target = innermost(&nodes, &tops)?;
    let mut out = Out {
        nodes: &nodes,
        unit,
        jsx,
        stop: 0,
        wrap: wrap.map(|w| (w, target)),
    };
    let mut lines = Vec::new();
    for &t in &tops {
        out.node(t, 0, "", 1, &mut lines);
    }
    Some(lines.join("\n"))
}

/// `abbr` expanded: a snippet, or `None` if it isn't an abbreviation.
/// In JSX a lone name expands only if it's an HTML element's.
pub fn expand(abbr: &str, unit: &str, jsx: bool) -> Option<String> {
    if abbr.is_empty() {
        return None;
    }
    let lone = abbr.chars().all(|c| c.is_ascii_alphanumeric());
    if jsx && lone && !KNOWN.contains(&abbr) {
        return None;
    }
    render(abbr, unit, jsx, None)
}

/// `text` (its lines) wrapped in `abbr` (Surround with Emmet).
pub fn wrap(abbr: &str, text: &str, unit: &str, jsx: bool) -> Option<String> {
    let lines: Vec<String> = text
        .trim_end_matches('\n')
        .lines()
        .map(str::to_string)
        .collect();
    render(abbr, unit, jsx, Some(&lines))
}

/// Where an abbreviation before the caret starts in `line` (the text
/// before the caret): after the last space outside brackets, braces and
/// quotes, and past a `>` that ends a tag.
pub fn abbreviation_start(line: &str) -> Option<usize> {
    let chars: Vec<(usize, char)> = line.char_indices().collect();
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut start = 0;
    for &(i, c) in chars.iter().rev() {
        if let Some(q) = quote {
            if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' if depth > 0 => quote = Some(c),
            ']' | '}' | ')' => depth += 1,
            '[' | '{' | '(' => depth -= 1,
            c if (c.is_whitespace() || c == '<' || c == ';' || c == ',') && depth <= 0 => {
                start = i + c.len_utf8();
                break;
            }
            _ => {}
        }
    }
    let rest = &line[start..];
    // Stopped at a tag's `<` (`<p>ul>li`): the abbreviation starts after
    // the tag's `>`.
    let start = if line[..start].ends_with('<') {
        start + rest.find('>')? + 1
    } else {
        start
    };
    let s = &line[start..];
    let first = s.chars().next()?;
    (first.is_alphabetic() || matches!(first, '.' | '#' | '(' | '[' | '{')).then_some(start)
}

/// Emmet for HTML (and templates): the platform's abbreviation hook.
pub fn contribution(
    extensions: Vec<&'static str>,
) -> oxide_workbench::language::AbbreviationContribution {
    oxide_workbench::language::AbbreviationContribution {
        extensions,
        expand: |line, unit| before_caret(line, unit, false),
        wrap: Some(|abbr, text, unit| wrap(abbr, text, unit, false)),
    }
}

/// Emmet for JSX: `className`, `htmlFor`, closed void tags.
pub fn jsx_contribution(
    extensions: Vec<&'static str>,
) -> oxide_workbench::language::AbbreviationContribution {
    oxide_workbench::language::AbbreviationContribution {
        extensions,
        expand: |line, unit| before_caret(line, unit, true),
        wrap: Some(|abbr, text, unit| wrap(abbr, text, unit, true)),
    }
}

/// The abbreviation before the caret in `line` and its expansion: its
/// start (bytes) and the snippet.
pub fn before_caret(line: &str, unit: &str, jsx: bool) -> Option<(usize, String)> {
    let start = abbreviation_start(line)?;
    let snippet = expand(&line[start..], unit, jsx)?;
    Some((start, snippet))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn x(a: &str) -> String {
        expand(a, "  ", false).unwrap()
    }

    #[test]
    fn abbreviations_expand() {
        assert_eq!(x("div"), "<div>$1</div>");
        assert_eq!(x("p.lead#intro"), "<p id=\"intro\" class=\"lead\">$1</p>");
        assert_eq!(
            x("ul>li.item$*3"),
            "<ul>\n  <li class=\"item1\">$1</li>\n  <li class=\"item2\">$2</li>\n  <li class=\"item3\">$3</li>\n</ul>"
        );
        assert_eq!(x("ul>.x"), "<ul>\n  <li class=\"x\">$1</li>\n</ul>");
        assert_eq!(x("a"), "<a href=\"$1\">$2</a>");
        assert_eq!(x("img"), "<img src=\"$1\" alt=\"$2\">");
        assert_eq!(x("a[href=/x]{Go}"), "<a href=\"/x\">Go</a>");
        assert_eq!(
            x("div>p+p^span"),
            "<div>\n  <p>$1</p>\n  <p>$2</p>\n</div>\n<span>$3</span>"
        );
        assert_eq!(
            x("(header>h1)+main"),
            "<header>\n  <h1>$1</h1>\n</header>\n<main>$2</main>"
        );
        assert_eq!(
            x("table>.r>.c"),
            "<table>\n  <tr class=\"r\">\n    <td class=\"c\">$1</td>\n  </tr>\n</table>"
        );
        assert_eq!(
            x("li#i$$*2"),
            "<li id=\"i01\">$1</li>\n<li id=\"i02\">$2</li>"
        );
        // JSX: className, htmlFor, closed void tags; identifiers stay.
        assert_eq!(
            expand("label.l+input", "  ", true).unwrap(),
            "<label className=\"l\" htmlFor=\"$1\">$2</label>\n<input type=\"text\" />"
        );
        assert_eq!(expand("useState", "  ", true), None);
        assert_eq!(expand("div", "  ", true).as_deref(), Some("<div>$1</div>"));
        // Not abbreviations.
        assert_eq!(expand("ul>", "  ", false), None);
        assert_eq!(expand("a..b", "  ", false), None);
    }

    #[test]
    fn the_abbreviation_before_the_caret() {
        assert_eq!(before_caret("    ul>li*2", "  ", false).unwrap().0, 4);
        assert_eq!(before_caret("<p>span.x", "  ", false).unwrap().0, 3);
        assert_eq!(
            before_caret("a[title=\"Hi there\"]", "  ", false)
                .unwrap()
                .0,
            0
        );
        assert_eq!(before_caret("text ", "  ", false), None);
    }

    #[test]
    fn surround_with_emmet() {
        assert_eq!(
            wrap("ul>li*", "One\nTwo\n", "  ", false).unwrap(),
            "<ul>\n  <li>One</li>\n  <li>Two</li>\n</ul>"
        );
        assert_eq!(
            wrap("div.box", "a\nb", "  ", false).unwrap(),
            "<div class=\"box\">\n  a\n  b\n</div>"
        );
        assert_eq!(
            wrap("strong", "$5", "  ", false).unwrap(),
            "<strong>\\$5</strong>"
        );
    }
}
