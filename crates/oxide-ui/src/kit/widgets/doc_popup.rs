//! A documentation popup (D-085): Markdown (a language server's hover,
//! Quick Documentation, a completion's docs) rendered as wrapped
//! paragraphs, headings, lists, rules and code blocks. Code blocks are
//! highlighted by a [`CodeStyler`] its owner supplies (the syntax layer
//! knows the languages; kit doesn't). Long content scrolls.

use std::ops::Range;
use std::rc::Rc;

use oxide_render::{Color, Quad, Rect, ShapedLine, SpanStyle, TextStyle};
use pulldown_cmark::{Alignment, CodeBlockKind, Event as Md, Options, Parser, Tag, TagEnd};
use taffy::{Dimension, Style};

use crate::kit::widgets::basic::ui_style;
use crate::kit::{
    AccessCx, Action, DrawCx, Event, EventCx, MeasureCx, OverlayOptions, Placement, Widget,
    WidgetId, WidgetTree, actions,
};
use crate::theme;

pub const MAX_WIDTH: f32 = 560.0;
pub const MAX_HEIGHT: f32 = 340.0;
const PAD: f32 = 10.0;
/// Space between blocks in a popup; documents and chat get more
/// (`block_gap`, D-385).
const GAP: f32 = 7.0;
const SHADOW: f32 = 16.0;
const RADIUS: f32 = 8.0;
const CODE_PAD: f32 = 10.0;
const CODE_RADIUS: f32 = 4.0;
const LINK: crate::theme::Token = theme::LINK;
const BG: crate::theme::Token = theme::POPUP;
const CODE_BG: crate::theme::Token = theme::CODE_BLOCK;

/// Styles for the lines of a code block: `(language, code)` → per line,
/// byte ranges and styles. Empty for languages it doesn't know.
pub type CodeStyler = Rc<dyn Fn(&str, &str) -> Vec<Vec<(Range<usize>, SpanStyle)>>>;

/// Renders a code block of a diagram language as an SVG picture (D-384):
/// given its language and text, `None` if that language isn't a diagram's,
/// else the SVG or why it can't be drawn.
pub type DiagramRenderer = Rc<dyn Fn(&str, &str) -> Option<Result<String, String>>>;

/// A list level's indent, and the least room its bullet takes.
const LIST_STEP: f32 = 16.0;

/// The length of the bullet ("• ", "12. ") `text` starts with, if any.
fn marker_len(text: &str) -> usize {
    if text.starts_with("• ") {
        return "• ".len();
    }
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 && text[digits..].starts_with(". ") {
        digits + 2
    } else {
        0
    }
}

type Links = Vec<(Range<usize>, String)>;

/// A list item's text with its bullet in front again (rows of text).
fn with_marker(
    marker: &str,
    text: String,
    spans: Vec<(Range<usize>, SpanStyle)>,
    links: Links,
) -> (String, Vec<(Range<usize>, SpanStyle)>, Links) {
    if marker.is_empty() {
        return (text, spans, links);
    }
    let prefix = format!("{marker} ");
    let k = prefix.len();
    (
        prefix + &text,
        spans
            .into_iter()
            .map(|(r, s)| (r.start + k..r.end + k, s))
            .collect(),
        links
            .into_iter()
            .map(|(r, l)| (r.start + k..r.end + k, l))
            .collect(),
    )
}

/// A diagram's padding inside its box.
const DIAGRAM_PAD: f32 = 12.0;

#[derive(Clone, Debug, PartialEq)]
enum Block {
    Text {
        text: String,
        spans: Vec<(Range<usize>, SpanStyle)>,
        indent: f32,
        /// 0, or the heading's level (1–6).
        heading: u8,
        /// Link text (bytes) and where it goes.
        links: Vec<(Range<usize>, String)>,
        /// A list item's bullet ("•", "12."), drawn apart so the whole
        /// item's text hangs beside it; empty otherwise.
        marker: String,
        /// How many block quotes it's in (D-672).
        quote: u8,
        /// A task's checkbox, ticked or not, in its bullet's place
        /// (D-672).
        check: Option<bool>,
    },
    /// Images in a row (D-672): wrapped to the width, centred or not.
    Images {
        items: Vec<ImageItem>,
        center: bool,
        quote: u8,
    },
    Code {
        lines: Vec<String>,
        styles: Vec<Vec<(Range<usize>, SpanStyle)>>,
    },
    Rule,
    /// A diagram (D-384): its language and source, and the SVG drawn from
    /// them.
    Diagram {
        lang: String,
        source: String,
        svg: Rc<str>,
    },
    /// A table (D-269): its columns' alignments, and its rows (the first
    /// `head` of them the header), each a cell per column.
    Table {
        aligns: Vec<Alignment>,
        rows: Vec<Vec<Cell>>,
        head: usize,
    },
}

/// A table being read: its alignments, rows, the row, and how many rows
/// are its header.
type TableRead = (Vec<Alignment>, Vec<Vec<Cell>>, Vec<Cell>, usize);

/// A table's cell: its text, spans and links.
#[derive(Clone, Debug, PartialEq)]
struct Cell {
    text: String,
    spans: Vec<(Range<usize>, SpanStyle)>,
    links: Vec<(Range<usize>, String)>,
}

/// A signature's spans: its colours (gaps in default text), split where
/// the current parameter starts and ends; that bold, the rest faded.
fn signature_spans(
    text: &str,
    colours: &[(Range<usize>, SpanStyle)],
    active: Option<Range<usize>>,
) -> Vec<(Range<usize>, SpanStyle)> {
    let mut cuts = vec![0, text.len()];
    cuts.extend(colours.iter().flat_map(|(r, _)| [r.start, r.end]));
    cuts.extend(active.iter().flat_map(|r| [r.start, r.end]));
    cuts.retain(|&c| c <= text.len() && text.is_char_boundary(c));
    cuts.sort_unstable();
    cuts.dedup();
    cuts.windows(2)
        .map(|w| {
            let r = w[0]..w[1];
            let base = colours
                .iter()
                .find(|(c, _)| c.start <= r.start && r.end <= c.end)
                .map_or(SpanStyle::default(), |(_, s)| *s);
            let color = if base.color == SpanStyle::default().color {
                theme::CODE.get()
            } else {
                base.color
            };
            let current = active
                .as_ref()
                .is_some_and(|a| a.start <= r.start && r.end <= a.end);
            let style = SpanStyle {
                color: if current || active.is_none() {
                    color
                } else {
                    fade(color)
                },
                bold: current,
                family: Some(theme::MONO_FONT),
                ..base
            };
            (r, style)
        })
        .collect()
}

/// `c` most of the way toward the popup's background.
fn fade(c: Color) -> Color {
    let t = 0.45;
    let bg = BG.get();
    Color::rgba(
        bg.r + (c.r - bg.r) * t,
        bg.g + (c.g - bg.g) * t,
        bg.b + (c.b - bg.b) * t,
        c.a,
    )
}

/// The space before `cur` after `prev` (D-385): about a line between
/// paragraphs, more above a heading than below it, list items close
/// together. `roomy`: a document or chat; popups stay tighter.
fn block_gap(prev: &Block, cur: &Block, roomy: bool) -> f32 {
    let heading = |b: &Block| match b {
        Block::Text { heading, .. } => *heading,
        _ => 0,
    };
    let list_item =
        |b: &Block| matches!(b, Block::Text { indent, heading: 0, .. } if *indent > 0.0);
    let (h_prev, h_cur) = (heading(prev), heading(cur));
    let pick = |roomy_v: f32, tight_v: f32| if roomy { roomy_v } else { tight_v };
    if h_cur > 0 {
        return if h_cur <= 2 {
            pick(24.0, 10.0)
        } else {
            pick(18.0, 9.0)
        };
    }
    if h_prev > 0 {
        return pick(8.0, 4.0);
    }
    if list_item(prev) && list_item(cur) {
        return pick(4.0, 3.0);
    }
    pick(14.0, GAP)
}

/// Parse Markdown into blocks.
fn parse(
    markdown: &str,
    styler: Option<&CodeStyler>,
    diagrams: Option<&DiagramRenderer>,
) -> Vec<Block> {
    parse_full(markdown, styler, diagrams, None).0
}

/// An image a document shows (D-672): pixels, pixels made for a display
/// `scale` times as dense (a screenshot at 2x is shown at half its pixels'
/// size, D-1045), or a picture rasterized at the size it's shown.
pub enum DocImage {
    Pixels(oxide_render::Frame),
    Scaled(oxide_render::Frame, f32),
    Svg(Box<oxide_render::SvgImage>),
}

impl DocImage {
    /// Its own size (logical px, as a page's CSS pixels).
    pub fn size(&self) -> (f32, f32) {
        match self {
            DocImage::Pixels(f) => (f.width as f32, f.height as f32),
            DocImage::Scaled(f, scale) => {
                let scale = scale.max(1.0);
                (f.width as f32 / scale, f.height as f32 / scale)
            }
            DocImage::Svg(s) => s.size(),
        }
    }
}

/// Finds an image a document names (its `src`, as written): `None` if
/// there's none to show (D-672). Its owner knows where the document is
/// and reads files; kit doesn't. Called each time the text is parsed, so
/// it should keep what it loaded.
pub type ImageLoader = Rc<dyn Fn(&str) -> Option<Rc<DocImage>>>;

/// A loaded image, the same while it's the same one loaded.
#[derive(Clone)]
struct ImageRef(Rc<DocImage>);

impl PartialEq for ImageRef {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl std::fmt::Debug for ImageRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (w, h) = self.0.size();
        write!(f, "image {w}x{h}")
    }
}

/// An SVG written into the document as a `data:` address (S25: a
/// language server's Baseline badge in its hover), base64 or not.
fn data_svg(src: &str) -> Option<Rc<DocImage>> {
    let rest = src.strip_prefix("data:image/svg+xml")?;
    let (head, body) = rest.split_once(',')?;
    let text = if head.ends_with(";base64") {
        String::from_utf8(base64_decode(body)?).ok()?
    } else {
        percent_decoded(body)
    };
    oxide_render::SvgImage::parse(&text)
        .ok()
        .map(|svg| Rc::new(DocImage::Svg(Box::new(svg))))
}

fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let val = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        } as u32)
    };
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in s.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=') {
        acc = (acc << 6) | val(c)?;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

fn percent_decoded(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let Some(v) = s
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// An image in a run of them (D-672): where it's from, its alt text, the
/// link around it, the size the document asks for, and what was loaded.
#[derive(Clone, Debug, PartialEq)]
struct ImageItem {
    src: String,
    alt: String,
    link: Option<String>,
    width: Option<f32>,
    height: Option<f32>,
    image: Option<ImageRef>,
}

/// An image's shown size (D-672): its own (`natural`), or the size the
/// document asks for (one side given: the other kept in proportion), no
/// wider than `avail`.
fn fit_image(
    natural: (f32, f32),
    width: Option<f32>,
    height: Option<f32>,
    avail: f32,
) -> (f32, f32) {
    let (nw, nh) = natural;
    let (w0, h0) = match (width, height) {
        (Some(w), Some(h)) => (w, h),
        (Some(w), None) => (w, nh * w / nw),
        (None, Some(h)) => (nw * h / nh, h),
        (None, None) => (nw, nh),
    };
    if w0 > avail {
        (avail, h0 * avail / w0)
    } else {
        (w0, h0)
    }
}

/// What images that came after the text was shown changed
/// ([`DocPopup::images_arrived`], D-768).
#[derive(Clone, Debug, PartialEq)]
pub enum ImagesArrived {
    /// None came.
    Nothing,
    /// They fit where their placeholders were: only these rects (logical
    /// px from the widget's top left) need painting.
    Repaint(Vec<Rect>),
    /// One's size differs from its placeholder's: what follows moves, so
    /// the document is laid out again (measure it again, as `get_mut`
    /// does). Nothing is parsed or shaped again but the images.
    Relayout,
}

impl Block {
    /// How many block quotes it's in (D-672).
    fn quote(&self) -> u8 {
        match self {
            Block::Text { quote, .. } | Block::Images { quote, .. } => *quote,
            _ => 0,
        }
    }
}

/// A piece of raw HTML (D-672).
#[derive(Debug, PartialEq)]
enum Tok<'a> {
    Open {
        name: String,
        attrs: Vec<(String, String)>,
    },
    Close(String),
    Text(&'a str),
}

/// Raw HTML's tags and text, comments left out.
fn html_tokens(s: &str) -> Vec<Tok<'_>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < s.len() {
        let rest = &s[i..];
        if let Some(c) = rest.strip_prefix("<!--") {
            i += 4 + c.find("-->").map_or(c.len(), |e| e + 3);
            continue;
        }
        let tag_like = rest.starts_with('<')
            && rest[1..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic() || c == '/' || c == '!');
        if !tag_like {
            let end = rest[1..].find('<').map_or(rest.len(), |e| e + 1);
            out.push(Tok::Text(&rest[..end]));
            i += end;
            continue;
        }
        let Some(close) = rest.find('>') else {
            out.push(Tok::Text(rest));
            break;
        };
        let inner = rest[1..close].trim_end_matches('/').trim();
        i += close + 1;
        if let Some(name) = inner.strip_prefix('/') {
            out.push(Tok::Close(name.trim().to_ascii_lowercase()));
            continue;
        }
        if inner.starts_with('!') {
            continue; // a doctype
        }
        let name_end = inner
            .find(|c: char| c.is_whitespace())
            .unwrap_or(inner.len());
        let name = inner[..name_end].to_ascii_lowercase();
        let mut attrs = Vec::new();
        let mut a = inner[name_end..].trim_start();
        while !a.is_empty() {
            let key_end = a
                .find(|c: char| c == '=' || c.is_whitespace())
                .unwrap_or(a.len());
            let key = a[..key_end].to_ascii_lowercase();
            a = a[key_end..].trim_start();
            let mut value = String::new();
            if let Some(v) = a.strip_prefix('=') {
                let v = v.trim_start();
                let (val, rest) = match v.chars().next() {
                    Some(q @ ('"' | '\'')) => {
                        let body = &v[1..];
                        let e = body.find(q).unwrap_or(body.len());
                        (&body[..e], body.get(e + 1..).unwrap_or(""))
                    }
                    _ => {
                        let e = v.find(char::is_whitespace).unwrap_or(v.len());
                        (&v[..e], &v[e..])
                    }
                };
                value = decode_entities(val);
                a = rest.trim_start();
            }
            if !key.is_empty() {
                attrs.push((key, value));
            }
        }
        out.push(Tok::Open { name, attrs });
    }
    out
}

/// HTML's character references decoded: the named ones documents use,
/// and numeric ones.
fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.find(';').filter(|e| *e <= 10);
        let decoded = end.and_then(|e| {
            let name = &rest[1..e];
            let c = match name {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                "nbsp" => '\u{a0}',
                "copy" => '©',
                "reg" => '®',
                "trade" => '™',
                "mdash" => '—',
                "ndash" => '–',
                "hellip" => '…',
                "middot" => '·',
                "times" => '×',
                "rarr" => '→',
                "larr" => '←',
                _ => {
                    let n = name.strip_prefix('#')?;
                    let v = match n.strip_prefix(['x', 'X']) {
                        Some(h) => u32::from_str_radix(h, 16).ok()?,
                        None => n.parse().ok()?,
                    };
                    char::from_u32(v)?
                }
            };
            Some((c, e))
        });
        match decoded {
            Some((c, e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// A block quote's indent per level, and its bar's width (D-672).
const QUOTE_STEP: f32 = 16.0;
const QUOTE_BAR: f32 = 3.0;
/// A task's checkbox side (D-672).
const CHECK_SIDE: f32 = 13.0;
/// The space between images in a row (D-672).
const IMAGE_GAP: f32 = 4.0;

/// Reads Markdown into blocks, keeping where each block starts in it.
struct Reader<'a> {
    styler: Option<&'a CodeStyler>,
    diagrams: Option<&'a DiagramRenderer>,
    images: Option<&'a ImageLoader>,
    blocks: Vec<Block>,
    /// Where each block starts in the Markdown (bytes; D-673).
    sources: Vec<usize>,
    /// Where the block being read starts.
    source: usize,
    text: String,
    spans: Vec<(Range<usize>, SpanStyle)>,
    links: Links,
    bold: i32,
    italic: i32,
    strike: i32,
    under: i32,
    mono: i32,
    /// The links being read, innermost last.
    urls: Vec<String>,
    lists: Vec<Option<u64>>,
    heading: u8,
    quote: u8,
    /// The task being read: checked or not (D-672).
    check: Option<bool>,
    code: Option<(String, String)>,
    table: Option<TableRead>,
    in_head: bool,
    /// Images read and not yet placed, and the one whose alt text is
    /// being read (D-672).
    pending: Vec<ImageItem>,
    image: Option<ImageItem>,
    /// Images centred (HTML's `align="center"`), by depth.
    center: Vec<bool>,
    /// Inside HTML whose text isn't shown (`<script>`, `<style>`).
    hidden: bool,
}

/// Parse Markdown into blocks, with where each starts in it (D-673),
/// loading images through `images` (D-672).
fn parse_full(
    markdown: &str,
    styler: Option<&CodeStyler>,
    diagrams: Option<&DiagramRenderer>,
    images: Option<&ImageLoader>,
) -> (Vec<Block>, Vec<usize>) {
    let mut r = Reader {
        styler,
        diagrams,
        images,
        blocks: Vec::new(),
        sources: Vec::new(),
        source: 0,
        text: String::new(),
        spans: Vec::new(),
        links: Vec::new(),
        bold: 0,
        italic: 0,
        strike: 0,
        under: 0,
        mono: 0,
        urls: Vec::new(),
        lists: Vec::new(),
        heading: 0,
        quote: 0,
        check: None,
        code: None,
        table: None,
        in_head: false,
        pending: Vec::new(),
        image: None,
        center: Vec::new(),
        hidden: false,
    };
    let mut options = Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES;
    // `$…$` and `$$…$$` (S25), where something draws math.
    if diagrams.is_some() {
        options |= Options::ENABLE_MATH;
    }
    for (event, range) in Parser::new_ext(markdown, options).into_offset_iter() {
        r.event(event, range.start);
    }
    r.flush();
    (r.blocks, r.sources)
}

impl Reader<'_> {
    fn indent(&self) -> f32 {
        self.lists.len() as f32 * LIST_STEP
    }

    fn push(&mut self, block: Block) {
        self.blocks.push(block);
        self.sources.push(self.source);
    }

    /// Place the images read so far, as a row of their own.
    fn flush_images(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let items = std::mem::take(&mut self.pending);
        let center = self.center.last().copied().unwrap_or(false);
        self.push(Block::Images {
            items,
            center,
            quote: self.quote,
        });
    }

    /// The text read so far as a block (images before it first).
    /// Web addresses written out in the prose read so far made links
    /// (GitHub's autolinks, D-1161): over the whole paragraph or cell, as
    /// the parser splits text at entities (`&amp;`); never in code or in a
    /// link already.
    fn autolink(&mut self) {
        // Where addresses can't be: links and code, merged and in order.
        let mut kept: Vec<Range<usize>> = self
            .links
            .iter()
            .map(|(r, _)| r.clone())
            .chain(
                self.spans
                    .iter()
                    .filter(|(_, st)| st.family.is_some())
                    .map(|(r, _)| r.clone()),
            )
            .filter(|r| !r.is_empty())
            .collect();
        kept.sort_by_key(|r| r.start);
        let mut merged: Vec<Range<usize>> = Vec::with_capacity(kept.len());
        for r in kept {
            match merged.last_mut() {
                Some(m) if r.start <= m.end => m.end = m.end.max(r.end),
                _ => merged.push(r),
            }
        }
        // The prose between them, each stretch scanned on its own: an
        // address ends where code or a link follows without a space, and
        // the next one may come straight after.
        let mut found = Vec::new();
        let mut from = 0;
        for m in merged.iter().chain([&(self.text.len()..self.text.len())]) {
            if from < m.start {
                found.extend(bare_urls(&self.text, from..m.start));
            }
            from = from.max(m.end);
        }
        if found.is_empty() {
            return;
        }
        let mut spans = Vec::with_capacity(self.spans.len() + 2 * found.len());
        // Spans come in order (as the text was read): each address is
        // visited by the spans it crosses.
        let mut j = 0;
        for (sp, st) in std::mem::take(&mut self.spans) {
            let mut at = sp.start;
            while found.get(j).is_some_and(|u| u.end <= sp.start) {
                j += 1;
            }
            for u in found[j..].iter().take_while(|u| u.start < sp.end) {
                let (a, b) = (u.start.max(at), u.end.min(sp.end));
                if at < a {
                    spans.push((at..a, st));
                }
                let mut linked = st;
                linked.color = LINK.get();
                linked.underline = true;
                spans.push((a..b, linked));
                at = b;
            }
            if at < sp.end {
                spans.push((at..sp.end, st));
            }
        }
        self.spans = spans;
        for u in found {
            let url = self.text[u.clone()].to_string();
            self.links.push((u, url));
        }
        self.links.sort_by_key(|(r, _)| r.start);
    }

    fn flush(&mut self) {
        self.flush_images();
        self.autolink();
        let indent = self.indent();
        let t = self.text.trim_end().to_string();
        // A list item's bullet comes off its text (it's drawn apart).
        let k = if indent > 0.0 { marker_len(&t) } else { 0 };
        let (marker, t) = (t[..k].trim_end().to_string(), t[k..].to_string());
        if !t.trim().is_empty() {
            let len = t.len();
            let spans = std::mem::take(&mut self.spans)
                .into_iter()
                .filter(|(r, _)| r.end > k && r.start < len + k)
                .map(|(r, s)| (r.start.max(k) - k..r.end.min(len + k) - k, s))
                .collect();
            let links = std::mem::take(&mut self.links)
                .into_iter()
                .filter(|(r, _)| r.start >= k && r.start < len + k)
                .map(|(r, l)| (r.start - k..r.end - k, l))
                .collect();
            let check = self.check.take();
            self.push(Block::Text {
                text: t,
                spans,
                indent,
                heading: self.heading,
                links,
                marker,
                quote: self.quote,
                check,
            });
        }
        self.text.clear();
        self.spans.clear();
        self.links.clear();
    }

    /// Prose (or inline code) at the current style.
    fn push_text(&mut self, t: &str, is_code: bool) {
        if self.hidden || t.is_empty() {
            return;
        }
        if let Some(img) = self.image.as_mut() {
            img.alt.push_str(t);
            return;
        }
        if !self.pending.is_empty() {
            if t.trim().is_empty() {
                return;
            }
            self.flush_images();
        }
        let is_code = is_code || self.mono > 0;
        let url = self.urls.last().cloned();
        let link = url.is_some();
        let start = self.text.len();
        self.text.push_str(t);
        let style = SpanStyle {
            color: if link {
                LINK.get()
            } else if is_code {
                theme::CODE.get()
            } else if self.quote > 0 {
                theme::UI_TEXT_SECONDARY.get()
            } else {
                theme::POPUP_PROSE.get()
            },
            bold: self.bold > 0 || self.heading > 0 || self.in_head,
            italic: self.italic > 0,
            underline: link || self.under > 0,
            strikethrough: self.strike > 0,
            family: is_code.then_some(theme::MONO_FONT),
        };
        if let Some(url) = url {
            self.links.push((start..self.text.len(), url));
        }
        self.spans.push((start..self.text.len(), style));
    }

    /// An image read: loaded, and placed with the others in its row.
    fn image_done(&mut self, mut item: ImageItem) {
        item.image = self
            .images
            .and_then(|load| load(&item.src))
            .or_else(|| data_svg(&item.src))
            .map(ImageRef);
        if !self.text.trim().is_empty()
            && marker_len(self.text.trim_end()) != self.text.trim_end().len()
        {
            self.flush();
        }
        self.pending.push(item);
    }

    fn event(&mut self, event: Md, at: usize) {
        match event {
            Md::Start(
                Tag::Paragraph
                | Tag::Heading { .. }
                | Tag::CodeBlock(_)
                | Tag::Table(_)
                | Tag::BlockQuote(_)
                | Tag::HtmlBlock
                | Tag::FootnoteDefinition(_),
            ) if self.table.is_none() => {
                // Flushed below; the block starts here.
                if !matches!(event, Md::Start(Tag::Paragraph)) || self.text.is_empty() {
                    self.flush_at(at);
                }
            }
            Md::Rule | Md::Start(Tag::List(_) | Tag::Item) => self.flush_at(at),
            _ => {}
        }
        match event {
            Md::Start(Tag::Table(aligns)) => {
                self.flush();
                self.table = Some((aligns, Vec::new(), Vec::new(), 0));
            }
            Md::Start(Tag::TableHead) => self.in_head = true,
            Md::End(TagEnd::TableHead | TagEnd::TableRow) => {
                if let Some((_, rows, row, head)) = self.table.as_mut() {
                    rows.push(std::mem::take(row));
                    if self.in_head {
                        *head += 1;
                    }
                }
                self.in_head = false;
            }
            Md::Start(Tag::TableCell) => {
                self.text.clear();
                self.spans.clear();
                self.links.clear();
            }
            Md::End(TagEnd::TableCell) => {
                // Images in a cell: their alt text (D-672).
                for img in std::mem::take(&mut self.pending) {
                    self.push_text(&img.alt, false);
                }
                self.autolink();
                if let Some((_, _, row, _)) = self.table.as_mut() {
                    let t = self.text.trim_end().to_string();
                    let len = t.len();
                    row.push(Cell {
                        text: t,
                        spans: std::mem::take(&mut self.spans)
                            .into_iter()
                            .filter(|(r, _)| r.start < len)
                            .map(|(r, st)| (r.start..r.end.min(len), st))
                            .collect(),
                        links: std::mem::take(&mut self.links),
                    });
                    self.text.clear();
                }
            }
            Md::End(TagEnd::Table) => {
                if let Some((aligns, rows, _, head)) = self.table.take() {
                    self.push(Block::Table { aligns, rows, head });
                }
            }
            Md::Start(Tag::CodeBlock(kind)) => {
                self.flush();
                let lang = match kind {
                    CodeBlockKind::Fenced(l) => {
                        l.split(',').next().unwrap_or("").trim().to_string()
                    }
                    CodeBlockKind::Indented => String::new(),
                };
                self.code = Some((lang, String::new()));
            }
            Md::End(TagEnd::CodeBlock) => {
                if let Some((lang, body)) = self.code.take() {
                    self.code_block(lang, body);
                }
            }
            Md::Text(t) if self.code.is_some() => self.code.as_mut().unwrap().1.push_str(&t),
            Md::Start(Tag::Heading { level, .. }) => {
                self.flush();
                self.heading = level as u8;
            }
            Md::End(TagEnd::Heading(_)) => {
                self.flush();
                self.heading = 0;
            }
            Md::Start(Tag::BlockQuote(_)) => {
                self.flush();
                self.quote += 1;
            }
            Md::End(TagEnd::BlockQuote(_)) => {
                self.flush();
                self.quote = self.quote.saturating_sub(1);
            }
            Md::Start(Tag::List(start)) => {
                self.flush();
                self.lists.push(start);
            }
            Md::End(TagEnd::List(_)) => {
                self.flush();
                self.lists.pop();
            }
            Md::Start(Tag::Item) => {
                self.flush();
                self.check = None;
                let bullet = match self.lists.last_mut() {
                    Some(Some(n)) => {
                        *n += 1;
                        format!("{}. ", *n - 1)
                    }
                    _ => "• ".to_string(),
                };
                self.text.push_str(&bullet);
            }
            // A task: a checkbox instead of the bullet (D-672).
            Md::TaskListMarker(done) => {
                if self.text.ends_with("• ") {
                    self.text.truncate(self.text.len() - "• ".len());
                }
                self.check = Some(done);
            }
            Md::Start(Tag::Paragraph) => {
                // A list item's text continues after its bullet.
                if !self.text.ends_with(". ") && !self.text.ends_with("• ") && !self.text.is_empty()
                {
                    self.flush();
                }
            }
            Md::End(TagEnd::Paragraph | TagEnd::Item) => self.flush(),
            Md::Start(Tag::FootnoteDefinition(label)) => {
                self.flush();
                self.text.push_str(&format!("{label}. "));
                let n = self.text.len();
                self.spans
                    .push((0..n, SpanStyle::from(theme::UI_TEXT_SECONDARY.get())));
            }
            Md::End(TagEnd::FootnoteDefinition) => self.flush(),
            Md::FootnoteReference(label) => {
                let start = self.text.len();
                self.text.push_str(&format!("[{label}]"));
                self.spans
                    .push((start..self.text.len(), SpanStyle::from(LINK.get())));
            }
            Md::Start(Tag::Strong) => self.bold += 1,
            Md::End(TagEnd::Strong) => self.bold -= 1,
            Md::Start(Tag::Emphasis) => self.italic += 1,
            Md::End(TagEnd::Emphasis) => self.italic -= 1,
            Md::Start(Tag::Strikethrough) => self.strike += 1,
            Md::End(TagEnd::Strikethrough) => self.strike -= 1,
            Md::Start(Tag::Link { dest_url, .. }) => self.urls.push(dest_url.to_string()),
            Md::End(TagEnd::Link) => {
                self.urls.pop();
            }
            Md::Start(Tag::Image { dest_url, .. }) => {
                self.image = Some(ImageItem {
                    src: dest_url.to_string(),
                    alt: String::new(),
                    link: self.urls.last().cloned(),
                    width: None,
                    height: None,
                    image: None,
                });
            }
            Md::End(TagEnd::Image) => {
                if let Some(item) = self.image.take() {
                    self.image_done(item);
                }
            }
            Md::Text(t) => self.push_text(&t, false),
            Md::Code(t) => self.push_text(&t, true),
            // Math (S25): a display formula drawn as its own block, by the
            // diagram renderer's `math`; an inline one as its source, as
            // code.
            Md::DisplayMath(t) => {
                self.flush();
                self.code_block("math".into(), t.to_string());
            }
            Md::InlineMath(t) => self.push_text(&t, true),
            Md::SoftBreak => {
                if self.image.is_none() && self.pending.is_empty() {
                    self.text.push(' ');
                }
            }
            Md::HardBreak => self.text.push('\n'),
            Md::Rule => {
                self.flush();
                self.push(Block::Rule);
            }
            Md::Html(raw) => self.html(&raw, true),
            Md::InlineHtml(raw) => self.html(&raw, false),
            _ => {}
        }
    }

    /// Flush, and note that the next block starts at `at`.
    fn flush_at(&mut self, at: usize) {
        self.flush();
        self.source = at;
    }

    fn code_block(&mut self, lang: String, body: String) {
        let body = body.trim_end_matches('\n').to_string();
        // A diagram's language: its picture, or its source with why it
        // can't be drawn (D-384).
        match self.diagrams.and_then(|d| d(&lang, &body)) {
            Some(Ok(svg)) => {
                self.push(Block::Diagram {
                    lang,
                    source: body,
                    svg: svg.into(),
                });
                return;
            }
            Some(Err(e)) => {
                // One still being drawn elsewhere says so (S25: "Drawing
                // the diagram…"), muted.
                let pending = e.ends_with('…');
                let message = if pending {
                    e
                } else {
                    format!("Can't draw this diagram: {e}")
                };
                let len = message.len();
                let color = if pending {
                    theme::UI_TEXT_SECONDARY.get()
                } else {
                    theme::ERROR_TEXT.get()
                };
                self.push(Block::Code {
                    lines: body.lines().map(str::to_string).collect(),
                    styles: Vec::new(),
                });
                self.push(Block::Text {
                    text: message,
                    spans: vec![(0..len, SpanStyle::from(color))],
                    indent: 0.0,
                    heading: 0,
                    links: Vec::new(),
                    marker: String::new(),
                    quote: self.quote,
                    check: None,
                });
                return;
            }
            None => {}
        }
        let styles = self.styler.map(|s| s(&lang, &body)).unwrap_or_default();
        self.push(Block::Code {
            lines: body.lines().map(str::to_string).collect(),
            styles,
        });
    }

    /// Raw HTML (D-672): what OxIDE's renderer can draw of it (images,
    /// line breaks, emphasis, code, links, headings, paragraphs, rules,
    /// lists), its other tags dropped and their text kept. A block's text
    /// has its white space collapsed, as a browser's.
    fn html(&mut self, raw: &str, block: bool) {
        for tok in html_tokens(raw) {
            match tok {
                Tok::Text(t) => {
                    let t = decode_entities(t);
                    if block {
                        let mut collapsed = String::new();
                        for (i, w) in t.split_whitespace().enumerate() {
                            if i > 0 {
                                collapsed.push(' ');
                            }
                            collapsed.push_str(w);
                        }
                        if collapsed.is_empty() {
                            continue;
                        }
                        // A space between this and what's before, where
                        // the source had one.
                        let lead = t.starts_with(char::is_whitespace)
                            && !self.text.is_empty()
                            && !self.text.ends_with([' ', '\n']);
                        let trail = t.ends_with(char::is_whitespace);
                        if lead {
                            self.push_text(" ", false);
                        }
                        self.push_text(&collapsed, false);
                        if trail {
                            self.push_text(" ", false);
                        }
                    } else {
                        self.push_text(&t, false);
                    }
                }
                Tok::Open { name, attrs } => self.html_open(&name, &attrs),
                Tok::Close(name) => self.html_close(&name),
            }
        }
    }

    fn html_open(&mut self, name: &str, attrs: &[(String, String)]) {
        let attr = |k: &str| attrs.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str());
        let px = |k: &str| {
            attr(k)
                .filter(|v| !v.ends_with('%'))
                .and_then(|v| v.trim_end_matches("px").trim().parse::<f32>().ok())
        };
        match name {
            "br" => self.text.push('\n'),
            "b" | "strong" => self.bold += 1,
            "i" | "em" | "cite" => self.italic += 1,
            "s" | "del" | "strike" => self.strike += 1,
            "u" | "ins" => self.under += 1,
            "code" | "kbd" | "samp" | "tt" | "var" => self.mono += 1,
            "a" => self.urls.push(attr("href").unwrap_or("").to_string()),
            "img" => {
                let item = ImageItem {
                    src: attr("src").unwrap_or("").to_string(),
                    alt: attr("alt").unwrap_or("").to_string(),
                    link: self.urls.last().cloned(),
                    width: px("width"),
                    height: px("height"),
                    image: None,
                };
                self.image_done(item);
            }
            "script" | "style" => self.hidden = true,
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.flush();
                self.heading = name[1..].parse().unwrap_or(1);
            }
            "p" | "div" | "center" | "section" | "header" | "footer" | "details" | "figure"
            | "picture" | "table" | "tr" => {
                self.flush();
                let centred = name == "center"
                    || attr("align").is_some_and(|a| a.eq_ignore_ascii_case("center"));
                let inherited = self.center.last().copied().unwrap_or(false);
                self.center.push(centred || inherited);
            }
            "summary" => {
                self.flush();
                self.bold += 1;
            }
            "hr" => {
                self.flush();
                self.push(Block::Rule);
            }
            "blockquote" => {
                self.flush();
                self.quote += 1;
            }
            "ul" | "ol" => {
                self.flush();
                self.lists.push((name == "ol").then_some(1));
            }
            "li" => {
                self.flush();
                let bullet = match self.lists.last_mut() {
                    Some(Some(n)) => {
                        *n += 1;
                        format!("{}. ", *n - 1)
                    }
                    _ => "• ".to_string(),
                };
                self.text.push_str(&bullet);
            }
            "td" | "th" => {
                if !self.text.is_empty() {
                    self.text.push_str("  ");
                }
                if name == "th" {
                    self.bold += 1;
                }
            }
            _ => {}
        }
    }

    fn html_close(&mut self, name: &str) {
        match name {
            "b" | "strong" => self.bold = (self.bold - 1).max(0),
            "i" | "em" | "cite" => self.italic = (self.italic - 1).max(0),
            "s" | "del" | "strike" => self.strike = (self.strike - 1).max(0),
            "u" | "ins" => self.under = (self.under - 1).max(0),
            "code" | "kbd" | "samp" | "tt" | "var" => self.mono = (self.mono - 1).max(0),
            "a" => {
                self.urls.pop();
            }
            "script" | "style" => self.hidden = false,
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.flush();
                self.heading = 0;
            }
            "p" | "div" | "center" | "section" | "header" | "footer" | "details" | "figure"
            | "picture" | "table" | "tr" => {
                self.flush();
                self.center.pop();
            }
            "summary" => {
                self.flush();
                self.bold = (self.bold - 1).max(0);
            }
            "blockquote" => {
                self.flush();
                self.quote = self.quote.saturating_sub(1);
            }
            "ul" | "ol" => {
                self.flush();
                self.lists.pop();
            }
            "li" => self.flush(),
            "th" => self.bold = (self.bold - 1).max(0),
            _ => {}
        }
    }
}

/// What a rendered row of Markdown is (D-215).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocRowKind {
    Text,
    /// A line of a code block (drawn on its background).
    Code,
    Rule,
    Blank,
}

/// One row of Markdown rendered for an editor's fixed-height rows (a doc
/// comment shown in place, D-215): its text, styled spans (bytes) and
/// links, indented `indent` columns.
#[derive(Clone, Debug, PartialEq)]
pub struct DocRow {
    pub kind: DocRowKind,
    pub text: String,
    pub spans: Vec<(Range<usize>, SpanStyle)>,
    pub links: Vec<(Range<usize>, String)>,
    pub indent: usize,
}

/// Markdown as rows of at most `cols` characters: paragraphs, headings
/// and list items wrapped at spaces, code blocks a row per line (not
/// wrapped), rules; a blank row between blocks (not between a list's
/// items). Prose spans are in the UI font (narrower than the columns,
/// so it fits), code in the editor's.
pub fn render_rows(markdown: &str, styler: Option<&CodeStyler>, cols: usize) -> Vec<DocRow> {
    let cols = cols.max(8);
    let mut rows: Vec<DocRow> = Vec::new();
    let mut last_list = false;
    for block in parse(markdown, styler, None) {
        let in_list = matches!(&block, Block::Text { indent, .. } if *indent > 0.0);
        if !rows.is_empty() && !(in_list && last_list) {
            rows.push(DocRow {
                kind: DocRowKind::Blank,
                text: String::new(),
                spans: Vec::new(),
                links: Vec::new(),
                indent: 0,
            });
        }
        last_list = in_list;
        // Rows of text can't hold a picture: a diagram's source, as code.
        let block = match block {
            Block::Diagram { source, .. } => Block::Code {
                lines: source.lines().map(str::to_string).collect(),
                styles: Vec::new(),
            },
            // Nor images: their alt text (D-672).
            Block::Images { items, quote, .. } => {
                let text = items
                    .iter()
                    .map(|i| i.alt.as_str())
                    .collect::<Vec<_>>()
                    .join(" ");
                let len = text.len();
                Block::Text {
                    text,
                    spans: vec![(0..len, SpanStyle::from(theme::UI_TEXT_SECONDARY.get()))],
                    indent: 0.0,
                    heading: 0,
                    links: Vec::new(),
                    marker: String::new(),
                    quote,
                    check: None,
                }
            }
            b => b,
        };
        match block {
            Block::Text {
                text,
                spans,
                indent,
                links,
                marker,
                ..
            } => {
                // Rows of text show the bullet as text, its item's later
                // rows hanging under the text.
                let (text, spans, links) = with_marker(&marker, text, spans, links);
                let indent = (indent / LIST_STEP * 2.0).round() as usize;
                // A list item's later rows hang under its text, not its
                // bullet ("• ", "12. ").
                let hang = if text.starts_with("• ") {
                    2
                } else {
                    let digits = text.chars().take_while(char::is_ascii_digit).count();
                    if digits > 0 && text[digits..].starts_with(". ") {
                        digits + 2
                    } else {
                        0
                    }
                };
                let width = cols.saturating_sub(indent + hang).max(4);
                for (k, (a, b)) in wrap(&text, width).into_iter().enumerate() {
                    let indent = if k > 0 { indent + hang } else { indent };
                    let clip = |r: &Range<usize>| {
                        let (s, e) = (r.start.max(a), r.end.min(b));
                        (s < e).then(|| s - a..e - a)
                    };
                    let mut row_spans: Vec<(Range<usize>, SpanStyle)> = spans
                        .iter()
                        .filter_map(|(r, st)| {
                            let mut st = *st;
                            if st.family.is_none() {
                                st.family = Some(theme::ui_font());
                            }
                            Some((clip(r)?, st))
                        })
                        .collect();
                    // Gaps (the space a line break became) in the prose
                    // font too, or they'd take the editor's wider one.
                    let prose = SpanStyle {
                        color: theme::POPUP_PROSE.get(),
                        family: Some(theme::ui_font()),
                        ..SpanStyle::default()
                    };
                    row_spans.sort_by_key(|(r, _)| r.start);
                    let mut gaps = Vec::new();
                    let mut at = 0;
                    for (r, _) in &row_spans {
                        if r.start > at {
                            gaps.push((at..r.start, prose));
                        }
                        at = at.max(r.end);
                    }
                    if at < b - a {
                        gaps.push((at..b - a, prose));
                    }
                    row_spans.extend(gaps);
                    row_spans.sort_by_key(|(r, _)| r.start);
                    rows.push(DocRow {
                        kind: DocRowKind::Text,
                        text: text[a..b].to_string(),
                        spans: row_spans,
                        links: links
                            .iter()
                            .filter_map(|(r, u)| Some((clip(r)?, u.clone())))
                            .collect(),
                        indent,
                    });
                }
            }
            Block::Code { lines, styles } => {
                for (i, line) in lines.into_iter().enumerate() {
                    rows.push(DocRow {
                        kind: DocRowKind::Code,
                        spans: styles.get(i).cloned().unwrap_or_default(),
                        text: line,
                        links: Vec::new(),
                        indent: 1,
                    });
                }
            }
            // Made code and text above.
            Block::Diagram { .. } | Block::Images { .. } => {}
            Block::Rule => rows.push(DocRow {
                kind: DocRowKind::Rule,
                text: String::new(),
                spans: Vec::new(),
                links: Vec::new(),
                indent: 0,
            }),
            // In fixed rows: each table row's cells padded to their
            // column's width, between bars, in the code font (D-269).
            Block::Table {
                rows: table, head, ..
            } => {
                let ncols = table.iter().map(Vec::len).max().unwrap_or(0);
                let widths: Vec<usize> = (0..ncols)
                    .map(|c| {
                        table
                            .iter()
                            .map(|r| r.get(c).map_or(0, |x| x.text.chars().count()))
                            .max()
                            .unwrap_or(0)
                    })
                    .collect();
                for (n, row) in table.iter().enumerate() {
                    let mut line = String::new();
                    for (c, w) in widths.iter().enumerate() {
                        let cell = row.get(c).map_or("", |x| x.text.as_str());
                        let pad = w - cell.chars().count();
                        line.push_str(&format!(
                            "{}{cell}{} ",
                            if c == 0 { "" } else { "│ " },
                            " ".repeat(pad)
                        ));
                    }
                    let style = SpanStyle {
                        color: theme::TEXT.get(),
                        bold: n < head,
                        ..SpanStyle::default()
                    };
                    rows.push(DocRow {
                        kind: DocRowKind::Code,
                        text: line.trim_end().to_string(),
                        spans: vec![(0..line.trim_end().len(), style)],
                        links: Vec::new(),
                        indent: 1,
                    });
                }
            }
        }
    }
    if rows.is_empty() {
        rows.push(DocRow {
            kind: DocRowKind::Blank,
            text: String::new(),
            spans: Vec::new(),
            links: Vec::new(),
            indent: 0,
        });
    }
    rows
}

/// Byte ranges of `text` wrapped at spaces to `width` characters (a word
/// longer than that is split); hard breaks (`\n`) end a row.
fn wrap(text: &str, width: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut base = 0;
    for part in text.split('\n') {
        let chars: Vec<(usize, char)> = part.char_indices().collect();
        let mut start = 0; // char index
        while start < chars.len() {
            let end = (start + width).min(chars.len());
            let mut cut = end;
            if end < chars.len() {
                // Back to the last space, if there is one in the row.
                if let Some(sp) = (start + 1..end).rev().find(|&i| chars[i].1 == ' ') {
                    cut = sp;
                }
            }
            let byte = |i: usize| chars.get(i).map_or(part.len(), |c| c.0);
            out.push((base + byte(start), base + byte(cut)));
            start = cut;
            while start < chars.len() && chars[start].1 == ' ' {
                start += 1;
            }
        }
        if chars.is_empty() {
            out.push((base, base));
        }
        base += part.len() + 1;
    }
    out
}

/// A block laid out: its top (content y) and what to draw.
enum Laid {
    /// A table (D-269): its columns' left edges and widths, its rows'
    /// tops (and the bottom), how many are the header, and each cell's
    /// text where it goes (logical px, from the table's top-left).
    Table {
        y: f32,
        cols: Rc<Vec<(f32, f32)>>,
        rows: Rc<Vec<f32>>,
        head: usize,
        cells: Rc<Vec<(f32, f32, ShapedLine)>>,
        /// Index into `blocks`: its cells, row by row, are `cells`' (for
        /// their links).
        block: usize,
    },
    // Lines are shared with what's prepared (D-286): a width that reuses
    // a wrap copies nothing.
    Text {
        y: f32,
        x: f32,
        line: Rc<ShapedLine>,
        /// Index into `blocks`.
        block: usize,
        /// A list item's bullet and its x (logical px).
        bullet: Option<(f32, Rc<ShapedLine>)>,
        /// A task's checkbox: its x, and whether it's ticked (D-672).
        check: Option<(f32, bool)>,
    },
    /// A row or rows of images (D-672): each one's place (logical px from
    /// the content's top left) and its index in the block's items.
    Images {
        block: usize,
        rects: Rc<Vec<(Rect, usize)>>,
        /// The width they were fitted to (for an image that comes later,
        /// D-768).
        avail: f32,
    },
    /// A block quote's bar (D-672).
    Quote {
        x: f32,
        y: f32,
        h: f32,
    },
    Code {
        y: f32,
        h: f32,
        lines: Rc<Vec<ShapedLine>>,
        /// The widest line (logical px).
        text_w: f32,
        /// Scrolled horizontally by (logical px): wide examples clip and
        /// scroll on their own.
        scroll_x: f32,
        /// Index into `blocks`.
        block: usize,
        /// How many of its lines show, and whether it folds (`None`:
        /// short) and is unfolded (D-362).
        shown: usize,
        fold: Option<bool>,
    },
    Rule {
        y: f32,
    },
    /// A diagram (D-384): its box's top and height, and the picture's size
    /// in it (logical px).
    Diagram {
        y: f32,
        h: f32,
        size: (f32, f32),
        block: usize,
    },
}

/// An identifier in the popup: which laid block, which code line (for
/// code blocks), and its bytes in that text.
type WordAt = (usize, Option<usize>, Range<usize>);

/// The web addresses (`http://`, `https://`) written out in `text`, as
/// GitHub's autolinks find them (D-1161): from the scheme to the next space
/// or `<`, less trailing punctuation and a `)` that closes no `(` in it.
///
/// Only within `within` of `text`: each address ends by its end at the
/// latest (where code or a link begins), and whether one starts a word is
/// judged by the text before it, outside `within` too.
fn bare_urls(text: &str, within: Range<usize>) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut from = within.start;
    let text = &text[..within.end];
    while let Some(i) = text[from..].find("http").map(|i| from + i) {
        let rest = &text[i..];
        let scheme = ["https://", "http://"]
            .into_iter()
            .find(|s| rest.starts_with(s))
            .map(str::len);
        // Inside a word (`xhttp://`) isn't one.
        let starts_word = text[..i]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric());
        let (Some(scheme), true) = (scheme, starts_word) else {
            from = i + 4;
            continue;
        };
        let end = i + rest
            .find(|c: char| c.is_whitespace() || c == '<')
            .unwrap_or(rest.len());
        let end = i + url_len(&text[i..end]);
        if end > i + scheme {
            out.push(i..end);
        }
        from = end.max(i + scheme);
    }
    out
}

/// How much of `url` is the address: less trailing punctuation, and a
/// `)` that closes no `(` in it (GitHub's rule). Linear: the brackets are
/// counted once, then as each is cut.
fn url_len(url: &str) -> usize {
    let (open, mut close) = url.bytes().fold((0usize, 0usize), |(o, c), b| match b {
        b'(' => (o + 1, c),
        b')' => (o, c + 1),
        _ => (o, c),
    });
    let mut end = url.len();
    while let Some(last) = url[..end].chars().next_back() {
        if last == ')' && close > open {
            close -= 1;
        } else if !"?!.,:;*_~'\"".contains(last) {
            break;
        }
        end -= last.len_utf8();
    }
    end
}

/// Text selected in a [`DocPopup`] (its anchor and head), to carry over
/// to another made from the same Markdown ([`DocPopup::set_selection`]):
/// a chat's row rebuilt keeps what you'd selected in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DocSelection(Spot, Spot);

/// A place in the text (D-359): a laid block, its code line (0 for
/// prose), a byte in that text. Ordered as the text reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Spot {
    laid: usize,
    line: usize,
    byte: usize,
}

/// Whether `p` is in `r`.
fn inside(r: Rect, p: (f32, f32)) -> bool {
    p.0 >= r.x && p.0 < r.x + r.w && p.1 >= r.y && p.1 < r.y + r.h
}

/// A code block's copy button: its side, and how long its tick shows.
const COPY_BUTTON: f32 = 22.0;
const COPIED_FOR: std::time::Duration = std::time::Duration::from_millis(1500);
/// The copy button's fade (D-362, D-364): from the block's top right
/// corner, solid over the button, then fading out over `2 × FADE`.
const FADE: f32 = 12.0;
/// Code blocks longer than this many lines show only these at first, an
/// Expand bar under them (D-362).
const MAX_CODE_LINES: usize = 12;
/// The Expand / Show less bar's height, and the fade over a folded
/// block's last lines.
const BAR_H: f32 = 22.0;
const FOLD_FADE: f32 = 28.0;

/// Code lines' height (logical px).
fn code_line_h() -> f32 {
    (theme::UI_FONT_SIZE - 0.5) * 1.35
}

/// The identifier around byte `at` of `text`, if there is one.
fn ident_at(text: &str, at: usize) -> Option<Range<usize>> {
    let is_ident = |c: char| c.is_alphanumeric() || c == '_';
    let at = at.min(text.len());
    let start = text[..at]
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_ident(*c))
        .last()
        .map_or(at, |(i, _)| i);
    let end = text[at..]
        .char_indices()
        .find(|(_, c)| !is_ident(*c))
        .map_or(text.len(), |(i, _)| at + i);
    let word = &text[start..end];
    (!word.is_empty() && !word.starts_with(|c: char| c.is_ascii_digit())).then_some(start..end)
}

/// Called with a link's target when it's clicked.
pub type OnLink = Rc<dyn Fn(&str)>;

/// A paragraph's last wrap and the widths it holds at (D-286).
type LastWrap = (Rc<ShapedLine>, Range<f32>);

/// A block shaped for laying out at any width (D-268).
enum Prepared {
    /// A paragraph shaped once, and its last wrap with the widths that
    /// wrap holds at (D-286): within them it isn't wrapped again.
    Text(Box<(oxide_render::TextBlock, Option<LastWrap>)>),
    Code(Rc<Vec<ShapedLine>>),
    /// A table's cells, by row, and its last layout with the least width
    /// it holds at (it fit at its columns' natural widths, so any width as
    /// wide lays it out the same; D-286).
    Table(Vec<Vec<oxide_render::TextBlock>>, Option<(f32, TableLaid)>),
    /// A diagram's picture, and its raster at a width (device px) shown
    /// as a surface (D-384); `None` if its SVG doesn't parse.
    Diagram(
        Option<Rc<oxide_render::SvgImage>>,
        Option<(u32, oxide_render::Surface)>,
    ),
    /// Each image's surface, and the width (device px) it was rasterized
    /// at (D-672).
    Images(Vec<Option<(u32, oxide_render::Surface)>>),
}

/// A table's cell padding (OpenIDEA's 4 × 8 px) and its columns' least
/// width before they wrap.
const CELL_MIN: f32 = 60.0;

/// How a table looks (D-471): its cells' padding (across, down) and its
/// corners' radius.
#[derive(Clone, Copy, Debug, PartialEq)]
struct TableLook {
    pad: (f32, f32),
    radius: f32,
}

/// Tables by default: room around each cell, rounder corners.
const TABLE: TableLook = TableLook {
    pad: (12.0, 7.0),
    radius: 8.0,
};
/// [`DocPopup::dense`]'s: tight cells, nearly square corners (as tables
/// were before D-471).
const TABLE_DENSE: TableLook = TableLook {
    pad: (8.0, 4.0),
    radius: 3.0,
};

/// A table laid out: its columns, its rows' tops, its cells' text.
type TableLaid = (
    Rc<Vec<(f32, f32)>>,
    Rc<Vec<f32>>,
    Rc<Vec<(f32, f32, ShapedLine)>>,
);

/// [`lay_out_table`], and the least width it holds at if its columns took
/// their natural widths (D-286).
fn lay_out_table_holding(
    text: &mut oxide_render::TextSystem,
    cells: &mut [Vec<oxide_render::TextBlock>],
    aligns: &[Alignment],
    head: usize,
    width: f32,
    scale: f32,
    look: TableLook,
) -> (TableLaid, Option<f32>) {
    let (cols, rows, laid, natural) = lay_out_table(text, cells, aligns, head, width, scale, look);
    let total: f32 = cols.last().map_or(0.0, |c| c.0 + c.1);
    // Its columns at their natural widths: any width at least that lays
    // it out the same. Squeezed columns fill this width only (`None`):
    // taken for wider ones, a table laid out while measured at a popup's
    // width stayed that narrow (D-473).
    let holds = natural.then_some(total);
    ((Rc::new(cols), Rc::new(rows), Rc::new(laid)), holds)
}

/// Column widths that fill `width` (D-473): each column its goal up to
/// one cap, the same for all, and at least its min. Columns that want
/// less than the cap keep all they want; only the longest are held to it
/// and wrap. Whole px; what rounding leaves over goes a px each to the
/// held columns, so the table is exactly `width` wide (unless the mins
/// alone are wider, when it's theirs).
fn fill_columns(mins: &[f32], goals: &[f32], width: f32) -> Vec<f32> {
    let at = |cap: f32| -> Vec<f32> {
        mins.iter()
            .zip(goals)
            .map(|(m, g)| g.min(cap).max(*m).floor())
            .collect()
    };
    let room = width.floor();
    let (mut lo, mut hi) = (0.0f32, goals.iter().copied().fold(0.0, f32::max));
    for _ in 0..40 {
        let mid = (lo + hi) / 2.0;
        if at(mid).iter().sum::<f32>() <= room {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let mut widths = at(lo);
    let mut left = room - widths.iter().sum::<f32>();
    // The held columns, widest goal first, take a px each.
    let mut held: Vec<usize> = (0..widths.len())
        .filter(|&i| goals[i] > widths[i])
        .collect();
    held.sort_by(|&a, &b| goals[b].total_cmp(&goals[a]));
    while left >= 1.0 && !held.is_empty() {
        for &i in &held {
            if left < 1.0 {
                break;
            }
            if widths[i] < goals[i] {
                widths[i] += 1.0;
                left -= 1.0;
            }
        }
        held.retain(|&i| widths[i] < goals[i]);
    }
    widths
}

/// A table laid out in `width` (D-269): columns as wide as their widest
/// cell if they all fit, else each as wide as its longest word if that
/// fits (D-472), else at least `CELL_MIN` (words breaking), and the rest
/// of the room filled up to one cap (`fill_columns`, D-473): the longest
/// columns wrap, the short ones keep their width. Returns
/// the columns' (left, width), the rows' tops (and the bottom), each
/// cell's text where it goes (aligned as its column says), and whether
/// the columns are at their natural widths.
#[allow(clippy::type_complexity)]
fn lay_out_table(
    text: &mut oxide_render::TextSystem,
    cells: &mut [Vec<oxide_render::TextBlock>],
    aligns: &[Alignment],
    head: usize,
    width: f32,
    scale: f32,
    look: TableLook,
) -> (Vec<(f32, f32)>, Vec<f32>, Vec<(f32, f32, ShapedLine)>, bool) {
    let _ = head;
    let pad = look.pad;
    let ncols = cells.iter().map(Vec::len).max().unwrap_or(0);
    // Each column's natural width (its widest cell on one line) and the
    // least it holds without breaking a word (its longest word, D-472).
    let mut natural = vec![0.0f32; ncols];
    let mut words = vec![0.0f32; ncols];
    for row in cells.iter_mut() {
        for (c, cell) in row.iter_mut().enumerate() {
            let line = text.wrap_block(cell, 1.0e6);
            natural[c] = natural[c].max(line.width / scale + 2.0 * pad.0);
            words[c] = words[c].max((cell.content_widths().0 + 2.0 * pad.0).ceil());
        }
    }
    for (w, n) in words.iter_mut().zip(&natural) {
        *w = w.min(n.ceil());
    }
    // Whole px each, and they must still fit once rounded up.
    let total: f32 = natural.iter().map(|w| w.ceil()).sum();
    let fits = total <= width || ncols == 0;
    let widths: Vec<f32> = if fits {
        natural.iter().map(|w| w.ceil()).collect()
    } else {
        // Every column as wide as its longest word if they all fit that
        // way (no word broken), the rest filled up to a cap. Else words
        // break where they must: each column at least `CELL_MIN` (or its
        // longest word if less), filled towards its longest word.
        let whole = words.iter().sum::<f32>() <= width;
        let mins: Vec<f32> = if whole {
            words.clone()
        } else {
            words.iter().map(|w| w.min(CELL_MIN)).collect()
        };
        // Whole px, as the mins are: a goal a fraction under its min
        // would take the column a px short of its word.
        let goals: Vec<f32> = if whole { &natural } else { &words }
            .iter()
            .zip(&mins)
            .map(|(g, m)| g.ceil().max(*m))
            .collect();
        fill_columns(&mins, &goals, width)
    };
    let mut cols = Vec::with_capacity(ncols);
    let mut x = 0.0;
    for w in &widths {
        cols.push((x, *w));
        x += w;
    }
    let mut tops = vec![0.0f32];
    let mut laid = Vec::new();
    let mut y = 0.0;
    for row in cells.iter_mut() {
        let mut h = 0.0f32;
        let mut lines = Vec::new();
        for (c, cell) in row.iter_mut().enumerate() {
            let inner = (widths[c] - 2.0 * pad.0).max(1.0);
            let line = text.wrap_block(cell, inner);
            h = h.max(line.height / scale);
            lines.push((c, line));
        }
        for (c, line) in lines {
            let (left, w) = cols[c];
            let lw = line.width / scale;
            let x = match aligns.get(c) {
                Some(Alignment::Right) => left + w - pad.0 - lw,
                Some(Alignment::Center) => left + (w - lw) / 2.0,
                _ => left + pad.0,
            };
            laid.push((x.max(left + pad.0), y + pad.1, line));
        }
        y += h + 2.0 * pad.1;
        tops.push(y);
    }
    (cols, tops, laid, fits)
}

pub struct DocPopup {
    blocks: Vec<Block>,
    /// The Markdown it was made from and its code colours, read again
    /// when the theme changes: its text's colours are the theme's as it
    /// was read (D-688).
    source: Option<(String, Option<CodeStyler>)>,
    /// Draws diagrams' code blocks as pictures (D-384).
    diagrams: Option<DiagramRenderer>,
    on_link: Option<OnLink>,
    /// Called with an identifier ⌘-clicked in code (go to its
    /// declaration).
    pub on_word: Option<OnLink>,
    /// The identifier under the mouse while ⌘ is held (underlined).
    cmd_word: Option<WordAt>,
    /// Where the mouse last was (window px): sideways scrolling goes to
    /// the code block under it.
    mouse: (f32, f32),
    laid: Vec<Laid>,
    laid_scale: f32,
    /// Each block shaped once at `prepared_scale` (D-268): prose to wrap
    /// at any width, code as its lines; a new width only re-wraps.
    prepared: Vec<Option<Prepared>>,
    prepared_scale: f32,
    /// In place: its size at widths already measured (taffy asks at more
    /// than one width a layout).
    sizes: Vec<(f32, (f32, f32))>,
    /// The widest it may be (the room it's given, up to `MAX_WIDTH`).
    max_w: f32,
    content_w: f32,
    content_h: f32,
    scroll: f32,
    bounds: Rect,
    /// Shown in place (a chat message, D-259) rather than as a popup: no
    /// frame or padding, as wide as it's given, as tall as its content,
    /// scrolled by what holds it.
    embedded: bool,
    /// Tables tight, with nearly square corners (D-471).
    dense: bool,
    /// In place, only as wide as its text needs (up to what it's given):
    /// a chat bubble that fits its message (D-277).
    fit: bool,
    /// A document (a file's preview, D-316): headings sized by level.
    document: bool,
    /// Text selected (D-359): where it began and where it ends (`None`,
    /// or both the same: nothing), and whether a drag is selecting.
    selection: Option<(Spot, Spot)>,
    selecting: bool,
    /// The code block under the mouse (its copy button shows), and the one
    /// just copied (a tick for a moment).
    hover_code: Option<usize>,
    copied: Option<(usize, std::time::Instant)>,
    /// Long code blocks unfolded (by block), and the one whose Expand bar
    /// is under the mouse (D-362).
    unfolded: std::collections::HashSet<usize>,
    hover_bar: Option<usize>,
    /// Loads the images a document names (D-672).
    images: Option<ImageLoader>,
    /// Its own look (S25: a preview's font size and CSS).
    look: DocLook,
    /// Where each block starts in the Markdown (bytes), and where each
    /// was laid out (content y, top and bottom): for keeping a preview
    /// level with its source (D-673).
    sources: Vec<usize>,
    block_y: Vec<(f32, f32)>,
}

/// A heading's anchor, as links name it: lower case, words joined by `-`,
/// other marks dropped (`Multiple carets` → `multiple-carets`).
pub fn anchor_of(heading: &str) -> String {
    let mut out = String::new();
    for c in heading.trim().chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
        } else if (c.is_whitespace() || c == '-' || c == '_') && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

/// A heading's anchor as GitHub writes it (a document's `#section`
/// links, D-672): lower case; letters, digits, `-` and `_` kept, each
/// space a `-`, other marks dropped (`C++ & Rust` → `c--rust`).
pub fn github_anchor(heading: &str) -> String {
    heading
        .trim()
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
            _ => None,
        })
        .flat_map(char::to_lowercase)
        .collect()
}

/// Show `markdown` as a popup next to `anchor` (below it, or above if
/// there's no room). Escape or a click elsewhere closes it.
pub fn show(
    tree: &mut WidgetTree,
    markdown: &str,
    styler: Option<&CodeStyler>,
    on_link: Option<OnLink>,
    anchor: Rect,
    placement: Placement,
) -> WidgetId {
    show_with(
        tree,
        DocPopup::new(markdown, styler),
        on_link,
        anchor,
        placement,
    )
}

/// Show `markdown` beside the overlay `beside` (e.g. a completion lookup) without
/// taking keys: the keyboard stays where it was. A click elsewhere closes
/// it; its owner closes it otherwise.
pub fn show_passive(
    tree: &mut WidgetTree,
    markdown: &str,
    styler: Option<&CodeStyler>,
    beside: WidgetId,
) -> WidgetId {
    tree.show_overlay(
        DocPopup::new(markdown, styler),
        Rect::default(),
        OverlayOptions {
            placement: Placement::Beside(beside),
            gap: 4.0,
            takes_keys_first: false,
            dismiss_on_outside_click: true,
            window: Default::default(),
        },
    )
}

/// [`show`] a popup already made (e.g. with `on_word` set).
pub fn show_with(
    tree: &mut WidgetTree,
    mut popup: DocPopup,
    on_link: Option<OnLink>,
    anchor: Rect,
    placement: Placement,
) -> WidgetId {
    popup.on_link = on_link;
    tree.show_overlay(
        popup,
        anchor,
        OverlayOptions {
            placement,
            gap: 4.0,
            takes_keys_first: true,
            dismiss_on_outside_click: true,
            window: Default::default(),
        },
    )
}

/// The documentation popups' text size, in points more (or fewer) than
/// the UI's (S19: Settings ▸ Editor ▸ General ▸ Documentation font size).
static FONT_DELTA: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// A document's own look (S25: the preview's settings and custom CSS):
/// text a size up or down, its families, its colour.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DocLook {
    /// Points added to the text's size (and code's).
    pub size: f32,
    pub family: Option<String>,
    pub mono: Option<String>,
    /// Points added to code's size on top.
    pub mono_size: f32,
    pub color: Option<Color>,
}

/// Set the popups' text size step (popups shown from then on).
pub fn set_font_delta(points: i32) {
    FONT_DELTA.store(points.clamp(-4, 12), std::sync::atomic::Ordering::Relaxed);
}

fn font_delta() -> f32 {
    FONT_DELTA.load(std::sync::atomic::Ordering::Relaxed) as f32
}

impl DocPopup {
    pub fn new(markdown: &str, styler: Option<&CodeStyler>) -> Self {
        Self {
            blocks: parse(markdown, styler, None),
            source: (!markdown.is_empty()).then(|| (markdown.to_string(), styler.cloned())),
            on_link: None,
            on_word: None,
            cmd_word: None,
            mouse: (0.0, 0.0),
            laid: Vec::new(),
            laid_scale: 0.0,
            prepared: Vec::new(),
            diagrams: None,
            prepared_scale: 0.0,
            sizes: Vec::new(),
            max_w: MAX_WIDTH,
            content_w: 0.0,
            content_h: 0.0,
            scroll: 0.0,
            bounds: Rect::default(),
            embedded: false,
            dense: false,
            fit: false,
            document: false,
            selection: None,
            selecting: false,
            hover_code: None,
            copied: None,
            unfolded: Default::default(),
            hover_bar: None,
            images: None,
            look: DocLook::default(),
            sources: Vec::new(),
            block_y: Vec::new(),
        }
    }

    /// Markdown shown in place (D-259): no frame, padding or height limit;
    /// it wraps to the width it's given, and its holder scrolls it.
    pub fn embedded(markdown: &str, styler: Option<&CodeStyler>) -> Self {
        let mut p = Self::new(markdown, styler);
        p.embedded = true;
        p
    }

    /// [`embedded`](Self::embedded), shown as a document (a file's
    /// preview, D-316): headings sized by their level, as a rendered page.
    pub fn document(mut self) -> Self {
        self.embedded = true;
        self.document = true;
        self
    }

    /// Called with a link's target when one is clicked (in place; a popup
    /// takes it from [`show`]).
    pub fn on_link(mut self, f: impl Fn(&str) + 'static) -> Self {
        self.on_link = Some(Rc::new(f));
        self
    }

    /// Called with a link's target when one is clicked, set after it's
    /// made (a preview's links, D-672).
    pub fn set_on_link(&mut self, f: impl Fn(&str) + 'static) {
        self.on_link = Some(Rc::new(f));
    }

    /// Where the heading with anchor `anchor` is (its top, logical px from
    /// the widget's), once laid out: a page's `#section` links scroll there
    /// (D-431). Anchors are the heading's words in lower case joined by
    /// `-` ([`anchor`]).
    pub fn heading_top(&self, anchor: &str) -> Option<f32> {
        // Only once laid out at the width it's drawn at: laid out while
        // measured at another width, its headings aren't where they'll be
        // (a `#section` link scrolled short of its heading, D-473).
        if self.bounds.w <= 0.0 || self.max_w < self.bounds.w - 1.0 || self.max_w > self.bounds.w {
            return None;
        }
        // Each heading's anchors, in order: a repeated heading's get `-1`,
        // `-2`… as GitHub's (D-1047).
        // Each style of anchor counts its own repeats.
        fn unique(counts: &mut std::collections::HashMap<String, usize>, base: String) -> String {
            let n = counts.entry(base.clone()).or_insert(0);
            let out = if *n == 0 { base } else { format!("{base}-{n}") };
            *n += 1;
            out
        }
        let (mut ours_seen, mut github_seen) = (Default::default(), Default::default());
        let target = self.blocks.iter().enumerate().find_map(|(i, b)| match b {
            Block::Text { heading, text, .. } if *heading > 0 => {
                let ours = unique(&mut ours_seen, anchor_of(text));
                let github = unique(&mut github_seen, github_anchor(text));
                (ours == anchor || github == anchor).then_some(i)
            }
            _ => None,
        })?;
        self.laid.iter().find_map(|l| match l {
            Laid::Text { y, block, .. } if *block == target => Some(*y + self.pad()),
            _ => None,
        })
    }

    /// Tables tight, with nearly square corners (D-471): for small text in
    /// little room. By default their cells have more room and their
    /// corners are rounder.
    pub fn dense(mut self) -> Self {
        self.dense = true;
        self
    }

    fn table_look(&self) -> TableLook {
        if self.dense { TABLE_DENSE } else { TABLE }
    }

    /// [`embedded`](Self::embedded), as wide as its widest line rather
    /// than all it's given (D-277).
    pub fn fit(mut self) -> Self {
        self.embedded = true;
        self.fit = true;
        self
    }

    /// Replace the text (a message streaming in); re-measure it then.
    /// Draw code blocks of diagram languages as pictures (D-384), from the
    /// next [`set_markdown`](Self::set_markdown).
    pub fn set_diagrams(&mut self, diagrams: Option<DiagramRenderer>) {
        self.diagrams = diagrams;
    }

    /// Draw with `look` (S25); laid out again if it changed.
    pub fn set_look(&mut self, look: DocLook) {
        if self.look == look {
            return;
        }
        self.look = look;
        self.laid.clear();
        self.prepared.clear();
        self.sizes.clear();
        self.laid_scale = 0.0;
    }

    pub fn look(&self) -> &DocLook {
        &self.look
    }

    /// Show the images the Markdown names, loaded by `images` (D-672),
    /// from the next [`set_markdown`](Self::set_markdown).
    pub fn set_images(&mut self, images: Option<ImageLoader>) {
        self.images = images;
    }

    /// Take in images the loader has now that it didn't have when the
    /// text was parsed (a file decoded, a web image fetched; D-768),
    /// without parsing or shaping the text again, and say what to repaint.
    pub fn images_arrived(&mut self) -> ImagesArrived {
        let Some(load) = self.images.clone() else {
            return ImagesArrived::Nothing;
        };
        let (pad, scroll) = (self.pad(), self.scroll);
        let mut repaint = Vec::new();
        let mut relayout = false;
        for (i, block) in self.blocks.iter_mut().enumerate() {
            let Block::Images { items, .. } = block else {
                continue;
            };
            let laid = self.laid.iter().find_map(|l| match l {
                Laid::Images {
                    block,
                    rects,
                    avail,
                    ..
                } if *block == i => Some((rects.clone(), *avail)),
                _ => None,
            });
            for (k, it) in items.iter_mut().enumerate() {
                if it.image.is_some() {
                    continue;
                }
                let Some(image) = load(&it.src) else {
                    continue;
                };
                let natural = image.size();
                it.image = Some(ImageRef(image));
                // Its surface made afresh when next drawn.
                if let Some(Some(Prepared::Images(rasters))) = self.prepared.get_mut(i)
                    && let Some(r) = rasters.get_mut(k)
                {
                    *r = None;
                }
                let placed = laid.as_ref().and_then(|(rects, avail)| {
                    Some((rects.iter().find(|(_, j)| *j == k)?.0, *avail))
                });
                match placed {
                    Some((r, avail))
                        if natural.0 > 0.0 && natural.1 > 0.0 && {
                            let (w, h) = fit_image(natural, it.width, it.height, avail);
                            (w - r.w).abs() < 0.01 && (h - r.h).abs() < 0.01
                        } =>
                    {
                        // A device px around it: drawn snapped to them.
                        repaint.push(Rect::new(
                            pad + r.x - 1.0,
                            pad - scroll + r.y - 1.0,
                            r.w + 2.0,
                            r.h + 2.0,
                        ));
                    }
                    _ => relayout = true,
                }
            }
        }
        if relayout {
            self.laid.clear();
            self.sizes.clear();
            ImagesArrived::Relayout
        } else if repaint.is_empty() {
            ImagesArrived::Nothing
        } else {
            ImagesArrived::Repaint(repaint)
        }
    }

    /// Its blocks' Markdown byte offsets, each with its top (content y,
    /// logical px from the top, padding included), and after them the
    /// bottom of the last one at `usize::MAX`, for scrolling it level
    /// with its source (D-673, D-1093). Empty before it's laid out.
    pub fn source_anchors(&self) -> Vec<(usize, f32)> {
        if self.block_y.len() != self.sources.len() || self.block_y.is_empty() {
            return Vec::new();
        }
        let pad = self.pad();
        let mut v: Vec<(usize, f32)> = self
            .sources
            .iter()
            .zip(&self.block_y)
            .map(|(s, (top, _))| (*s, pad + top))
            .collect();
        v.push((usize::MAX, pad + self.block_y[self.block_y.len() - 1].1));
        v
    }

    pub fn set_markdown(&mut self, markdown: &str, styler: Option<&CodeStyler>) {
        self.source = Some((markdown.to_string(), styler.cloned()));
        let (blocks, sources) = parse_full(
            markdown,
            styler,
            self.diagrams.as_ref(),
            self.images.as_ref(),
        );
        self.sources = sources;
        // Blocks that came out the same keep their shaping and wraps: a
        // streaming reply shapes only what grew (D-307).
        let same = self
            .blocks
            .iter()
            .zip(&blocks)
            .take_while(|(a, b)| a == b)
            .count();
        self.prepared.truncate(same);
        self.prepared.resize_with(blocks.len(), || None);
        self.blocks = blocks;
        self.laid.clear();
        self.sizes.clear();
    }

    /// Its padding: none in place.
    fn pad(&self) -> f32 {
        if self.embedded { 0.0 } else { PAD }
    }

    /// Signatures for Parameter Info, one per line in code font,
    /// syntax-coloured by `styler` as `language` (if given). A line's
    /// current parameter (bytes) is bold and the rest faded toward the
    /// background, so it stands out by more than weight.
    pub fn signatures(
        lines: &[(String, Option<Range<usize>>)],
        styler: Option<(&CodeStyler, &str)>,
    ) -> Self {
        let mut p = Self::new("", None);
        p.blocks = lines
            .iter()
            .map(|(text, active)| {
                let colours = styler
                    .and_then(|(s, lang)| s(lang, text).into_iter().next())
                    .unwrap_or_default();
                let active = active.clone().filter(|r| r.end <= text.len());
                let spans = signature_spans(text, &colours, active);
                Block::Text {
                    text: text.clone(),
                    spans,
                    indent: 0.0,
                    heading: 0,
                    links: Vec::new(),
                    marker: String::new(),
                    quote: 0,
                    check: None,
                }
            })
            .collect();
        p
    }

    /// The Markdown it shows.
    pub fn markdown(&self) -> &str {
        self.source.as_ref().map_or("", |(m, _)| m.as_str())
    }

    /// Its text selected, if any is.
    pub fn selection(&self) -> Option<DocSelection> {
        self.selected().map(|(a, b)| DocSelection(a, b))
    }

    /// Selects as `selection` says (one taken from a view of the same
    /// Markdown), or nothing; whether that changed what's selected (it
    /// wants drawing again).
    pub fn set_selection(&mut self, selection: Option<DocSelection>) -> bool {
        let next = selection.map(|DocSelection(a, b)| (a, b));
        if self.selected() == next {
            return false;
        }
        let had = self.selected().is_some();
        self.selection = next;
        self.selecting = false;
        had || next.is_some()
    }

    /// Its long code blocks unfolded, by block (D-362): for a view of the
    /// same Markdown to show them so too.
    pub fn unfolded(&self) -> &std::collections::HashSet<usize> {
        &self.unfolded
    }

    /// Unfolds these long code blocks (taken from a view of the same
    /// Markdown) and folds the rest; whether that changed anything (it
    /// wants laying out again, which this asks for: reach it through
    /// `get_mut`, or lay the tree out).
    pub fn set_unfolded(&mut self, blocks: std::collections::HashSet<usize>) -> bool {
        if self.unfolded == blocks {
            return false;
        }
        self.unfolded = blocks;
        self.laid.clear();
        self.sizes.clear();
        true
    }

    /// The text, without markup (tests, accessibility).
    pub fn plain_text(&self) -> String {
        let mut out = Vec::new();
        for b in &self.blocks {
            match b {
                Block::Text { text, marker, .. } if !marker.is_empty() => {
                    out.push(format!("{marker} {text}"))
                }
                Block::Text { text, .. } => out.push(text.clone()),
                Block::Code { lines, .. } => out.push(lines.join("\n")),
                Block::Rule => out.push("---".into()),
                Block::Diagram { lang, source, .. } => {
                    out.push(format!("```{lang}\n{source}\n```"))
                }
                Block::Images { items, .. } => out.push(
                    items
                        .iter()
                        .map(|i| i.alt.as_str())
                        .collect::<Vec<_>>()
                        .join(" "),
                ),
                Block::Table { rows, .. } => {
                    for r in rows {
                        let cells: Vec<&str> = r.iter().map(|c| c.text.as_str()).collect();
                        out.push(cells.join("\t"));
                    }
                }
            }
        }
        out.join("\n")
    }

    fn lay_out(&mut self, text: &mut oxide_render::TextSystem, scale: f32) {
        if self.laid_scale == scale && !self.laid.is_empty() {
            return;
        }
        self.laid.clear();
        self.laid_scale = scale;
        if self.prepared_scale != scale || self.prepared.len() != self.blocks.len() {
            self.prepared = (0..self.blocks.len()).map(|_| None).collect();
            self.prepared_scale = scale;
            self.sizes.clear();
        }
        let mut prepared = std::mem::take(&mut self.prepared);
        // A document's own look (S25: the preview's font size and CSS).
        let look = self.look.clone();
        let prose_color = look.color.unwrap_or_else(|| theme::POPUP_PROSE.get());
        let with_family = |mut st: TextStyle| {
            if let Some(f) = &look.family {
                st.family = f.clone().into();
            }
            st
        };
        let prose = with_family(ui_style(theme::UI_FONT_SIZE + font_delta() + look.size));
        // Headings: a size up in popups and chat; by level in a document.
        let headings: [TextStyle; 6] = std::array::from_fn(|i| {
            let up = if self.document {
                [11.0, 7.0, 4.0, 2.0, 1.0, 0.0][i]
            } else {
                1.0
            };
            with_family(ui_style(
                theme::UI_FONT_SIZE + up + font_delta() + look.size,
            ))
        });
        let mono = TextStyle {
            family: look
                .mono
                .clone()
                .map_or_else(|| theme::MONO_FONT.into(), Into::into),
            size: theme::UI_FONT_SIZE - 0.5 + font_delta() + look.size + look.mono_size,
            line_height: 1.35,
            cell_grid: false,
            weight: 400.0,
            ligatures: true,
        };
        let inner = self.max_w - 2.0 * self.pad();
        // A popup is at least 120 px wide; fitted text as narrow as it is.
        let (mut y, mut w) = (0.0f32, if self.fit { 0.0 } else { 120.0f32 });
        let mut block_y = Vec::with_capacity(self.blocks.len());
        for (i, b) in self.blocks.iter().enumerate() {
            if i > 0 {
                y += block_gap(&self.blocks[i - 1], b, self.document || self.embedded);
            }
            let top = y;
            match b {
                Block::Text {
                    text: t,
                    spans,
                    indent: list,
                    heading: h,
                    marker,
                    quote,
                    check,
                    ..
                } => {
                    // Inside block quotes, further in (D-672).
                    let base = f32::from(*quote) * QUOTE_STEP;
                    let indent = &(*list + base);
                    let style = match *h {
                        0 => &prose,
                        n => &headings[usize::from(n.min(6)) - 1],
                    };
                    // Shaped once; wrapped again only at a width its last
                    // wrap doesn't hold at (D-286).
                    let slot = &mut prepared[i];
                    if !matches!(slot, Some(Prepared::Text(_))) {
                        // CSS's colour (S25) in place of the theme's prose.
                        let recolored: Vec<(Range<usize>, SpanStyle)>;
                        let spans = match look.color {
                            Some(c) => {
                                let prose = theme::POPUP_PROSE.get();
                                recolored = spans
                                    .iter()
                                    .map(|(r, st)| {
                                        let mut st = *st;
                                        if st.color == prose {
                                            st.color = c;
                                        }
                                        (r.clone(), st)
                                    })
                                    .collect();
                                &recolored
                            }
                            None => spans,
                        };
                        *slot = Some(Prepared::Text(Box::new((
                            text.prepare_block(t, spans, prose_color, style, scale),
                            None,
                        ))));
                    }
                    let Some(Prepared::Text(p)) = slot else {
                        unreachable!()
                    };
                    let (block, last) = &mut **p;
                    // A list's text hangs beside its bullet, every row of
                    // it; paragraphs after an item's first line up too.
                    let bullet = (!marker.is_empty() && check.is_none())
                        .then(|| Rc::new(text.shape_line(marker, &[], prose_color, style, scale)));
                    // Numbers are measured as zeros and right-aligned, so
                    // "1." and "2." items' text lines up (as browsers do).
                    let numbered = marker.starts_with(|c: char| c.is_ascii_digit());
                    let room = if numbered {
                        let zeros: String = marker
                            .chars()
                            .map(|c| if c.is_ascii_digit() { '0' } else { c })
                            .collect();
                        text.shape_line(&zeros, &[], prose_color, style, scale)
                            .width
                            / scale
                    } else if check.is_some() {
                        CHECK_SIDE
                    } else {
                        bullet.as_ref().map_or(0.0, |b| b.width / scale)
                    };
                    let hang = if *list > 0.0 {
                        (room + 6.0).max(LIST_STEP)
                    } else {
                        0.0
                    };
                    let bullet_x = |b: &ShapedLine| {
                        let w = b.width / scale;
                        if numbered {
                            indent + hang - 6.0 - w
                        } else {
                            *indent
                        }
                    };
                    let bullet = bullet.map(|b| (bullet_x(&b), b));
                    let check = check.map(|done| (*indent, done));
                    let indent = &(indent + hang);
                    let width = inner - indent;
                    let line = match last {
                        Some((line, holds)) if holds.contains(&width) => line.clone(),
                        _ => {
                            let (line, holds) = text.wrap_block_stable(block, width);
                            let line = Rc::new(line);
                            *last = Some((line.clone(), holds));
                            line
                        }
                    };
                    w = w.max(line.width / scale + indent);
                    let lh = line.height / scale;
                    self.laid.push(Laid::Text {
                        y,
                        x: *indent,
                        line,
                        block: i,
                        bullet,
                        check,
                    });
                    y += lh;
                }
                Block::Code { lines, styles } => {
                    // Code doesn't wrap: shaped once for every width.
                    let slot = &mut prepared[i];
                    if !matches!(slot, Some(Prepared::Code(_))) {
                        *slot = Some(Prepared::Code(Rc::new(
                            lines
                                .iter()
                                .enumerate()
                                .map(|(n, l)| {
                                    let spans = styles.get(n).cloned().unwrap_or_default();
                                    text.shape_line_styled(
                                        l,
                                        &spans,
                                        theme::CODE.get(),
                                        &mono,
                                        scale,
                                    )
                                })
                                .collect(),
                        )));
                    }
                    let Some(Prepared::Code(shaped)) = slot else {
                        unreachable!()
                    };
                    let shaped = shaped.clone();
                    let lh = mono.size * mono.line_height;
                    // A long one folds to its first lines (D-362).
                    let fold = (lines.len() > MAX_CODE_LINES).then(|| self.unfolded.contains(&i));
                    let shown = if fold == Some(false) {
                        MAX_CODE_LINES
                    } else {
                        lines.len()
                    };
                    let bar = if fold.is_some() { BAR_H } else { 0.0 };
                    let h = shown as f32 * lh + 2.0 * CODE_PAD + bar;
                    let text_w = shaped.iter().map(|l| l.width / scale).fold(0.0, f32::max);
                    w = w.max(text_w + 2.0 * CODE_PAD);
                    self.laid.push(Laid::Code {
                        y,
                        h,
                        lines: shaped,
                        text_w,
                        scroll_x: 0.0,
                        block: i,
                        shown,
                        fold,
                    });
                    y += h;
                }
                Block::Rule => {
                    self.laid.push(Laid::Rule { y });
                    y += 1.0;
                }
                Block::Diagram { svg, .. } => {
                    // Parsed once; as wide as it is, or as the space.
                    let slot = &mut prepared[i];
                    if !matches!(slot, Some(Prepared::Diagram(..))) {
                        *slot = Some(Prepared::Diagram(
                            oxide_render::SvgImage::parse(svg).ok().map(Rc::new),
                            None,
                        ));
                    }
                    let Some(Prepared::Diagram(image, _)) = slot else {
                        unreachable!()
                    };
                    let (cw, ch) = image.as_ref().map_or((0.0, 0.0), |i| i.size());
                    let avail = (inner - 2.0 * DIAGRAM_PAD).max(1.0);
                    let iw = cw.min(avail);
                    let ih = if cw > 0.0 { ch * iw / cw } else { 0.0 };
                    let h = ih + 2.0 * DIAGRAM_PAD;
                    w = w.max(iw + 2.0 * DIAGRAM_PAD);
                    self.laid.push(Laid::Diagram {
                        y,
                        h,
                        size: (iw, ih),
                        block: i,
                    });
                    y += h;
                }
                Block::Images {
                    items,
                    center,
                    quote,
                } => {
                    // Each at its own size (or the size asked for), no
                    // wider than the room; in rows that wrap (D-672).
                    let base = f32::from(*quote) * QUOTE_STEP;
                    let avail = (inner - base).max(1.0);
                    let prose_h = prose.size * prose.line_height;
                    let sizes: Vec<(f32, f32)> = items
                        .iter()
                        .map(|it| {
                            let natural = it.image.as_ref().map(|i| i.0.size());
                            let (nw, nh) = match natural {
                                Some((w, h)) if w > 0.0 && h > 0.0 => (w, h),
                                // Not found: its alt text in a box.
                                _ => {
                                    let label = if it.alt.is_empty() { &it.src } else { &it.alt };
                                    let lw = text
                                        .shape_line(label, &[], prose_color, &prose, scale)
                                        .width
                                        / scale;
                                    (lw + 16.0 + 4.0 + 12.0, prose_h + 8.0)
                                }
                            };
                            fit_image((nw, nh), it.width, it.height, avail)
                        })
                        .collect();
                    let mut rects = Vec::with_capacity(items.len());
                    let mut row: Vec<(usize, f32, f32)> = Vec::new();
                    let mut row_y = y;
                    let place = |row: &mut Vec<(usize, f32, f32)>,
                                 row_y: &mut f32,
                                 rects: &mut Vec<(Rect, usize)>| {
                        let row_w: f32 = row.iter().map(|r| r.1).sum::<f32>()
                            + IMAGE_GAP * row.len().saturating_sub(1) as f32;
                        let row_h = row.iter().map(|r| r.2).fold(0.0, f32::max);
                        let mut x = base
                            + if *center {
                                ((avail - row_w) / 2.0).max(0.0)
                            } else {
                                0.0
                            };
                        for (k, iw, ih) in row.drain(..) {
                            // Bottoms lined up, as inline images sit.
                            rects.push((Rect::new(x, *row_y + row_h - ih, iw, ih), k));
                            x += iw + IMAGE_GAP;
                        }
                        *row_y += row_h + IMAGE_GAP;
                    };
                    let mut used = 0.0;
                    for (k, (iw, ih)) in sizes.into_iter().enumerate() {
                        if !row.is_empty() && used + IMAGE_GAP + iw > avail {
                            place(&mut row, &mut row_y, &mut rects);
                            used = 0.0;
                        }
                        used += if row.is_empty() { iw } else { IMAGE_GAP + iw };
                        row.push((k, iw, ih));
                    }
                    place(&mut row, &mut row_y, &mut rects);
                    let h = (row_y - y - IMAGE_GAP).max(0.0);
                    let right = rects.iter().map(|(r, _)| r.x + r.w).fold(0.0, f32::max);
                    w = w.max(right);
                    self.laid.push(Laid::Images {
                        block: i,
                        rects: Rc::new(rects),
                        avail,
                    });
                    y += h;
                }
                Block::Table { aligns, rows, head } => {
                    // Each cell shaped once (D-268), wrapped to its column.
                    let slot = &mut prepared[i];
                    if !matches!(slot, Some(Prepared::Table(..))) {
                        *slot = Some(Prepared::Table(
                            rows.iter()
                                .map(|r| {
                                    r.iter()
                                        .map(|c| {
                                            // A word too long for its
                                            // column breaks rather than
                                            // run into the next cell.
                                            text.prepare_block_breaking_words(
                                                &c.text,
                                                &c.spans,
                                                prose_color,
                                                &prose,
                                                scale,
                                            )
                                        })
                                        .collect()
                                })
                                .collect(),
                            None,
                        ));
                    }
                    let Some(Prepared::Table(cells, last)) = slot else {
                        unreachable!()
                    };
                    let laid = match last {
                        Some((least, laid)) if inner >= *least => laid.clone(),
                        _ => {
                            let (laid, holds) = lay_out_table_holding(
                                text,
                                cells,
                                aligns,
                                *head,
                                inner,
                                scale,
                                self.table_look(),
                            );
                            *last = holds.map(|h| (h, laid.clone()));
                            laid
                        }
                    };
                    let (tw, th) = (
                        laid.0.last().map_or(0.0, |c| c.0 + c.1),
                        laid.1.last().copied().unwrap_or(0.0),
                    );
                    w = w.max(tw);
                    self.laid.push(Laid::Table {
                        y,
                        cols: laid.0,
                        rows: laid.1,
                        head: *head,
                        cells: laid.2,
                        block: i,
                    });
                    y += th;
                }
            }
            block_y.push((top, y));
        }
        // Block quotes' bars (D-672): down the blocks a quote holds, one
        // per level, the gaps between them included.
        for depth in 1..=self.blocks.iter().map(Block::quote).max().unwrap_or(0) {
            let mut i = 0;
            while i < self.blocks.len() {
                if self.blocks[i].quote() < depth {
                    i += 1;
                    continue;
                }
                let first = i;
                while i + 1 < self.blocks.len() && self.blocks[i + 1].quote() >= depth {
                    i += 1;
                }
                let (y0, y1) = (block_y[first].0, block_y[i].1);
                self.laid.push(Laid::Quote {
                    x: f32::from(depth - 1) * QUOTE_STEP,
                    y: y0,
                    h: y1 - y0,
                });
                i += 1;
            }
        }
        self.block_y = block_y;
        self.prepared = prepared;
        self.content_w = w.min(inner);
        self.content_h = y;
    }

    fn size(&self) -> (f32, f32) {
        if self.embedded {
            let w = if self.fit {
                self.content_w.ceil().min(self.max_w)
            } else {
                self.max_w
            };
            return (w, self.content_h.ceil());
        }
        (
            (self.content_w + 2.0 * self.pad()).ceil(),
            (self.content_h + 2.0 * self.pad()).min(MAX_HEIGHT).ceil(),
        )
    }

    /// The link target at a window point, if any.
    pub fn link_at(&self, pos: (f32, f32)) -> Option<&str> {
        let s = self.laid_scale;
        let (ox, oy) = (
            self.bounds.x + self.pad(),
            self.bounds.y + self.pad() - self.scroll,
        );
        // An image in a link (a badge; D-672).
        for l in &self.laid {
            if let Laid::Images { block, rects, .. } = l
                && let Some(Block::Images { items, .. }) = self.blocks.get(*block)
                && let Some((_, k)) = rects
                    .iter()
                    .find(|(r, _)| inside(Rect::new(ox + r.x, oy + r.y, r.w, r.h), pos))
            {
                return items[*k].link.as_deref();
            }
        }
        // A table's cell (a link written in it, or a bare address).
        for l in &self.laid {
            let Laid::Table {
                y, cells, block, ..
            } = l
            else {
                continue;
            };
            let Some(Block::Table { rows, .. }) = self.blocks.get(*block) else {
                continue;
            };
            for (cell, (x, cy, line)) in rows.iter().flatten().zip(cells.iter()) {
                let (top, left) = (oy + y + cy, ox + x);
                if !inside(Rect::new(left, top, line.width / s, line.height / s), pos) {
                    continue;
                }
                let at = line.byte_at((pos.0 - left) * s, (pos.1 - top) * s);
                return cell
                    .links
                    .iter()
                    .find(|(r, _)| r.contains(&at))
                    .map(|(_, u)| u.as_str());
            }
        }
        for l in &self.laid {
            let Laid::Text {
                y, x, line, block, ..
            } = l
            else {
                continue;
            };
            let (top, left) = (oy + y, ox + x);
            if pos.1 < top || pos.1 >= top + line.height / s || pos.0 < left {
                continue;
            }
            let at = line.byte_at((pos.0 - left) * s, (pos.1 - top) * s);
            let Block::Text { links, .. } = &self.blocks[*block] else {
                continue;
            };
            return links
                .iter()
                .find(|(r, _)| r.contains(&at))
                .map(|(_, u)| u.as_str());
        }
        None
    }

    /// The identifier at a window point: any in a code block; in prose,
    /// only inside inline code (so plain words aren't links).
    fn word_at(&self, pos: (f32, f32)) -> Option<WordAt> {
        let s = self.laid_scale;
        let (ox, oy) = (
            self.bounds.x + self.pad(),
            self.bounds.y + self.pad() - self.scroll,
        );
        for (i, l) in self.laid.iter().enumerate() {
            match l {
                Laid::Text {
                    y, x, line, block, ..
                } => {
                    let (top, left) = (oy + y, ox + x);
                    if pos.1 < top || pos.1 >= top + line.height / s || pos.0 < left {
                        continue;
                    }
                    let at = line.byte_at((pos.0 - left) * s, (pos.1 - top) * s);
                    let Block::Text { text, spans, .. } = &self.blocks[*block] else {
                        return None;
                    };
                    let r = ident_at(text, at)?;
                    let in_code = spans.iter().any(|(sr, st)| {
                        st.family.is_some() && sr.start <= r.start && r.end <= sr.end
                    });
                    return in_code.then_some((i, None, r));
                }
                Laid::Code {
                    y,
                    h,
                    lines,
                    scroll_x,
                    block,
                    shown,
                    ..
                } => {
                    if pos.1 < oy + y || pos.1 >= oy + y + h {
                        continue;
                    }
                    let br = self.code_rect(*y, *h);
                    if pos.0 < br.x || pos.0 >= br.x + br.w {
                        return None;
                    }
                    let n = ((pos.1 - oy - y - CODE_PAD) / code_line_h()).floor();
                    // Not a folded block's hidden lines (D-362).
                    if n < 0.0 || n as usize >= lines.len().min(*shown) {
                        return None;
                    }
                    let n = n as usize;
                    let at = lines[n].byte_for_x((pos.0 - ox - CODE_PAD + scroll_x) * s);
                    let Block::Code { lines: text, .. } = &self.blocks[*block] else {
                        return None;
                    };
                    let r = ident_at(&text[n], at)?;
                    return Some((i, Some(n), r));
                }
                Laid::Rule { .. }
                | Laid::Table { .. }
                | Laid::Diagram { .. }
                | Laid::Images { .. }
                | Laid::Quote { .. } => {}
            }
        }
        None
    }

    /// The row an identifier sits on (window px), to repaint its
    /// underline.
    fn word_row(&self, (i, n, r): &WordAt) -> Rect {
        let s = self.laid_scale;
        let (ox, oy) = (
            self.bounds.x + self.pad(),
            self.bounds.y + self.pad() - self.scroll,
        );
        let row = match (&self.laid[*i], n) {
            (Laid::Text { y, line, .. }, None) => {
                let (top, bottom) = line.line_box(r.start);
                Rect::new(
                    ox - 2.0,
                    oy + y + top / s,
                    self.content_w + 4.0,
                    (bottom - top) / s,
                )
            }
            (Laid::Code { y, .. }, Some(n)) => Rect::new(
                ox - 2.0,
                oy + y + CODE_PAD + *n as f32 * code_line_h(),
                self.content_w + 4.0,
                code_line_h(),
            ),
            _ => Rect::default(),
        };
        row.intersect(&self.clip_rect())
    }

    /// The text of an identifier found by `word_at`.
    fn word_text(&self, (i, n, r): &WordAt) -> Option<String> {
        let block = match &self.laid[*i] {
            Laid::Text { block, .. } | Laid::Code { block, .. } => *block,
            Laid::Rule { .. }
            | Laid::Table { .. }
            | Laid::Diagram { .. }
            | Laid::Images { .. }
            | Laid::Quote { .. } => return None,
        };
        match (&self.blocks[block], n) {
            (Block::Text { text, .. }, None) => text.get(r.clone()).map(str::to_string),
            (Block::Code { lines, .. }, Some(n)) => lines[*n].get(r.clone()).map(str::to_string),
            _ => None,
        }
    }

    /// Where laid content starts (window px): its padding, less scrolling.
    fn origin(&self) -> (f32, f32) {
        (
            self.bounds.x + self.pad(),
            self.bounds.y + self.pad() - self.scroll,
        )
    }

    /// A laid block's text (prose) or code line, if it has text.
    fn text_of(&self, laid: usize, line: usize) -> Option<&str> {
        match self.laid.get(laid)? {
            Laid::Text { block, .. } => match &self.blocks[*block] {
                Block::Text { text, .. } => Some(text.as_str()),
                _ => None,
            },
            Laid::Code { block, .. } => match &self.blocks[*block] {
                Block::Code { lines, .. } => lines.get(line).map(String::as_str),
                _ => None,
            },
            _ => None,
        }
    }

    /// The text place nearest `pos` (window px), for selecting (D-359):
    /// above a block, its start; past the last, its end.
    fn spot_at(&self, pos: (f32, f32)) -> Option<Spot> {
        let s = self.laid_scale;
        let (ox, oy) = self.origin();
        let mut last = None;
        for (i, l) in self.laid.iter().enumerate() {
            match l {
                Laid::Text { y, x, line, .. } => {
                    let top = oy + y;
                    if pos.1 < top {
                        return Some(last.unwrap_or(Spot {
                            laid: i,
                            line: 0,
                            byte: 0,
                        }));
                    }
                    if pos.1 < top + line.height / s {
                        let byte = line.byte_at(((pos.0 - ox - x) * s).max(0.0), (pos.1 - top) * s);
                        return Some(Spot {
                            laid: i,
                            line: 0,
                            byte,
                        });
                    }
                    let end = self.text_of(i, 0).map_or(0, str::len);
                    last = Some(Spot {
                        laid: i,
                        line: 0,
                        byte: end,
                    });
                }
                Laid::Code {
                    y,
                    h,
                    lines,
                    scroll_x,
                    shown,
                    ..
                } => {
                    let top = oy + y;
                    if pos.1 < top {
                        return Some(last.unwrap_or(Spot {
                            laid: i,
                            line: 0,
                            byte: 0,
                        }));
                    }
                    if lines.is_empty() {
                        continue;
                    }
                    if pos.1 < top + h {
                        let n = (((pos.1 - top - CODE_PAD) / code_line_h()).floor().max(0.0)
                            as usize)
                            .min(*shown.max(&1) - 1);
                        let byte =
                            lines[n].byte_for_x(((pos.0 - ox - CODE_PAD + scroll_x) * s).max(0.0));
                        return Some(Spot {
                            laid: i,
                            line: n,
                            byte,
                        });
                    }
                    let n = lines.len() - 1;
                    let end = self.text_of(i, n).map_or(0, str::len);
                    last = Some(Spot {
                        laid: i,
                        line: n,
                        byte: end,
                    });
                }
                Laid::Rule { .. }
                | Laid::Table { .. }
                | Laid::Diagram { .. }
                | Laid::Images { .. }
                | Laid::Quote { .. } => {}
            }
        }
        last
    }

    /// The selection, in reading order, if there's any.
    fn selected(&self) -> Option<(Spot, Spot)> {
        let (a, b) = self.selection?;
        (a != b).then(|| if a < b { (a, b) } else { (b, a) })
    }

    /// The selected text: prose blocks apart by a blank line, code lines
    /// by a newline.
    pub fn selected_text(&self) -> Option<String> {
        let (a, b) = self.selected()?;
        // Not laid out yet (its text just set, or a selection carried
        // over): nothing to copy, rather than an empty string.
        if b.laid >= self.laid.len() {
            return None;
        }
        let mut out = String::new();
        for i in a.laid..=b.laid {
            // Not laid out yet (its text just set, or a selection carried
            // over): nothing to read there.
            let lines = match self.laid.get(i) {
                Some(Laid::Text { .. }) => 1,
                Some(Laid::Code { lines, .. }) => lines.len(),
                _ => continue,
            };
            if !out.is_empty() {
                out.push_str(if matches!(self.laid[i], Laid::Text { .. }) {
                    "\n\n"
                } else {
                    "\n"
                });
            }
            for n in 0..lines {
                let here = Spot {
                    laid: i,
                    line: n,
                    byte: 0,
                };
                let text = self.text_of(i, n).unwrap_or("");
                let line_end = Spot {
                    laid: i,
                    line: n,
                    byte: text.len(),
                };
                if line_end < a || here > b {
                    continue;
                }
                let from = if a.laid == i && a.line == n {
                    a.byte
                } else {
                    0
                };
                let to = if b.laid == i && b.line == n {
                    b.byte
                } else {
                    text.len()
                };
                if n > 0 && !(a.laid == i && a.line == n) {
                    out.push('\n');
                }
                out.push_str(text.get(from.min(to)..to).unwrap_or(""));
            }
        }
        Some(out)
    }

    /// Everything selected.
    fn select_all(&mut self) {
        let first = self
            .laid
            .iter()
            .position(|l| matches!(l, Laid::Text { .. } | Laid::Code { .. }));
        let last = self
            .laid
            .iter()
            .rposition(|l| matches!(l, Laid::Text { .. } | Laid::Code { .. }));
        if let (Some(f), Some(l)) = (first, last) {
            let n = match &self.laid[l] {
                Laid::Code { lines, .. } => lines.len().saturating_sub(1),
                _ => 0,
            };
            let end = self.text_of(l, n).map_or(0, str::len);
            self.selection = Some((
                Spot {
                    laid: f,
                    line: 0,
                    byte: 0,
                },
                Spot {
                    laid: l,
                    line: n,
                    byte: end,
                },
            ));
        }
    }

    /// A word (letters, digits, `_`) or else a run of other non-space
    /// characters around `spot`: double-click's selection.
    fn word_around(&self, spot: Spot) -> (Spot, Spot) {
        let text = self.text_of(spot.laid, spot.line).unwrap_or("");
        let at = spot.byte.min(text.len());
        let kind = |c: char| {
            if c.is_alphanumeric() || c == '_' {
                0
            } else if c.is_whitespace() {
                1
            } else {
                2
            }
        };
        let k = text[at..]
            .chars()
            .next()
            .or_else(|| text[..at].chars().next_back())
            .map_or(1, kind);
        let start = text[..at]
            .char_indices()
            .rev()
            .take_while(|(_, c)| kind(*c) == k)
            .last()
            .map_or(at, |(i, _)| i);
        let end = text[at..]
            .char_indices()
            .find(|(_, c)| kind(*c) != k)
            .map_or(text.len(), |(i, _)| at + i);
        (
            Spot {
                byte: start,
                ..spot
            },
            Spot { byte: end, ..spot },
        )
    }

    /// Whether `pos` is on a table, a diagram or an image: none of them has
    /// text to select.
    fn on_picture(&self, pos: (f32, f32)) -> bool {
        let (ox, oy) = self.origin();
        let y = pos.1 - oy;
        self.laid.iter().any(|l| match l {
            Laid::Table { y: top, rows, .. } => {
                y >= *top && y < top + rows.last().copied().unwrap_or(0.0)
            }
            Laid::Diagram { y: top, h, .. } => y >= *top && y < top + h,
            Laid::Images { rects, .. } => rects
                .iter()
                .any(|(r, _)| inside(Rect::new(ox + r.x, oy + r.y, r.w, r.h), pos)),
            _ => false,
        })
    }

    /// The code block (its laid index) under `pos`, if any.
    fn code_at(&self, pos: (f32, f32)) -> Option<usize> {
        let (_, oy) = self.origin();
        self.laid.iter().enumerate().find_map(|(i, l)| match l {
            Laid::Code { y, h, .. } => {
                let br = self.code_rect(*y, *h);
                (pos.1 >= oy + y && pos.1 < oy + y + h && pos.0 >= br.x && pos.0 < br.x + br.w)
                    .then_some(i)
            }
            _ => None,
        })
    }

    /// A code block's copy button (window px): its top right.
    fn copy_rect(&self, laid: usize) -> Option<Rect> {
        let Laid::Code { y, h, .. } = self.laid.get(laid)? else {
            return None;
        };
        let br = self.code_rect(*y, *h);
        // At its top right, however tall it is (D-362).
        let inset = 4.0;
        Some(Rect::new(
            br.x + br.w - COPY_BUTTON - inset,
            br.y + inset,
            COPY_BUTTON,
            COPY_BUTTON,
        ))
    }

    /// A folding code block's Expand / Show less bar (window px), and
    /// whether it's unfolded.
    fn bar_rect(&self, laid: usize) -> Option<(Rect, bool)> {
        let Laid::Code {
            y,
            h,
            fold: Some(open),
            ..
        } = self.laid.get(laid)?
        else {
            return None;
        };
        let br = self.code_rect(*y, *h);
        Some((Rect::new(br.x, br.y + br.h - BAR_H, br.w, BAR_H), *open))
    }

    /// Where a code block's lines show (window px): above its bar.
    fn lines_rect(&self, y: f32, h: f32, fold: Option<bool>) -> Rect {
        let br = self.code_rect(y, h);
        let bar = if fold.is_some() { BAR_H } else { 0.0 };
        Rect::new(br.x, br.y, br.w, br.h - bar)
    }

    /// A code block's area (window px): what its button's showing changes
    /// (its text is clipped short of it).
    fn code_area(&self, laid: usize) -> Option<Rect> {
        let Laid::Code { y, h, .. } = self.laid.get(laid)? else {
            return None;
        };
        Some(self.code_rect(*y, *h).intersect(&self.clip_rect()))
    }

    /// A code block's text, lines apart by newlines.
    fn code_text(&self, laid: usize) -> Option<String> {
        let Laid::Code { block, .. } = self.laid.get(laid)? else {
            return None;
        };
        match &self.blocks[*block] {
            Block::Code { lines, .. } => Some(lines.join("\n")),
            _ => None,
        }
    }

    /// What content is clipped to: inside the border. The padding
    /// scrolls with the content, so it runs right to the edges.
    fn clip_rect(&self) -> Rect {
        let b = self.bounds;
        if self.embedded {
            return b;
        }
        Rect::new(b.x + 1.0, b.y + 1.0, b.w - 2.0, b.h - 2.0)
    }

    /// What a vertical scroll blits: the clip rect without the strips
    /// level with the rounded corners (blits must not carry them), which
    /// repaint instead.
    fn blit_rect(&self) -> Rect {
        let b = self.bounds;
        Rect::new(b.x + 1.0, b.y + RADIUS, b.w - 2.0, b.h - 2.0 * RADIUS)
    }

    /// The clip rect's strips level with the rounded corners.
    fn corner_strips(&self) -> [Rect; 2] {
        let b = self.bounds;
        [
            Rect::new(b.x + 1.0, b.y + 1.0, b.w - 2.0, RADIUS - 1.0),
            Rect::new(b.x + 1.0, b.y + b.h - RADIUS, b.w - 2.0, RADIUS - 1.0),
        ]
    }

    /// A code block's background (window px), from its laid `y` and `h`.
    fn code_rect(&self, y: f32, h: f32) -> Rect {
        let (ox, oy) = (
            self.bounds.x + self.pad(),
            self.bounds.y + self.pad() - self.scroll,
        );
        Rect::new(ox - 2.0, oy + y, self.content_w + 4.0, h)
    }

    /// Where a code block's text is drawn: wide lines clip inside its
    /// background.
    fn text_clip(block: Rect) -> Rect {
        Rect::new(block.x + 2.0, block.y, block.w - 4.0, block.h)
    }

    /// Scroll the code block under the mouse sideways by `dx`, if it's
    /// wider than the popup.
    fn scroll_code(&mut self, cx: &mut EventCx, dx: f32) {
        let s = cx.scale();
        let (mx, my) = self.mouse;
        let Some(i) = self.laid.iter().position(|l| match l {
            Laid::Code { y, h, .. } => {
                let r = self.code_rect(*y, *h);
                my >= r.y && my < r.y + r.h && mx >= r.x && mx < r.x + r.w
            }
            _ => false,
        }) else {
            return;
        };
        let content_w = self.content_w;
        let Laid::Code {
            y,
            h,
            text_w,
            scroll_x,
            fold,
            ..
        } = &mut self.laid[i]
        else {
            return;
        };
        let max = (*text_w + 2.0 * CODE_PAD - content_w).max(0.0);
        let target = (((*scroll_x + dx) * s).round() / s).clamp(0.0, max);
        if target == *scroll_x {
            return;
        }
        let d = *scroll_x - target;
        *scroll_x = target;
        let (y, h, fold) = (*y, *h, *fold);
        let full = self.code_rect(y, h);
        let br = full.intersect(&self.clip_rect());
        // Blit only where text is drawn (`text_clip`), clear of the block's
        // rounded corners and the popup's.
        let t = Self::text_clip(self.lines_rect(y, h, fold));
        let blit = Rect::new(t.x, t.y + CODE_RADIUS, t.w, t.h - 2.0 * CODE_RADIUS)
            .intersect(&self.blit_rect());
        cx.scroll_rect(blit, d, 0.0);
        let strips = [
            Rect::new(full.x, full.y, full.w, CODE_RADIUS),
            Rect::new(full.x, full.y + full.h - CODE_RADIUS, full.w, CODE_RADIUS),
        ];
        for r in strips.into_iter().chain(self.corner_strips()) {
            cx.set_needs_display_in(r.intersect(&br));
        }
        // The copy button and its fade are fixed over the text: drawn
        // again where they were and where the blit moved them (D-359).
        let shown = self.hover_code == Some(i)
            || self
                .copied
                .is_some_and(|(c, at)| c == i && at.elapsed() < COPIED_FOR);
        if shown && let Some(r) = self.copy_rect(i) {
            // The corner fade's reach (as drawn), and the blit's shift.
            let right = full.x + full.w;
            let solid = ((right - r.x).powi(2) + (r.y + r.h - full.y).powi(2)).sqrt();
            let reach = solid + 2.0 * FADE + 1.0;
            let x = right - reach - d.abs();
            let around = Rect::new(x, full.y, right - x, reach);
            cx.set_needs_display_in(around.intersect(&br));
        }
        // A folded block's fade over its last lines is fixed too (D-362).
        if fold == Some(false) {
            let fade = Rect::new(t.x, t.y + t.h - FOLD_FADE - 1.0, t.w, FOLD_FADE + 1.0);
            cx.set_needs_display_in(fade.intersect(&br));
        }
    }
}

impl Widget for DocPopup {
    /// The I-beam over its text, which can be selected (D-359); the
    /// pointing hand over a link that opens.
    fn mouse_cursor(&self, _frame: Rect, pos: (f32, f32)) -> Option<winit::window::CursorIcon> {
        use winit::window::CursorIcon;
        if self.selecting {
            return Some(CursorIcon::Text);
        }
        if (self.on_link.is_some() && self.link_at(pos).is_some())
            || (self.on_word.is_some() && self.cmd_word.is_some())
        {
            return Some(CursorIcon::Pointer);
        }
        // A code block's buttons are buttons.
        if let Some(i) = self.code_at(pos)
            && (self.copy_rect(i).is_some_and(|r| inside(r, pos))
                || self.bar_rect(i).is_some_and(|(r, _)| inside(r, pos)))
        {
            return None;
        }
        (self.spot_at(pos).is_some() && !self.on_picture(pos)).then_some(CursorIcon::Text)
    }

    fn theme_changed(&mut self) {
        // Its text read again in the new theme's colours (D-688).
        if let Some((md, styler)) = self.source.take() {
            self.set_markdown(&md, styler.as_ref());
        }
    }

    fn style(&self) -> Style {
        Style {
            size: taffy::Size {
                width: Dimension::auto(),
                height: Dimension::auto(),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, cx: &mut MeasureCx, width: Option<f32>) -> (f32, f32) {
        // Given less room than usual (beside a wide lookup): wrap to it.
        // In place, to whole px: layout rounds the frame, which can then be
        // up to a px narrower than a fractional width, and wrapping again
        // to that could take a line more than the height measured (a
        // chat's message cut off at its foot).
        let max_w = match width {
            Some(w) if self.embedded => w.floor().max(80.0),
            _ => width.map_or(MAX_WIDTH, |w| w.clamp(240.0, MAX_WIDTH)),
        };
        // In place, a width measured before (since the text or scale
        // changed) is answered from what it was (D-268).
        if self.embedded {
            if self.prepared_scale != cx.scale {
                self.sizes.clear();
            }
            if let Some(&(_, size)) = self.sizes.iter().find(|(w, _)| *w == max_w) {
                return size;
            }
        }
        if max_w != self.max_w {
            self.max_w = max_w;
            self.laid.clear();
        }
        self.lay_out(cx.text, cx.scale);
        let size = self.size();
        if self.embedded {
            if self.sizes.len() >= 4 {
                self.sizes.remove(0);
            }
            self.sizes.push((max_w, size));
        }
        size
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        self.bounds = b;
        let s = cx.scale;
        // In place: laid out at the width it was given, whichever width
        // was measured last. A frame rounded up to the next px keeps the
        // lines measured (wider, the same text could wrap to fewer lines
        // than the height it was given).
        if self.embedded && b.w > 0.0 && (b.w < self.max_w || b.w > self.max_w + 1.0) {
            self.max_w = b.w;
            self.laid.clear();
        }
        self.lay_out(cx.text, s);
        if !self.embedded {
            cx.scene.quad(
                Quad::fill(Rect::new(b.x, b.y + 3.0, b.w, b.h), theme::SHADOW.get())
                    .rounded(RADIUS)
                    .blur(SHADOW * 0.6),
            );
            cx.scene.quad(
                Quad::fill(b, BG.get())
                    .rounded(RADIUS)
                    .border(1.0, theme::MENU_BORDER.get()),
            );
        }
        cx.scene.push_clip(self.clip_rect());
        let (ox, oy) = (b.x + self.pad(), b.y + self.pad() - self.scroll);
        // The selection (D-359), under the text: grey when not focused.
        let selected = self.selected();
        let sel_color = if cx.is_focused() {
            theme::SELECTION.get()
        } else {
            theme::SELECTION_INACTIVE.get()
        };
        let range_in = |i: usize, n: usize, len: usize| -> Option<(usize, usize)> {
            let (a, b) = selected?;
            let here = Spot {
                laid: i,
                line: n,
                byte: 0,
            };
            let end = Spot {
                laid: i,
                line: n,
                byte: len,
            };
            if end < a || here > b {
                return None;
            }
            let from = if (a.laid, a.line) == (i, n) {
                a.byte
            } else {
                0
            };
            let to = if (b.laid, b.line) == (i, n) {
                b.byte
            } else {
                len
            };
            (from < to || to == len && (b.laid, b.line) != (i, n)).then_some((from, to))
        };
        for (i, l) in self.laid.iter().enumerate() {
            match l {
                Laid::Text {
                    y,
                    x,
                    line,
                    bullet,
                    check,
                    ..
                } => {
                    if let Some((bx, b)) = bullet {
                        cx.text.paint_line(cx.scene, b, (ox + bx, oy + y));
                    }
                    // A task's checkbox, on its first line (D-672).
                    if let Some((cx0, done)) = check {
                        let first_h = line.line_box(0).1 / s;
                        let r = Rect::new(
                            ((ox + cx0) * s).round() / s,
                            ((oy + y + (first_h - CHECK_SIDE) / 2.0) * s).round() / s,
                            CHECK_SIDE,
                            CHECK_SIDE,
                        );
                        if *done {
                            cx.scene
                                .quad(Quad::fill(r, theme::ACCENT.get()).rounded(3.0));
                            cx.text.paint_icon(
                                cx.scene,
                                crate::icons::actions_checked(),
                                (
                                    r.x + (CHECK_SIDE - 14.0) / 2.0,
                                    r.y + (CHECK_SIDE - 14.0) / 2.0,
                                ),
                                14.0,
                                1.0,
                            );
                        } else {
                            cx.scene.quad(
                                Quad::fill(r, theme::POPUP.get())
                                    .rounded(3.0)
                                    .border(1.0, theme::UI_TEXT_SECONDARY.get()),
                            );
                        }
                    }
                    let len = self.text_of(i, 0).map_or(0, str::len);
                    if let Some((from, to)) = range_in(i, 0, len) {
                        for (x0, x1, top, bottom) in line.spans(from, to) {
                            cx.scene.quad(Quad::fill(
                                Rect::new(
                                    ox + x + x0 / s,
                                    oy + y + top / s,
                                    (x1 - x0) / s,
                                    (bottom - top) / s,
                                ),
                                sel_color,
                            ));
                        }
                    }
                    cx.text.paint_line(cx.scene, line, (ox + x, oy + y));
                }
                Laid::Code {
                    y,
                    h,
                    lines,
                    scroll_x,
                    shown,
                    fold,
                    ..
                } => {
                    let br = self.code_rect(*y, *h);
                    cx.scene
                        .quad(Quad::fill(br, CODE_BG.get()).rounded(CODE_RADIUS));
                    let ticked = self
                        .copied
                        .is_some_and(|(c, at)| c == i && at.elapsed() < COPIED_FOR);
                    let button = (self.hover_code == Some(i) || ticked)
                        .then(|| self.copy_rect(i))
                        .flatten();
                    let text_area = Self::text_clip(self.lines_rect(*y, *h, *fold));
                    cx.scene.push_clip(text_area);
                    for (n, line) in lines.iter().enumerate().take(*shown) {
                        let ly = oy + y + CODE_PAD + n as f32 * code_line_h();
                        let lx = ox + CODE_PAD - scroll_x;
                        let len = self.text_of(i, n).map_or(0, str::len);
                        if let Some((from, to)) = range_in(i, n, len) {
                            let x0 = line.x_for_byte(from) / s;
                            // Running on to the next line: a little past
                            // this one's end, as editors show it.
                            let x1 = if to >= len {
                                line.width / s + if to == len && from < to { 0.0 } else { 4.0 }
                            } else {
                                line.x_for_byte(to) / s
                            };
                            cx.scene.quad(Quad::fill(
                                Rect::new(lx + x0, ly, (x1 - x0).max(4.0), code_line_h()),
                                sel_color,
                            ));
                        }
                        cx.text.paint_line(cx.scene, line, (lx, ly));
                    }
                    cx.scene.pop_clip();
                    let bg = CODE_BG.get();
                    let tint = |a: f32| Color::rgba(bg.r, bg.g, bg.b, bg.a * a);
                    // Over the text, on a layer of its own (shapes paint
                    // under text within one): a folded block's last lines
                    // fading out, and the copy button (D-359, D-362).
                    if *fold == Some(false) || button.is_some() {
                        cx.scene.push_layer();
                    }
                    if *fold == Some(false) {
                        const STEPS: usize = 14;
                        let step = FOLD_FADE / STEPS as f32;
                        let top = text_area.y + text_area.h - FOLD_FADE;
                        for k in 0..STEPS {
                            let a = (k as f32 + 1.0) / STEPS as f32;
                            cx.scene.quad(Quad::fill(
                                Rect::new(
                                    text_area.x,
                                    top + k as f32 * step,
                                    text_area.w,
                                    step + 0.5,
                                )
                                .intersect(&text_area),
                                tint(a * a.sqrt()),
                            ));
                        }
                    }
                    if let Some(r) = button {
                        // A fade from the block's top right corner: a
                        // blurred circle centred on the corner, solid over
                        // the button, gone `CORNER_FADE` past it. Masked to
                        // the block, and kept off its rounded corner (two
                        // clips that don't overlap), which it would square
                        // off (D-364).
                        let (cx0, cy0) = (br.x + br.w, br.y);
                        let solid = ((cx0 - r.x).powi(2) + (r.y + r.h - cy0).powi(2)).sqrt();
                        let radius = solid + FADE;
                        let glow = Quad::fill(
                            Rect::new(cx0 - radius, cy0 - radius, 2.0 * radius, 2.0 * radius),
                            bg,
                        )
                        .rounded(radius)
                        .blur(FADE);
                        let below = Rect::new(br.x, br.y + CODE_RADIUS, br.w, br.h - CODE_RADIUS);
                        let beside = Rect::new(br.x, br.y, br.w - CODE_RADIUS, CODE_RADIUS);
                        for clip in [below, beside] {
                            cx.scene.push_clip(clip.intersect(&text_area));
                            cx.scene.quad(glow);
                            cx.scene.pop_clip();
                        }
                        if self.hover_code == Some(i) && inside(r, self.mouse) {
                            cx.scene
                                .quad(Quad::fill(r, theme::ICON_HOVER.get()).rounded(4.0));
                        }
                        let icon = if ticked {
                            crate::icons::actions_checked()
                        } else {
                            crate::icons::general_copy()
                        };
                        let at = (
                            ((r.x + (r.w - 16.0) / 2.0) * s).round() / s,
                            ((r.y + (r.h - 16.0) / 2.0) * s).round() / s,
                        );
                        cx.text.paint_icon(cx.scene, icon, at, 16.0, 1.0);
                        if let Some((_, at)) = self.copied.filter(|_| ticked)
                            && let Some(area) = self.code_area(i)
                        {
                            cx.set_needs_display_in_at(area, at + COPIED_FOR);
                        }
                    }
                    // The bar: "Show all N lines" folded, "Show less" not.
                    // Just text (and its chevron), lighter when hovered.
                    if let Some((bar, open)) = self.bar_rect(i) {
                        let hovered = self.hover_bar == Some(i);
                        let label = if open {
                            "Show less".to_string()
                        } else {
                            format!("Show all {} lines", lines.len())
                        };
                        let color = if hovered {
                            theme::UI_TEXT.get()
                        } else {
                            theme::UI_TEXT_SECONDARY.get()
                        };
                        let style = ui_style(theme::UI_FONT_SIZE - 1.0);
                        let shaped = cx.text.shape_line(&label, &[], color, &style, s);
                        let icon = if open {
                            crate::icons::chevron_up()
                        } else {
                            crate::icons::chevron_down()
                        };
                        let w = 16.0 + 2.0 + shaped.width / s;
                        let x = ((bar.x + (bar.w - w) / 2.0) * s).round() / s;
                        let iy = ((bar.y + (bar.h - 16.0) / 2.0) * s).round() / s;
                        let dim = if hovered { 1.0 } else { 0.7 };
                        cx.text.paint_icon(cx.scene, icon, (x, iy), 16.0, dim);
                        let ty = ((bar.y + (bar.h - shaped.height / s) / 2.0) * s).round() / s;
                        cx.text.paint_line(cx.scene, &shaped, (x + 18.0, ty));
                    }
                }
                Laid::Rule { y } => {
                    cx.scene.quad(Quad::fill(
                        Rect::new(ox, oy + y, self.content_w, 1.0),
                        theme::BORDER.get(),
                    ));
                }
                Laid::Quote { x, y, h } => {
                    cx.scene.quad(
                        Quad::fill(
                            Rect::new(ox + x, oy + y, QUOTE_BAR, *h),
                            theme::BORDER.get(),
                        )
                        .rounded(QUOTE_BAR / 2.0),
                    );
                }
                // Each image as a surface: pixels as they are, a picture
                // rasterized at the width it shows at; one not found, its
                // alt text in a box (D-672).
                Laid::Images { block, rects, .. } => {
                    let (block, rects) = (*block, rects.clone());
                    let Some(Block::Images { items, .. }) = self.blocks.get(block) else {
                        continue;
                    };
                    let items = items.clone();
                    if !matches!(self.prepared.get(block), Some(Some(Prepared::Images(_))))
                        && let Some(slot) = self.prepared.get_mut(block)
                    {
                        *slot = Some(Prepared::Images(items.iter().map(|_| None).collect()));
                    }
                    for (r, k) in rects.iter() {
                        let r = Rect::new(
                            ((ox + r.x) * s).round() / s,
                            ((oy + r.y) * s).round() / s,
                            r.w,
                            r.h,
                        );
                        if !cx.scene.shows(r) {
                            continue;
                        }
                        let item = &items[*k];
                        let Some(image) = &item.image else {
                            cx.scene.quad(
                                Quad::fill(r, theme::CODE_BLOCK.get())
                                    .rounded(CODE_RADIUS)
                                    .border(1.0, theme::BORDER.get()),
                            );
                            let label = if item.alt.is_empty() {
                                &item.src
                            } else {
                                &item.alt
                            };
                            let color = if item.link.is_some() {
                                LINK.get()
                            } else {
                                theme::UI_TEXT_SECONDARY.get()
                            };
                            let shaped = cx.text.shape_line(
                                label,
                                &[],
                                color,
                                &ui_style(theme::UI_FONT_SIZE),
                                s,
                            );
                            let iy = ((r.y + (r.h - 16.0) / 2.0) * s).round() / s;
                            cx.text.paint_icon(
                                cx.scene,
                                crate::icons::picture(),
                                (r.x + 6.0, iy),
                                16.0,
                                0.7,
                            );
                            let ty = ((r.y + (r.h - shaped.height / s) / 2.0) * s).round() / s;
                            cx.text.paint_line(cx.scene, &shaped, (r.x + 26.0, ty));
                            continue;
                        };
                        let px = (r.w * s).round().max(1.0) as u32;
                        let Some(Some(Prepared::Images(rasters))) = self.prepared.get_mut(block)
                        else {
                            continue;
                        };
                        let Some(raster) = rasters.get_mut(*k) else {
                            continue;
                        };
                        let stale = match (&*image.0, raster.as_ref()) {
                            (_, None) => true,
                            (DocImage::Svg(_), Some((w, _))) => *w != px,
                            (DocImage::Pixels(_) | DocImage::Scaled(..), Some(_)) => false,
                        };
                        if stale {
                            let surface = oxide_render::Surface::new();
                            match &*image.0 {
                                DocImage::Pixels(f) | DocImage::Scaled(f, _) => {
                                    surface.set_frame(f.clone())
                                }
                                DocImage::Svg(svg) => {
                                    if let Some(frame) = svg.rasterize(px) {
                                        surface.set_frame(frame);
                                    }
                                }
                            }
                            *raster = Some((px, surface));
                        }
                        if let Some((_, surface)) = raster {
                            cx.scene.surface(surface.id(), r, 1.0, 0.0);
                        }
                    }
                }
                // On a box as a code block's, centred (D-384): rasterized
                // at the width it shows at, again only when that changes.
                Laid::Diagram {
                    y,
                    h,
                    size: (iw, ih),
                    block,
                } => {
                    let (y, h, iw, ih, block) = (*y, *h, *iw, *ih, *block);
                    let r = Rect::new(ox, oy + y, self.content_w, h);
                    if !cx.scene.shows(r) {
                        continue;
                    }
                    cx.scene
                        .quad(Quad::fill(r, theme::CODE_BLOCK.get()).rounded(CODE_RADIUS));
                    let x = ((r.x + (r.w - iw) / 2.0) * s).round() / s;
                    let pic = Rect::new(x, r.y + DIAGRAM_PAD, iw, ih);
                    let px = (iw * s).round().max(1.0) as u32;
                    if let Some(Some(Prepared::Diagram(Some(image), raster))) =
                        self.prepared.get_mut(block)
                    {
                        if raster.as_ref().is_none_or(|(w, _)| *w != px) {
                            let surface = oxide_render::Surface::new();
                            if let Some(frame) = image.rasterize(px) {
                                surface.set_frame(frame);
                            }
                            *raster = Some((px, surface));
                        }
                        if let Some((_, surface)) = raster {
                            cx.scene.surface(surface.id(), pic, 1.0, 0.0);
                        }
                    }
                }
                // A 1 px border round it and between its cells, the header
                // on a tint (D-269).
                Laid::Table {
                    y,
                    cols,
                    rows,
                    head,
                    cells,
                    ..
                } => {
                    let (tx, ty) = (ox, oy + y);
                    let tw = cols.last().map_or(0.0, |c| c.0 + c.1);
                    let th = rows.last().copied().unwrap_or(0.0);
                    let line = theme::LINE.get();
                    let radius = self.table_look().radius;
                    // The header's fill: the table's rounded shape, cut
                    // to the header's rows (its top corners round).
                    if *head > 0 && rows.len() > *head {
                        cx.scene.quad(
                            Quad::fill(Rect::new(tx, ty, tw, th), theme::TABLE_HEADER.get())
                                .rounded(radius)
                                .clip(Rect::new(tx, ty, tw, rows[*head])),
                        );
                    }
                    for r in &rows[1..rows.len().saturating_sub(1)] {
                        cx.scene
                            .quad(Quad::fill(Rect::new(tx, ty + r, tw, 1.0), line));
                    }
                    for c in cols.iter().skip(1) {
                        cx.scene
                            .quad(Quad::fill(Rect::new(tx + c.0, ty, 1.0, th), line));
                    }
                    cx.scene.quad(
                        Quad::fill(Rect::new(tx, ty, tw, th), Color::TRANSPARENT)
                            .border(1.0, line)
                            .rounded(radius),
                    );
                    // Each cell's text kept to its column, whatever it is.
                    for (x, cy, l) in cells.iter() {
                        let col = cols.iter().rev().find(|c| c.0 <= *x).copied();
                        if let Some((left, cw)) = col {
                            cx.scene.push_clip(
                                Rect::new(tx + left, ty, cw, th).intersect(&self.clip_rect()),
                            );
                        }
                        cx.text.paint_line(cx.scene, l, (tx + x, ty + cy));
                        if col.is_some() {
                            cx.scene.pop_clip();
                        }
                    }
                }
            }
        }
        // ⌘ over an identifier: a link underline.
        if let Some((i, n, r)) = &self.cmd_word {
            let (x0, x1, base) = match (&self.laid[*i], n) {
                (Laid::Text { y, x, line, .. }, None) => {
                    let (_, bottom) = line.line_box(r.start);
                    (
                        ox + x + line.x_for_byte(r.start) / s,
                        ox + x + line.x_for_byte(r.end) / s,
                        oy + y + bottom / s - 2.0,
                    )
                }
                (
                    Laid::Code {
                        y,
                        h,
                        lines,
                        scroll_x,
                        ..
                    },
                    Some(n),
                ) => {
                    let l = &lines[*n];
                    let top = oy + y + CODE_PAD + *n as f32 * code_line_h();
                    let br = self.code_rect(*y, *h);
                    let x = ox + CODE_PAD - scroll_x;
                    (
                        (x + l.x_for_byte(r.start) / s).max(br.x + 2.0),
                        (x + l.x_for_byte(r.end) / s).min(br.x + br.w - 2.0),
                        top + code_line_h() - 2.0,
                    )
                }
                _ => (0.0, 0.0, 0.0),
            };
            if x1 > x0 {
                let y = (base * s).round() / s;
                cx.scene.quad(Quad::fill(
                    Rect::new(x0, y, x1 - x0, (1.0 / s).max(1.0)),
                    LINK.get(),
                ));
            }
        }
        cx.scene.pop_clip();
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        self.bounds = cx.bounds();
        match event {
            // In place, its holder scrolls it (sideways, a code block).
            Event::Scroll { dx, .. } if self.embedded => {
                if *dx != 0.0 {
                    self.scroll_code(cx, *dx);
                }
                false
            }
            Event::Scroll { dx, dy, .. } => {
                if *dx != 0.0 {
                    self.scroll_code(cx, *dx);
                }
                let max = (self.content_h + 2.0 * self.pad() - self.bounds.h).max(0.0);
                let s = cx.scale();
                let target = ((self.scroll + dy) * s).round() / s;
                let target = target.clamp(0.0, max);
                if target != self.scroll {
                    let d = self.scroll - target;
                    self.scroll = target;
                    cx.scroll_rect(self.blit_rect(), 0.0, d);
                    for r in self.corner_strips() {
                        cx.set_needs_display_in(r);
                    }
                }
                true
            }
            // In place (a chat message), a right-click is its holder's
            // (its menu; D-265).
            Event::MouseDown {
                button: winit::event::MouseButton::Right,
                ..
            } if self.embedded => false,
            Event::MouseDown {
                pos, click_count, ..
            } => {
                // A long code block's Expand / Show less bar (D-362):
                // laid out again, its holder too (it's a new height).
                if let Some(i) = self.code_at(*pos)
                    && let Some((bar, open)) = self.bar_rect(i)
                    && inside(bar, *pos)
                    && let Laid::Code { block, .. } = self.laid[i]
                {
                    if open {
                        self.unfolded.remove(&block);
                    } else {
                        self.unfolded.insert(block);
                    }
                    self.laid.clear();
                    self.sizes.clear();
                    cx.set_needs_layout();
                    cx.set_needs_display();
                    return true;
                }
                // A code block's copy button (D-359).
                if let Some(i) = self.code_at(*pos)
                    && self.copy_rect(i).is_some_and(|r| inside(r, *pos))
                {
                    if let Some(text) = self.code_text(i) {
                        crate::clipboard::set(&text);
                        self.copied = Some((i, std::time::Instant::now()));
                        if let Some(r) = self.code_area(i) {
                            cx.set_needs_display_in(r);
                        }
                    }
                    return true;
                }
                if cx.modifiers().super_key()
                    && let Some(w) = self.word_at(*pos)
                    && let (Some(word), Some(f)) = (self.word_text(&w), &self.on_word)
                {
                    f(&word);
                } else if let (Some(url), Some(f)) = (self.link_at(*pos), &self.on_link) {
                    f(url);
                } else if let Some(spot) = self.spot_at(*pos) {
                    // Selecting (D-359): a drag from here, a double-click
                    // a word, a triple-click its paragraph or code line.
                    self.selection = Some(match *click_count {
                        2 => self.word_around(spot),
                        n if n >= 3 => {
                            let len = self.text_of(spot.laid, spot.line).map_or(0, str::len);
                            (Spot { byte: 0, ..spot }, Spot { byte: len, ..spot })
                        }
                        _ => (spot, spot),
                    });
                    self.selecting = true;
                    cx.set_needs_display();
                } else {
                    self.selection = None;
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseMoved { pos } => {
                let before = self.mouse;
                self.mouse = *pos;
                let code = self.code_at(*pos);
                let on_button = |me: &Self, p| {
                    code.and_then(|i| me.copy_rect(i))
                        .is_some_and(|r| inside(r, p))
                };
                if code != self.hover_code || on_button(self, before) != on_button(self, *pos) {
                    for i in [self.hover_code, code].into_iter().flatten() {
                        if let Some(r) = self.code_area(i) {
                            cx.set_needs_display_in(r);
                        }
                    }
                    self.hover_code = code;
                }
                let bar = code.filter(|&i| self.bar_rect(i).is_some_and(|(r, _)| inside(r, *pos)));
                if bar != self.hover_bar {
                    for i in [self.hover_bar, bar].into_iter().flatten() {
                        if let Some((r, _)) = self.bar_rect(i) {
                            cx.set_needs_display_in(r.intersect(&self.clip_rect()));
                        }
                    }
                    self.hover_bar = bar;
                }
                let w = if cx.modifiers().super_key() {
                    self.word_at(*pos)
                } else {
                    None
                };
                if w != self.cmd_word {
                    for old in self.cmd_word.iter().chain(w.iter()) {
                        cx.set_needs_display_in(self.word_row(old));
                    }
                    self.cmd_word = w;
                }
                true
            }
            Event::MouseExited => {
                if let Some(old) = self.cmd_word.take() {
                    cx.set_needs_display_in(self.word_row(&old));
                }
                if let Some(r) = self.hover_code.take().and_then(|i| self.code_area(i)) {
                    cx.set_needs_display_in(r);
                }
                self.hover_bar = None;
                true
            }
            Event::MouseDragged { pos } => {
                if self.selecting
                    && let (Some((anchor, _)), Some(head)) = (self.selection, self.spot_at(*pos))
                {
                    // A double-click's word stays whole as it's dragged.
                    self.selection = Some((anchor, head));
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseUp { .. } => {
                self.selecting = false;
                true
            }
            Event::FocusLost | Event::FocusGained => {
                if self.selected().is_some() {
                    cx.set_needs_display();
                }
                false
            }
            _ => false,
        }
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        if *action == actions::CANCEL && !self.embedded {
            cx.close_overlay(cx.id());
            return true;
        }
        // Its selection copied, or all of it selected (D-359).
        if *action == actions::COPY
            && let Some(text) = self.selected_text()
        {
            crate::clipboard::set(&text);
            return true;
        }
        if *action == actions::SELECT_ALL {
            self.select_all();
            cx.set_needs_display();
            return true;
        }
        false
    }

    fn validate(&self, action: &Action) -> bool {
        (*action == actions::CANCEL && !self.embedded)
            || (*action == actions::COPY
                && self
                    .selected()
                    .is_some_and(|(_, b)| b.laid < self.laid.len()))
            || *action == actions::SELECT_ALL
    }

    /// It takes focus when clicked, so ⌘C and ⌘A reach its selection.
    fn accepts_focus(&self) -> bool {
        true
    }

    fn clips_to_bounds(&self) -> bool {
        self.embedded
    }

    fn overdraw(&self) -> f32 {
        if self.embedded { 0.0 } else { SHADOW + 4.0 }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        self.bounds = cx.bounds;
        cx.node.set_role(accesskit::Role::Tooltip);
        cx.node.set_label(self.plain_text());
    }

    crate::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A screenshot made at 2x shows at half its pixels' size (D-1045).
    #[test]
    fn scaled_images_take_their_logical_size() {
        let frame = oxide_render::Frame {
            width: 200,
            height: 100,
            pixels: vec![0u8; 200 * 100 * 4].into(),
            dirty: None,
        };
        assert_eq!(DocImage::Scaled(frame.clone(), 2.0).size(), (100.0, 50.0));
        assert_eq!(DocImage::Pixels(frame).size(), (200.0, 100.0));
    }

    /// A repeated heading's anchor counts up, as GitHub's (D-1047): a
    /// link to the second finds the second.
    #[test]
    fn repeated_headings_have_their_own_anchors() {
        let mut doc = DocPopup::embedded(
            "## Rust\n\nOne.\n\n## JSON\n\nTwo.\n\n## Rust\n\nThree.\n",
            None,
        )
        .document();
        let mut text = oxide_render::TextSystem::new();
        doc.lay_out(&mut text, 1.0);
        doc.bounds = Rect::new(0.0, 0.0, 400.0, 400.0);
        doc.max_w = 400.0;
        let (first, second) = (doc.heading_top("rust"), doc.heading_top("rust-1"));
        assert!(first.is_some() && second.is_some(), "{first:?} {second:?}");
        assert!(second > first);
        assert_eq!(doc.heading_top("rust-2"), None);
    }

    const HOVER: &str = "```rust\naxum_service::models\n```\n\n```rust\npub struct Todo {\n    pub id: Uuid,\n}\n```\n\n---\n\nA **todo** item, see [`Uuid`](https://docs.rs) and `code`.\n\n- one\n- two *items*\n\n1. first\n2. second";

    const TABLE_MD: &str = "| Layer | Technology | Count |\n|---|:---:|---:|\n| **Backend** | Rust (Axum, Tokio, V8) and a much longer note that wraps when narrow | 3 |\n| Frontend | React | 12 |";

    /// A table (D-269): parsed with its header, alignments and cells (the
    /// header bold); laid out with columns as wide as their widest cell
    /// when they fit, wrapping when they don't; right-aligned cells to the
    /// right; in fixed rows, columns padded to line up.
    /// A theme change reads the text again (its colours are the theme's
    /// as read, D-688); a popup made of blocks, not Markdown, keeps them.
    #[test]
    fn data_svg_images() {
        assert_eq!(base64_decode("aGk=").unwrap(), b"hi");
        let svg = r#"<svg width="18" height="10" xmlns="http://www.w3.org/2000/svg"><rect width="18" height="10"/></svg>"#;
        let b64: String = {
            const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
            let mut o = String::new();
            for c in svg.as_bytes().chunks(3) {
                let n = (c[0] as u32) << 16
                    | (*c.get(1).unwrap_or(&0) as u32) << 8
                    | *c.get(2).unwrap_or(&0) as u32;
                for k in 0..4 {
                    if k <= c.len() {
                        o.push(T[(n >> (18 - 6 * k) & 63) as usize] as char);
                    } else {
                        o.push('=');
                    }
                }
            }
            o
        };
        let img = data_svg(&format!("data:image/svg+xml;base64,{b64}")).expect("decoded");
        assert_eq!(img.size(), (18.0, 10.0));
        assert!(data_svg("data:image/svg+xml,%3Csvg%20width%3D%224%22%20height%3D%224%22%20xmlns%3D%22http%3A%2F%2Fwww.w3.org%2F2000%2Fsvg%22%2F%3E").is_some());
        assert!(data_svg("img.png").is_none());
    }

    #[test]
    fn theme_changes_read_the_text_again() {
        let mut p = DocPopup::new("Some [link](x) and > text", None);
        let before = p.blocks.clone();
        p.theme_changed();
        assert!(p.source.is_some());
        assert_eq!(p.blocks, before);
        let mut sig = DocPopup::signatures(&[("fn f(a: u8)".into(), Some(5..10))], None);
        let before = sig.blocks.clone();
        sig.theme_changed();
        assert_eq!(sig.blocks, before);
        assert!(!sig.blocks.is_empty());
    }

    #[test]
    fn tables_are_parsed_laid_out_and_rowed() {
        let blocks = parse(TABLE_MD, None, None);
        let [Block::Table { aligns, rows, head }] = &blocks[..] else {
            panic!("{blocks:?}");
        };
        assert_eq!(*head, 1);
        assert_eq!(
            aligns,
            &[Alignment::None, Alignment::Center, Alignment::Right]
        );
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1][0].text, "Backend");
        assert!(
            rows[0][0].spans.iter().all(|(_, st)| st.bold),
            "the header bold"
        );
        assert!(!rows[2][0].spans.iter().any(|(_, st)| st.bold));

        let mut text = oxide_render::TextSystem::new();
        let lay = |text: &mut oxide_render::TextSystem, w: f32| {
            let mut p = DocPopup::embedded(TABLE_MD, None);
            p.max_w = w;
            p.lay_out(text, 2.0);
            let Some(Laid::Table {
                cols, rows, cells, ..
            }) = p.laid.into_iter().next()
            else {
                panic!("a table");
            };
            (cols, rows, cells)
        };
        let (cols, rows, _) = lay(&mut text, 2000.0);
        let wide_h = *rows.last().unwrap();
        assert_eq!(rows.len(), 4, "three rows and the bottom");
        let (ncols, nrows, cells) = lay(&mut text, 300.0);
        let total: f32 = ncols.iter().map(|c| c.1).sum();
        assert!(total <= 300.0, "fits: {total}");
        assert!(*nrows.last().unwrap() > wide_h, "the long cell wraps");
        assert!(cols[1].1 > ncols[1].1);
        // "12", right-aligned: ends at its column's right, less padding.
        let (x, _, l) = &cells[8];
        let (left, w) = ncols[2];
        assert!((x + l.width / 2.0 - (left + w - TABLE.pad.0)).abs() < 0.5);

        let r = render_rows(TABLE_MD, None, 80);
        let lines: Vec<&str> = r.iter().map(|x| x.text.as_str()).collect();
        assert!(lines[0].starts_with("Layer    │ Technology"), "{lines:?}");
        assert_eq!(lines[0].find('│'), lines[2].find('│'), "columns line up");
    }

    /// Dense (D-471): tables as they were, tight; by default their cells
    /// have more room, so the same table is wider and taller.
    #[test]
    fn dense_tables_are_tighter() {
        let mut text = oxide_render::TextSystem::new();
        let size = |text: &mut oxide_render::TextSystem, p: DocPopup| {
            let mut p = p;
            p.max_w = 2000.0;
            p.lay_out(text, 2.0);
            let Some(Laid::Table { cols, rows, .. }) = p.laid.first() else {
                panic!("a table");
            };
            (
                cols.last().map_or(0.0, |c| c.0 + c.1),
                *rows.last().unwrap(),
            )
        };
        let (w, h) = size(&mut text, DocPopup::embedded(TABLE_MD, None));
        let (dw, dh) = size(&mut text, DocPopup::embedded(TABLE_MD, None).dense());
        // Three columns, three rows: 4 px more each side across, 3 down.
        assert_eq!(w - dw, 3.0 * 2.0 * 4.0);
        assert_eq!(h - dh, 3.0 * 2.0 * 3.0);
        assert!(DocPopup::embedded("", None).dense().table_look().radius < TABLE.radius);
    }

    /// Squeezed, the long column wraps and the short ones keep their
    /// width (D-473): the .NET page's table, at the widths a page has.
    /// The table fills the room exactly.
    #[test]
    fn a_squeezed_table_wraps_its_long_column() {
        let md = "| Row | What it shows |\n|---|---|\n| A project | Its name, with what it is (`program`, `library` or `tests`) and its framework (`net11.0`, or several, such as `net8.0;net10.0`) on the right |\n| Packages | The project's NuGet packages, with a count |\n| A package | Its name and version. A version set centrally (`Directory.Packages.props`) or with `VersionOverride` is shown too |";
        let mut text = oxide_render::TextSystem::new();
        // (Under about 310 px, `Directory.Packages.props` alone takes the
        // second column's least width, and words stay whole first.)
        for w in [340.0, 420.0, 560.0, 700.0, 780.0] {
            let mut p = DocPopup::embedded(md, None);
            p.max_w = w;
            p.lay_out(&mut text, 2.0);
            let Some(Laid::Table { cols, cells, .. }) = p.laid.first() else {
                panic!("a table");
            };
            let first: Vec<_> = cells.iter().filter(|(x, ..)| *x < cols[1].0).collect();
            for (_, _, l) in &first {
                assert_eq!(l.row_count(), 1, "at {w}: {cols:?}");
            }
            let tw = cols.last().map_or(0.0, |c| c.0 + c.1);
            assert_eq!(tw, w, "at {w}: fills the room");
        }
        // One laid out narrow first (a popup's width, while measured),
        // then wide: it fills the wide room, not the narrow one's.
        let mut p = DocPopup::embedded(md, None);
        for w in [560.0, 700.0] {
            p.max_w = w;
            p.laid.clear();
            p.lay_out(&mut text, 2.0);
        }
        let Some(Laid::Table { cols, .. }) = p.laid.first() else {
            panic!("a table");
        };
        assert_eq!(cols.last().map_or(0.0, |c| c.0 + c.1), 700.0);
    }

    /// Words stay whole where they can (D-472): squeezed, a column keeps
    /// its longest word on a line when every column can, and the prose
    /// beside it wraps between words instead.
    #[test]
    fn table_columns_keep_their_longest_word_whole() {
        let md = "| Key | About |\n|---|---|\n| `workbench.editor.minimapEnabled` | Whether the editor shows a minimap of the whole file at its right, scaled down, which can be dragged to scroll. |";
        let mut text = oxide_render::TextSystem::new();
        // The key needs 266 px whole (in the code font, padded), the
        // prose's longest word 85: both fit from 351 px.
        for w in [351.0, 420.0, 600.0] {
            let mut p = DocPopup::embedded(md, None);
            p.max_w = w;
            p.lay_out(&mut text, 2.0);
            let Some(Laid::Table { cols, cells, .. }) = p.laid.first() else {
                panic!("a table");
            };
            // The key's cell (the first column's second): one line.
            let key: Vec<_> = cells.iter().filter(|(x, ..)| *x < cols[1].0).collect();
            assert_eq!(key[1].2.row_count(), 1, "at {w}: the key broke ({cols:?})");
            // The prose beside it wraps instead.
            let about: Vec<_> = cells.iter().filter(|(x, ..)| *x >= cols[1].0).collect();
            assert!(about[1].2.row_count() > 1, "at {w}");
        }
        // Too narrow for every longest word: the key breaks, into as few
        // lines as the room allows, and the table still fits.
        let mut p = DocPopup::embedded(md, None);
        p.max_w = 280.0;
        p.lay_out(&mut text, 2.0);
        let Some(Laid::Table { cols, cells, .. }) = p.laid.first() else {
            panic!("a table");
        };
        assert!(cols.last().map_or(0.0, |c| c.0 + c.1) <= 280.0);
        let key: Vec<_> = cells.iter().filter(|(x, ..)| *x < cols[1].0).collect();
        assert_eq!(key[1].2.row_count(), 2, "{cols:?}");
    }

    /// A word too long for its column breaks inside the cell rather than
    /// running into the next one, at any width; and columns at their
    /// natural widths, rounded up, still fit the room.
    #[test]
    fn table_cells_keep_their_text_inside() {
        let md = "| Name | Value | Notes |\n|---|---|---|\n| `a_really_long_identifier_with_no_spaces_at_all` | https://example.com/a/very/long/path/without/any/spaces | short |\n| x | y | z |";
        let mut text = oxide_render::TextSystem::new();
        for w in [120.0, 180.0, 240.0, 300.0, 420.0, 700.0] {
            let mut p = DocPopup::embedded(md, None);
            p.max_w = w;
            p.lay_out(&mut text, 2.0);
            let Some(Laid::Table { cols, cells, .. }) = p.laid.first() else {
                panic!("a table");
            };
            for (x, _, l) in cells.iter() {
                let (left, cw) = *cols.iter().rev().find(|c| c.0 <= *x).unwrap();
                let right = x + l.width / 2.0;
                assert!(
                    right <= left + cw + 0.5,
                    "at {w}: a cell's text ends at {right}, its column at {}",
                    left + cw
                );
            }
            if cols.len() * 60 <= w as usize {
                let tw = cols.last().map_or(0.0, |c| c.0 + c.1);
                assert!(tw <= w, "at {w}: the table is {tw} wide");
            }
        }
    }

    /// Fitted in place (D-277): a short message is as wide as its text,
    /// not all it's given; a long one wraps to the room and fills it.
    #[test]
    fn fitted_text_is_as_wide_as_it_needs() {
        let mut text = oxide_render::TextSystem::new();
        let mut cx = MeasureCx {
            text: &mut text,
            scale: 2.0,
        };
        let (w, _) = DocPopup::embedded("hi", None).measure(&mut cx, Some(500.0));
        assert_eq!(w, 500.0, "plain embedded fills its room");
        let (short, h) = DocPopup::embedded("hi", None)
            .fit()
            .measure(&mut cx, Some(500.0));
        assert!(short > 0.0 && short < 40.0, "{short}");
        assert!(h > 0.0);
        let long = "word ".repeat(200);
        let (w, _) = DocPopup::embedded(&long, None)
            .fit()
            .measure(&mut cx, Some(500.0));
        assert!(w <= 500.0 && w > 450.0, "wraps to the room: {w}");
    }

    /// Resized in place (D-268), narrow, wide and narrow again: each
    /// width's height and lines are what a fresh one shapes there, though
    /// its text is shaped once and earlier widths' sizes are remembered.
    #[test]
    fn in_place_it_rewraps_as_a_fresh_one_does() {
        use crate::kit::widgets::Panel;
        let md = "A **long** paragraph that wraps over several lines when it's narrow, and fewer when it's wide.\n\n```\nfn main() {}\n```";
        let mut text = oxide_render::TextSystem::new();
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(taffy::Style {
            flex_direction: taffy::FlexDirection::Column,
            ..Default::default()
        }));
        tree.set_root(root);
        let doc = tree.add_child(root, DocPopup::embedded(md, None));
        for w in [400.0, 150.0, 600.0, 150.0, 400.0] {
            tree.layout((w, 600.0), 2.0, &mut text);
            let mut scene = oxide_render::Scene::new(2.0);
            tree.invalidate_all();
            tree.paint(&mut scene, &mut text);
            let mut fresh_tree = WidgetTree::new();
            let fresh_root = fresh_tree.add(Panel::new(taffy::Style {
                flex_direction: taffy::FlexDirection::Column,
                ..Default::default()
            }));
            fresh_tree.set_root(fresh_root);
            let fresh = fresh_tree.add_child(fresh_root, DocPopup::embedded(md, None));
            fresh_tree.layout((w, 600.0), 2.0, &mut text);
            assert_eq!(tree.frame(doc), fresh_tree.frame(fresh), "at {w}");
            let rows = |t: &mut WidgetTree, id| {
                let d = t.get_mut_quiet::<DocPopup>(id).unwrap();
                d.laid
                    .iter()
                    .map(|l| match l {
                        Laid::Text { line, .. } => line.height,
                        _ => 0.0,
                    })
                    .collect::<Vec<_>>()
            };
            let mut scene = oxide_render::Scene::new(2.0);
            fresh_tree.invalidate_all();
            fresh_tree.paint(&mut scene, &mut text);
            assert_eq!(rows(&mut tree, doc), rows(&mut fresh_tree, fresh), "at {w}");
        }
    }

    /// In place, at any fractional width and position: what's drawn is
    /// never taller than the frame it was measured for. Layout rounds the
    /// frame to whole px, so it can come out narrower than the width
    /// measured; wrapping again to that took a line more than the height
    /// allowed, and a chat message's last line was cut off.
    #[test]
    fn in_place_it_never_draws_taller_than_its_frame() {
        use crate::kit::widgets::Panel;
        let md = "A paragraph long enough to wrap over a few lines, with words of all sorts of lengths so that some width makes a line fit to a fraction of a pixel.\n\n- and a list item that wraps as well when the room is narrow enough";
        let mut text = oxide_render::TextSystem::new();
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(taffy::Style {
            flex_direction: taffy::FlexDirection::Column,
            padding: taffy::Rect {
                left: taffy::LengthPercentage::length(0.7),
                right: taffy::LengthPercentage::length(0.0),
                top: taffy::LengthPercentage::length(0.0),
                bottom: taffy::LengthPercentage::length(0.0),
            },
            ..Default::default()
        }));
        tree.set_root(root);
        let doc = tree.add_child(root, DocPopup::embedded(md, None));
        let mut w = 200.0;
        while w < 420.0 {
            tree.layout((w, 800.0), 2.0, &mut text);
            let mut scene = oxide_render::Scene::new(2.0);
            tree.invalidate_all();
            tree.paint(&mut scene, &mut text);
            let f = tree.frame(doc);
            let d = tree.get_mut_quiet::<DocPopup>(doc).unwrap();
            assert!(
                d.content_h <= f.h + 0.01,
                "at {w}: drawn {} tall in a {} frame ({} wide)",
                d.content_h,
                f.h,
                f.w
            );
            w += 0.3;
        }
    }

    #[test]
    fn markdown_renders_to_wrapped_rows() {
        let rows = render_rows(
            "Adds **two** numbers, `a` and `b`, which is quite useful indeed.\n\n- one\n- two\n\n```\nlet x = 1;\n```",
            None,
            30,
        );
        let texts: Vec<(&str, DocRowKind)> =
            rows.iter().map(|r| (r.text.as_str(), r.kind)).collect();
        assert_eq!(
            texts,
            [
                ("Adds two numbers, a and b,", DocRowKind::Text),
                ("which is quite useful indeed.", DocRowKind::Text),
                ("", DocRowKind::Blank),
                ("• one", DocRowKind::Text),
                ("• two", DocRowKind::Text),
                ("", DocRowKind::Blank),
                ("let x = 1;", DocRowKind::Code),
            ]
        );
        assert!(
            rows[0]
                .spans
                .iter()
                .any(|(r, s)| &rows[0].text[r.clone()] == "two" && s.bold)
        );
        assert!(rows.iter().all(|r| r.text.chars().count() <= 30));
    }

    #[test]
    fn parses_rust_analyzer_hovers() {
        let styled: CodeStyler = Rc::new(|lang, code| {
            assert_eq!(lang, "rust");
            code.lines()
                .map(|l| vec![(0..l.len().min(3), SpanStyle::default())])
                .collect()
        });
        let blocks = parse(HOVER, Some(&styled), None);
        let kinds: Vec<&str> = blocks
            .iter()
            .map(|b| match b {
                Block::Text { .. } => "text",
                Block::Code { .. } => "code",
                Block::Rule => "rule",
                Block::Table { .. } => "table",
                Block::Diagram { .. } => "diagram",
                Block::Images { .. } => "images",
            })
            .collect();
        assert_eq!(
            kinds,
            [
                "code", "code", "rule", "text", "text", "text", "text", "text"
            ]
        );
        let Block::Code { lines, styles } = &blocks[1] else {
            unreachable!()
        };
        assert_eq!(lines.len(), 3);
        assert_eq!(styles.len(), 3, "the styler coloured each line");
        let Block::Text { text, spans, .. } = &blocks[3] else {
            unreachable!()
        };
        assert_eq!(text, "A todo item, see Uuid and code.");
        let style_of = |word: &str| {
            let at = text.find(word).unwrap();
            spans.iter().find(|(r, _)| r.contains(&at)).unwrap().1
        };
        assert!(style_of("todo").bold);
        assert!(style_of("Uuid").underline, "a link");
        let Block::Text { links, .. } = &blocks[3] else {
            unreachable!()
        };
        assert_eq!(links.len(), 1);
        assert_eq!(&text[links[0].0.clone()], "Uuid");
        assert_eq!(links[0].1, "https://docs.rs");
        assert_eq!(style_of("code").family, Some(theme::MONO_FONT));
        let texts: Vec<&str> = blocks[4..]
            .iter()
            .map(|b| match b {
                Block::Text { text, .. } => text.as_str(),
                _ => "",
            })
            .collect();
        assert_eq!(texts, ["one", "two items", "first", "second"]);
        let markers: Vec<&str> = blocks[4..]
            .iter()
            .map(|b| match b {
                Block::Text { marker, .. } => marker.as_str(),
                _ => "",
            })
            .collect();
        assert_eq!(markers, ["•", "•", "1.", "2."]);
    }

    #[test]
    fn clicking_a_link_reports_its_target() {
        use std::cell::RefCell;
        let mut tree = WidgetTree::new();
        let root = tree.add(crate::kit::widgets::Panel::new(Style::default()));
        tree.set_root(root);
        let clicked: Rc<RefCell<Vec<String>>> = Rc::default();
        let c = clicked.clone();
        let id = show(
            &mut tree,
            "Long prose that wraps over a couple of lines before we reach the [target link](https://example.com/x) at the end.",
            None,
            Some(Rc::new(move |u: &str| c.borrow_mut().push(u.to_string()))),
            Rect::new(10.0, 10.0, 8.0, 16.0),
            Placement::Below,
        );
        let mut text = oxide_render::TextSystem::new();
        tree.layout((1000.0, 800.0), 2.0, &mut text);
        let mut scene = oxide_render::Scene::new(2.0);
        tree.paint(&mut scene, &mut text);
        // Find the link's position by scanning the popup.
        let f = tree.frame(id);
        let p = tree.get_mut_quiet::<DocPopup>(id).unwrap();
        let mut hit = None;
        'scan: for yy in 0..(f.h as i32) {
            for xx in 0..(f.w as i32) {
                let pos = (f.x + xx as f32, f.y + yy as f32);
                if p.link_at(pos).is_some() {
                    hit = Some(pos);
                    break 'scan;
                }
            }
        }
        let pos = hit.expect("the link is somewhere");
        tree.mouse_down(pos, winit::event::MouseButton::Left, 1);
        assert_eq!(clicked.borrow().as_slice(), ["https://example.com/x"]);
        // Prose isn't a link.
        assert!(
            tree.get_mut_quiet::<DocPopup>(id)
                .unwrap()
                .link_at((f.x + 12.0, f.y + 12.0))
                .is_none()
        );
    }

    /// A link in a table's cell opens as one in prose does: a bare
    /// address and a written link both, and the cells' plain text isn't.
    #[test]
    fn links_in_table_cells_are_clicked() {
        use std::cell::RefCell;
        let mut tree = WidgetTree::new();
        let root = tree.add(crate::kit::widgets::Panel::new(Style::default()));
        tree.set_root(root);
        let clicked: Rc<RefCell<Vec<String>>> = Rc::default();
        let c = clicked.clone();
        let id = show(
            &mut tree,
            "| Name | Where |\n|---|---|\n| plain words | https://a.io/t |\n| more words | [docs](https://b.io/d) |",
            None,
            Some(Rc::new(move |u: &str| c.borrow_mut().push(u.to_string()))),
            Rect::new(10.0, 10.0, 8.0, 16.0),
            Placement::Below,
        );
        let mut text = oxide_render::TextSystem::new();
        tree.layout((1000.0, 800.0), 2.0, &mut text);
        let mut scene = oxide_render::Scene::new(2.0);
        tree.paint(&mut scene, &mut text);
        let f = tree.frame(id);
        let p = tree.get_mut_quiet::<DocPopup>(id).unwrap();
        let mut found: Vec<(String, (f32, f32))> = Vec::new();
        for yy in 0..(f.h as i32) {
            for xx in 0..(f.w as i32) {
                let pos = (f.x + xx as f32, f.y + yy as f32);
                if let Some(u) = p.link_at(pos)
                    && !found.iter().any(|(v, _)| v == u)
                {
                    found.push((u.to_string(), pos));
                }
            }
        }
        let targets: Vec<&str> = found.iter().map(|(u, _)| u.as_str()).collect();
        assert_eq!(targets, ["https://a.io/t", "https://b.io/d"]);
        for (_, pos) in &found {
            tree.mouse_down(*pos, winit::event::MouseButton::Left, 1);
            tree.mouse_up(*pos, winit::event::MouseButton::Left);
        }
        assert_eq!(
            clicked.borrow().as_slice(),
            ["https://a.io/t", "https://b.io/d"]
        );
    }

    /// Its text can be selected and copied (D-359): a drag across prose
    /// into code, a double-click's word; a code block's copy button.
    #[test]
    fn text_selects_and_code_copies() {
        let mut tree = WidgetTree::new();
        let root = tree.add(crate::kit::widgets::Panel::new(Style::default()));
        tree.set_root(root);
        let id = show(
            &mut tree,
            "Hello world.\n\n```\nlet a = 1;\nlet b = 2;\n```",
            None,
            None,
            Rect::new(10.0, 10.0, 8.0, 16.0),
            Placement::Below,
        );
        let mut text = oxide_render::TextSystem::new();
        tree.layout((1000.0, 800.0), 2.0, &mut text);
        let mut scene = oxide_render::Scene::new(2.0);
        tree.paint(&mut scene, &mut text);
        let p = tree.get_mut_quiet::<DocPopup>(id).unwrap();
        let (ox, oy) = p.origin();
        // The prose's start, and the code's second line.
        let Laid::Code { y, .. } = p.laid[1] else {
            panic!("code second")
        };
        let start = (ox + 1.0, oy + 4.0);
        let code2 = (
            ox + CODE_PAD + 400.0,
            oy + y + CODE_PAD + code_line_h() * 1.5,
        );
        use winit::event::MouseButton::Left;
        tree.mouse_down(start, Left, 1);
        tree.mouse_moved(code2);
        tree.mouse_up(code2, Left);
        let p = tree.get_mut_quiet::<DocPopup>(id).unwrap();
        assert_eq!(
            p.selected_text().as_deref(),
            Some("Hello world.\nlet a = 1;\nlet b = 2;")
        );
        // A double-click: the word.
        let world = (ox + 1.0 + 50.0, oy + 4.0);
        tree.mouse_down(world, Left, 2);
        tree.mouse_up(world, Left);
        let word = tree.get_mut_quiet::<DocPopup>(id).unwrap().selected_text();
        assert!(
            matches!(word.as_deref(), Some("world") | Some("Hello")),
            "{word:?}"
        );
        // The code block's copy button.
        let p = tree.get_mut_quiet::<DocPopup>(id).unwrap();
        let r = p.copy_rect(1).unwrap();
        assert_eq!(p.code_text(1).as_deref(), Some("let a = 1;\nlet b = 2;"));
        let _ = r;
    }

    /// Web addresses written out in prose are links (D-1161); in code,
    /// or a link's own text, they aren't made again.
    #[test]
    fn bare_web_addresses_are_links() {
        let found = |t: &str| -> Vec<String> {
            bare_urls(t, 0..t.len())
                .into_iter()
                .map(|r| t[r].to_string())
                .collect()
        };
        assert_eq!(
            found("See https://a.io/x, and (http://b.io/wiki/F_(x)). Done."),
            ["https://a.io/x", "http://b.io/wiki/F_(x)"]
        );
        assert_eq!(found("https://c.io/q?a=1!"), ["https://c.io/q?a=1"]);
        assert!(found("xhttp://no.io https:// http").is_empty());
        // Trimming is linear: 64,000 closers at once.
        let many = format!("https://a.io/{}", ")".repeat(64_000));
        let t = std::time::Instant::now();
        assert_eq!(found(&many), ["https://a.io/"]);
        assert!(t.elapsed().as_millis() < 500, "{:?}", t.elapsed());
        let links = |md: &str| -> Vec<String> {
            DocPopup::new(md, None)
                .blocks
                .iter()
                .flat_map(|b| match b {
                    Block::Text { links, .. } => links.iter().map(|(_, u)| u.clone()).collect(),
                    Block::Table { rows, .. } => rows
                        .iter()
                        .flatten()
                        .flat_map(|c| c.links.iter().map(|(_, u)| u.clone()))
                        .collect(),
                    _ => Vec::new(),
                })
                .collect()
        };
        assert_eq!(
            links("Opened https://github.com/o/r/pull/3."),
            ["https://github.com/o/r/pull/3"]
        );
        // The parser splits text at an entity: the address is one link.
        assert_eq!(
            links("See https://a.io/?a=1&amp;b=2 now"),
            ["https://a.io/?a=1&b=2"]
        );
        assert_eq!(
            links("| x |\n|---|\n| https://a.io/t |"),
            ["https://a.io/t"]
        );
        assert_eq!(links("**https://a.io/b** then `code`"), ["https://a.io/b"]);
        assert!(links("Run `curl https://x.io`.\n\n```\nhttps://y.io\n```").is_empty());
        assert_eq!(
            links("[https://a.io](https://a.io/real) and <https://b.io>"),
            ["https://a.io/real", "https://b.io"]
        );
        // An address cut short by code, and another straight after it.
        assert_eq!(
            links("https://a.io/`code`(https://b.io/)"),
            ["https://a.io/", "https://b.io/"]
        );
        // The text around keeps its place: the link is the address.
        let p = DocPopup::new("Go to https://a.io now", None);
        let Block::Text { text, links, .. } = &p.blocks[0] else {
            panic!("text")
        };
        assert_eq!(text, "Go to https://a.io now");
        assert_eq!(&text[links[0].0.clone()], "https://a.io");
        // Linear in a paragraph too: 10,000 addresses between code spans
        // (each address checked against every span took 1.7 s here).
        let para: String = (0..10_000)
            .map(|n| format!("https://x.io/{n} `c{n}` "))
            .collect();
        let t = std::time::Instant::now();
        let p = DocPopup::new(&para, None);
        let elapsed = t.elapsed();
        let Block::Text { links, .. } = &p.blocks[0] else {
            panic!("text")
        };
        assert_eq!(links.len(), 10_000);
        assert!(elapsed.as_millis() < 500, "{elapsed:?}");
    }

    /// A selection carried to another view of the same Markdown (a chat's
    /// row rebuilt): nothing to read before it's laid out, the same text
    /// after.
    #[test]
    fn a_selection_carries_to_a_view_of_the_same_text() {
        let md = "Hello world.\n\n```\nlet a = 1;\n```";
        let lay = |p: DocPopup| {
            let mut tree = WidgetTree::new();
            let id = tree.add(p);
            tree.set_root(id);
            let mut text = oxide_render::TextSystem::new();
            tree.layout((400.0, 300.0), 2.0, &mut text);
            (tree, id)
        };
        let (mut tree, id) = lay(DocPopup::embedded(md, None));
        let p = tree.get_mut_quiet::<DocPopup>(id).unwrap();
        p.select_all();
        let sel = p.selection();
        let all = p.selected_text();
        assert!(sel.is_some());
        let mut fresh = DocPopup::embedded(md, None);
        assert!(fresh.set_selection(sel));
        assert!(!fresh.set_selection(sel), "no change");
        assert_eq!(fresh.selected_text(), None, "not laid out");
        assert!(!fresh.validate(&actions::COPY), "nothing to copy yet");
        let (mut tree, id) = lay(fresh);
        let p = tree.get_mut_quiet::<DocPopup>(id).unwrap();
        assert_eq!(p.selected_text(), all);
        assert!(p.set_selection(None));
        assert_eq!(p.selected_text(), None);
    }

    #[test]
    fn long_code_folds_and_unfolds() {
        let mut tree = WidgetTree::new();
        let root = tree.add(crate::kit::widgets::Panel::new(Style::default()));
        tree.set_root(root);
        let code: Vec<String> = (0..30).map(|n| format!("let x{n} = {n};")).collect();
        let id = show(
            &mut tree,
            &format!("```\n{}\n```", code.join("\n")),
            None,
            None,
            Rect::new(10.0, 10.0, 8.0, 16.0),
            Placement::Below,
        );
        let mut text = oxide_render::TextSystem::new();
        let paint = |tree: &mut WidgetTree, text: &mut oxide_render::TextSystem| {
            tree.layout((1000.0, 2000.0), 2.0, text);
            let mut scene = oxide_render::Scene::new(2.0);
            tree.paint(&mut scene, text);
        };
        paint(&mut tree, &mut text);
        let p = tree.get_mut_quiet::<DocPopup>(id).unwrap();
        let Laid::Code { shown, fold, h, .. } = p.laid[0] else {
            panic!("code")
        };
        assert_eq!((shown, fold), (MAX_CODE_LINES, Some(false)));
        let folded_h = h;
        // The copy button at the top right, the bar at the bottom.
        let br = p.code_rect(0.0, h);
        let c = p.copy_rect(0).unwrap();
        assert_eq!(
            (c.y - p.code_rect(0.0, h).y, br.x + br.w - (c.x + c.w)),
            (4.0, 4.0)
        );
        let (bar, open) = p.bar_rect(0).unwrap();
        assert!(!open);
        // Everything copies, hidden lines too.
        assert_eq!(p.code_text(0).unwrap().lines().count(), 30);
        let at = (bar.x + bar.w / 2.0, bar.y + bar.h / 2.0);
        use winit::event::MouseButton::Left;
        tree.mouse_down(at, Left, 1);
        tree.mouse_up(at, Left);
        paint(&mut tree, &mut text);
        let p = tree.get_mut_quiet::<DocPopup>(id).unwrap();
        let Laid::Code { shown, fold, h, .. } = p.laid[0] else {
            panic!("code")
        };
        assert_eq!((shown, fold), (30, Some(true)));
        assert!(h > folded_h + 17.0 * 10.0, "{h} vs {folded_h}");
        // And back (scrolled to the bar: the popup's now at its height
        // limit).
        p.scroll = (p.content_h + 2.0 * p.pad() - p.bounds.h).max(0.0);
        let (bar, open) = p.bar_rect(0).unwrap();
        assert!(open);
        assert!(inside(p.bounds, (bar.x + 1.0, bar.y + bar.h / 2.0)));
        let at = (bar.x + bar.w / 2.0, bar.y + bar.h / 2.0);
        tree.mouse_down(at, Left, 1);
        tree.mouse_up(at, Left);
        paint(&mut tree, &mut text);
        let p = tree.get_mut_quiet::<DocPopup>(id).unwrap();
        assert!(matches!(
            p.laid[0],
            Laid::Code {
                fold: Some(false),
                ..
            }
        ));
    }

    #[test]
    fn cmd_click_reports_identifiers_in_code_only() {
        use std::cell::RefCell;
        let mut tree = WidgetTree::new();
        let root = tree.add(crate::kit::widgets::Panel::new(Style::default()));
        tree.set_root(root);
        let words: Rc<RefCell<Vec<String>>> = Rc::default();
        let w = words.clone();
        let mut p = DocPopup::new(
            "```rust\npub type AppResult<T> = Result<T, AppError>\n```\n\nPlain prose with `Inline` code.",
            None,
        );
        p.on_word = Some(Rc::new(move |s: &str| w.borrow_mut().push(s.to_string())));
        let id = show_with(
            &mut tree,
            p,
            None,
            Rect::new(10.0, 10.0, 8.0, 16.0),
            Placement::Below,
        );
        let mut text = oxide_render::TextSystem::new();
        tree.layout((1000.0, 800.0), 2.0, &mut text);
        let mut scene = oxide_render::Scene::new(2.0);
        tree.paint(&mut scene, &mut text);
        let f = tree.frame(id);
        // Every word the popup offers, scanning it.
        tree.set_modifiers(winit::keyboard::ModifiersState::SUPER);
        let mut seen = std::collections::BTreeSet::new();
        for yy in (0..f.h as i32).step_by(3) {
            for xx in (0..f.w as i32).step_by(3) {
                let p = tree.get_mut_quiet::<DocPopup>(id).unwrap();
                if let Some(at) = p.word_at((f.x + xx as f32, f.y + yy as f32)) {
                    seen.insert(p.word_text(&at).unwrap());
                }
            }
        }
        let seen: Vec<&str> = seen.iter().map(String::as_str).collect();
        assert_eq!(
            seen,
            [
                "AppError",
                "AppResult",
                "Inline",
                "Result",
                "T",
                "pub",
                "type"
            ],
            "code and inline code only, not `Plain`, `prose`…"
        );
        // A ⌘-click reports it.
        let p = tree.get_mut_quiet::<DocPopup>(id).unwrap();
        let mut target = None;
        'scan: for yy in 0..f.h as i32 {
            for xx in 0..f.w as i32 {
                let pos = (f.x + xx as f32, f.y + yy as f32);
                if p.word_at(pos).and_then(|a| p.word_text(&a)).as_deref() == Some("AppError") {
                    target = Some(pos);
                    break 'scan;
                }
            }
        }
        tree.mouse_down(target.unwrap(), winit::event::MouseButton::Left, 1);
        assert_eq!(words.borrow().as_slice(), ["AppError"]);
    }

    #[test]
    fn wide_examples_scroll_sideways_on_their_own() {
        let mut tree = WidgetTree::new();
        let root = tree.add(crate::kit::widgets::Panel::new(Style::default()));
        tree.set_root(root);
        let wide = format!("let {} = done;", "very_long_name_".repeat(12));
        let md = format!("```rust\n{wide}\n```\n\nProse.");
        let id = show(
            &mut tree,
            &md,
            None,
            None,
            Rect::new(20.0, 20.0, 8.0, 16.0),
            Placement::Below,
        );
        let mut text = oxide_render::TextSystem::new();
        tree.layout((1000.0, 800.0), 2.0, &mut text);
        let f = tree.frame(id);
        assert!(f.w <= MAX_WIDTH, "the example doesn't widen the popup");
        let scroll_x = |tree: &mut WidgetTree| {
            let p = tree.get_mut_quiet::<DocPopup>(id).unwrap();
            match &p.laid[0] {
                Laid::Code { scroll_x, .. } => *scroll_x,
                _ => unreachable!(),
            }
        };
        // Over the prose: nothing scrolls sideways.
        let prose = (f.x + 40.0, f.y + f.h - 14.0);
        tree.mouse_moved(prose);
        tree.scroll(prose, 30.0, 0.0, true);
        assert_eq!(scroll_x(&mut tree), 0.0);
        // Over the example: it does, by whole device pixels, up to its end.
        let code = (f.x + 40.0, f.y + 20.0);
        tree.mouse_moved(code);
        tree.scroll(code, 30.25, 0.0, true);
        assert_eq!(scroll_x(&mut tree), 30.5);
        tree.scroll(code, 1e6, 0.0, true);
        let p = tree.get_mut_quiet::<DocPopup>(id).unwrap();
        let Laid::Code {
            y,
            h,
            text_w,
            scroll_x,
            ..
        } = &p.laid[0]
        else {
            unreachable!()
        };
        assert_eq!(*scroll_x, text_w + 2.0 * CODE_PAD - p.content_w);
        // Hit-testing follows the scroll: the last word sits at the block's
        // right edge (before the `;`).
        let br = p.code_rect(*y, *h);
        let at = p
            .word_at((br.x + br.w - 2.0 - CODE_PAD - 14.0, code.1))
            .unwrap();
        assert_eq!(p.word_text(&at).as_deref(), Some("done"));
    }

    #[test]
    fn signatures_keep_colours_and_fade_all_but_the_current_parameter() {
        let text = "fn f(a: u8, b: u8)";
        let kw = SpanStyle {
            color: Color::hex(0xcc7832),
            ..SpanStyle::default()
        };
        let ty = SpanStyle {
            color: Color::hex(0x6897bb),
            ..SpanStyle::default()
        };
        // `fn`, and both `u8`s.
        let colours = vec![(0..2, kw), (8..10, ty), (15..17, ty)];
        let spans = signature_spans(text, &colours, Some(12..17));
        let at = |b: usize| spans.iter().find(|(r, _)| r.contains(&b)).unwrap().1;
        assert_eq!(at(0).color, fade(kw.color), "keyword faded");
        assert!(!at(0).bold);
        assert_eq!(at(8).color, fade(ty.color), "the other parameter faded");
        assert_eq!(
            at(12).color,
            theme::CODE.get(),
            "current: code's default colour, bright"
        );
        assert!(at(12).bold);
        assert_eq!(at(15).color, ty.color, "current: its type keeps its colour");
        assert!(at(15).bold);
        assert!(
            spans
                .iter()
                .all(|(_, s)| s.family == Some(theme::MONO_FONT))
        );
        // Spans cover the text without gaps.
        assert_eq!(spans.first().unwrap().0.start, 0);
        assert_eq!(spans.last().unwrap().0.end, text.len());
        assert!(spans.windows(2).all(|w| w[0].0.end == w[1].0.start));
        // No current parameter: nothing faded.
        let spans = signature_spans(text, &colours, None);
        assert_eq!(spans[0].1.color, kw.color);
    }

    /// Streamed in chunks, a message keeps what didn't change and ends as
    /// it would laid out at once (D-307): same blocks, same size, the same
    /// wraps; an edit that changes an early block (a list made a heading)
    /// re-shapes from there.
    #[test]
    fn streaming_keeps_unchanged_blocks_and_ends_the_same() {
        let full = format!("{HOVER}\n\n- one\n- two\n\n```rust\nfn a() {{}}\n```\n\nEnd **bold**.");
        let mut text = oxide_render::TextSystem::new();
        let mut p = DocPopup::embedded("", None);
        p.max_w = 300.0;
        for end in (5..full.len()).step_by(7).chain([full.len()]) {
            p.set_markdown(&full[..end], None);
            p.lay_out(&mut text, 2.0);
        }
        let mut fresh = DocPopup::embedded(&full, None);
        fresh.max_w = 300.0;
        fresh.lay_out(&mut text, 2.0);
        assert_eq!(p.blocks, fresh.blocks);
        assert_eq!(p.size(), fresh.size());
        let ys = |d: &DocPopup| -> Vec<(f32, f32)> {
            d.laid
                .iter()
                .map(|l| match l {
                    Laid::Text { y, line, .. } => (*y, line.height),
                    Laid::Code { y, h, .. } => (*y, *h),
                    _ => (0.0, 0.0),
                })
                .collect()
        };
        assert_eq!(ys(&p), ys(&fresh));
        // One more chunk: only the last block is shaped again.
        let kept = |d: &DocPopup| d.prepared.iter().filter(|x| x.is_some()).count();
        let n = kept(&p);
        assert!(matches!(p.prepared.last(), Some(Some(_))));
        p.set_markdown(&format!("{full} More."), None);
        assert_eq!(kept(&p), n - 1);
        // An early block changed: it and everything after go.
        p.set_markdown(&full.replacen("- one", "# one", 1), None);
        assert!(kept(&p) < n - 2);
    }

    /// A long reply streamed 24 bytes at a time: each chunk's
    /// `set_markdown` and layout, timed over the last 200 chunks
    /// (D-307). `cargo test --release -p oxide-ui stream_bench -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn stream_bench() {
        let para = "The **renderer** batches quads and glyph sprites per frame; \
            a paragraph like this one wraps over a few lines at the chat's width, \
            with `inline code` and a [link](https://example.com) in it.\n\n";
        let code = "```rust\nfn main() {\n    println!(\"hello\");\n}\n```\n\n";
        let list = "- one item that is fairly long\n- another item\n- a third\n\n";
        let mut full = String::new();
        for i in 0..60 {
            full.push_str(&format!("## Section {i}\n\n"));
            full.push_str(para);
            full.push_str(if i % 3 == 0 { code } else { list });
        }
        let mut text = oxide_render::TextSystem::new();
        let mut p = DocPopup::embedded("", None);
        p.max_w = 700.0;
        let chunks: Vec<usize> = (24..full.len()).step_by(24).collect();
        let mut times = Vec::new();
        for &end in &chunks {
            let mut end = end;
            while !full.is_char_boundary(end) {
                end += 1;
            }
            let t = std::time::Instant::now();
            p.set_markdown(&full[..end], None);
            p.lay_out(&mut text, 2.0);
            times.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        let tail = &times[times.len() - 200..];
        let mean = tail.iter().sum::<f64>() / tail.len() as f64;
        let max = tail.iter().cloned().fold(0.0, f64::max);
        let total: f64 = times.iter().sum();
        println!(
            "{} bytes, {} chunks, {} blocks: last 200 mean {mean:.3} ms, max {max:.3} ms; all {total:.0} ms",
            full.len(),
            times.len(),
            p.blocks.len()
        );
    }

    /// A document (a file's preview, D-316) sizes headings by level; in
    /// place (chat) they're all a size up.
    #[test]
    fn documents_size_headings_by_level() {
        let md = "# One\n\n## Two\n\n### Three\n\nBody";
        let mut text = oxide_render::TextSystem::new();
        let heights = |p: DocPopup, text: &mut oxide_render::TextSystem| -> Vec<f32> {
            let mut p = p;
            p.max_w = 600.0;
            p.lay_out(text, 1.0);
            p.laid
                .iter()
                .map(|l| match l {
                    Laid::Text { line, .. } => line.height,
                    _ => 0.0,
                })
                .collect()
        };
        let doc = heights(DocPopup::embedded(md, None).document(), &mut text);
        assert!(
            doc[0] > doc[1] && doc[1] > doc[2] && doc[2] > doc[3],
            "{doc:?}"
        );
        let chat = heights(DocPopup::embedded(md, None), &mut text);
        assert!(
            chat[0] == chat[1] && chat[1] == chat[2] && chat[2] > chat[3],
            "{chat:?}"
        );
    }

    #[test]
    fn lays_out_within_the_limits() {
        let mut p = DocPopup::new(&HOVER.repeat(4), None);
        let mut text = oxide_render::TextSystem::new();
        p.lay_out(&mut text, 2.0);
        let (w, h) = p.size();
        assert!((120.0..=MAX_WIDTH).contains(&w));
        assert_eq!(h, MAX_HEIGHT, "long docs scroll");
        assert!(p.content_h > MAX_HEIGHT);
    }

    /// A diagram language's code block becomes a picture; one that can't
    /// be drawn stays code with the reason under it; other code is code
    /// (D-384).
    #[test]
    fn diagram_blocks_become_pictures() {
        let diagrams: DiagramRenderer = Rc::new(|lang, code| {
            (lang == "dia").then(|| {
                if code.contains("bad") {
                    Err("no such shape".into())
                } else {
                    Ok(format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"40\" height=\"20\"><text>{code}</text></svg>"))
                }
            })
        });
        let md = "```dia\nA --> B\n```\n\n```dia\nbad\n```\n\n```rust\nfn x() {}\n```\n";
        let blocks = parse(md, None, Some(&diagrams));
        assert!(
            matches!(&blocks[0], Block::Diagram { lang, source, .. } if lang == "dia" && source == "A --> B")
        );
        assert!(matches!(&blocks[1], Block::Code { .. }));
        assert!(matches!(&blocks[2], Block::Text { text, .. } if text.contains("no such shape")));
        assert!(matches!(&blocks[3], Block::Code { .. }));
        // Copied as its source.
        let mut p = DocPopup::new("", None);
        p.set_diagrams(Some(diagrams));
        p.set_markdown(md, None);
        assert!(p.plain_text().starts_with("```dia\nA --> B\n```"));
    }

    /// Block quotes, tasks, images, footnotes and raw HTML (D-672).
    #[test]
    fn quotes_tasks_images_and_html() {
        let md = "> Quoted **text**\n>\n> > deeper\n\n- [ ] todo\n- [x] done\n- plain\n\n\
                  [![build](badge.svg)](https://ci) ![logo](logo.png \"Logo\")\n\n\
                  Text ~~gone~~ here[^1].\n\n[^1]: A note.\n\n\
                  <p align=\"center\">\n  <img src=\"a.png\" width=\"100\" alt=\"A\">\n  <br>\n  <b>Bold</b> &amp; <a href=\"x.md\">link</a>\n</p>\n\n\
                  <!-- hidden -->\n<h2>Html heading</h2>\n";
        let loaded = Rc::new(DocImage::Pixels(oxide_render::Frame {
            width: 20,
            height: 10,
            pixels: vec![255u8; 20 * 10 * 4].into(),
            dirty: None,
        }));
        let l = loaded.clone();
        let loader: ImageLoader = Rc::new(move |src| (src == "logo.png").then(|| l.clone()));
        let (blocks, sources) = parse_full(md, None, None, Some(&loader));
        assert_eq!(blocks.len(), sources.len());
        let summary: Vec<String> = blocks
            .iter()
            .map(|b| match b {
                Block::Text {
                    text,
                    quote,
                    check,
                    heading,
                    ..
                } => format!("text q{quote} c{check:?} h{heading}: {text}"),
                Block::Images { items, center, .. } => format!(
                    "images c{center}: {}",
                    items
                        .iter()
                        .map(|i| format!(
                            "{}{}{}",
                            i.alt,
                            if i.image.is_some() { "+" } else { "" },
                            i.link
                                .as_deref()
                                .map(|l| format!("->{l}"))
                                .unwrap_or_default()
                        ))
                        .collect::<Vec<_>>()
                        .join(",")
                ),
                other => format!("{other:?}").chars().take(10).collect(),
            })
            .collect();
        assert_eq!(
            summary,
            [
                "text q1 cNone h0: Quoted text",
                "text q2 cNone h0: deeper",
                "text q0 cSome(false) h0: todo",
                "text q0 cSome(true) h0: done",
                "text q0 cNone h0: plain",
                "images cfalse: build->https://ci,logo+",
                "text q0 cNone h0: Text gone here[1].",
                "text q0 cNone h0: 1. A note.",
                "images ctrue: A",
                "text q0 cNone h0: \nBold & link",
                "text q0 cNone h2: Html heading",
            ]
        );
        // Strikethrough, and the HTML link a link.
        let Block::Text { spans, .. } = &blocks[6] else {
            panic!()
        };
        assert!(spans.iter().any(|(_, st)| st.strikethrough));
        let Block::Text { links, .. } = &blocks[9] else {
            panic!()
        };
        assert_eq!(links[0].1, "x.md");
        // Sources: each block where it starts in the Markdown.
        assert_eq!(&md[sources[2]..sources[2] + 5], "- [ ]");
        assert!(md[sources[10]..].starts_with("<h2>"));
    }

    #[test]
    fn html_tokens_and_entities() {
        let toks = html_tokens("<img src='a b.png' width=40/><!-- x -->t&lt;</a>");
        assert_eq!(
            toks,
            [
                Tok::Open {
                    name: "img".into(),
                    attrs: vec![
                        ("src".into(), "a b.png".into()),
                        ("width".into(), "40".into())
                    ],
                },
                Tok::Text("t&lt;"),
                Tok::Close("a".into()),
            ]
        );
        assert_eq!(
            decode_entities("&#x41;&#66;&nbsp;&bogus;"),
            "AB\u{a0}&bogus;"
        );
    }

    /// Images that come after the text (D-768) are taken in without a new
    /// parse: one the size its placeholder was (its size given) repaints
    /// only its rect; one of another size lays the document out again,
    /// the text's shaping kept.
    #[test]
    fn images_arriving_repaint_or_relayout() {
        use std::cell::RefCell;
        use std::collections::HashMap;
        let have: Rc<RefCell<HashMap<String, Rc<DocImage>>>> = Rc::default();
        let h = have.clone();
        let loader: ImageLoader = Rc::new(move |src| h.borrow().get(src).cloned());
        let pixels = |w, h| {
            Rc::new(DocImage::Pixels(oxide_render::Frame {
                width: w,
                height: h,
                pixels: vec![0u8; (w * h * 4) as usize].into(),
                dirty: None,
            }))
        };
        let md = "# Title\n\n<img src=\"https://x/sized.png\" width=\"40\" height=\"20\" alt=\"S\">\n\nText.\n\n![Badge](https://x/badge.svg)\n\nMore text.\n";
        let mut text = oxide_render::TextSystem::new();
        let mut p = DocPopup::embedded("", None);
        p.set_images(Some(loader));
        p.set_markdown(md, None);
        p.max_w = 400.0;
        p.lay_out(&mut text, 2.0);
        assert_eq!(p.images_arrived(), ImagesArrived::Nothing);
        let shaped_before = p.prepared.iter().filter(|x| x.is_some()).count();
        // The sized one: where its placeholder was, at the size asked.
        have.borrow_mut()
            .insert("https://x/sized.png".into(), pixels(80, 40));
        let ImagesArrived::Repaint(rects) = p.images_arrived() else {
            panic!("a repaint");
        };
        assert_eq!(rects.len(), 1);
        assert_eq!((rects[0].w, rects[0].h), (42.0, 22.0));
        assert!(!p.laid.is_empty(), "not laid out again");
        // Asked again: nothing new.
        assert_eq!(p.images_arrived(), ImagesArrived::Nothing);
        // The badge, larger than its alt text's box: laid out again,
        // nothing else shaped again.
        have.borrow_mut()
            .insert("https://x/badge.svg".into(), pixels(300, 60));
        assert_eq!(p.images_arrived(), ImagesArrived::Relayout);
        assert_eq!(
            p.prepared.iter().filter(|x| x.is_some()).count(),
            shaped_before
        );
        p.lay_out(&mut text, 2.0);
        let sizes: Vec<(f32, f32)> = p
            .laid
            .iter()
            .filter_map(|l| match l {
                Laid::Images { rects, .. } => Some((rects[0].0.w, rects[0].0.h)),
                _ => None,
            })
            .collect();
        assert_eq!(sizes, [(40.0, 20.0), (300.0, 60.0)]);
        // A new parse of the same text keeps everything (the images are
        // the loader's now).
        let before = p.prepared.iter().filter(|x| x.is_some()).count();
        p.set_markdown(md, None);
        assert_eq!(p.prepared.iter().filter(|x| x.is_some()).count(), before);
    }
}
