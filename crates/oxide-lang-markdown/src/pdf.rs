//! Export to PDF (S25, the maintainer's choice: OxIDE's own layout written with
//! `pdf-writer`): the document set on A4 pages as the preview draws it:
//! headings, paragraphs with bold, italic, code and links (clickable),
//! lists and task lists, quotes, code blocks, rules, tables, images, and
//! diagrams and math as pictures. Text is Inter (OxIDE's UI font,
//! embedded; italics slanted), code a monospaced font found on the system
//! (Menlo, DejaVu Sans Mono, Consolas), else Inter.

use std::collections::BTreeMap;
use std::path::Path;

use pdf_writer::types::{
    ActionType, AnnotationType, CidFontType, FontFlags, SystemInfo, UnicodeCmap,
};
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref, Str};
use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag, TagEnd};

const W: f32 = 595.28;
const H: f32 = 841.89;
const MARGIN: f32 = 56.0;
const BODY: f32 = 10.5;
const LEAD: f32 = 1.45;
const CODE: f32 = 9.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum FontKind {
    Regular = 0,
    Bold = 1,
    Mono = 2,
}

/// A font: its face and the glyphs used (for widths and copying text).
struct Font<'a> {
    face: ttf_parser::Face<'a>,
    data: &'a [u8],
    used: BTreeMap<u16, char>,
}

impl Font<'_> {
    fn scale(&self, size: f32) -> f32 {
        size / f32::from(self.face.units_per_em())
    }

    fn glyph(&self, c: char) -> u16 {
        self.face.glyph_index(c).map_or(0, |g| g.0)
    }

    fn advance(&self, g: u16, size: f32) -> f32 {
        f32::from(
            self.face
                .glyph_hor_advance(ttf_parser::GlyphId(g))
                .unwrap_or(0),
        ) * self.scale(size)
    }

    fn width(&self, s: &str, size: f32) -> f32 {
        s.chars().map(|c| self.advance(self.glyph(c), size)).sum()
    }

    /// `s` as glyph ids, two bytes each, noted as used.
    fn encode(&mut self, s: &str) -> Vec<u8> {
        let mut out = Vec::with_capacity(s.len() * 2);
        for c in s.chars() {
            let g = self.glyph(c);
            self.used.entry(g).or_insert(c);
            out.extend_from_slice(&g.to_be_bytes());
        }
        out
    }
}

/// A piece of text with its look.
#[derive(Clone, Debug)]
struct Run {
    text: String,
    font: FontKind,
    italic: bool,
    size: f32,
    color: [f32; 3],
    link: Option<String>,
    code: bool,
    strike: bool,
}

const TEXT: [f32; 3] = [0.12, 0.14, 0.16];
const MUTED: [f32; 3] = [0.35, 0.39, 0.43];
const LINK: [f32; 3] = [0.04, 0.41, 0.85];
const CODE_BG: [f32; 3] = [0.95, 0.96, 0.97];
const RULE: [f32; 3] = [0.82, 0.85, 0.88];

/// A picture to place: its pixels (RGBA) and size.
struct Picture {
    rgba: Vec<u8>,
    w: u32,
    h: u32,
    /// Points per pixel.
    scale: f32,
}

/// A page being written: its drawing, its links (where and to), and the
/// pictures it shows (by number).
type PageOut = (Content, Vec<(Rect, String)>, Vec<usize>);

/// The pages being written.
struct Writer<'a> {
    fonts: [Font<'a>; 3],
    pages: Vec<PageOut>,
    pictures: Vec<Picture>,
    y: f32,
}

impl<'a> Writer<'a> {
    fn page(&mut self) -> &mut PageOut {
        if self.pages.is_empty() {
            self.new_page();
        }
        self.pages.last_mut().unwrap()
    }

    fn new_page(&mut self) {
        self.pages.push((Content::new(), Vec::new(), Vec::new()));
        self.y = H - MARGIN;
    }

    /// Room for `h` more points, else a new page.
    fn room(&mut self, h: f32) {
        if self.pages.is_empty() || self.y - h < MARGIN {
            self.new_page();
        }
    }

    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: [f32; 3]) {
        let c = &mut self.page().0;
        c.set_fill_rgb(color[0], color[1], color[2]);
        c.rect(x, y, w, h);
        c.fill_nonzero();
    }

    /// Runs laid out in lines `width` wide from `x`, each line given
    /// `decorate` (a quote's bar) before its text; the first line after
    /// `marker` at `x - 16`.
    fn paragraph(&mut self, runs: &[Run], x: f32, width: f32, marker: Option<&str>, quote: usize) {
        // Pieces: words with their space, in their run's look.
        let mut pieces: Vec<(String, usize, bool)> = Vec::new();
        for (i, r) in runs.iter().enumerate() {
            for (j, line) in r.text.split('\n').enumerate() {
                if j > 0 {
                    pieces.push((String::new(), i, true));
                }
                let mut word = String::new();
                for c in line.chars() {
                    word.push(c);
                    if c == ' ' {
                        pieces.push((std::mem::take(&mut word), i, false));
                    }
                }
                if !word.is_empty() {
                    pieces.push((word, i, false));
                }
            }
        }
        let size = runs.iter().map(|r| r.size).fold(BODY, f32::max);
        let line_h = size * LEAD;
        let mut lines: Vec<Vec<(String, usize)>> = vec![Vec::new()];
        let mut used = 0.0;
        for (text, i, brk) in pieces {
            if brk {
                lines.push(Vec::new());
                used = 0.0;
                continue;
            }
            let r = &runs[i];
            let w = self.fonts[r.font as usize].width(&text, r.size);
            if used + w > width && !lines.last().unwrap().is_empty() && !text.trim().is_empty() {
                lines.push(Vec::new());
                used = 0.0;
            }
            // A word longer than the line: broken by characters.
            if w > width {
                let mut part = String::new();
                for c in text.chars() {
                    let cw = self.fonts[r.font as usize].width(&c.to_string(), r.size);
                    if used + cw > width && !part.is_empty() {
                        lines
                            .last_mut()
                            .unwrap()
                            .push((std::mem::take(&mut part), i));
                        lines.push(Vec::new());
                        used = 0.0;
                    }
                    part.push(c);
                    used += cw;
                }
                lines.last_mut().unwrap().push((part, i));
                continue;
            }
            lines.last_mut().unwrap().push((text, i));
            used += w;
        }
        for (n, line) in lines.iter().enumerate() {
            self.room(line_h);
            let base = self.y - size;
            for q in 0..quote {
                let bx = MARGIN + q as f32 * 14.0;
                self.rect(bx, self.y - line_h, 3.0, line_h, RULE);
            }
            if n == 0
                && let Some(m) = marker
            {
                let r = Run {
                    text: m.to_string(),
                    font: FontKind::Regular,
                    italic: false,
                    size: BODY,
                    color: TEXT,
                    link: None,
                    code: false,
                    strike: false,
                };
                let mw = self.fonts[0].width(m, BODY);
                self.show(&r, x - 6.0 - mw, base);
            }
            let mut cx = x;
            for (text, i) in line {
                let r = runs[*i].clone();
                let piece = Run {
                    text: text.clone(),
                    ..r
                };
                let w = self.fonts[piece.font as usize].width(&piece.text, piece.size);
                if piece.code {
                    self.rect(cx - 1.0, base - 2.5, w + 2.0, piece.size + 3.5, CODE_BG);
                }
                self.show(&piece, cx, base);
                if piece.strike {
                    let mid = base + piece.size * 0.3;
                    self.rect(cx, mid, w, 0.6, piece.color);
                }
                if let Some(url) = &piece.link {
                    self.rect(cx, base - 1.5, w, 0.5, LINK);
                    let rect = Rect::new(cx, base - 2.0, cx + w, base + piece.size);
                    self.page().1.push((rect, url.clone()));
                }
                cx += w;
            }
            self.y -= line_h;
        }
    }

    fn show(&mut self, r: &Run, x: f32, y: f32) {
        let bytes = self.fonts[r.font as usize].encode(&r.text);
        let name = [b"F0", b"F1", b"F2"][r.font as usize];
        let shear = if r.italic { 0.2 } else { 0.0 };
        let c = &mut self.page().0;
        c.set_fill_rgb(r.color[0], r.color[1], r.color[2]);
        c.begin_text();
        c.set_font(Name(name), r.size);
        c.set_text_matrix([1.0, 0.0, shear, 1.0, x, y]);
        c.show(Str(&bytes));
        c.end_text();
    }

    /// A picture placed at the left, scaled to fit `width`.
    fn picture(&mut self, p: Picture, x: f32, width: f32, centered: bool) {
        let mut w = p.w as f32 * p.scale;
        let mut h = p.h as f32 * p.scale;
        if w > width {
            h *= width / w;
            w = width;
        }
        let max_h = H - 2.0 * MARGIN;
        if h > max_h {
            w *= max_h / h;
            h = max_h;
        }
        self.room(h + 6.0);
        let px = if centered { x + (width - w) / 2.0 } else { x };
        let i = self.pictures.len();
        self.pictures.push(p);
        let y = self.y - h;
        let page = self.page();
        page.2.push(i);
        let name = format!("Im{i}");
        page.0.save_state();
        page.0.transform([w, 0.0, 0.0, h, px, y]);
        page.0.x_object(Name(name.as_bytes()));
        page.0.restore_state();
        self.y -= h + 6.0;
    }
}

/// An image file's pixels (SVGs rasterized).
fn picture_of(path: &Path) -> Option<Picture> {
    let bytes = std::fs::read(path).ok()?;
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("svg"))
    {
        return svg_picture(&String::from_utf8_lossy(&bytes));
    }
    let img = image::load_from_memory(&bytes).ok()?.to_rgba8();
    Some(Picture {
        w: img.width(),
        h: img.height(),
        rgba: img.into_raw(),
        scale: 0.75,
    })
}

/// An SVG drawn at twice its size, placed at its size.
fn svg_picture(svg: &str) -> Option<Picture> {
    let s = oxide_render::SvgImage::parse(svg).ok()?;
    let (w, _) = s.size();
    let frame = s.rasterize((w * 2.0).ceil() as u32)?;
    Some(Picture {
        w: frame.width,
        h: frame.height,
        rgba: frame.pixels.to_vec(),
        scale: 0.375,
    })
}

/// The monospaced font to embed: one of the system's, else none.
fn system_mono() -> Option<Vec<u8>> {
    let candidates: [(&str, usize); 5] = [
        ("/System/Library/Fonts/Menlo.ttc", 0),
        ("/System/Library/Fonts/SFNSMono.ttf", 0),
        ("/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf", 0),
        ("/usr/share/fonts/TTF/DejaVuSansMono.ttf", 0),
        ("C:\\Windows\\Fonts\\consola.ttf", 0),
    ];
    candidates.iter().find_map(|(p, i)| {
        let data = std::fs::read(p).ok()?;
        if p.ends_with(".ttc") {
            oxide_render::font_face_bytes(&data, *i)
        } else {
            Some(data)
        }
    })
}

fn deflate(data: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    let _ = e.write_all(data);
    e.finish().unwrap_or_default()
}

/// The document as a PDF.
pub fn to_pdf(text: &str, dir: &Path, title: &str) -> Result<Vec<u8>, String> {
    let mono_data = system_mono();
    let regular = oxide_render::bundled_font(0);
    let bold = oxide_render::bundled_font(2);
    let mono: &[u8] = mono_data.as_deref().unwrap_or(regular);
    let face = |d| ttf_parser::Face::parse(d, 0).map_err(|e| format!("a font: {e}"));
    let mut w = Writer {
        fonts: [
            Font {
                face: face(regular)?,
                data: regular,
                used: BTreeMap::new(),
            },
            Font {
                face: face(bold)?,
                data: bold,
                used: BTreeMap::new(),
            },
            Font {
                face: face(mono)?,
                data: mono,
                used: BTreeMap::new(),
            },
        ],
        pages: Vec::new(),
        pictures: Vec::new(),
        y: H - MARGIN,
    };
    lay_out(&mut w, text, dir);
    if w.pages.is_empty() {
        w.new_page();
    }
    Ok(write(w, title))
}

/// The look of text as the events have it.
#[derive(Default)]
struct Style {
    bold: usize,
    italic: usize,
    strike: usize,
    links: Vec<String>,
    heading: Option<u8>,
    quote: usize,
}

fn lay_out(w: &mut Writer, text: &str, dir: &Path) {
    let width = W - 2.0 * MARGIN;
    let mut st = Style::default();
    let mut runs: Vec<Run> = Vec::new();
    // Lists: ordered's next number (None: bullets).
    let mut lists: Vec<Option<u64>> = Vec::new();
    let mut marker: Option<String> = None;
    let mut code: Option<(String, String)> = None;
    // A table: its rows of cells' runs, the header's count.
    let mut table: Option<(Vec<Vec<Vec<Run>>>, usize)> = None;
    let mut in_head = false;
    let indent = |lists: usize, quote: usize| MARGIN + lists as f32 * 18.0 + quote as f32 * 14.0;
    let run = |t: &str, st: &Style, code: bool| -> Run {
        let size = match st.heading {
            Some(1) => 20.0,
            Some(2) => 16.0,
            Some(3) => 13.5,
            Some(4) => 12.0,
            Some(_) => BODY,
            None if code => CODE,
            None => BODY,
        };
        Run {
            text: t.to_string(),
            font: if code {
                FontKind::Mono
            } else if st.bold > 0 || st.heading.is_some() {
                FontKind::Bold
            } else {
                FontKind::Regular
            },
            italic: st.italic > 0,
            size,
            color: if !st.links.is_empty() {
                LINK
            } else if st.quote > 0 {
                MUTED
            } else {
                TEXT
            },
            link: st.links.last().cloned(),
            code,
            strike: st.strike > 0,
        }
    };
    // Text so far as a paragraph.
    macro_rules! flush {
        () => {{
            if runs.iter().any(|r| !r.text.trim().is_empty()) {
                let x = indent(lists.len(), st.quote);
                let m = marker.take();
                w.paragraph(&runs, x, W - MARGIN - x, m.as_deref(), st.quote);
                w.y -= 4.0;
            }
            runs.clear();
        }};
    }
    for event in Parser::new_ext(text, crate::export::options()) {
        if let Some((_, body)) = code.as_mut() {
            match event {
                Event::Text(t) => {
                    body.push_str(&t);
                    continue;
                }
                Event::End(TagEnd::CodeBlock) => {}
                _ => continue,
            }
        }
        if let Some((rows, _)) = table.as_mut() {
            match &event {
                Event::Start(Tag::TableHead) => in_head = true,
                Event::End(TagEnd::TableHead) => {
                    in_head = false;
                }
                Event::Start(Tag::TableRow) => rows.push(Vec::new()),
                Event::Start(Tag::TableCell) => {
                    if rows.is_empty() {
                        rows.push(Vec::new());
                    }
                    rows.last_mut().unwrap().push(Vec::new());
                }
                Event::Text(t) | Event::Code(t) => {
                    let mut s = Style {
                        bold: st.bold + usize::from(in_head),
                        italic: st.italic,
                        ..Default::default()
                    };
                    s.links = st.links.clone();
                    let r = run(t, &s, matches!(event, Event::Code(_)));
                    if let Some(cell) = rows.last_mut().and_then(|r| r.last_mut()) {
                        cell.push(r);
                    }
                }
                Event::Start(Tag::Strong) => st.bold += 1,
                Event::End(TagEnd::Strong) => st.bold -= 1,
                Event::Start(Tag::Emphasis) => st.italic += 1,
                Event::End(TagEnd::Emphasis) => st.italic -= 1,
                Event::End(TagEnd::Table) => {
                    let (rows, _) = table.take().unwrap();
                    draw_table(w, &rows, indent(lists.len(), st.quote), width);
                }
                _ => {}
            }
            if !matches!(event, Event::End(TagEnd::TableHead)) {
                // Rows started inside the head count as head rows.
            }
            continue;
        }
        match event {
            Event::Start(Tag::Paragraph) => {}
            Event::End(TagEnd::Paragraph) => {
                flush!();
                w.y -= 4.0;
            }
            Event::Start(Tag::Heading { level, .. }) => {
                flush!();
                let l = level as u8;
                w.y -= if l <= 2 { 12.0 } else { 8.0 };
                st.heading = Some(l);
            }
            Event::End(TagEnd::Heading(level)) => {
                flush!();
                st.heading = None;
                if (level as u8) <= 2 {
                    w.room(4.0);
                    let y = w.y + 1.0;
                    w.rect(MARGIN, y, width, 0.7, RULE);
                }
                w.y -= 6.0;
            }
            Event::Start(Tag::BlockQuote(_)) => {
                flush!();
                st.quote += 1;
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                flush!();
                st.quote -= 1;
                w.y -= 4.0;
            }
            Event::Start(Tag::List(first)) => {
                flush!();
                lists.push(first);
            }
            Event::End(TagEnd::List(_)) => {
                flush!();
                lists.pop();
                if lists.is_empty() {
                    w.y -= 4.0;
                }
            }
            Event::Start(Tag::Item) => {
                flush!();
                marker = Some(match lists.last_mut() {
                    Some(Some(n)) => {
                        let m = format!("{n}.");
                        *n += 1;
                        m
                    }
                    _ => "•".into(),
                });
            }
            Event::End(TagEnd::Item) => flush!(),
            Event::TaskListMarker(done) => {
                marker = Some(if done { "☑".into() } else { "☐".into() });
                // Inter may lack the boxes: plain brackets then.
                if w.fonts[0].glyph('☐') == 0 {
                    marker = Some(if done { "[x]".into() } else { "[ ]".into() });
                }
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                flush!();
                let lang = match kind {
                    CodeBlockKind::Fenced(l) => {
                        l.split([' ', ',']).next().unwrap_or("").to_string()
                    }
                    CodeBlockKind::Indented => String::new(),
                };
                code = Some((lang, String::new()));
            }
            Event::End(TagEnd::CodeBlock) => {
                let (lang, body) = code.take().unwrap_or_default();
                let x = indent(lists.len(), st.quote);
                let svg = if crate::math::NAMES.contains(&lang.as_str()) {
                    crate::math::render(&body, &oxide_workbench::language::DiagramColors::page())
                        .ok()
                } else {
                    oxide_workbench::language::render_diagram(&lang, &body).and_then(Result::ok)
                };
                match svg.and_then(|s| svg_picture(&s)) {
                    Some(p) => w.picture(p, x, W - MARGIN - x, true),
                    None => draw_code(w, &body, x, W - MARGIN - x),
                }
                w.y -= 6.0;
            }
            Event::DisplayMath(t) => {
                flush!();
                let x = indent(lists.len(), st.quote);
                match crate::math::render(&t, &oxide_workbench::language::DiagramColors::page())
                    .ok()
                    .and_then(|s| svg_picture(&s))
                {
                    Some(p) => w.picture(p, x, W - MARGIN - x, true),
                    None => draw_code(w, &t, x, W - MARGIN - x),
                }
            }
            Event::Start(Tag::Image { dest_url, .. }) => {
                flush!();
                let x = indent(lists.len(), st.quote);
                match crate::export::local_image(dir, &dest_url).and_then(|p| picture_of(&p)) {
                    Some(p) => w.picture(p, x, W - MARGIN - x, false),
                    None => runs.push(run(&format!("[{dest_url}]"), &st, false)),
                }
                // Its alt text is the events up to its end: dropped.
                st.links.push(String::new());
            }
            Event::End(TagEnd::Image) => {
                st.links.pop();
                runs.retain(|r| r.link.as_deref() != Some(""));
            }
            Event::Start(Tag::Table(_)) => {
                flush!();
                table = Some((Vec::new(), 0));
            }
            Event::Start(Tag::Strong) => st.bold += 1,
            Event::End(TagEnd::Strong) => st.bold -= 1,
            Event::Start(Tag::Emphasis) => st.italic += 1,
            Event::End(TagEnd::Emphasis) => st.italic -= 1,
            Event::Start(Tag::Strikethrough) => st.strike += 1,
            Event::End(TagEnd::Strikethrough) => st.strike -= 1,
            Event::Start(Tag::Link { dest_url, .. }) => st.links.push(dest_url.to_string()),
            Event::End(TagEnd::Link) => {
                st.links.pop();
            }
            Event::Text(t) => runs.push(run(&t, &st, false)),
            Event::Code(t) | Event::InlineMath(t) => runs.push(run(&t, &st, true)),
            Event::SoftBreak => runs.push(run(" ", &st, false)),
            Event::HardBreak => runs.push(run("\n", &st, false)),
            Event::Rule => {
                flush!();
                w.room(12.0);
                w.y -= 6.0;
                let y = w.y;
                w.rect(MARGIN, y, width, 0.8, RULE);
                w.y -= 8.0;
            }
            Event::FootnoteReference(name) => runs.push(run(&format!("[{name}]"), &st, false)),
            Event::Start(Tag::FootnoteDefinition(name)) => {
                flush!();
                runs.push(run(&format!("[{name}] "), &st, false));
            }
            _ => {}
        }
    }
    flush!();
}

/// A code block: a grey band per line, lines broken where they're too
/// long.
fn draw_code(w: &mut Writer, body: &str, x: f32, width: f32) {
    let line_h = CODE * 1.4;
    let inner = width - 16.0;
    w.room(8.0);
    w.rect(x, w.y - 6.0, width, 6.0, CODE_BG);
    w.y -= 6.0;
    for line in body.trim_end_matches('\n').split('\n') {
        // Broken by characters at the width.
        let mut parts: Vec<String> = vec![String::new()];
        let mut used = 0.0;
        for c in line.chars() {
            let cw = w.fonts[2].width(&c.to_string(), CODE);
            if used + cw > inner && !parts.last().unwrap().is_empty() {
                parts.push(String::new());
                used = 0.0;
            }
            parts.last_mut().unwrap().push(c);
            used += cw;
        }
        for p in parts {
            w.room(line_h);
            w.rect(x, w.y - line_h, width, line_h, CODE_BG);
            let r = Run {
                text: p,
                font: FontKind::Mono,
                italic: false,
                size: CODE,
                color: TEXT,
                link: None,
                code: false,
                strike: false,
            };
            let base = w.y - CODE - 1.0;
            w.show(&r, x + 8.0, base);
            w.y -= line_h;
        }
    }
    w.room(6.0);
    w.rect(x, w.y - 6.0, width, 6.0, CODE_BG);
    w.y -= 6.0;
}

/// A table: columns sharing the width, cells wrapped, the first row bold
/// (it was the head), borders.
fn draw_table(w: &mut Writer, rows: &[Vec<Vec<Run>>], x: f32, width: f32) {
    let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    if cols == 0 {
        return;
    }
    let col_w = width / cols as f32;
    w.y -= 4.0;
    for row in rows {
        // Each cell laid out on a scratch writer to know its height.
        let heights: Vec<f32> = row
            .iter()
            .map(|cell| {
                let words: String = cell.iter().map(|r| r.text.as_str()).collect();
                let size = cell.first().map_or(BODY, |r| r.size);
                let tw = w.fonts[0].width(&words, size);
                let lines = (tw / (col_w - 12.0)).ceil().max(1.0);
                lines * size * LEAD + 8.0
            })
            .collect();
        let h = heights.iter().cloned().fold(BODY * LEAD + 8.0, f32::max);
        w.room(h);
        let top = w.y;
        for (i, cell) in row.iter().enumerate() {
            let cx = x + i as f32 * col_w;
            // Borders.
            w.rect(cx, top - h, col_w, 0.6, RULE);
            w.rect(cx, top, col_w, 0.6, RULE);
            w.rect(cx, top - h, 0.6, h, RULE);
            w.rect(cx + col_w, top - h, 0.6, h, RULE);
            w.y = top - 4.0;
            if !cell.is_empty() {
                w.paragraph(cell, cx + 6.0, col_w - 12.0, None, 0);
            }
        }
        w.y = top - h;
    }
    w.y -= 8.0;
}

/// The PDF's objects: catalog, pages, fonts (embedded, their widths and
/// text for copying), pictures, links.
fn write(w: Writer, title: &str) -> Vec<u8> {
    let mut pdf = Pdf::new();
    let mut next = 1;
    let mut id = || {
        let r = Ref::new(next);
        next += 1;
        r
    };
    let catalog = id();
    let tree = id();
    let info = id();
    pdf.catalog(catalog).pages(tree);
    pdf.document_info(info)
        .title(pdf_writer::TextStr(title))
        .producer(pdf_writer::TextStr("OxIDE"));
    // Fonts.
    let mut font_ids = Vec::new();
    for (i, f) in w.fonts.iter().enumerate() {
        let (t0, cid, desc, file, cmap) = (id(), id(), id(), id(), id());
        font_ids.push(t0);
        let name = Name(match i {
            0 => b"Inter-Regular".as_slice(),
            1 => b"Inter-Bold".as_slice(),
            _ => b"Monospace".as_slice(),
        });
        pdf.type0_font(t0)
            .base_font(name)
            .encoding_predefined(Name(b"Identity-H"))
            .descendant_font(cid)
            .to_unicode(cmap);
        let info = SystemInfo {
            registry: Str(b"Adobe"),
            ordering: Str(b"Identity"),
            supplement: 0,
        };
        let mut c = pdf.cid_font(cid);
        c.subtype(CidFontType::Type2)
            .base_font(name)
            .system_info(info)
            .font_descriptor(desc)
            .default_width(0.0)
            .cid_to_gid_map_predefined(Name(b"Identity"));
        {
            let mut widths = c.widths();
            for g in f.used.keys() {
                widths.consecutive(*g, [f.advance(*g, 1000.0)]);
            }
        }
        c.finish();
        let s = 1000.0 / f32::from(f.face.units_per_em());
        let bb = f.face.global_bounding_box();
        pdf.font_descriptor(desc)
            .name(name)
            .flags(FontFlags::NON_SYMBOLIC)
            .bbox(Rect::new(
                f32::from(bb.x_min) * s,
                f32::from(bb.y_min) * s,
                f32::from(bb.x_max) * s,
                f32::from(bb.y_max) * s,
            ))
            .italic_angle(0.0)
            .ascent(f32::from(f.face.ascender()) * s)
            .descent(f32::from(f.face.descender()) * s)
            .cap_height(f32::from(f.face.capital_height().unwrap_or(700)) * s)
            .stem_v(80.0)
            .font_file2(file);
        let packed = deflate(f.data);
        pdf.stream(file, &packed).filter(Filter::FlateDecode);
        let mut cm = UnicodeCmap::new(Name(b"Custom"), info);
        for (g, c) in &f.used {
            cm.pair(*g, *c);
        }
        let cm = cm.finish();
        pdf.cmap(cmap, &cm);
    }
    // Pictures.
    let mut picture_ids = Vec::new();
    for p in &w.pictures {
        let (img, mask) = (id(), id());
        picture_ids.push(img);
        let mut rgb = Vec::with_capacity(p.rgba.len() / 4 * 3);
        let mut alpha = Vec::with_capacity(p.rgba.len() / 4);
        for px in p.rgba.chunks(4) {
            rgb.extend_from_slice(&px[..3]);
            alpha.push(px[3]);
        }
        let rgb = deflate(&rgb);
        let alpha = deflate(&alpha);
        let mut x = pdf.image_xobject(img, &rgb);
        x.filter(Filter::FlateDecode);
        x.width(p.w as i32)
            .height(p.h as i32)
            .bits_per_component(8)
            .s_mask(mask);
        x.color_space().device_rgb();
        x.finish();
        let mut m = pdf.image_xobject(mask, &alpha);
        m.filter(Filter::FlateDecode);
        m.width(p.w as i32).height(p.h as i32).bits_per_component(8);
        m.color_space().device_gray();
        m.finish();
    }
    // Pages.
    let mut page_ids = Vec::new();
    for (content, links, pics) in w.pages {
        let (page, body) = (id(), id());
        page_ids.push(page);
        let annots: Vec<Ref> = links
            .iter()
            .map(|(rect, url)| {
                let a = id();
                let mut an = pdf.annotation(a);
                an.subtype(AnnotationType::Link)
                    .rect(*rect)
                    .border(0.0, 0.0, 0.0, None);
                an.action()
                    .action_type(ActionType::Uri)
                    .uri(Str(url.as_bytes()));
                an.finish();
                a
            })
            .collect();
        let data = deflate(&content.finish());
        pdf.stream(body, &data).filter(Filter::FlateDecode);
        let mut p = pdf.page(page);
        p.media_box(Rect::new(0.0, 0.0, W, H))
            .parent(tree)
            .contents(body);
        if !annots.is_empty() {
            p.annotations(annots);
        }
        let mut res = p.resources();
        {
            let mut fonts = res.fonts();
            for (i, f) in font_ids.iter().enumerate() {
                fonts.pair(Name(format!("F{i}").as_bytes()), *f);
            }
        }
        if !pics.is_empty() {
            let mut xo = res.x_objects();
            for i in pics {
                xo.pair(Name(format!("Im{i}").as_bytes()), picture_ids[i]);
            }
        }
        res.finish();
        p.finish();
    }
    let count = page_ids.len() as i32;
    pdf.pages(tree).kids(page_ids).count(count);
    pdf.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documents_become_pdfs() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("oxide-md-pdf-{stamp}"));
        std::fs::create_dir_all(&dir).unwrap();
        image::RgbaImage::from_pixel(40, 20, image::Rgba([200, 30, 30, 255]))
            .save(dir.join("red.png"))
            .unwrap();
        let mut md = String::from(
            "# Report\n\nSome **bold**, *italic*, `code` and a [link](https://example.com).\n\n![red](red.png)\n\n- one\n- two\n  1. a\n\n> quoted\n\n```rust\nfn main() {}\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n---\n\n$$\nx^2\n$$\n",
        );
        // Long enough for a second page.
        for i in 0..80 {
            md.push_str(&format!("\nParagraph {i} with words enough to wrap across the width of the page, again and again.\n"));
        }
        let pdf = to_pdf(&md, &dir, "Report").unwrap();
        // To look at it: `OXIDE_TEST_PDF_OUT=file`.
        if let Some(out) = std::env::var_os("OXIDE_TEST_PDF_OUT") {
            std::fs::write(out, &pdf).unwrap();
        }
        let s = String::from_utf8_lossy(&pdf);
        assert!(s.starts_with("%PDF-"));
        assert!(s.contains("/Type /Page"));
        assert!(
            s.matches("/Type /Page\n").count() + s.matches("/Type /Page ").count() >= 2
                || s.contains("/Count 2")
                || s.contains("/Count 3"),
            "pages"
        );
        assert!(s.contains("/URI (https://example.com)"));
        assert!(s.contains("/Subtype /Image"));
        assert!(s.contains("/FontFile2"));
        assert!(s.contains("/ToUnicode"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
