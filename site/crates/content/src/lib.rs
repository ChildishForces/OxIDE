//! The site's content: OxIDE's documentation, and the current release
//! ([`release`]).
//!
//! The pages come from `content/docs.json`, which `oxide docs export` writes
//! (`npm run content`): the same set the IDE's Documentation window shows on
//! a fresh install, with every `{{action:…}}` already filled in with its
//! default keys. Here each page's Markdown becomes HTML once, the first time
//! it's asked for:
//!
//! - headings get the anchors the IDE gives them (lower case, words joined by
//!   `-`, other marks dropped), so `doc:page#section` links land where they do
//!   in the IDE;
//! - `doc:` links become the site's `/docs/…` URLs;
//! - fenced code is highlighted (classes, coloured by the site's CSS);
//! - text drawings the site has a picture for become that picture
//!   ([`figures`]);
//! - raw HTML is shown as text: the pages are Markdown only.

pub mod figures;
pub mod release;

/// The shapes pages are given (`src/content_types.rs`, which ossido also
/// reads for their TypeScript types).
#[path = "../../../src/content_types.rs"]
pub mod types;
pub use types::{DocGroup, DocHeading, DocLink, Release, SearchEntry};

use std::collections::HashMap;
use std::sync::LazyLock;

use pulldown_cmark::{CodeBlockKind, CowStr, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use serde::Deserialize;

/// The export, as `oxide docs export` writes it.
pub const SOURCE: &str = include_str!("../../../content/docs.json");

/// The groups, in the IDE's sidebar order (`oxide_workbench::docs::GROUPS`).
/// A group not listed goes after them.
pub const GROUPS: &[&str] = &[
    "Start",
    "Editing",
    "Navigation",
    "Tool windows",
    "Version control",
    "Run and debug",
    "Agents",
    "Languages",
    "Customizing",
    "Plugins",
    "Reference",
];

/// Pages the home page shows as OxIDE's highlights, with their own titles
/// and summaries.
/// (Coding agents, live previews and plugins have their own place on the
/// home page, in what sets OxIDE apart.)
pub const HIGHLIGHTS: &[&str] = &[
    "editor",
    "search-everywhere",
    "code-actions",
    "completion",
    "git",
    "debugger",
    "run-configurations",
    "tests",
    "terminal",
];

/// Language pages that aren't one language's (or are about another page's).
const NOT_A_LANGUAGE: &[&str] = &["languages-and-profiles", "rust-live-templates"];

/// When each page last changed (`npm run content`: the last OxIDE commit
/// that touched its source; `_exported` for pages made from the registries).
pub const MODIFIED: &str = include_str!("../../../content/modified.json");

/// Where the docs live on the site.
pub const BASE: &str = "/docs";

#[derive(Deserialize)]
struct Export {
    version: u32,
    pages: Vec<RawPage>,
    /// Each code class's look in the light and the dark theme (OxIDE's
    /// colours, D-1046 in its log).
    #[serde(default)]
    code_styles: serde_json::Map<String, serde_json::Value>,
    /// Plain code's colour in either theme (the editor's text).
    #[serde(default)]
    code_text: serde_json::Value,
}

/// A code block as OxIDE's grammar reads it: each line's tokens, (text,
/// class).
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct CodeTokens {
    pub lang: String,
    pub lines: Vec<Vec<(String, Option<String>)>>,
}

#[derive(Deserialize)]
struct RawPage {
    id: String,
    title: String,
    group: String,
    order: i32,
    summary: String,
    body: String,
    /// The pictures its body names (`screenshot:NAME`), written beside
    /// the export as `NAME.light.png` and `NAME.dark.png`.
    #[serde(default)]
    screenshots: Vec<Shot>,
    /// Its fenced code blocks in order, coloured by OxIDE (`None`: no
    /// grammar, shown plain).
    #[serde(default)]
    code: Vec<Option<CodeTokens>>,
}

/// A screenshot a page shows: its name and its pixels' size, made at
/// `scale` (2: shown at half that size).
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Shot {
    pub name: String,
    pub width: u32,
    pub height: u32,
    #[serde(default = "two")]
    pub scale: f32,
    /// A video too (OxIDE's D-1064): `NAME.light.mp4` and `NAME.dark.mp4`
    /// beside the pictures, which are its posters.
    #[serde(default)]
    pub video: bool,
}

fn two() -> f32 {
    2.0
}

/// Where the screenshots are on the site (`npm run content` puts them in
/// `public/screenshots/docs`).
pub const SHOTS: &str = "/screenshots/docs";

/// A page's image target that names a screenshot.
const SHOT_SCHEME: &str = "screenshot:";

/// A page, rendered.
#[derive(Clone, Debug)]
pub struct Page {
    pub id: String,
    pub title: String,
    pub group: String,
    pub order: i32,
    pub summary: String,
    /// The Markdown as exported.
    pub markdown: String,
    pub html: String,
    /// Its `##` and `###` headings.
    pub toc: Vec<DocHeading>,
    /// Pages and sections it links to (`doc:` links), as written.
    pub links: Vec<String>,
    /// Its screenshots, and the ones its body names.
    pub screenshots: Vec<Shot>,
    pub shown: Vec<String>,
    /// The day it last changed, `YYYY-MM-DD`.
    pub modified: String,
}

/// Every page, in the sidebar's order.
pub struct Docs {
    pub pages: Vec<Page>,
    by_id: HashMap<String, usize>,
    code_styles: serde_json::Map<String, serde_json::Value>,
    code_text: serde_json::Value,
}

static DOCS: LazyLock<Docs> =
    LazyLock::new(|| Docs::parse(SOURCE).unwrap_or_else(|e| panic!("content/docs.json: {e}")));

/// The site's docs.
pub fn docs() -> &'static Docs {
    &DOCS
}

impl Docs {
    pub fn parse(json: &str) -> Result<Self, String> {
        let mut export: Export = serde_json::from_str(json).map_err(|e| e.to_string())?;
        if export.version != 1 {
            return Err(format!(
                "export version {} (this site reads 1)",
                export.version
            ));
        }
        let rank = |g: &str| GROUPS.iter().position(|x| *x == g).unwrap_or(GROUPS.len());
        let mut raw = std::mem::take(&mut export.pages);
        // Stable: within a group, the export's order (by order, then title).
        raw.sort_by_key(|p| rank(&p.group));
        let modified: HashMap<String, String> =
            serde_json::from_str(MODIFIED).map_err(|e| format!("content/modified.json: {e}"))?;
        let exported = modified.get("_exported").cloned().unwrap_or_default();
        let pages: Vec<Page> = raw
            .into_iter()
            .map(|p| {
                let date = modified.get(&p.id).unwrap_or(&exported).clone();
                render_page(p, date)
            })
            .collect();
        let by_id = pages
            .iter()
            .enumerate()
            .map(|(i, p)| (p.id.clone(), i))
            .collect();
        Ok(Self {
            pages,
            by_id,
            code_styles: export.code_styles,
            code_text: export.code_text,
        })
    }

    pub fn get(&self, id: &str) -> Option<&Page> {
        self.by_id.get(id).map(|&i| &self.pages[i])
    }

    /// The pages before and after `id`, in reading order.
    pub fn neighbours(&self, id: &str) -> (Option<&Page>, Option<&Page>) {
        let Some(&i) = self.by_id.get(id) else {
            return (None, None);
        };
        (
            i.checked_sub(1).map(|j| &self.pages[j]),
            self.pages.get(i + 1),
        )
    }

    pub fn nav(&self) -> Vec<DocGroup> {
        let mut out: Vec<DocGroup> = Vec::new();
        for p in &self.pages {
            if out.last().is_none_or(|g| g.title != p.group) {
                out.push(DocGroup {
                    title: p.group.clone(),
                    pages: Vec::new(),
                });
            }
            out.last_mut().expect("pushed").pages.push(link(p));
        }
        out
    }

    /// [`HIGHLIGHTS`]' pages.
    pub fn highlights(&self) -> Vec<DocLink> {
        HIGHLIGHTS
            .iter()
            .filter_map(|id| self.get(id))
            .map(link)
            .collect()
    }

    /// The pages of the Languages group that are about a language or its
    /// tools.
    pub fn languages(&self) -> Vec<DocLink> {
        self.pages
            .iter()
            .filter(|p| p.group == "Languages" && !NOT_A_LANGUAGE.contains(&p.id.as_str()))
            .map(link)
            .collect()
    }

    /// The code's colours as CSS (`src/styles/code.css`): each class's look
    /// in the light theme, then in the dark one, and plain code's colour.
    pub fn code_css(&self) -> String {
        let mut out = String::from(
            "/* OxIDE's code colours, light and dark (made by `npm run content`\n   from the export: don't edit). */\n\n",
        );
        let rule = |look: &serde_json::Value| {
            let color = look["color"].as_str().unwrap_or("inherit");
            let weight = if look["bold"] == true {
                "600"
            } else {
                "inherit"
            };
            let style = if look["italic"] == true {
                "italic"
            } else {
                "normal"
            };
            let mut deco = Vec::new();
            if look["underline"] == true {
                deco.push("underline");
            }
            if look["strikethrough"] == true {
                deco.push("line-through");
            }
            let deco = if deco.is_empty() {
                "none".to_string()
            } else {
                deco.join(" ")
            };
            format!(
                "color: {color}; font-weight: {weight}; font-style: {style}; text-decoration: {deco};"
            )
        };
        for (theme, scope) in [
            ("light", ".docs pre.code"),
            ("dark", "html[data-docs-theme='dark'] .docs pre.code"),
        ] {
            if let Some(c) = self.code_text[theme].as_str() {
                out += &format!("{scope} {{\n  color: {c};\n}}\n\n");
            }
            let mut classes: Vec<_> = self.code_styles.iter().collect();
            classes.sort_by_key(|(k, _)| k[1..].parse::<u32>().unwrap_or(0));
            for (class, looks) in classes {
                out += &format!("{scope} .{class} {{\n  {}\n}}\n", rule(&looks[theme]));
            }
            out.push('\n');
        }
        out
    }

    /// Every section of every page, for the search box.
    pub fn search_index(&self) -> Vec<SearchEntry> {
        let mut out = Vec::new();
        for p in &self.pages {
            for (heading, anchor, text) in sections(&p.title, &p.markdown) {
                let href = if anchor.is_empty() {
                    format!("{BASE}/{}", p.id)
                } else {
                    format!("{BASE}/{}#{anchor}", p.id)
                };
                let text = if anchor.is_empty() && text.trim().is_empty() {
                    p.summary.clone()
                } else {
                    plain(&text)
                };
                out.push(SearchEntry {
                    href,
                    page: p.title.clone(),
                    heading,
                    text,
                });
            }
        }
        out
    }
}

fn link(p: &Page) -> DocLink {
    DocLink {
        id: p.id.clone(),
        title: p.title.clone(),
        summary: p.summary.clone(),
    }
}

/// A heading's anchor, as the IDE makes it (`doc_popup::anchor_of`): lower
/// case, words joined by `-`, other marks dropped (`Multiple carets` →
/// `multiple-carets`).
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

/// An anchor made unique in its page, as OxIDE makes them (and GitHub): the
/// heading's own the first time, then `-1`, `-2`…
pub fn unique_anchor(seen: &mut HashMap<String, usize>, anchor: &str) -> String {
    let n = seen.entry(anchor.to_string()).or_insert(0);
    let out = if *n == 0 {
        anchor.to_string()
    } else {
        format!("{anchor}-{n}")
    };
    *n += 1;
    out
}

/// A `doc:` link's URL on the site (`doc:git#branches` → `/docs/git#branches`).
pub fn doc_href(target: &str) -> Option<String> {
    let rest = target.strip_prefix("doc:")?;
    Some(match rest.split_once('#') {
        Some((id, section)) => format!("{BASE}/{id}#{section}"),
        None => format!("{BASE}/{rest}"),
    })
}

fn options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS
}

fn render_page(p: RawPage, modified: String) -> Page {
    let (html, toc, links) = render_with(&p.body, &p.screenshots, &p.code);
    let shown = shot_names(&p.body);
    Page {
        id: p.id,
        title: p.title,
        group: p.group,
        order: p.order,
        summary: p.summary,
        markdown: p.body,
        html,
        toc,
        links,
        modified,
        screenshots: p.screenshots,
        shown,
    }
}

/// Every `screenshot:` a page's Markdown names, in order.
pub fn shot_names(markdown: &str) -> Vec<String> {
    Parser::new_ext(markdown, options())
        .filter_map(|e| match e {
            Event::Start(Tag::Image { dest_url, .. }) => {
                dest_url.strip_prefix(SHOT_SCHEME).map(str::to_string)
            }
            _ => None,
        })
        .collect()
}

/// A screenshot as the page shows it: the light and the dark picture, the
/// docs' theme showing one (`.shot-light`, `.shot-dark`), at their logical
/// size so the page doesn't move as they load. A shot with a video has it
/// over its picture (`.film`), unseen until it has a frame to show: silent
/// and looping, not loaded until the page plays it (`DocBody` plays the
/// theme's one while it's in view, and leaves it paused with its controls
/// for less motion).
fn shot_html(shot: Option<&Shot>, name: &str, alt: &str) -> String {
    let size = shot.map_or(String::new(), |s| {
        let scale = s.scale.max(1.0);
        format!(
            " width=\"{}\" height=\"{}\"",
            (s.width as f32 / scale).round(),
            (s.height as f32 / scale).round()
        )
    });
    let (name, alt) = (escape(name), escape(alt));
    if shot.is_some_and(|s| s.video) {
        let film = |theme: &str| {
            format!(
                "<span class=\"film shot-{theme}\">\
                 <img src=\"{SHOTS}/{name}.{theme}.png\" alt=\"\"{size} loading=\"lazy\" decoding=\"async\">\
                 <video src=\"{SHOTS}/{name}.{theme}.mp4\" aria-label=\"{alt}\" muted loop playsinline preload=\"none\"></video>\
                 </span>"
            )
        };
        return format!(
            "<span class=\"shot\">{}{}</span>",
            film("light"),
            film("dark")
        );
    }
    format!(
        "<span class=\"shot\">\
         <img class=\"shot-light\" src=\"{SHOTS}/{name}.light.png\" alt=\"{alt}\"{size} loading=\"lazy\" decoding=\"async\">\
         <img class=\"shot-dark\" src=\"{SHOTS}/{name}.dark.png\" alt=\"{alt}\"{size} loading=\"lazy\" decoding=\"async\">\
         </span>"
    )
}

/// A page's Markdown as HTML, its headings, and the `doc:` links in it.
pub fn render(markdown: &str) -> (String, Vec<DocHeading>, Vec<String>) {
    render_with(markdown, &[], &[])
}

/// [`render`], with the page's screenshots (their sizes).
pub fn render_with(
    markdown: &str,
    shots: &[Shot],
    code: &[Option<CodeTokens>],
) -> (String, Vec<DocHeading>, Vec<String>) {
    // Which fenced block this is, to find its tokens.
    let mut fenced = 0;
    // Headings' anchors so far: a repeated one counts up, as OxIDE's.
    let mut anchors: HashMap<String, usize> = HashMap::new();
    let events: Vec<Event> = Parser::new_ext(markdown, options()).collect();
    let mut out: Vec<Event> = Vec::with_capacity(events.len());
    let mut toc = Vec::new();
    let mut links = Vec::new();
    let mut i = 0;
    while i < events.len() {
        match &events[i] {
            // A heading: its anchor from its text, and a link to itself.
            Event::Start(Tag::Heading {
                level,
                classes,
                attrs,
                ..
            }) => {
                let end = events[i..]
                    .iter()
                    .position(|e| matches!(e, Event::End(TagEnd::Heading(_))))
                    .map_or(events.len(), |n| i + n);
                let inner = &events[i + 1..end];
                let text: String = inner
                    .iter()
                    .filter_map(|e| match e {
                        Event::Text(t) | Event::Code(t) => Some(t.as_ref()),
                        _ => None,
                    })
                    .collect();
                let anchor = unique_anchor(&mut anchors, &anchor_of(&text));
                let n = heading_number(*level);
                if (2..=4).contains(&n) {
                    toc.push(DocHeading {
                        level: n,
                        text: text.clone(),
                        anchor: anchor.clone(),
                    });
                }
                out.push(Event::Start(Tag::Heading {
                    level: *level,
                    id: Some(CowStr::from(anchor.clone())),
                    classes: classes.clone(),
                    attrs: attrs.clone(),
                }));
                out.extend(inner.iter().cloned().map(no_html).map(|e| match e {
                    Event::Code(t) => match shortcut_html(&t) {
                        Some(html) => Event::InlineHtml(CowStr::from(html)),
                        None => Event::Code(t),
                    },
                    e => e,
                }));
                out.push(Event::Html(CowStr::from(format!(
                    "<a class=\"anchor\" href=\"#{anchor}\" aria-label=\"Link to this section\">#</a>"
                ))));
                out.push(Event::End(TagEnd::Heading(*level)));
                i = end + 1;
                continue;
            }
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                title,
                id,
            }) => {
                let dest = if let Some(href) = doc_href(dest_url) {
                    links.push(dest_url.to_string());
                    CowStr::from(href)
                } else {
                    dest_url.clone()
                };
                out.push(Event::Start(Tag::Link {
                    link_type: *link_type,
                    dest_url: dest,
                    title: title.clone(),
                    id: id.clone(),
                }));
            }
            // A screenshot: both themes' pictures, its alt text from the
            // image's text.
            Event::Start(Tag::Image { dest_url, .. }) if dest_url.starts_with(SHOT_SCHEME) => {
                let name = dest_url[SHOT_SCHEME.len()..].to_string();
                let end = events[i..]
                    .iter()
                    .position(|e| matches!(e, Event::End(TagEnd::Image)))
                    .map_or(events.len(), |n| i + n);
                let alt: String = events[i + 1..end]
                    .iter()
                    .filter_map(|e| match e {
                        Event::Text(t) | Event::Code(t) => Some(t.as_ref()),
                        _ => None,
                    })
                    .collect();
                let shot = shots.iter().find(|s| s.name == name);
                out.push(Event::InlineHtml(CowStr::from(shot_html(
                    shot, &name, &alt,
                ))));
                i = end + 1;
                continue;
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                let (lang, tokens) = match kind {
                    CodeBlockKind::Fenced(info) => {
                        let tokens = code.get(fenced).cloned().flatten();
                        fenced += 1;
                        (
                            info.split_whitespace().next().unwrap_or("").to_string(),
                            tokens,
                        )
                    }
                    CodeBlockKind::Indented => (String::new(), None),
                };
                let end = events[i..]
                    .iter()
                    .position(|e| matches!(e, Event::End(TagEnd::CodeBlock)))
                    .map_or(events.len(), |n| i + n);
                let code: String = events[i + 1..end]
                    .iter()
                    .filter_map(|e| match e {
                        Event::Text(t) => Some(t.as_ref()),
                        _ => None,
                    })
                    .collect();
                if let Some(html) = figures::figure_html(&lang, &code) {
                    out.push(Event::Html(CowStr::from(html)));
                    i = end + 1;
                    continue;
                }
                out.push(Event::Html(CowStr::from(code_html(
                    &code,
                    &lang,
                    tokens.as_ref(),
                ))));
                i = end + 1;
                continue;
            }
            Event::Code(text) => match shortcut_html(text) {
                Some(html) => out.push(Event::InlineHtml(CowStr::from(html))),
                None => out.push(Event::Code(text.clone())),
            },
            e => out.push(no_html(e.clone())),
        }
        i += 1;
    }
    let mut html = String::with_capacity(markdown.len() * 3 / 2);
    pulldown_cmark::html::push_html(&mut html, out.into_iter());
    // Wide tables scroll on their own rather than the page.
    let html = html
        .replace("<table>", "<div class=\"table\"><table>")
        .replace("</table>", "</table></div>");
    (html, toc, links)
}

/// Modifiers as the Mac writes them, in the order key caps show them (Cmd
/// first, as RustRover's documentation does), with their names.
const MODIFIERS: &[(char, &str)] = &[('⌘', "Cmd"), ('⌃', "Ctrl"), ('⌥', "Option"), ('⇧', "Shift")];

/// Keys written as a glyph, and their names.
const NAMED_KEYS: &[(&str, &str)] = &[
    ("↩", "Enter"),
    ("⏎", "Enter"),
    ("⇥", "Tab"),
    ("⌫", "Backspace"),
    ("⌦", "Delete"),
    ("⎋", "Escape"),
    ("⇞", "Page Up"),
    ("⇟", "Page Down"),
    ("↖", "Home"),
    ("↘", "End"),
];

/// A key (after its modifiers): one character, an F key, an arrow or a named
/// key.
fn is_key(key: &str) -> bool {
    let mut chars = key.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => !c.is_whitespace(),
        _ => {
            key == "Space"
                || key == "Tab"
                || key == "Esc"
                || key.strip_prefix('F').is_some_and(|n| {
                    !n.is_empty() && n.len() <= 2 && n.bytes().all(|b| b.is_ascii_digit())
                })
        }
    }
}

/// A keyboard shortcut as the IDE writes them (`⇧⌘A`, `F7`, `⌥⇧6, F` for two
/// strokes) as key caps, or `None` if `text` isn't one. A stroke needs a
/// modifier unless its key is an F key or a glyph of [`NAMED_KEYS`] or an arrow,
/// so code that happens to be one letter stays code.
pub fn shortcut_html(text: &str) -> Option<String> {
    // A modifier pressed twice (`⇧⇧`, Search Everywhere's): two caps.
    let mut chars = text.chars();
    if let (Some(a), Some(b), None) = (chars.next(), chars.next(), chars.next())
        && a == b
        && let Some((m, name)) = MODIFIERS.iter().find(|(m, _)| *m == a)
    {
        let cap = format!(
            "<kbd class=\"key\"><span class=\"key-glyph\" aria-hidden=\"true\">{m}</span>{name}</kbd>"
        );
        return Some(format!(
            "<span class=\"shortcut\" title=\"{}\">{cap}{cap}</span>",
            escape(text)
        ));
    }
    let strokes: Vec<&str> = text.split(", ").collect();
    if strokes.is_empty() || strokes.len() > 2 {
        return None;
    }
    let mut parts = Vec::new();
    for (n, stroke) in strokes.iter().enumerate() {
        let key = stroke.trim_start_matches(|c| MODIFIERS.iter().any(|(m, _)| *m == c));
        let mods: Vec<char> = stroke[..stroke.len() - key.len()].chars().collect();
        if !is_key(key) {
            return None;
        }
        let glyph_key = NAMED_KEYS.iter().any(|(g, _)| *g == key) || "↑↓←→".contains(key);
        let f_key = key.starts_with('F') && key.len() > 1;
        // Only the first stroke has to look like a shortcut by itself: the
        // second of two (`, F`) is often a plain key.
        if n == 0 && mods.is_empty() && !glyph_key && !f_key {
            return None;
        }
        let mut caps = String::new();
        for (m, name) in MODIFIERS {
            if mods.contains(m) {
                caps.push_str(&format!(
                    "<kbd class=\"key\"><span class=\"key-glyph\" aria-hidden=\"true\">{m}</span>{name}</kbd>"
                ));
            }
        }
        match NAMED_KEYS.iter().find(|(g, _)| *g == key) {
            Some((g, name)) => caps.push_str(&format!(
                "<kbd class=\"key\"><span class=\"key-glyph\" aria-hidden=\"true\">{g}</span>{name}</kbd>"
            )),
            None => caps.push_str(&format!("<kbd class=\"key\">{}</kbd>", escape(key))),
        }
        parts.push(caps);
    }
    Some(format!(
        "<span class=\"shortcut\" title=\"{}\">{}</span>",
        escape(text),
        parts.join("<span class=\"then\">,</span>")
    ))
}

/// Raw HTML in a page is shown as written: the pages are Markdown only.
fn no_html(e: Event) -> Event {
    match e {
        Event::Html(t) | Event::InlineHtml(t) => Event::Text(t),
        e => e,
    }
}

fn heading_number(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

/// A code block as HTML: OxIDE's tokens (each a class of `code.css`) when
/// it coloured the block and they still spell its code, the code escaped
/// otherwise; a Copy button.
pub fn code_html(code: &str, lang: &str, tokens: Option<&CodeTokens>) -> String {
    let attr = if lang.is_empty() {
        String::new()
    } else {
        format!(" data-lang=\"{}\"", escape(lang))
    };
    let spelled = tokens.is_some_and(|t| {
        let text: Vec<String> = t
            .lines
            .iter()
            .map(|l| l.iter().map(|(s, _)| s.as_str()).collect())
            .collect();
        text.join("\n") == code.strip_suffix('\n').unwrap_or(code)
    });
    let body = match tokens {
        Some(t) if spelled => {
            let mut out = String::with_capacity(code.len() * 2);
            for (i, line) in t.lines.iter().enumerate() {
                if i > 0 {
                    out.push('\n');
                }
                for (text, class) in line {
                    match class {
                        Some(c) => out.push_str(&format!(
                            "<span class=\"{}\">{}</span>",
                            escape(c),
                            escape(text)
                        )),
                        None => out.push_str(&escape(text)),
                    }
                }
            }
            out.push('\n');
            out
        }
        _ => escape(code),
    };
    format!(
        "<div class=\"code-block\"><pre class=\"code\"{attr}><code>{body}</code></pre>\
         <button type=\"button\" class=\"copy\" data-copy aria-label=\"Copy code\">Copy</button></div>\n"
    )
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
    out
}

/// A page cut at its `##` and `###` headings (outside code), as the IDE's
/// search cuts it: (heading, anchor, Markdown). The first is the page's
/// opening, under its title, with no anchor.
pub fn sections(title: &str, markdown: &str) -> Vec<(String, String, String)> {
    let mut out = vec![(title.to_string(), String::new(), String::new())];
    let mut fence = false;
    let mut anchors: HashMap<String, usize> = HashMap::new();
    // The headings above the current one, by level.
    let mut above: Vec<(usize, String)> = Vec::new();
    for line in markdown.lines() {
        let t = line.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            fence = !fence;
        }
        let level = t.bytes().take_while(|b| *b == b'#').count();
        let heading =
            (!fence && (2..=5).contains(&level) && t.as_bytes().get(level) == Some(&b' '))
                .then(|| &t[level + 1..]);
        match heading {
            Some(h) => {
                let h = plain(h.trim());
                above.retain(|(l, _)| *l < level);
                // Shown with the headings it's under (a settings page's place
                // in the tree: Editor › Code Style › Rust).
                let shown = above
                    .iter()
                    .map(|(_, a)| a.as_str())
                    .chain([h.as_str()])
                    .collect::<Vec<_>>()
                    .join(" › ");
                out.push((
                    shown,
                    unique_anchor(&mut anchors, &anchor_of(&h)),
                    String::new(),
                ));
                above.push((level, h));
            }
            None => {
                let text = &mut out.last_mut().expect("first").2;
                text.push_str(line);
                text.push('\n');
            }
        }
    }
    out
}

/// Markdown's words alone: no marks, links' text without their targets, code
/// as its text.
pub fn plain(markdown: &str) -> String {
    let mut out = String::new();
    // An image's alt text isn't the page's words.
    let mut image = 0;
    for e in Parser::new_ext(markdown, options()) {
        match e {
            Event::Start(Tag::Image { .. }) => image += 1,
            Event::End(TagEnd::Image) => image -= 1,
            _ if image > 0 => {}
            Event::Text(t) | Event::Code(t) => out.push_str(&t),
            Event::SoftBreak | Event::HardBreak => out.push(' '),
            // A tight item's text runs straight into a nested list.
            Event::Start(Tag::Item | Tag::List(_)) => out.push(' '),
            Event::End(
                TagEnd::Paragraph | TagEnd::Item | TagEnd::TableCell | TagEnd::CodeBlock,
            )
            | Event::End(TagEnd::Heading(_)) => out.push(' '),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests;
