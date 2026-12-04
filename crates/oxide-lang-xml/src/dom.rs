//! XML read with every name, value and tag's place (S25): a tolerant
//! parser for the editor's needs (completion and checks while typing),
//! noting what isn't well-formed and going on.

use std::ops::Range;

/// An attribute: its name, value (as written, entities left) and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attr {
    pub name: String,
    pub name_range: Range<usize>,
    pub value: String,
    /// Inside the quotes.
    pub value_range: Range<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Element,
    Text,
    Comment,
    CData,
    Pi,
}

/// A node: an element (its tags), or text, a comment, CDATA or an
/// instruction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub kind: Kind,
    pub name: String,
    pub name_range: Range<usize>,
    pub attrs: Vec<Attr>,
    /// The start tag (or the whole node for others).
    pub start: Range<usize>,
    /// The end tag, if it has one.
    pub end: Option<Range<usize>>,
    pub self_closing: bool,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
}

impl Node {
    /// From its start to its end tag's end (or its start tag's).
    pub fn range(&self) -> Range<usize> {
        self.start.start..self.end.as_ref().map_or(self.start.end, |e| e.end)
    }

    /// Its content: between its tags.
    pub fn inner(&self) -> Range<usize> {
        self.start.end..self.end.as_ref().map_or(self.start.end, |e| e.start)
    }

    pub fn attr(&self, name: &str) -> Option<&Attr> {
        self.attrs.iter().find(|a| a.name == name)
    }

    /// Its name without a prefix.
    pub fn local(&self) -> &str {
        local(&self.name)
    }

    pub fn prefix(&self) -> Option<&str> {
        self.name.split_once(':').map(|(p, _)| p)
    }
}

pub fn local(name: &str) -> &str {
    name.rsplit_once(':').map_or(name, |(_, l)| l)
}

/// `<!DOCTYPE name PUBLIC "…" "system" [ subset ]>`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Doctype {
    pub name: String,
    pub system: Option<(String, Range<usize>)>,
    pub public: Option<String>,
    /// The internal subset and where it starts.
    pub subset: Option<(String, usize)>,
    pub range: Range<usize>,
}

#[derive(Clone, Debug, Default)]
pub struct Doc {
    pub nodes: Vec<Node>,
    /// Top-level nodes.
    pub top: Vec<usize>,
    pub doctype: Option<Doctype>,
    /// What isn't well-formed, and where.
    pub errors: Vec<(Range<usize>, String)>,
}

fn is_name_start(c: char) -> bool {
    c.is_alphabetic() || c == '_' || c == ':'
}

fn is_name(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | ':' | '-' | '.' | '\u{b7}')
}

struct Parser<'a> {
    t: &'a str,
    at: usize,
    doc: Doc,
    stack: Vec<usize>,
}

impl Parser<'_> {
    fn peek(&self) -> Option<char> {
        self.t[self.at..].chars().next()
    }

    fn starts(&self, s: &str) -> bool {
        self.t[self.at..].starts_with(s)
    }

    fn skip_space(&mut self) {
        while let Some(c) = self.peek()
            && c.is_whitespace()
        {
            self.at += c.len_utf8();
        }
    }

    fn name(&mut self) -> Option<(String, Range<usize>)> {
        let start = self.at;
        match self.peek() {
            Some(c) if is_name_start(c) => self.at += c.len_utf8(),
            _ => return None,
        }
        while let Some(c) = self.peek()
            && is_name(c)
        {
            self.at += c.len_utf8();
        }
        Some((self.t[start..self.at].to_string(), start..self.at))
    }

    fn error(&mut self, r: Range<usize>, msg: impl Into<String>) {
        self.doc.errors.push((r, msg.into()));
    }

    fn add(&mut self, node: Node) -> usize {
        let id = self.doc.nodes.len();
        let mut node = node;
        node.parent = self.stack.last().copied();
        match node.parent {
            Some(p) => self.doc.nodes[p].children.push(id),
            None => self.doc.top.push(id),
        }
        self.doc.nodes.push(node);
        id
    }

    fn other(&mut self, kind: Kind, open: &str, close: &str) {
        let start = self.at;
        self.at += open.len();
        let end = match self.t[self.at..].find(close) {
            Some(i) => self.at + i + close.len(),
            None => {
                let what = match kind {
                    Kind::Comment => "comment",
                    Kind::CData => "CDATA section",
                    _ => "instruction",
                };
                self.error(
                    start..start + open.len(),
                    format!("The {what} isn't closed"),
                );
                self.t.len()
            }
        };
        self.at = end;
        let name = if kind == Kind::Pi {
            self.t[start + 2..end]
                .split(|c: char| c.is_whitespace() || c == '?')
                .next()
                .unwrap_or("")
                .to_string()
        } else {
            String::new()
        };
        self.add(Node {
            kind,
            name,
            name_range: start..start,
            attrs: Vec::new(),
            start: start..end,
            end: None,
            self_closing: true,
            parent: None,
            children: Vec::new(),
        });
    }

    fn doctype(&mut self) {
        let start = self.at;
        self.at += "<!DOCTYPE".len();
        self.skip_space();
        let name = self.name().map(|n| n.0).unwrap_or_default();
        let mut d = Doctype {
            name,
            ..Default::default()
        };
        let literal = |p: &mut Self| -> Option<(String, Range<usize>)> {
            p.skip_space();
            let q = p.peek().filter(|c| *c == '"' || *c == '\'')?;
            let from = p.at + 1;
            let end = p.t[from..].find(q).map_or(p.t.len(), |i| from + i);
            p.at = (end + 1).min(p.t.len());
            Some((p.t[from..end].to_string(), from..end))
        };
        self.skip_space();
        if self.starts("PUBLIC") {
            self.at += 6;
            d.public = literal(self).map(|l| l.0);
            d.system = literal(self);
        } else if self.starts("SYSTEM") {
            self.at += 6;
            d.system = literal(self);
        }
        self.skip_space();
        if self.starts("[") {
            let from = self.at + 1;
            let end = self.t[from..].find("]").map_or(self.t.len(), |i| from + i);
            d.subset = Some((self.t[from..end].to_string(), from));
            self.at = (end + 1).min(self.t.len());
        }
        let end = self.t[self.at..]
            .find('>')
            .map_or(self.t.len(), |i| self.at + i + 1);
        self.at = end;
        d.range = start..end;
        self.doc.doctype = Some(d);
    }

    fn end_tag(&mut self) {
        let start = self.at;
        self.at += 2;
        let Some((name, nr)) = self.name() else {
            self.error(start..start + 2, "An end tag needs a name");
            return;
        };
        self.skip_space();
        if self.starts(">") {
            self.at += 1;
        } else {
            self.error(nr.clone(), "The end tag isn't closed with `>`");
        }
        let tag = start..self.at;
        // The open element it closes; any open inside it weren't closed.
        match self
            .stack
            .iter()
            .rposition(|n| self.doc.nodes[*n].name == name)
        {
            Some(i) => {
                for n in self.stack.split_off(i + 1).into_iter().rev() {
                    let r = self.doc.nodes[n].name_range.clone();
                    let nm = self.doc.nodes[n].name.clone();
                    self.error(r, format!("Element '{nm}' isn't closed"));
                }
                let n = self.stack.pop().expect("there");
                self.doc.nodes[n].end = Some(tag);
            }
            None => self.error(nr, format!("There's no open element '{name}' to close")),
        }
    }

    fn start_tag(&mut self) {
        let start = self.at;
        self.at += 1;
        let Some((name, nr)) = self.name() else {
            self.error(start..start + 1, "`<` needs an element's name after it");
            return;
        };
        let mut attrs: Vec<Attr> = Vec::new();
        let mut self_closing = false;
        loop {
            self.skip_space();
            if self.starts("/>") {
                self.at += 2;
                self_closing = true;
                break;
            }
            if self.starts(">") {
                self.at += 1;
                break;
            }
            if self.at >= self.t.len() || self.starts("<") {
                self.error(
                    nr.clone(),
                    format!("The start tag of '{name}' isn't closed"),
                );
                break;
            }
            let Some((an, ar)) = self.name() else {
                let c = self.peek().map_or(1, char::len_utf8);
                self.error(
                    self.at..self.at + c,
                    "An attribute's name was expected here",
                );
                self.at += c;
                continue;
            };
            self.skip_space();
            if !self.starts("=") {
                self.error(
                    ar.clone(),
                    format!("Attribute '{an}' needs `=` and a value"),
                );
                attrs.push(Attr {
                    name: an,
                    name_range: ar.clone(),
                    value: String::new(),
                    value_range: ar.end..ar.end,
                });
                continue;
            }
            self.at += 1;
            self.skip_space();
            let (value, vr) = match self.peek() {
                Some(q @ ('"' | '\'')) => {
                    let from = self.at + 1;
                    let end = self.t[from..]
                        .find([q, '<'])
                        .map_or(self.t.len(), |i| from + i);
                    if !self.t[end..].starts_with(q) {
                        self.error(ar.clone(), format!("The value of '{an}' isn't closed"));
                        self.at = end;
                    } else {
                        self.at = end + 1;
                    }
                    (self.t[from..end].to_string(), from..end)
                }
                _ => {
                    self.error(ar.clone(), format!("The value of '{an}' needs quotes"));
                    let from = self.at;
                    while let Some(c) = self.peek()
                        && !c.is_whitespace()
                        && c != '>'
                        && c != '/'
                    {
                        self.at += c.len_utf8();
                    }
                    (self.t[from..self.at].to_string(), from..self.at)
                }
            };
            if attrs.iter().any(|a| a.name == an) {
                self.error(ar.clone(), format!("Attribute '{an}' is there twice"));
            }
            attrs.push(Attr {
                name: an,
                name_range: ar,
                value,
                value_range: vr,
            });
        }
        if self.stack.is_empty()
            && self
                .doc
                .top
                .iter()
                .any(|t| self.doc.nodes[*t].kind == Kind::Element)
        {
            self.error(nr.clone(), "A document has one root element");
        }
        let id = self.add(Node {
            kind: Kind::Element,
            name,
            name_range: nr,
            attrs,
            start: start..self.at,
            end: None,
            self_closing,
            parent: None,
            children: Vec::new(),
        });
        if !self_closing {
            self.stack.push(id);
        }
    }

    fn text(&mut self) {
        let start = self.at;
        let end = self.t[start..]
            .find('<')
            .map_or(self.t.len(), |i| start + i);
        self.at = end;
        let s = &self.t[start..end];
        if self.stack.is_empty() {
            if !s.trim().is_empty() {
                let lead = s.len() - s.trim_start().len();
                self.error(
                    start + lead..start + s.trim_end().len(),
                    "Text isn't allowed outside the root element",
                );
            }
            return;
        }
        // Entities: the predefined ones, characters, and the DTD's.
        let mut i = 0;
        while let Some(j) = s[i..].find('&') {
            let a = i + j;
            let semi = s[a..].find(';').map(|k| a + k);
            match semi {
                Some(b) if b - a > 1 && s[a + 1..b].chars().all(|c| is_name(c) || c == '#') => {
                    let name = &s[a + 1..b];
                    let known = matches!(name, "lt" | "gt" | "amp" | "quot" | "apos")
                        || name.starts_with('#')
                        || self.doc.doctype.is_some();
                    if !known {
                        self.error(
                            start + a..start + b + 1,
                            format!("Entity '{name}' isn't declared"),
                        );
                    }
                    i = b + 1;
                }
                _ => {
                    self.error(start + a..start + a + 1, "`&` must be written `&amp;`");
                    i = a + 1;
                }
            }
        }
        self.add(Node {
            kind: Kind::Text,
            name: String::new(),
            name_range: start..start,
            attrs: Vec::new(),
            start: start..end,
            end: None,
            self_closing: true,
            parent: None,
            children: Vec::new(),
        });
    }
}

/// `text` read.
pub fn parse(text: &str) -> Doc {
    let mut p = Parser {
        t: text,
        at: 0,
        doc: Doc::default(),
        stack: Vec::new(),
    };
    while p.at < text.len() {
        if p.starts("<!--") {
            p.other(Kind::Comment, "<!--", "-->");
        } else if p.starts("<![CDATA[") {
            p.other(Kind::CData, "<![CDATA[", "]]>");
        } else if p.starts("<!DOCTYPE") {
            p.doctype();
        } else if p.starts("<?") {
            p.other(Kind::Pi, "<?", "?>");
        } else if p.starts("</") {
            p.end_tag();
        } else if p.starts("<") {
            p.start_tag();
        } else {
            p.text();
        }
    }
    for n in std::mem::take(&mut p.stack).into_iter().rev() {
        let r = p.doc.nodes[n].name_range.clone();
        let nm = p.doc.nodes[n].name.clone();
        p.error(r, format!("Element '{nm}' isn't closed"));
    }
    if !p.doc.nodes.iter().any(|n| n.kind == Kind::Element) && !text.trim().is_empty() {
        p.error(0..0, "There's no root element");
    }
    p.doc
}

impl Doc {
    /// The root element.
    pub fn root(&self) -> Option<usize> {
        self.top
            .iter()
            .copied()
            .find(|t| self.nodes[*t].kind == Kind::Element)
    }

    /// Element children of `n`.
    pub fn elements(&self, n: usize) -> impl Iterator<Item = usize> + '_ {
        self.nodes[n]
            .children
            .iter()
            .copied()
            .filter(|c| self.nodes[*c].kind == Kind::Element)
    }

    /// The innermost element whose start tag or content holds `at`.
    pub fn element_at(&self, at: usize) -> Option<usize> {
        let mut best = None;
        for (i, n) in self.nodes.iter().enumerate() {
            if n.kind == Kind::Element {
                let r = n.range();
                if r.start <= at && (at < r.end || (n.end.is_none() && !n.self_closing)) {
                    best = Some(i);
                }
            }
        }
        best
    }

    /// The namespace `prefix` (or the default, `None`) means at element
    /// `n`, from its and its ancestors' `xmlns` attributes.
    pub fn namespace(&self, n: usize, prefix: Option<&str>) -> Option<String> {
        let key = prefix.map_or("xmlns".to_string(), |p| format!("xmlns:{p}"));
        if prefix == Some("xml") {
            return Some("http://www.w3.org/XML/1998/namespace".into());
        }
        let mut cur = Some(n);
        while let Some(i) = cur {
            if let Some(a) = self.nodes[i].attr(&key) {
                return Some(a.value.clone());
            }
            cur = self.nodes[i].parent;
        }
        None
    }
}

/// `s` with the predefined and character entities replaced.
pub fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let after = &rest[i..];
        let Some(semi) = after.find(';') else {
            out.push_str(after);
            return out;
        };
        let name = &after[1..semi];
        let c = match name {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            n if n.starts_with("#x") => u32::from_str_radix(&n[2..], 16)
                .ok()
                .and_then(char::from_u32),
            n if n.starts_with('#') => n[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match c {
            Some(c) => out.push(c),
            None => out.push_str(&after[..=semi]),
        }
        rest = &after[semi + 1..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documents_read() {
        let t = "<?xml version=\"1.0\"?>\n<!DOCTYPE note SYSTEM \"note.dtd\" [<!ENTITY me \"x\">]>\n<note a=\"1\" b='2'><to>Tove</to><!-- c --><br/>&me;</note>\n";
        let d = parse(t);
        assert!(d.errors.is_empty(), "{:?}", d.errors);
        let root = d.root().unwrap();
        assert_eq!(d.nodes[root].name, "note");
        assert_eq!(d.nodes[root].attr("b").unwrap().value, "2");
        assert_eq!(
            d.elements(root)
                .map(|e| d.nodes[e].name.as_str())
                .collect::<Vec<_>>(),
            ["to", "br"]
        );
        let dt = d.doctype.as_ref().unwrap();
        assert_eq!(dt.system.as_ref().unwrap().0, "note.dtd");
        assert!(dt.subset.as_ref().unwrap().0.contains("ENTITY me"));
        let to = d.elements(root).next().unwrap();
        assert_eq!(&t[d.nodes[to].inner()], "Tove");
        assert_eq!(d.element_at(t.find("Tove").unwrap()), Some(to));
    }

    #[test]
    fn mistakes_found() {
        let errs = |t: &str| {
            parse(t)
                .errors
                .into_iter()
                .map(|(_, m)| m)
                .collect::<Vec<_>>()
        };
        assert_eq!(errs("<a><b></a>"), ["Element 'b' isn't closed"]);
        assert_eq!(
            errs("<a x=1 x=\"2\">&bad; & </a>"),
            [
                "The value of 'x' needs quotes",
                "Attribute 'x' is there twice",
                "Entity 'bad' isn't declared",
                "`&` must be written `&amp;`"
            ]
        );
        assert_eq!(
            errs("<a></b></a>"),
            ["There's no open element 'b' to close"]
        );
        assert_eq!(errs("<a/><b/>"), ["A document has one root element"]);
        assert_eq!(errs("<a>"), ["Element 'a' isn't closed"]);
        assert_eq!(
            errs("<a><!-- x</a>"),
            ["The comment isn't closed", "Element 'a' isn't closed"]
        );
        assert_eq!(unescape("a &lt; b &#65;&#x42;"), "a < b AB");
        let d = parse("<r xmlns=\"urn:d\" xmlns:p=\"urn:p\"><p:x/></r>");
        let x = d.elements(d.root().unwrap()).next().unwrap();
        assert_eq!(d.namespace(x, Some("p")).as_deref(), Some("urn:p"));
        assert_eq!(d.namespace(x, None).as_deref(), Some("urn:d"));
    }
}
