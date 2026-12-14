//! OxIDE's documentation (D-431): the pages the Documentation window shows
//! and coding agents read, from one source.
//!
//! - **Pages** are Markdown with a little front matter (`id`, `title`,
//!   `group`, `order`, `summary`). The platform's are in `pages/`, written
//!   without naming a language or tool; languages and profiles contribute
//!   their own (`LanguageContributions::docs`, `profile::Contributions::docs`);
//!   the app adds the plugin guide; [`reference`] generates the rest from
//!   the live registries (actions and keys, settings, languages, run
//!   configuration types), so they can't go stale.
//! - **Keys are never typed:** a page says `{{action:ide.gotoClass}}` (the
//!   action's title and keys) or `{{keys:ide.gotoClass}}` (its keys), and
//!   [`Docs::build`] fills them in from the keymap in effect, the user's
//!   own shortcuts included. `{{oxide}}` is the path of the running
//!   `oxide` binary (for the agents page's setup command).
//! - **Search** is by section (a page's `##` headings): every word asked
//!   must appear, titles and headings weigh most. The window's filter and
//!   the agents' `docs_search` share it.
//! - **Agents** read it through the IDE's own MCP server
//!   (`agent_tools`: `docs_list`, `docs_search`, `docs_read`) and through
//!   `oxide mcp`, a stdio server for agents outside the IDE, which serves
//!   the set the IDE last [`export`]ed.

pub mod code;
pub mod reference;
pub mod screenshot;
mod shots;
pub mod window;

pub use screenshot::Screenshot;

pub use window::DocsWindow;

use std::collections::HashMap;
use std::path::Path;

use oxide_ui::kit::{Action, ActionRegistry, Keymap};
use serde_json::{Value, json};

/// The groups, in the sidebar's order. A page in another group goes after
/// them.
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

/// A page of the documentation.
#[derive(Clone, Debug, PartialEq)]
pub struct DocPage {
    /// Stable, for links (`doc:id`) and agents (`docs_read`).
    pub id: String,
    pub title: String,
    /// One of [`GROUPS`].
    pub group: String,
    /// Sorts pages within the set (then by title).
    pub order: i32,
    /// One plain sentence: what the page covers.
    pub summary: String,
    /// Markdown, without the title (its sections are `##`).
    pub body: String,
    /// A file's name whose icon is the page's in the sidebar (front
    /// matter `icon: main.rs`): a language's page shows its files' icon
    /// without the platform naming it (D-469).
    pub icon: Option<String>,
    /// The screenshots its body names (`screenshot:NAME`, D-1045).
    pub screenshots: Vec<Screenshot>,
}

impl DocPage {
    pub fn new(
        id: impl Into<String>,
        group: impl Into<String>,
        order: i32,
        title: impl Into<String>,
        summary: impl Into<String>,
        body: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            group: group.into(),
            order,
            summary: summary.into(),
            body: body.into(),
            icon: None,
            screenshots: Vec::new(),
        }
    }

    /// With the screenshots of `all` that are this page's (D-1045): a
    /// crate's pages take theirs from its own list.
    pub fn with_screenshots(mut self, all: &[Screenshot]) -> Self {
        self.screenshots
            .extend(all.iter().filter(|s| s.page == self.id).copied());
        self
    }

    /// A page from Markdown with front matter:
    ///
    /// ```text
    /// ---
    /// id: editor
    /// title: The editor
    /// group: Editing
    /// order: 20
    /// summary: Typing, selecting and changing code.
    /// ---
    /// The body…
    /// ```
    pub fn parse(source: &str) -> Result<Self, String> {
        let source = source.trim_start_matches('\u{feff}');
        let rest = source
            .strip_prefix("---")
            .ok_or("no front matter (`---` first)")?;
        let (head, body) = rest
            .split_once("\n---")
            .ok_or("front matter isn't closed (`---`)")?;
        let mut fields: HashMap<&str, &str> = HashMap::new();
        for line in head.lines() {
            if let Some((k, v)) = line.split_once(':') {
                fields.insert(k.trim(), v.trim());
            }
        }
        let field = |k: &str| {
            fields
                .get(k)
                .map(|v| v.to_string())
                .ok_or_else(|| format!("no `{k}` in its front matter"))
        };
        let id = field("id")?;
        let body = body.split_once('\n').map_or("", |(_, b)| b);
        Ok(Self {
            title: field("title")?,
            group: field("group")?,
            order: field("order")?
                .parse()
                .map_err(|_| format!("{id}: `order` isn't a number"))?,
            summary: field("summary").unwrap_or_default(),
            body: body.trim().to_string(),
            icon: fields.get("icon").map(|v| v.to_string()),
            screenshots: Vec::new(),
            id,
        })
    }

    /// The page as an agent reads it: its title, summary and body.
    pub fn markdown(&self) -> String {
        format!(
            "# {}\n\n_{} ▸ {} (`{}`)_\n\n{}\n\n{}\n",
            self.title, self.group, self.title, self.id, self.summary, self.body
        )
    }
}

/// [`DocPage::parse`] for pages built in: a mistake in one is a bug, so it
/// panics with the page's name.
pub fn page(name: &str, source: &str) -> DocPage {
    DocPage::parse(source).unwrap_or_else(|e| panic!("docs page {name}: {e}"))
}

macro_rules! platform_pages {
    ($($name:literal),* $(,)?) => {
        /// The platform's own pages (`docs/pages/*.md`).
        pub fn platform_pages() -> Vec<DocPage> {
            vec![$(page($name, include_str!(concat!("pages/", $name, ".md")))
                .with_screenshots(shots::SCREENSHOTS)),*]
        }
    };
}

platform_pages![
    "welcome",
    "getting-started",
    "agents-and-docs",
    "project-security",
    "editor",
    "completion",
    "live-templates",
    "code-actions",
    "find-replace",
    "voice-input",
    "local-history",
    "copyright",
    "file-previews",
    "search-everywhere",
    "navigation",
    "diagrams",
    "tool-windows",
    "project-view",
    "scopes",
    "terminal",
    "problems",
    "inspections",
    "spelling",
    "git",
    "run-configurations",
    "tests",
    "debugger",
    "coverage",
    "live-preview",
    "external-tools",
    "coding-agents",
    "mcp-server",
    "mobile-devices",
    "settings",
    "appearance",
    "keymap",
    "accessibility",
    "languages-and-profiles",
];

/// The whole documentation: the platform's pages, `contributed` ones
/// (languages', profiles', agents', plugins', and references the app
/// makes), and the references made here from `actions` and `settings`;
/// placeholders filled from `actions`.
pub fn assemble(
    contributed: Vec<DocPage>,
    actions: &ActionTable,
    settings: &[crate::settings::SettingDef],
) -> Docs {
    assemble_with(contributed, actions, settings, exe())
}

/// [`assemble`] with `exe` for `{{oxide}}` (`oxide docs export`: the
/// installed app's, not this binary's).
pub fn assemble_with(
    contributed: Vec<DocPage>,
    actions: &ActionTable,
    settings: &[crate::settings::SettingDef],
    exe: String,
) -> Docs {
    let mut pages = platform_pages();
    pages.extend(contributed);
    pages.push(reference::actions(actions));
    pages.push(reference::settings(settings));
    pages.push(reference::mcp_tools(&crate::agent_tools::every_tool()));
    Docs::build(pages, &Context { actions, exe })
}

/// The running `oxide`'s path, for agents' setup (`{{oxide}}`).
pub fn exe() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|p| std::fs::canonicalize(&p).ok().or(Some(p)))
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "oxide".into())
}

// ── Keys ───────────────────────────────────────────────────────────────

/// Every action's title and keys (as macOS writes them), to fill in pages'
/// `{{action:…}}` and `{{keys:…}}` and to list them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ActionTable {
    /// By id: the title and the keystrokes bound to it.
    pub actions: HashMap<String, (String, Vec<String>)>,
}

impl ActionTable {
    pub fn new(keymap: &Keymap, registry: &ActionRegistry) -> Self {
        let mut actions = HashMap::new();
        for e in &registry.entries {
            let keys = keymap
                .shortcuts_for(&e.action)
                .iter()
                .map(|k| k.display_mac())
                .collect();
            actions
                .entry(e.action.as_str().to_string())
                .or_insert_with(|| (e.title.to_string(), keys));
        }
        Self { actions }
    }

    /// Actions not registered in this window (another profile's): their
    /// titles and default keys.
    pub fn add_missing(&mut self, actions: &[(Action, String, Option<String>)]) {
        for (a, title, keys) in actions {
            self.actions
                .entry(a.as_str().to_string())
                .or_insert_with(|| {
                    let keys = keys
                        .as_deref()
                        .and_then(oxide_ui::kit::Keystroke::parse)
                        .map(|k| vec![k.display_mac()])
                        .unwrap_or_default();
                    (title.clone(), keys)
                });
        }
    }

    pub fn get(&self, id: &str) -> Option<&(String, Vec<String>)> {
        self.actions.get(id)
    }

    /// `` `⌘O` `` (or `` `⌘O` or `⌃N` ``), or "no shortcut".
    pub fn keys(&self, id: &str) -> Option<String> {
        let (_, keys) = self.actions.get(id)?;
        Some(if keys.is_empty() {
            "no shortcut".to_string()
        } else {
            keys.iter()
                .map(|k| format!("`{k}`"))
                .collect::<Vec<_>>()
                .join(" or ")
        })
    }

    /// **Title** (`⌘O`), or **Title** alone without keys.
    pub fn action(&self, id: &str) -> Option<String> {
        let (title, keys) = self.actions.get(id)?;
        Some(if keys.is_empty() {
            format!("**{title}**")
        } else {
            format!("**{title}** ({})", self.keys(id)?)
        })
    }
}

/// What a page's placeholders are filled from.
pub struct Context<'a> {
    pub actions: &'a ActionTable,
    /// The running `oxide` binary, for `{{oxide}}`.
    pub exe: String,
}

/// `body` with its placeholders filled in. Ids not known are left as code
/// (`` `ide.foo` ``) and pushed to `unknown`.
pub fn resolve(body: &str, cx: &Context, unknown: &mut Vec<String>) -> String {
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            out.push_str(&rest[start..]);
            return out;
        };
        let inner = after[..end].trim();
        let filled = match inner.split_once(':') {
            // `{{=name}}`: braces as written (a request file's variables,
            // D-801), no placeholder.
            _ if inner.starts_with('=') => Some(format!("{{{{{}}}}}", &inner[1..])),
            Some(("action", id)) => cx.actions.action(id.trim()),
            Some(("keys", id)) => cx.actions.keys(id.trim()),
            None if inner == "oxide" => Some(cx.exe.clone()),
            _ => None,
        };
        match filled {
            Some(f) => out.push_str(&f),
            None => {
                let id = inner.split_once(':').map_or(inner, |(_, id)| id.trim());
                unknown.push(inner.to_string());
                out.push('`');
                out.push_str(id);
                out.push('`');
            }
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    out
}

// ── The set ────────────────────────────────────────────────────────────

/// A page's section: its heading (the page's title for what's before the
/// first `##`), the heading's level and anchor, and its Markdown.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub heading: String,
    pub level: u8,
    pub anchor: String,
    pub text: String,
    /// The headings it's under, outermost first (a settings page's place
    /// in the tree): searched as its own heading's context (D-1047).
    pub parents: Vec<String>,
}

/// The documentation: every page, in order, with its placeholders filled.
#[derive(Clone, Debug, Default)]
pub struct Docs {
    pub pages: Vec<DocPage>,
    /// Each page's sections, and their words for search.
    sections: Vec<Vec<(Section, Words)>>,
    /// Each page's title and summary words.
    heads: Vec<Words>,
    /// Placeholders that named no action (a page's mistake).
    pub unknown: Vec<(String, String)>,
}

impl Docs {
    /// The set from pages as written: placeholders filled from `cx`,
    /// sorted by group and order. A later page with an id already used
    /// replaces the earlier (a plugin's page over a built-in one).
    pub fn build(pages: Vec<DocPage>, cx: &Context) -> Self {
        let mut unknown = Vec::new();
        let mut by_id: Vec<DocPage> = Vec::new();
        for mut p in pages {
            let mut missing = Vec::new();
            p.body = resolve(&p.body, cx, &mut missing);
            unknown.extend(missing.into_iter().map(|m| (p.id.clone(), m)));
            match by_id.iter_mut().find(|q| q.id == p.id) {
                Some(q) => *q = p,
                None => by_id.push(p),
            }
        }
        Self::from_resolved(by_id, unknown)
    }

    /// The set from pages already filled in (an export read back).
    pub fn from_resolved(mut pages: Vec<DocPage>, unknown: Vec<(String, String)>) -> Self {
        let group = |g: &str| GROUPS.iter().position(|x| *x == g).unwrap_or(GROUPS.len());
        pages.sort_by(|a, b| {
            group(&a.group)
                .cmp(&group(&b.group))
                .then(a.order.cmp(&b.order))
                .then(a.title.cmp(&b.title))
        });
        let sections = pages
            .iter()
            .map(|p| {
                sections_of(p)
                    .into_iter()
                    .map(|s| {
                        let w = Words::of(&format!("{} {}", s.heading, s.text));
                        (s, w)
                    })
                    .collect()
            })
            .collect();
        let heads = pages
            .iter()
            .map(|p| Words::of(&format!("{} {}", p.title, p.summary)))
            .collect();
        Self {
            pages,
            sections,
            heads,
            unknown,
        }
    }

    /// Every page's screenshots (D-1045).
    pub fn screenshots(&self) -> Vec<Screenshot> {
        self.pages
            .iter()
            .flat_map(|p| p.screenshots.iter().copied())
            .collect()
    }

    pub fn find(&self, id: &str) -> Option<usize> {
        self.pages.iter().position(|p| p.id == id)
    }

    pub fn sections(&self, page: usize) -> impl Iterator<Item = &Section> {
        self.sections
            .get(page)
            .into_iter()
            .flatten()
            .map(|(s, _)| s)
    }

    /// The groups that have pages, in order, each with its pages.
    pub fn groups(&self) -> Vec<(&str, Vec<usize>)> {
        let mut out: Vec<(&str, Vec<usize>)> = Vec::new();
        for (i, p) in self.pages.iter().enumerate() {
            match out.last_mut() {
                Some((g, v)) if *g == p.group => v.push(i),
                _ => out.push((&p.group, vec![i])),
            }
        }
        out
    }

    /// The sections that answer `query`, best first, at most `limit`.
    /// Every word asked must be in the section (or its page's title and
    /// summary); a title or heading that has it counts most.
    pub fn search(&self, query: &str, limit: usize) -> Vec<Hit> {
        // The pages are written in American English: `colour` finds
        // `color` when the UI respells (D-1063).
        let query = oxide_ui::i18n::as_written(query);
        let terms: Vec<String> = words(&query)
            .filter(|w| !STOP.contains(&w.as_str()))
            .collect();
        if terms.is_empty() {
            return Vec::new();
        }
        let mut hits = Vec::new();
        for (p, secs) in self.sections.iter().enumerate() {
            let head = &self.heads[p];
            for (s, (sec, body)) in secs.iter().enumerate() {
                let heading = Words::of(&sec.heading);
                let parents = Words::of(&sec.parents.join(" "));
                let mut score = 0.0;
                let mut all = true;
                for t in &terms {
                    let (h, ph, b) = (
                        heading.has(t),
                        head.has(t).max(parents.has(t)),
                        body.count(t),
                    );
                    if h + ph + b == 0.0 {
                        all = false;
                        break;
                    }
                    score += 5.0 * h + 3.0 * ph + b.min(4.0);
                }
                if !all {
                    continue;
                }
                // The intro of a page whose title matches beats its
                // sections that merely mention the words.
                if s == 0 {
                    score += 0.5;
                }
                hits.push(Hit {
                    page: p,
                    section: s,
                    score,
                    snippet: snippet(&sec.text, &terms),
                });
            }
        }
        hits.sort_by(|a, b| b.score.total_cmp(&a.score));
        hits.truncate(limit);
        hits
    }

    /// The pages that answer `query` (the window's filter), in order.
    pub fn matching_pages(&self, query: &str) -> Vec<usize> {
        let mut pages: Vec<usize> = self
            .search(query, usize::MAX)
            .iter()
            .map(|h| h.page)
            .collect();
        pages.sort_unstable();
        pages.dedup();
        pages
    }

    // ── For agents ─────────────────────────────────────────────────────

    /// Every page by group: id, title and summary (`docs_list`).
    pub fn index_markdown(&self) -> String {
        let mut out = String::from(
            "# OxIDE documentation\n\nRead a page with `docs_read` and its id; \
             find a section with `docs_search`.\n",
        );
        for (group, pages) in self.groups() {
            out += &format!("\n## {group}\n\n");
            for i in pages {
                let p = &self.pages[i];
                out += &format!("- `{}`: **{}**. {}\n", p.id, p.title, p.summary);
            }
        }
        out
    }

    /// A page, or one of its sections (by heading or anchor), as Markdown
    /// (`docs_read`); with the page's sections listed when it's long.
    pub fn read_markdown(&self, id: &str, section: Option<&str>) -> Result<String, String> {
        let (id, anchor) = match id.split_once('#') {
            Some((i, a)) => (i, Some(a)),
            None => (id, None),
        };
        let section = section.filter(|s| !s.is_empty()).or(anchor);
        let Some(i) = self.find(id.trim_start_matches("doc:")) else {
            return Err(format!(
                "No page `{id}`. `docs_list` gives every page's id, `docs_search` finds one."
            ));
        };
        let page = &self.pages[i];
        match section {
            None => Ok(page.markdown()),
            Some(want) => {
                let slug = slug(want);
                let found = self
                    .sections(i)
                    .find(|s| s.anchor == slug || s.heading.eq_ignore_ascii_case(want));
                match found {
                    Some(s) => Ok(format!("# {} ▸ {}\n\n{}\n", page.title, s.heading, s.text)),
                    None => Err(format!(
                        "`{id}` has no section `{want}`. Its sections: {}.",
                        self.sections(i)
                            .skip(1)
                            .map(|s| format!("`{}`", s.anchor))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )),
                }
            }
        }
    }

    /// Search results as Markdown (`docs_search`).
    /// The id (`page` or `page#section`) of the best match for `query`
    /// (S21: contextual help).
    pub fn best(&self, query: &str) -> Option<String> {
        let h = self.search(query, 1).into_iter().next()?;
        let p = &self.pages[h.page];
        Some(if h.section == 0 {
            p.id.clone()
        } else {
            format!("{}#{}", p.id, self.sections[h.page][h.section].0.anchor)
        })
    }

    pub fn search_markdown(&self, query: &str, limit: usize) -> String {
        let hits = self.search(query, limit);
        if hits.is_empty() {
            return format!(
                "Nothing in the documentation matches “{query}”. Try fewer or other words, \
                 or `docs_list` for every page."
            );
        }
        let mut out = format!("Sections matching “{query}”, best first:\n");
        for (n, h) in hits.iter().enumerate() {
            let p = &self.pages[h.page];
            let s = &self.sections[h.page][h.section].0;
            let (title, at) = if h.section == 0 {
                (p.title.clone(), p.id.clone())
            } else {
                (
                    format!("{} ▸ {}", p.title, s.heading),
                    format!("{}#{}", p.id, s.anchor),
                )
            };
            out += &format!("\n{}. **{title}** (`{at}`)\n   {}\n", n + 1, h.snippet);
        }
        out += "\nRead one with `docs_read` and its id (`page` or `page#section`).";
        out
    }

    // ── Export ─────────────────────────────────────────────────────────

    pub fn to_json(&self) -> Value {
        json!({
            "version": 1,
            "pages": self.pages.iter().map(|p| json!({
                "id": p.id,
                "title": p.title,
                "group": p.group,
                "order": p.order,
                "summary": p.summary,
                "body": p.body,
                "icon": p.icon,
                // Their pictures, written beside the export (D-1045).
                "screenshots": p.screenshots.iter().map(|s| {
                    let (w, h) = s.pixels().unwrap_or((0, 0));
                    // A video too (D-1064): `NAME.light.mp4` and `.dark.mp4`
                    // beside the pictures, which are its posters.
                    json!({ "name": s.name, "width": w, "height": h, "scale": screenshot::SCALE, "video": s.video.is_some() })
                }).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        if v["version"] != 1 {
            return None;
        }
        let s = |p: &Value, k: &str| p[k].as_str().map(str::to_string);
        let pages = v["pages"]
            .as_array()?
            .iter()
            .map(|p| {
                Some(DocPage {
                    id: s(p, "id")?,
                    title: s(p, "title")?,
                    group: s(p, "group")?,
                    order: p["order"].as_i64()? as i32,
                    summary: s(p, "summary").unwrap_or_default(),
                    body: s(p, "body")?,
                    icon: s(p, "icon"),
                    // The pictures stay in the binary that has them.
                    screenshots: Vec::new(),
                })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self::from_resolved(pages, Vec::new()))
    }
}

/// Where the IDE writes the docs it shows (`<data>/docs.json`), for
/// `oxide mcp`.
pub fn export_path() -> Option<std::path::PathBuf> {
    crate::state::data_dir().map(|d| d.join("docs.json"))
}

/// Write docs (their [`Docs::to_json`]) to `path`: a temporary file, then
/// renamed, so a reader never sees half of it. Off the UI thread: it's the
/// disk.
pub fn export(json: &Value, path: &Path) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text = serde_json::to_string(json).map_err(std::io::Error::other)?;
    // Unchanged: leave it (and its time) alone.
    if std::fs::read_to_string(path).is_ok_and(|old| old == text) {
        return Ok(());
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

/// The docs the IDE last exported, if any.
pub fn import(path: &Path) -> Option<Docs> {
    let text = std::fs::read_to_string(path).ok()?;
    Docs::from_json(&serde_json::from_str(&text).ok()?)
}

/// A search result: a page's section and a line of it with the words.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub page: usize,
    pub section: usize,
    pub score: f32,
    pub snippet: String,
}

// ── Sections and words ─────────────────────────────────────────────────

/// A heading's anchor: lower case, words joined by `-`, other marks
/// dropped (`Multiple carets` → `multiple-carets`).
pub fn slug(heading: &str) -> String {
    oxide_ui::kit::widgets::doc_popup::anchor_of(heading)
}

/// The deepest heading that's a section of its own (`#####`, a settings
/// page four deep in the reference, D-1047).
pub const SECTION_DEPTH: usize = 5;

/// A page cut at its `##` to `#####` headings (outside code blocks), each
/// with its anchor (unique in the page: a repeated heading's gets `-1`,
/// `-2`…, as GitHub's) and the headings it's under.
pub fn sections_of(page: &DocPage) -> Vec<Section> {
    let mut out = vec![Section {
        heading: page.title.clone(),
        level: 1,
        anchor: String::new(),
        text: String::new(),
        parents: Vec::new(),
    }];
    let mut fence = false;
    let mut anchors = Anchors::default();
    // The headings above the current one, by level.
    let mut above: Vec<(usize, String)> = Vec::new();
    for line in page.body.lines() {
        let t = line.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            fence = !fence;
        }
        let level = t.bytes().take_while(|b| *b == b'#').count();
        if !fence && (2..=SECTION_DEPTH).contains(&level) && t.as_bytes().get(level) == Some(&b' ')
        {
            let heading = t[level..].trim().to_string();
            above.retain(|(l, _)| *l < level);
            out.push(Section {
                anchor: anchors.next(&slug(&heading)),
                parents: above.iter().map(|(_, h)| h.clone()).collect(),
                level: level as u8,
                heading: heading.clone(),
                text: String::new(),
            });
            above.push((level, heading));
            continue;
        }
        let s = out.last_mut().expect("the intro");
        s.text.push_str(line);
        s.text.push('\n');
    }
    for s in &mut out {
        s.text = s.text.trim().to_string();
    }
    // An empty intro (a page that starts with a heading) is still the
    // page's own entry; empty sections are dropped, unless sections under
    // them follow (a settings group with only pages inside).
    let keep: Vec<bool> = (0..out.len())
        .map(|i| {
            i == 0
                || !out[i].text.is_empty()
                || out.get(i + 1).is_some_and(|n| n.level > out[i].level)
        })
        .collect();
    let mut keep = keep.into_iter();
    out.retain(|_| keep.next().unwrap_or(false));
    out
}

/// Anchors made unique in a page as GitHub makes them: a heading's anchor
/// the first time, then `-1`, `-2`… (`rust`, `rust-1`).
#[derive(Default)]
pub struct Anchors(HashMap<String, usize>);

impl Anchors {
    pub fn next(&mut self, anchor: &str) -> String {
        let n = self.0.entry(anchor.to_string()).or_insert(0);
        let out = if *n == 0 {
            anchor.to_string()
        } else {
            format!("{anchor}-{n}")
        };
        *n += 1;
        out
    }
}

/// Words too common to search by.
const STOP: &[&str] = &[
    "a", "an", "and", "are", "can", "do", "does", "for", "how", "i", "in", "is", "it", "of", "on",
    "or", "the", "to", "what", "where", "with", "you", "my", "me",
];

/// The lower-case words of `text` (letters and digits).
fn words(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
}

/// A text's words and how often each comes, for search.
#[derive(Clone, Debug, Default)]
struct Words(HashMap<String, u32>);

impl Words {
    fn of(text: &str) -> Self {
        let mut m = HashMap::new();
        for w in words(text) {
            *m.entry(w).or_insert(0) += 1;
        }
        Self(m)
    }

    /// How well `term` is here: whole words count fully, a word it begins
    /// (3 letters or more: `config` in `configuration`) or its plural
    /// half.
    fn count(&self, term: &str) -> f32 {
        let mut n = 0.0;
        for (w, c) in &self.0 {
            let c = *c as f32;
            if w == term {
                n += c;
            } else if (term.len() >= 3 && w.starts_with(term))
                || (term.len() > 3 && term.ends_with('s') && *w == term[..term.len() - 1])
            {
                n += 0.5 * c;
            }
        }
        n
    }

    fn has(&self, term: &str) -> f32 {
        self.count(term).min(1.0)
    }
}

/// The line of `text` with the most of `terms`, without Markdown marks,
/// cut to about 200 characters around the first.
fn snippet(text: &str, terms: &[String]) -> String {
    let plain = |l: &str| {
        l.trim()
            .trim_start_matches(['#', '-', '*', '>', '|', ' '])
            .replace(['*', '`', '|'], "")
    };
    // A rare word counts for more: in a table of every action, the row
    // with "rename" beats the header with "shortcut".
    let all = Words::of(text);
    let weight: Vec<f32> = terms.iter().map(|t| 1.0 / all.count(t).max(1.0)).collect();
    let best = text
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with("```"))
        .map(|l| {
            let w = Words::of(l);
            let score: f32 = terms.iter().zip(&weight).map(|(t, k)| w.has(t) * k).sum();
            (score, l)
        })
        .fold(None::<(f32, &str)>, |best, (s, l)| match best {
            Some((b, _)) if b >= s => best,
            _ => Some((s, l)),
        })
        .map(|(_, l)| plain(l))
        .unwrap_or_default();
    // Links: their text only.
    let best = strip_links(&best);
    const MAX: usize = 200;
    if best.chars().count() <= MAX {
        return best;
    }
    let lower = best.to_lowercase();
    let at = terms
        .iter()
        .filter_map(|t| lower.find(t.as_str()))
        .min()
        .unwrap_or(0);
    let chars: Vec<char> = best.chars().collect();
    let at = best[..at.min(best.len())].chars().count();
    let start = at.saturating_sub(60);
    let end = (start + MAX).min(chars.len());
    let mut s: String = chars[start..end].iter().collect();
    if start > 0 {
        s.insert(0, '…');
    }
    if end < chars.len() {
        s.push('…');
    }
    s
}

/// `[text](url)` → `text`.
fn strip_links(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(open) = rest.find('[') {
        let Some(close) = rest[open..].find("](") else {
            break;
        };
        let Some(end) = rest[open + close..].find(')') else {
            break;
        };
        out.push_str(&rest[..open]);
        out.push_str(&rest[open + 1..open + close]);
        rest = &rest[open + close + end + 1..];
    }
    out.push_str(rest);
    out
}

/// An action's id, for `Action`s made from page links (`action:ide.foo`).
pub fn action_link(url: &str) -> Option<Action> {
    url.strip_prefix("action:")
        .map(|id| Action(id.to_string().into()))
}

#[cfg(test)]
mod tests;
