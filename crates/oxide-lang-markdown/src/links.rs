//! A Markdown document's headings and links (D-671): what the Markdown
//! server completes, follows, finds and renames. Links are CommonMark's
//! (inline, reference and their definitions, images), read with
//! pulldown-cmark; headings' anchors are GitHub's, as IntelliJ's are.

use std::ops::Range;
use std::path::{Component, Path, PathBuf};

use pulldown_cmark::{Event, LinkType, Options, Parser, Tag, TagEnd};

/// A heading: its level, its text (inline marks off), its anchor, its
/// line, and where its text is (bytes) in the document.
#[derive(Clone, Debug, PartialEq)]
pub struct Heading {
    pub level: usize,
    pub text: String,
    pub anchor: String,
    pub line: usize,
    pub text_range: Range<usize>,
    /// Whether its anchor is an explicit id (`{#id}`), not its text's.
    pub explicit_id: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkKind {
    /// `[text](dest)`.
    Inline,
    /// `![alt](dest)`.
    Image,
    /// `[text][label]`, `[label][]` or `[label]`: its destination is its
    /// definition's.
    Reference,
    /// `[label]: dest`.
    Definition,
}

/// A link: where it is (bytes), its destination as written and where
/// that is (empty for a reference, whose destination is its
/// definition's), and the label a reference or definition goes by.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub kind: LinkKind,
    pub range: Range<usize>,
    pub dest: String,
    pub dest_range: Range<usize>,
    pub label: Option<(String, Range<usize>)>,
}

impl Link {
    /// The destination's path part (before `#`), with where it is.
    pub fn path(&self) -> (&str, Range<usize>) {
        let p = self.dest.split('#').next().unwrap_or("");
        (p, self.dest_range.start..self.dest_range.start + p.len())
    }

    /// The destination's anchor (after `#`), with where it is.
    pub fn anchor(&self) -> Option<(&str, Range<usize>)> {
        let i = self.dest.find('#')?;
        let a = &self.dest[i + 1..];
        let start = self.dest_range.start + i + 1;
        Some((a, start..start + a.len()))
    }
}

/// A document's headings and links, in order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Doc {
    pub headings: Vec<Heading>,
    pub links: Vec<Link>,
}

impl Doc {
    /// The heading with `anchor`.
    pub fn heading(&self, anchor: &str) -> Option<&Heading> {
        let a = decode(anchor).to_lowercase();
        self.headings.iter().find(|h| h.anchor == a)
    }

    /// The definition of reference label `label`.
    pub fn definition(&self, label: &str) -> Option<&Link> {
        let l = normalize_label(label);
        self.links.iter().find(|k| {
            k.kind == LinkKind::Definition
                && k.label
                    .as_ref()
                    .is_some_and(|(x, _)| normalize_label(x) == l)
        })
    }

    /// The destination a link goes to: its own, or its definition's.
    pub fn dest_of<'a>(&'a self, link: &'a Link) -> Option<&'a str> {
        match link.kind {
            LinkKind::Reference => {
                let (label, _) = link.label.as_ref()?;
                Some(&self.definition(label)?.dest)
            }
            _ => Some(&link.dest),
        }
    }
}

/// A reference label as matched: case and runs of space folded.
pub fn normalize_label(label: &str) -> String {
    label
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// GitHub's anchor for a heading's text: lower case; letters, digits,
/// `-` and `_` kept, spaces made `-`, the rest dropped.
pub fn slug(text: &str) -> String {
    text.trim()
        .chars()
        .filter_map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                Some(c)
            } else if c == ' ' {
                Some('-')
            } else {
                None
            }
        })
        .flat_map(char::to_lowercase)
        .collect()
}

/// The options documents are read with.
pub fn options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_HEADING_ATTRIBUTES
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
}

/// Read `text`'s headings and links.
pub fn parse(text: &str) -> Doc {
    let parser = Parser::new_ext(text, options());
    let mut links = Vec::new();
    for (label, def) in parser.reference_definitions().iter() {
        let span = def.span.clone();
        let Some(src) = text.get(span.clone()) else {
            continue;
        };
        let Some(close) = src.find("]:") else {
            continue;
        };
        let after = close + 2;
        let ws = src[after..].len() - src[after..].trim_start().len();
        let mut at = after + ws;
        if src[at..].starts_with('<') {
            at += 1;
        }
        let len = written_len(&src[at..], &def.dest);
        let label_start = span.start + src.find('[').map_or(0, |i| i + 1);
        links.push(Link {
            kind: LinkKind::Definition,
            range: span.clone(),
            dest: src[at..at + len].to_string(),
            dest_range: span.start + at..span.start + at + len,
            label: Some((
                label.to_string(),
                label_start..span.start + close.max(label_start - span.start),
            )),
        });
    }
    let mut headings = Vec::new();
    // A heading being read: its level, explicit id, range and text.
    let mut heading: Option<(usize, Option<String>, Range<usize>, String)> = None;
    let mut seen: std::collections::HashMap<String, usize> = Default::default();
    for (event, range) in parser.into_offset_iter() {
        match event {
            Event::Start(Tag::Heading { level, id, .. }) => {
                heading = Some((
                    level as usize,
                    id.map(|i| i.to_string()),
                    range,
                    String::new(),
                ));
            }
            Event::Text(t) | Event::Code(t) => {
                if let Some((.., s)) = heading.as_mut() {
                    s.push_str(&t);
                }
            }
            Event::End(TagEnd::Heading(_)) => {
                if let Some((level, id, range, s)) = heading.take() {
                    let explicit_id = id.is_some();
                    let base = id.unwrap_or_else(|| slug(&s));
                    let n = seen.entry(base.clone()).or_insert(0);
                    let anchor = if *n == 0 {
                        base.clone()
                    } else {
                        format!("{base}-{n}")
                    };
                    *n += 1;
                    let line = text[..range.start].matches('\n').count();
                    headings.push(Heading {
                        level,
                        text: s.trim().to_string(),
                        anchor,
                        line,
                        text_range: heading_text_range(text, range),
                        explicit_id,
                    });
                }
            }
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                id,
                ..
            })
            | Event::Start(Tag::Image {
                link_type,
                dest_url,
                id,
                ..
            }) => {
                let image = text[range.clone()].starts_with('!');
                if let Some(l) = read_link(text, range, link_type, &dest_url, &id, image) {
                    links.push(l);
                }
            }
            _ => {}
        }
    }
    links.sort_by_key(|l| l.range.start);
    Doc { headings, links }
}

/// How many bytes of `src` the destination `dest` takes as written
/// (escapes and `%`-encoding may make it longer): up to the first
/// whitespace or `>`, or `)` that isn't nested.
fn written_len(src: &str, dest: &str) -> usize {
    if src.starts_with(dest) {
        return dest.len();
    }
    let mut depth = 0i32;
    for (i, c) in src.char_indices() {
        match c {
            '(' => depth += 1,
            ')' if depth == 0 => return i,
            ')' => depth -= 1,
            '>' => return i,
            c if c.is_whitespace() => return i,
            _ => {}
        }
    }
    src.len()
}

fn read_link(
    text: &str,
    range: Range<usize>,
    link_type: LinkType,
    dest: &str,
    id: &str,
    image: bool,
) -> Option<Link> {
    let src = text.get(range.clone())?;
    match link_type {
        LinkType::Inline => {
            // The destination follows the last `](` that's followed by it.
            let mut search = src.len();
            while let Some(i) = src[..search].rfind("](") {
                let mut at = i + 2;
                let ws = src[at..].len() - src[at..].trim_start().len();
                at += ws;
                if src[at..].starts_with('<') {
                    at += 1;
                }
                let len = written_len(&src[at..], dest);
                if len > 0 || dest.is_empty() {
                    return Some(Link {
                        kind: if image {
                            LinkKind::Image
                        } else {
                            LinkKind::Inline
                        },
                        range: range.clone(),
                        dest: src[at..at + len].to_string(),
                        dest_range: range.start + at..range.start + at + len,
                        label: None,
                    });
                }
                search = i;
            }
            None
        }
        LinkType::Reference
        | LinkType::ReferenceUnknown
        | LinkType::Collapsed
        | LinkType::CollapsedUnknown
        | LinkType::Shortcut
        | LinkType::ShortcutUnknown => {
            // `[text][label]`: the label's the last brackets'; otherwise
            // the first's.
            let label_range =
                if matches!(link_type, LinkType::Reference | LinkType::ReferenceUnknown) {
                    let open = src.rfind('[')?;
                    open + 1..src.len() - 1
                } else {
                    let open = src.find('[')?;
                    let close = src[open..].find(']')? + open;
                    open + 1..close
                };
            let label = if id.is_empty() {
                src.get(label_range.clone())?.to_string()
            } else {
                id.to_string()
            };
            Some(Link {
                kind: LinkKind::Reference,
                range: range.clone(),
                dest: String::new(),
                dest_range: range.end..range.end,
                label: Some((
                    label,
                    range.start + label_range.start..range.start + label_range.end,
                )),
            })
        }
        _ => None,
    }
}

/// Where a heading's text is: after its `#`s (and before closing ones),
/// or a setext heading's lines before its underline.
fn heading_text_range(text: &str, range: Range<usize>) -> Range<usize> {
    let src = &text[range.clone()];
    let first = src.lines().next().unwrap_or("");
    let t = first.trim_start();
    if t.starts_with('#') {
        let lead = first.len() - t.len();
        let hashes = t.bytes().take_while(|b| *b == b'#').count();
        let rest = &t[hashes..];
        let ws = rest.len() - rest.trim_start().len();
        let start = lead + hashes + ws;
        let body = first[start..].trim_end();
        let closed = body.trim_end_matches('#');
        let body = if closed.is_empty() || closed.ends_with([' ', '\t']) {
            closed.trim_end()
        } else {
            body
        };
        // Heading attributes (`{#id}`) aren't the text.
        let body = match body.rfind(" {") {
            Some(i) if body.ends_with('}') => body[..i].trim_end(),
            _ => body,
        };
        return range.start + start..range.start + start + body.len();
    }
    // Setext: every line but the underline.
    let body = src.trim_end_matches(['\n', '\r']);
    let end = body.rfind('\n').unwrap_or(body.len());
    let body = &src[..end];
    let lead = body.len() - body.trim_start().len();
    range.start + lead..range.start + body.trim_end().len()
}

/// The line of the heading `anchor` names in `text` (D-672).
pub fn anchor_line(text: &str, anchor: &str) -> Option<usize> {
    parse(text).heading(anchor).map(|h| h.line)
}

/// Whether a destination is in the project rather than on the web.
pub fn is_local(dest: &str) -> bool {
    let d = dest.trim();
    let scheme = d.find(':').is_some_and(|i| {
        i > 1
            && d[..i]
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    });
    !scheme && !d.starts_with("//")
}

/// `%`-encoding undone.
pub fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Some(v) = std::str::from_utf8(&b[i + 1..i + 3])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

/// `%`-encoding for what a link's path can't hold as is: spaces and
/// brackets.
pub fn encode(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            ' ' => out.push_str("%20"),
            '(' => out.push_str("%28"),
            ')' => out.push_str("%29"),
            _ => out.push(c),
        }
    }
    out
}

/// The file a link's path names, from the document at `from`: relative
/// to its folder, or to `root` when it starts with `/`. `None` for an
/// empty path (the document itself).
pub fn resolve(from: &Path, root: &Path, path: &str) -> Option<PathBuf> {
    let path = decode(path);
    if path.is_empty() {
        return None;
    }
    let joined = match path.strip_prefix('/') {
        Some(rest) => root.join(rest),
        None => from.parent()?.join(&path),
    };
    Some(normalize(&joined))
}

/// `..` and `.` taken out of a path, without asking the disk.
pub fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            c => out.push(c),
        }
    }
    out
}

/// `to` relative to folder `from` (both absolute and normalized), with
/// `/`s, as a link writes it.
pub fn relative(from_dir: &Path, to: &Path) -> String {
    let a: Vec<_> = from_dir.components().collect();
    let b: Vec<_> = to.components().collect();
    let common = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let mut parts: Vec<String> = Vec::new();
    for _ in common..a.len() {
        parts.push("..".into());
    }
    for c in &b[common..] {
        parts.push(c.as_os_str().to_string_lossy().into_owned());
    }
    parts.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_as_github() {
        assert_eq!(slug("Getting Started"), "getting-started");
        assert_eq!(slug("C++ & Rust: why?"), "c--rust-why");
        assert_eq!(slug("snake_case and-dash"), "snake_case-and-dash");
    }

    #[test]
    fn reads_headings_and_links() {
        let text = "# Title\n\nSee [the guide](docs/guide.md#install-it) and [here](#usage).\n\n![logo](img/logo%20big.png)\n\n## Usage ##\n\n[ref link][Guide] and [Guide][]\n\n[guide]: ./docs/guide.md\n\nUsage\n-----\n";
        let doc = parse(text);
        let h: Vec<_> = doc
            .headings
            .iter()
            .map(|h| (h.level, h.text.as_str(), h.anchor.as_str(), h.line))
            .collect();
        assert_eq!(
            h,
            [
                (1, "Title", "title", 0),
                (2, "Usage", "usage", 6),
                (2, "Usage", "usage-1", 12)
            ]
        );
        assert_eq!(&text[doc.headings[1].text_range.clone()], "Usage");
        assert_eq!(&text[doc.headings[2].text_range.clone()], "Usage");
        let l: Vec<_> = doc
            .links
            .iter()
            .map(|l| (l.kind, &text[l.dest_range.clone()]))
            .collect();
        assert_eq!(
            l,
            [
                (LinkKind::Inline, "docs/guide.md#install-it"),
                (LinkKind::Inline, "#usage"),
                (LinkKind::Image, "img/logo%20big.png"),
                (LinkKind::Reference, ""),
                (LinkKind::Reference, ""),
                (LinkKind::Definition, "./docs/guide.md"),
            ]
        );
        assert_eq!(doc.links[0].path().0, "docs/guide.md");
        assert_eq!(doc.links[0].anchor().unwrap().0, "install-it");
        let r = &doc.links[3];
        assert_eq!(&text[r.label.as_ref().unwrap().1.clone()], "Guide");
        assert_eq!(doc.dest_of(r), Some("./docs/guide.md"));
        let d = &doc.links[5];
        assert_eq!(&text[d.label.as_ref().unwrap().1.clone()], "guide");
    }

    #[test]
    fn paths() {
        let root = Path::new("/p");
        let from = Path::new("/p/docs/a.md");
        assert_eq!(
            resolve(from, root, "../README.md"),
            Some(PathBuf::from("/p/README.md"))
        );
        assert_eq!(
            resolve(from, root, "/src/x%20y.md"),
            Some(PathBuf::from("/p/src/x y.md"))
        );
        assert_eq!(resolve(from, root, ""), None);
        assert_eq!(
            relative(Path::new("/p/docs"), Path::new("/p/src/b.md")),
            "../src/b.md"
        );
        assert!(is_local("docs/a.md") && is_local("#x") && is_local("C:/x"));
        assert!(!is_local("https://x.org") && !is_local("mailto:a@b"));
    }
}
