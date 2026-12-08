//! Markdown's editor commands (D-675 to D-677), as IntelliJ's Markdown
//! plugin's: the floating toolbar's styles and its keys, the Insert
//! popup's Link, Image, Table and Table of Contents, and a table's row
//! and column actions.

use std::ops::Range;

use oxide_ui::kit::Action;
use oxide_workbench::language::{
    CommandCx, CommandEdit, CommandRun, CommandsContribution, EditorCommand, FormField,
};

use crate::table::{Align, Table};

/// Hide the floating toolbar (IntelliJ's Advanced Settings ▸ Markdown).
pub const HIDE_TOOLBAR: &str = "markdown.toolbar.hide";

macro_rules! icon {
    ($file:literal) => {{
        fn f() -> oxide_render::Icon {
            use std::sync::OnceLock;
            static ICON: OnceLock<oxide_render::Icon> = OnceLock::new();
            ICON.get_or_init(|| {
                oxide_render::Icon::from_svg(include_bytes!(concat!("../icons/", $file)))
                    .expect("bundled icon is valid SVG")
            })
            .clone()
        }
        Some(f as fn() -> oxide_render::Icon)
    }};
}

/// One selection.
fn one(r: Range<usize>) -> Vec<Range<usize>> {
    vec![r]
}

fn cmd(id: &'static str, title: &'static str, run: CommandRun) -> EditorCommand {
    EditorCommand {
        action: Action::new(id),
        title,
        keys: None,
        icon: None,
        toolbar: None,
        insert: false,
        run,
        applies: None,
        menu: oxide_workbench::language::CommandMenu::None,
    }
}

pub fn contribution(extensions: Vec<&'static str>) -> CommandsContribution {
    let mut commands = vec![
        EditorCommand {
            icon: icon!("heading.svg"),
            toolbar: Some(0),
            ..cmd(
                "markdown.setHeaderLevel",
                "Set Heading Level",
                CommandRun::Choice(heading_choices, set_heading),
            )
        },
        EditorCommand {
            keys: Some("cmd+b"),
            icon: icon!("bold.svg"),
            toolbar: Some(1),
            applies: Some(styles_apply),
            menu: oxide_workbench::language::CommandMenu::None,
            ..cmd("markdown.toggleBold", "Bold", CommandRun::Edit(bold))
        },
        EditorCommand {
            keys: Some("cmd+i"),
            icon: icon!("italic.svg"),
            toolbar: Some(1),
            applies: Some(styles_apply),
            menu: oxide_workbench::language::CommandMenu::None,
            ..cmd("markdown.toggleItalic", "Italic", CommandRun::Edit(italic))
        },
        EditorCommand {
            keys: Some("cmd+shift+s"),
            icon: icon!("strikeThrough.svg"),
            toolbar: Some(1),
            applies: Some(styles_apply),
            menu: oxide_workbench::language::CommandMenu::None,
            ..cmd(
                "markdown.toggleStrikethrough",
                "Strikethrough",
                CommandRun::Edit(strike),
            )
        },
        EditorCommand {
            keys: Some("cmd+shift+c"),
            icon: icon!("codeSpan.svg"),
            toolbar: Some(1),
            applies: Some(code_apply),
            menu: oxide_workbench::language::CommandMenu::None,
            ..cmd("markdown.toggleCode", "Code", CommandRun::Edit(code))
        },
        EditorCommand {
            keys: Some("cmd+shift+u"),
            icon: icon!("link.svg"),
            toolbar: Some(1),
            insert: true,
            ..cmd("markdown.createLink", "Link", CommandRun::Edit(link))
        },
        EditorCommand {
            icon: icon!("bulletList.svg"),
            toolbar: Some(2),
            ..cmd(
                "markdown.bulletList",
                "Unordered List",
                CommandRun::Edit(bullets),
            )
        },
        EditorCommand {
            icon: icon!("numberedList.svg"),
            toolbar: Some(2),
            ..cmd(
                "markdown.numberedList",
                "Ordered List",
                CommandRun::Edit(numbers),
            )
        },
        EditorCommand {
            icon: icon!("checkmarkList.svg"),
            toolbar: Some(2),
            ..cmd(
                "markdown.checkmarkList",
                "Checkmark List",
                CommandRun::Edit(checks),
            )
        },
        EditorCommand {
            icon: icon!("imageGutter.svg"),
            insert: true,
            ..cmd(
                "markdown.insertImage",
                "Image…",
                CommandRun::Form("Insert Image", image_fields, image),
            )
        },
        EditorCommand {
            icon: icon!("table.svg"),
            insert: true,
            ..cmd(
                "markdown.insertTable",
                "Table…",
                CommandRun::Grid(insert_table),
            )
        },
        EditorCommand {
            icon: icon!("bulletList.svg"),
            insert: true,
            ..cmd(
                "markdown.generateToc",
                "Table of Contents",
                CommandRun::Edit(table_of_contents),
            )
        },
    ];
    commands.push(EditorCommand {
        action: oxide_ui::kit::actions::FILL_PARAGRAPH,
        ..cmd("", "Fill Paragraph", CommandRun::Edit(fill_paragraph))
    });
    commands.extend(table_commands());
    // File ▸ Export (S25).
    commands.extend(crate::export::commands());
    CommandsContribution {
        extensions,
        commands,
        hide_toolbar: Some(HIDE_TOOLBAR),
    }
}

// ---- Emphasis ----

/// The emphasis marker the settings ask for: `*` or `_`.
fn emphasis(cx: &CommandCx) -> char {
    if cx.settings.text(crate::keys::EMPHASIS) == "underscores" {
        '_'
    } else {
        '*'
    }
}

/// Whether bold, italic and strikethrough apply at the selection: not
/// in a link, a code span or a code block, as IntelliJ's (D-684). On a
/// link, their keys go on to the next action's (⌘B: Go to Declaration).
fn styles_apply(cx: &CommandCx) -> bool {
    !in_link_or_code(cx.text, cx.selection.clone(), true)
}

/// Whether Code applies: not in a link or a code block (in a code span
/// it takes the backticks off).
fn code_apply(cx: &CommandCx) -> bool {
    !in_link_or_code(cx.text, cx.selection.clone(), false)
}

/// Whether the selection's ends (or the caret) are in a link, a code
/// block, or (`spans`) a code span. Only the paragraph around them is
/// read, and the text above for fences.
fn in_link_or_code(text: &str, sel: Range<usize>, spans: bool) -> bool {
    use pulldown_cmark::{Event, Parser, Tag};
    let ends = if sel.is_empty() {
        vec![sel.start]
    } else {
        vec![sel.start, sel.end.saturating_sub(1).max(sel.start)]
    };
    for at in ends {
        let at = at.min(text.len());
        let line = text[..at].rfind('\n').map_or(0, |i| i + 1);
        if crate::keys::fence_open(std::iter::once(&text[..line])) {
            return true;
        }
        // The paragraph: between blank lines.
        let start = text[..line].rfind("\n\n").map_or(0, |i| i + 2);
        let end = text[at..].find("\n\n").map_or(text.len(), |i| at + i + 1);
        let part = &text[start..end];
        let rel = at - start;
        // Any reference is a link here: its definition may be elsewhere.
        let mut any_ref = |_: pulldown_cmark::BrokenLink| Some(("".into(), "".into()));
        let parser = Parser::new_with_broken_link_callback(
            part,
            crate::links::options(),
            Some(&mut any_ref),
        );
        for (ev, r) in parser.into_offset_iter() {
            let hit = r.contains(&rel);
            match ev {
                Event::Start(Tag::Link { .. } | Tag::Image { .. } | Tag::CodeBlock(_)) if hit => {
                    return true;
                }
                Event::Code(_) if hit && spans => return true,
                _ => {}
            }
        }
    }
    false
}

fn bold(cx: &CommandCx) -> Option<CommandEdit> {
    let m = emphasis(cx).to_string().repeat(2);
    Some(toggle_wrap(cx, &m))
}

fn italic(cx: &CommandCx) -> Option<CommandEdit> {
    Some(toggle_wrap(cx, &emphasis(cx).to_string()))
}

fn strike(cx: &CommandCx) -> Option<CommandEdit> {
    Some(toggle_wrap(cx, "~~"))
}

fn code(cx: &CommandCx) -> Option<CommandEdit> {
    Some(toggle_wrap(cx, "`"))
}

/// The selection (or the word at the caret) wrapped in `m`, or `m` taken
/// off it when it's already wrapped (inside the selection or just
/// outside it).
pub fn toggle_wrap(cx: &CommandCx, m: &str) -> CommandEdit {
    let t = cx.text;
    let mut r = cx.selection.clone();
    if r.is_empty() {
        r = word_at(t, r.start);
    }
    // White space at either end stays outside (`**word** `, not `**word **`).
    let inner = &t[r.clone()];
    let lead_ws = inner.len() - inner.trim_start().len();
    let trail_ws = inner.len() - inner.trim_end().len();
    if lead_ws + trail_ws < inner.len() {
        r = r.start + lead_ws..r.end - trail_ws;
    }
    let sel = &t[r.clone()];
    let n = m.len();
    let c = m.chars().next().unwrap_or('*');
    // Whether runs of the marker's character of these lengths hold `m`:
    // `*` (italic) is an odd run, `**` (bold) two or more.
    let holds = |a: usize, b: usize| {
        if m.len() == 1 && (c == '*' || c == '_') {
            a % 2 == 1 && b % 2 == 1
        } else {
            a >= n && b >= n
        }
    };
    let lead = |s: &str| s.chars().take_while(|x| *x == c).count();
    let trail = |s: &str| s.chars().rev().take_while(|x| *x == c).count();
    // `m` inside the selection: off.
    if sel.len() >= 2 * n && lead(sel) < sel.len() && holds(lead(sel), trail(sel)) {
        let inner = sel[n..sel.len() - n].to_string();
        let len = inner.len();
        return CommandEdit {
            edits: vec![(r.clone(), inner)],
            selections: one(r.start..r.start + len),
        };
    }
    // Just outside it: off.
    let (before, after) = (trail(&t[..r.start]), lead(&t[r.end..]));
    if before >= n && after >= n && holds(before, after) {
        return CommandEdit {
            edits: vec![
                (r.end..r.end + n, String::new()),
                (r.start - n..r.start, String::new()),
            ],
            selections: one(r.start - n..r.end - n),
        };
    }
    // On.
    let wrapped = format!("{m}{sel}{m}");
    let caret = if sel.is_empty() {
        r.start + n..r.start + n
    } else {
        r.start + n..r.end + n
    };
    CommandEdit {
        edits: vec![(r, wrapped)],
        selections: vec![caret],
    }
}

/// The word around byte `at` (empty between words).
fn word_at(t: &str, at: usize) -> Range<usize> {
    let is_word = |c: char| c.is_alphanumeric() || c == '_' || c == '-' || c == '\'';
    let start = t[..at]
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_word(*c))
        .last()
        .map_or(at, |(i, _)| i);
    let end = t[at..]
        .char_indices()
        .find(|(_, c)| !is_word(*c))
        .map_or(t.len(), |(i, _)| at + i);
    start..end
}

/// Create Link (D-675): the selection as the link's text, the clipboard's
/// URL as its destination (or the selection as the destination when
/// it's a URL), the caret where something's left to write.
fn link(cx: &CommandCx) -> Option<CommandEdit> {
    let r = cx.selection.clone();
    let sel = &cx.text[r.clone()];
    let is_url = |s: &str| {
        let s = s.trim();
        !s.contains(char::is_whitespace)
            && (s.starts_with("http://") || s.starts_with("https://") || s.starts_with("www."))
    };
    if !sel.is_empty() && is_url(sel) {
        let text = format!("[]({sel})");
        return Some(CommandEdit {
            edits: vec![(r.clone(), text)],
            selections: one(r.start + 1..r.start + 1),
        });
    }
    let url = cx
        .clipboard
        .as_deref()
        .filter(|c| is_url(c))
        .map(|c| c.trim().to_string())
        .unwrap_or_default();
    let text = format!("[{sel}]({url})");
    let caret = if sel.is_empty() {
        r.start + 1
    } else if url.is_empty() {
        r.start + sel.len() + 3
    } else {
        r.start + text.len()
    };
    Some(CommandEdit {
        edits: vec![(r, text)],
        selections: one(caret..caret),
    })
}

// ---- Headings ----

const LEVELS: [&str; 7] = [
    "Normal Text",
    "Heading 1",
    "Heading 2",
    "Heading 3",
    "Heading 4",
    "Heading 5",
    "Heading 6",
];

/// The lines the selection touches (bytes of each line's start, without
/// its newline end).
fn lines_of(t: &str, r: &Range<usize>) -> Vec<Range<usize>> {
    let start = t[..r.start].rfind('\n').map_or(0, |i| i + 1);
    let end = if r.end > r.start && t[..r.end].ends_with('\n') {
        r.end - 1
    } else {
        r.end
    };
    let end = t[end..].find('\n').map_or(t.len(), |i| end + i);
    let mut out = Vec::new();
    let mut a = start;
    loop {
        let b = t[a..].find('\n').map_or(t.len(), |i| a + i).min(end.max(a));
        out.push(a..b);
        if b >= end {
            break;
        }
        a = b + 1;
    }
    out
}

fn heading_choices(cx: &CommandCx) -> (Vec<&'static str>, Option<usize>) {
    let first = lines_of(cx.text, &cx.selection)[0].clone();
    let level = crate::outline::atx(&cx.text[first]).map_or(0, |(_, l)| l);
    (LEVELS.to_vec(), Some(level))
}

/// The selection's lines as headings of `level` (0: plain text).
fn set_heading(cx: &CommandCx, level: usize) -> Option<CommandEdit> {
    let mut edits = Vec::new();
    for l in lines_of(cx.text, &cx.selection) {
        let line = &cx.text[l.clone()];
        let text = match crate::outline::atx(line) {
            Some((t, _)) => t,
            None => line.trim().to_string(),
        };
        let new = if level == 0 {
            text
        } else {
            format!("{} {text}", "#".repeat(level))
        };
        if new != line {
            edits.push((l, new));
        }
    }
    Some(CommandEdit {
        edits,
        selections: Vec::new(),
    })
}

// ---- Lists ----

/// The selection's lines made a list of the kind `marker` makes for the
/// nth item, or that list's markers taken off if they all are one.
fn make_list(
    cx: &CommandCx,
    marker: fn(usize) -> String,
    is: fn(&crate::keys::Item) -> bool,
) -> CommandEdit {
    let lines: Vec<Range<usize>> = lines_of(cx.text, &cx.selection)
        .into_iter()
        .filter(|l| !cx.text[l.clone()].trim().is_empty())
        .collect();
    let all = lines
        .iter()
        .all(|l| crate::keys::item(&cx.text[l.clone()]).is_some_and(|it| is(&it)));
    let mut edits = Vec::new();
    for (n, l) in lines.iter().enumerate() {
        let line = &cx.text[l.clone()];
        let indent = line.len() - line.trim_start().len();
        let start = l.start + indent;
        let existing = crate::keys::item(line).map(|it| {
            // Bytes: markers and boxes are ASCII.
            start..l.start + it.content
        });
        if all {
            if let Some(r) = existing {
                edits.push((r, String::new()));
            }
        } else {
            let r = existing.unwrap_or(start..start);
            edits.push((r, marker(n)));
        }
    }
    CommandEdit {
        edits,
        selections: Vec::new(),
    }
}

fn bullets(cx: &CommandCx) -> Option<CommandEdit> {
    Some(make_list(
        cx,
        |_| "- ".into(),
        |it| it.number.is_none() && it.task.is_none(),
    ))
}

fn numbers(cx: &CommandCx) -> Option<CommandEdit> {
    Some(make_list(
        cx,
        |n| format!("{}. ", n + 1),
        |it| it.number.is_some(),
    ))
}

fn checks(cx: &CommandCx) -> Option<CommandEdit> {
    Some(make_list(cx, |_| "- [ ] ".into(), |it| it.task.is_some()))
}

// ---- Insert ----

/// Text inserted at the caret as a block of its own: blank lines around
/// it where there's text.
fn block_at(t: &str, at: usize, block: &str) -> (Range<usize>, String, usize) {
    let line_start = t[..at].rfind('\n').map_or(0, |i| i + 1);
    let line_end = t[at..].find('\n').map_or(t.len(), |i| at + i);
    let blank = |l: &str| l.trim().is_empty();
    let prev = t[..line_start.saturating_sub(1)].rsplit('\n').next();
    let next = t.get(line_end + 1..).and_then(|r| r.split('\n').next());
    let next_text = next.is_some_and(|l| !blank(l));
    let after = if next_text { "\n" } else { "" };
    if blank(&t[line_start..line_end]) {
        // On an empty line: there, a blank line before it if text is.
        let before = if line_start > 0 && prev.is_some_and(|l| !blank(l)) {
            "\n"
        } else {
            ""
        };
        let text = format!("{before}{block}{after}");
        (line_start..line_end, text, line_start + before.len())
    } else {
        // After the caret's line.
        let text = format!("\n\n{block}{after}");
        (line_end..line_end, text, line_end + 2)
    }
}

/// A table of `rows` rows (the header among them) and `cols` columns,
/// the caret in its first cell.
fn insert_table(cx: &CommandCx, rows: usize, cols: usize) -> Option<CommandEdit> {
    let rows = rows.max(2);
    let mut lines = vec![vec![String::new(); cols]; rows];
    lines.insert(1, vec!["---".to_string(); cols]);
    let mut t = Table {
        start_line: 0,
        text: String::new(),
        rows: lines,
        aligns: vec![Align::None; cols],
        delimiter: 1,
        indent: String::new(),
    };
    t.rebuild();
    let t = t.formatted();
    let (r, text, at) = block_at(cx.text, cx.selection.start, &t.text);
    let caret = at + char_to_byte(&t.text, t.cell_start(0, 0));
    Some(CommandEdit {
        edits: vec![(r, text)],
        selections: one(caret..caret),
    })
}

fn char_to_byte(s: &str, c: usize) -> usize {
    s.char_indices().nth(c).map_or(s.len(), |(i, _)| i)
}

fn image_fields(cx: &CommandCx) -> Vec<FormField> {
    let field = |label, value: String| FormField {
        label,
        value,
        toggle: false,
    };
    // The image at the caret, to configure (S25: its gutter icon).
    let old = crate::images::image_at(cx.text, cx.selection.clone()).unwrap_or_else(|| {
        crate::images::Image {
            alt: cx.text[cx.selection.clone()].to_string(),
            ..Default::default()
        }
    });
    vec![
        field("Path", old.path),
        field("Width", old.width),
        field("Height", old.height),
        field("Title", old.title),
        field("Alt text", old.alt),
        FormField {
            label: "Convert to HTML",
            value: old.html.to_string(),
            toggle: true,
        },
    ]
}

/// An image from the Insert Image dialog: Markdown, or `<img>` when it's
/// given a size or asked for HTML (Markdown has no size).
fn image(cx: &CommandCx, v: &[String]) -> Option<CommandEdit> {
    let get = |i: usize| v.get(i).map(|s| s.trim().to_string()).unwrap_or_default();
    let (path, width, height, title, alt) = (get(0), get(1), get(2), get(3), get(4));
    if path.is_empty() {
        return None;
    }
    let html = get(5) == "true" || !width.is_empty() || !height.is_empty();
    let text = if html {
        let mut s = format!("<img src=\"{path}\"");
        for (k, val) in [
            ("width", &width),
            ("height", &height),
            ("title", &title),
            ("alt", &alt),
        ] {
            if !val.is_empty() {
                s.push_str(&format!(" {k}=\"{}\"", val.replace('"', "&quot;")));
            }
        }
        s.push_str(" />");
        s
    } else if title.is_empty() {
        format!("![{alt}]({})", crate::links::encode(&path))
    } else {
        format!("![{alt}]({} \"{title}\")", crate::links::encode(&path))
    };
    // Replacing the image at the caret, if it's in one.
    let r = crate::images::image_at(cx.text, cx.selection.clone())
        .map_or(cx.selection.clone(), |i| i.range);
    let end = r.start + text.len();
    Some(CommandEdit {
        edits: vec![(r, text)],
        selections: one(end..end),
    })
}

const TOC_START: &str = "<!-- TOC -->";
const TOC_END: &str = "<!-- TOC -->";
/// A heading kept out of the table of contents.
pub const OMIT: &str = "<!-- omit from toc -->";

/// A table of contents (D-676): a nested list of links to the headings,
/// between `<!-- TOC -->` comments; the one there already, updated.
fn table_of_contents(cx: &CommandCx) -> Option<CommandEdit> {
    let t = cx.text;
    let doc = crate::links::parse(t);
    // An existing one: its range, to be replaced.
    let existing = t.find(TOC_START).and_then(|a| {
        let after = a + TOC_START.len();
        let b = t[after..].find(TOC_END)? + after + TOC_END.len();
        Some(a..b)
    });
    let lines: Vec<&str> = t.lines().collect();
    let omitted = |line: usize| {
        line > 0 && lines.get(line - 1).is_some_and(|l| l.trim() == OMIT)
            || lines.get(line).is_some_and(|l| l.contains(OMIT))
    };
    let min = doc.headings.iter().map(|h| h.level).min().unwrap_or(1);
    let mut list = String::new();
    for h in &doc.headings {
        let in_toc = existing.as_ref().is_some_and(|r| {
            let off = t.lines().take(h.line).map(|l| l.len() + 1).sum::<usize>();
            r.contains(&off)
        });
        if omitted(h.line) || in_toc {
            continue;
        }
        list.push_str(&format!(
            "{}- [{}](#{})\n",
            "  ".repeat(h.level - min),
            h.text,
            h.anchor
        ));
    }
    let block = format!("{TOC_START}\n{list}{TOC_END}");
    match existing {
        Some(r) => Some(CommandEdit {
            edits: vec![(r, block)],
            selections: Vec::new(),
        }),
        None => {
            let (r, text, at) = block_at(t, cx.selection.start, &block);
            let end = at + block.len();
            Some(CommandEdit {
                edits: vec![(r, text)],
                selections: one(end..end),
            })
        }
    }
}

/// Fill Paragraph (D-680): the paragraph at the caret filled to the
/// Markdown margin.
fn fill_paragraph(cx: &CommandCx) -> Option<CommandEdit> {
    let (r, s) = crate::format::fill(
        cx.text,
        cx.selection.start,
        crate::format::margin(cx.settings),
    )?;
    let end = r.start + s.len();
    Some(CommandEdit {
        edits: vec![(r, s)],
        selections: one(end..end),
    })
}

// ---- Tables ----

fn in_table(cx: &CommandCx) -> bool {
    table_at(cx).is_some()
}

/// The table at the caret: the table, its first byte, and the caret's
/// row and cell.
fn table_at(cx: &CommandCx) -> Option<(Table, usize, usize, usize)> {
    let rope = oxide_syntax::Rope::from_str(cx.text);
    let at = rope.byte_to_char(cx.selection.start);
    let line = rope.char_to_line(at);
    let t = Table::at(&rope, line)?;
    let (row, cell, _) = t.position(&rope, at)?;
    let start = rope.char_to_byte(t.start_char(&rope));
    Some((t, start, row, cell))
}

/// The table changed by `f` (given its row and cell), lined up, and the
/// caret in cell (row, cell) `f` returns.
fn table_edit(
    cx: &CommandCx,
    f: impl Fn(&mut Table, usize, usize) -> Option<(usize, usize)>,
) -> Option<CommandEdit> {
    let (mut t, start, row, cell) = table_at(cx)?;
    let old_len = t.text.len();
    let (r, c) = f(&mut t, row, cell)?;
    t.rebuild();
    let fmt = t.formatted();
    let caret = start
        + char_to_byte(
            &fmt.text,
            fmt.cell_start(r, c.min(fmt.columns().saturating_sub(1))),
        );
    Some(CommandEdit {
        edits: vec![(start..start + old_len, fmt.text)],
        selections: one(caret..caret),
    })
}

fn data_row(t: &Table, row: usize) -> bool {
    row != t.delimiter && row > 0
}

fn row_above(cx: &CommandCx) -> Option<CommandEdit> {
    table_edit(cx, |t, row, cell| {
        let at = if row <= t.delimiter {
            t.delimiter + 1
        } else {
            row
        };
        let n = t.columns();
        t.rows.insert(at, vec![String::new(); n]);
        let _ = cell;
        Some((at, 0))
    })
}

fn row_below(cx: &CommandCx) -> Option<CommandEdit> {
    table_edit(cx, |t, row, _| {
        let at = if row < t.delimiter {
            t.delimiter + 1
        } else {
            row + 1
        };
        let n = t.columns();
        t.rows.insert(at, vec![String::new(); n]);
        Some((at, 0))
    })
}

fn remove_row(cx: &CommandCx) -> Option<CommandEdit> {
    table_edit(cx, |t, row, cell| {
        if !data_row(t, row) {
            return None;
        }
        t.rows.remove(row);
        Some((
            (row)
                .min(t.rows.len() - 1)
                .max(t.delimiter + 1)
                .min(t.rows.len() - 1),
            cell,
        ))
    })
}

fn swap_rows(cx: &CommandCx, down: bool) -> Option<CommandEdit> {
    table_edit(cx, |t, row, cell| {
        if !data_row(t, row) {
            return None;
        }
        let other = if down { row + 1 } else { row - 1 };
        if !data_row(t, other) || other >= t.rows.len() {
            return None;
        }
        t.rows.swap(row, other);
        Some((other, cell))
    })
}

fn row_up(cx: &CommandCx) -> Option<CommandEdit> {
    swap_rows(cx, false)
}

fn row_down(cx: &CommandCx) -> Option<CommandEdit> {
    swap_rows(cx, true)
}

fn insert_column(cx: &CommandCx, right: bool) -> Option<CommandEdit> {
    table_edit(cx, |t, row, cell| {
        let n = t.columns();
        let at = if right { (cell + 1).min(n) } else { cell };
        for (r, cells) in t.rows.iter_mut().enumerate() {
            cells.resize(n, String::new());
            let v = if r == t.delimiter {
                "---".to_string()
            } else {
                String::new()
            };
            cells.insert(at, v);
        }
        t.aligns.resize(n, Align::None);
        t.aligns.insert(at, Align::None);
        Some((row, at))
    })
}

fn column_left(cx: &CommandCx) -> Option<CommandEdit> {
    insert_column(cx, false)
}

fn column_right(cx: &CommandCx) -> Option<CommandEdit> {
    insert_column(cx, true)
}

fn remove_column(cx: &CommandCx) -> Option<CommandEdit> {
    table_edit(cx, |t, row, cell| {
        let n = t.columns();
        if n <= 1 {
            return None;
        }
        for cells in t.rows.iter_mut() {
            cells.resize(n, String::new());
            cells.remove(cell);
        }
        t.aligns.resize(n, Align::None);
        t.aligns.remove(cell);
        Some((row, cell.min(n - 2)))
    })
}

fn swap_columns(cx: &CommandCx, right: bool) -> Option<CommandEdit> {
    table_edit(cx, |t, row, cell| {
        let n = t.columns();
        let other = if right {
            cell + 1
        } else {
            cell.checked_sub(1)?
        };
        if other >= n {
            return None;
        }
        for cells in t.rows.iter_mut() {
            cells.resize(n, String::new());
            cells.swap(cell, other);
        }
        t.aligns.resize(n, Align::None);
        t.aligns.swap(cell, other);
        Some((row, other))
    })
}

fn move_column_left(cx: &CommandCx) -> Option<CommandEdit> {
    swap_columns(cx, false)
}

fn move_column_right(cx: &CommandCx) -> Option<CommandEdit> {
    swap_columns(cx, true)
}

fn align(cx: &CommandCx, a: Align) -> Option<CommandEdit> {
    table_edit(cx, |t, row, cell| {
        let n = t.columns();
        t.aligns.resize(n, Align::None);
        t.aligns[cell] = if t.aligns[cell] == a { Align::None } else { a };
        let d = t.delimiter;
        let spec = match t.aligns[cell] {
            Align::Left => ":--",
            Align::Center => ":-:",
            Align::Right => "--:",
            Align::None => "---",
        };
        t.rows[d].resize(n, String::new());
        t.rows[d][cell] = spec.into();
        Some((row, cell))
    })
}

fn align_left(cx: &CommandCx) -> Option<CommandEdit> {
    align(cx, Align::Left)
}

fn align_center(cx: &CommandCx) -> Option<CommandEdit> {
    align(cx, Align::Center)
}

fn align_right(cx: &CommandCx) -> Option<CommandEdit> {
    align(cx, Align::Right)
}

/// The table lined up (IntelliJ's format-table quick fix).
fn reformat_table(cx: &CommandCx) -> Option<CommandEdit> {
    let (t, start, row, cell) = table_at(cx)?;
    let fmt = t.formatted();
    if fmt.text == t.text {
        return None;
    }
    let caret = start + char_to_byte(&fmt.text, fmt.cell_start(row, cell));
    Some(CommandEdit {
        edits: vec![(start..start + t.text.len(), fmt.text)],
        selections: one(caret..caret),
    })
}

/// Select Row: the caret's row's cells.
fn select_row(cx: &CommandCx) -> Option<CommandEdit> {
    let (t, start, row, _) = table_at(cx)?;
    let line_start: usize = t.text.split('\n').take(row).map(|l| l.len() + 1).sum();
    let line = t.text.split('\n').nth(row)?;
    let a = start + line_start;
    Some(CommandEdit {
        edits: Vec::new(),
        selections: one(a..a + line.len()),
    })
}

/// Select Column Cells: a selection in each of the column's cells (not
/// the delimiter's).
fn select_column(cx: &CommandCx) -> Option<CommandEdit> {
    let (t, start, row, cell) = table_at(cx)?;
    let mut sels = Vec::new();
    for r in 0..t.rows.len() {
        if r == t.delimiter {
            continue;
        }
        let a = char_to_byte(&t.text, t.cell_start(r, cell));
        let len = t.rows[r].get(cell).map_or(0, String::len);
        sels.push(start + a..start + a + len);
    }
    // The caret's cell first: the primary selection.
    let mine = if row > t.delimiter { row - 1 } else { row };
    if mine < sels.len() {
        let s = sels.remove(mine);
        sels.insert(0, s);
    }
    Some(CommandEdit {
        edits: Vec::new(),
        selections: sels,
    })
}

fn table_commands() -> Vec<EditorCommand> {
    let t = |id,
             title,
             f: fn(&CommandCx) -> Option<CommandEdit>,
             icon: Option<fn() -> oxide_render::Icon>| EditorCommand {
        icon,
        applies: Some(in_table as fn(&CommandCx) -> bool),
        menu: oxide_workbench::language::CommandMenu::None,
        ..cmd(id, title, CommandRun::Edit(f))
    };
    let mut v = vec![
        t(
            "markdown.table.insertRowAbove",
            "Insert Row Above",
            row_above,
            icon!("addRowAbove.svg"),
        ),
        t(
            "markdown.table.insertRowBelow",
            "Insert Row Below",
            row_below,
            icon!("addRowBelow.svg"),
        ),
        t(
            "markdown.table.insertColumnLeft",
            "Insert Column Left",
            column_left,
            icon!("addColumnLeft.svg"),
        ),
        t(
            "markdown.table.insertColumnRight",
            "Insert Column Right",
            column_right,
            icon!("addColumnRight.svg"),
        ),
        t("markdown.table.moveRowUp", "Move Row Up", row_up, None),
        t(
            "markdown.table.moveRowDown",
            "Move Row Down",
            row_down,
            None,
        ),
        t(
            "markdown.table.moveColumnLeft",
            "Move Column Left",
            move_column_left,
            None,
        ),
        t(
            "markdown.table.moveColumnRight",
            "Move Column Right",
            move_column_right,
            None,
        ),
        t(
            "markdown.table.alignLeft",
            "Align Column Left",
            align_left,
            icon!("leftAlign.svg"),
        ),
        t(
            "markdown.table.alignCenter",
            "Align Column Center",
            align_center,
            icon!("centerAlign.svg"),
        ),
        t(
            "markdown.table.alignRight",
            "Align Column Right",
            align_right,
            icon!("rightAlign.svg"),
        ),
        t("markdown.table.selectRow", "Select Row", select_row, None),
        t(
            "markdown.table.selectColumn",
            "Select Column Cells",
            select_column,
            None,
        ),
        t("markdown.table.removeRow", "Remove Row", remove_row, None),
        t(
            "markdown.table.removeColumn",
            "Remove Column",
            remove_column,
            None,
        ),
        t(
            "markdown.table.reformat",
            "Reformat Table",
            reformat_table,
            None,
        ),
    ];
    // Moves and removals only where they'd do something (D-1092): not
    // the header row up, the last column right, the only column away.
    for c in &mut v {
        let when: Option<fn(&CommandCx) -> bool> = match c.action.0.as_ref() {
            "markdown.table.moveRowUp" => Some(|cx| row_up(cx).is_some()),
            "markdown.table.moveRowDown" => Some(|cx| row_down(cx).is_some()),
            "markdown.table.moveColumnLeft" => Some(|cx| move_column_left(cx).is_some()),
            "markdown.table.moveColumnRight" => Some(|cx| move_column_right(cx).is_some()),
            "markdown.table.removeRow" => Some(|cx| remove_row(cx).is_some()),
            "markdown.table.removeColumn" => Some(|cx| remove_column(cx).is_some()),
            _ => None,
        };
        if when.is_some() {
            c.applies = when;
        }
    }
    v
}

/// A command's edit, from what it's given.
type MakeEdit = fn(&CommandCx) -> Option<CommandEdit>;

/// The table actions that edit, as ⌥Enter intentions where the caret is
/// in a table (D-677): (id, title, command).
pub fn table_intentions(
    text: &str,
    sel: Range<usize>,
) -> Vec<oxide_workbench::language::Intention> {
    let mut out = heading_intentions(text, sel.clone());
    out.extend(table_only(text, sel));
    out
}

/// On an ATX heading (S19): "Omit heading from table of contents", or
/// "Include heading in table of contents" when it's omitted.
fn heading_intentions(text: &str, sel: Range<usize>) -> Vec<oxide_workbench::language::Intention> {
    let at = sel.start.min(text.len());
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let end = text[start..].find('\n').map_or(text.len(), |i| start + i);
    let line = &text[start..end];
    let hashes = line.trim_start().chars().take_while(|c| *c == '#').count();
    if !(1..=6).contains(&hashes)
        || !line
            .trim_start()
            .chars()
            .nth(hashes)
            .is_none_or(|c| c == ' ')
    {
        return Vec::new();
    }
    let (title, edits) = match line.find(OMIT) {
        Some(i) => {
            // The marker and the space before it, taken away.
            let from = line[..i].trim_end().len();
            (
                "Include heading in table of contents",
                vec![(start + from..start + i + OMIT.len(), String::new())],
            )
        }
        None => (
            "Omit heading from table of contents",
            vec![(start + line.trim_end().len()..end, format!(" {OMIT}"))],
        ),
    };
    vec![oxide_workbench::language::Intention {
        id: "md-toc-omit",
        title: title.to_string(),
        caret: None,
        edits,
    }]
}

fn table_only(text: &str, sel: Range<usize>) -> Vec<oxide_workbench::language::Intention> {
    let settings = oxide_workbench::settings::Settings::default();
    let cx = CommandCx {
        root: std::path::Path::new(""),
        path: std::path::Path::new(""),
        text,
        selection: sel,
        clipboard: None,
        settings: &settings,
    };
    if !in_table(&cx) {
        return Vec::new();
    }
    let list: [(&'static str, &str, MakeEdit); 14] = [
        ("md-table-reformat", "Reformat table", reformat_table),
        ("md-row-above", "Insert row above", row_above),
        ("md-row-below", "Insert row below", row_below),
        ("md-column-left", "Insert column left", column_left),
        ("md-column-right", "Insert column right", column_right),
        ("md-row-up", "Move row up", row_up),
        ("md-row-down", "Move row down", row_down),
        ("md-column-move-left", "Move column left", move_column_left),
        (
            "md-column-move-right",
            "Move column right",
            move_column_right,
        ),
        ("md-align-left", "Align column left", align_left),
        ("md-align-center", "Align column center", align_center),
        ("md-align-right", "Align column right", align_right),
        ("md-remove-row", "Remove row", remove_row),
        ("md-remove-column", "Remove column", remove_column),
    ];
    list.into_iter()
        .filter_map(|(id, title, f)| {
            let e = f(&cx)?;
            Some(oxide_workbench::language::Intention {
                id,
                title: title.to_string(),
                caret: e.selections.first().map(|r| r.start),
                edits: e.edits,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str, f: fn(&CommandCx) -> Option<CommandEdit>, clip: Option<&str>) -> String {
        let (a, b) = (text.find('[').unwrap_or(0), 0);
        let _ = (a, b);
        let start = text.find('‹').unwrap();
        let clean = text.replacen('‹', "", 1);
        let end = clean.find('›').unwrap();
        let clean = clean.replacen('›', "", 1);
        let settings = oxide_workbench::settings::Settings::default();
        let cx = CommandCx {
            root: std::path::Path::new(""),
            path: std::path::Path::new("a.md"),
            text: &clean,
            selection: start..end,
            clipboard: clip.map(str::to_string),
            settings: &settings,
        };
        let e = f(&cx).expect("applies");
        let mut out = clean.clone();
        let mut edits = e.edits.clone();
        edits.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
        for (r, t) in edits {
            out.replace_range(r, &t);
        }
        if let Some(s) = e.selections.first() {
            out.insert(s.end, '›');
            out.insert(s.start, '‹');
        }
        out
    }

    /// Bold and the others don't apply in a link, a code span or a code
    /// block, so their keys go on to the next action (D-684).
    #[test]
    fn styles_apply_outside_links_and_code() {
        let settings = oxide_workbench::settings::Settings::default();
        let at = |text: &str, f: fn(&CommandCx) -> bool| {
            let start = text.find('‹').unwrap();
            let clean = text.replacen('‹', "", 1);
            let end = clean.find('›').unwrap();
            let clean = clean.replacen('›', "", 1);
            f(&CommandCx {
                root: std::path::Path::new(""),
                path: std::path::Path::new("a.md"),
                text: &clean,
                selection: start..end,
                clipboard: None,
                settings: &settings,
            })
        };
        assert!(at("a wo‹›rd here", styles_apply));
        assert!(!at("see [the gu‹›ide](guide.md) now", styles_apply));
        assert!(!at("see [x](gui‹›de.md) now", styles_apply));
        assert!(!at("see [x][la‹›bel] now", styles_apply));
        assert!(!at("see <https://exa‹›mple.com>", styles_apply));
        assert!(!at("run `car‹›go` now", styles_apply));
        assert!(at("run `car‹›go` now", code_apply));
        assert!(!at("# T\n\n```sh\nec‹›ho\n```\n", styles_apply));
        assert!(!at("# T\n\n```sh\nec‹›ho\n```\n", code_apply));
        assert!(at("```sh\necho\n```\n\nwo‹›rd", styles_apply));
        // A selection over plain words between links applies.
        assert!(at("[a](x) ‹plain words› [b](y)", styles_apply));
    }

    #[test]
    fn emphasis_toggles() {
        assert_eq!(run("a ‹word› b", bold, None), "a **‹word›** b");
        assert_eq!(run("a ‹word ›b", bold, None), "a **‹word›** b");
        assert_eq!(run("a **‹word›** b", bold, None), "a ‹word› b");
        assert_eq!(run("a ‹**word**› b", bold, None), "a ‹word› b");
        assert_eq!(run("a ‹word› b", italic, None), "a *‹word›* b");
        assert_eq!(run("a ‹word› b", strike, None), "a ~~‹word›~~ b");
        assert_eq!(run("a wo‹›rd b", code, None), "a `‹word›` b");
        // `*` isn't taken off bold.
        assert_eq!(run("a **‹word›** b", italic, None), "a ***‹word›*** b");
    }

    #[test]
    fn links() {
        assert_eq!(
            run("see ‹docs›", link, Some("https://x.org")),
            "see [docs](https://x.org)‹›"
        );
        assert_eq!(run("see ‹docs›", link, None), "see [docs](‹›)");
        assert_eq!(run("‹https://x.org›", link, None), "[‹›](https://x.org)");
    }

    #[test]
    fn headings_and_lists() {
        let settings = oxide_workbench::settings::Settings::default();
        let cx = CommandCx {
            root: std::path::Path::new(""),
            path: std::path::Path::new("a.md"),
            text: "## Title\ntext",
            selection: 3..5,
            clipboard: None,
            settings: &settings,
        };
        assert_eq!(heading_choices(&cx).1, Some(2));
        let e = set_heading(&cx, 3).unwrap();
        assert_eq!(e.edits, [(0..8, "### Title".to_string())]);
        assert_eq!(
            set_heading(&cx, 0).unwrap().edits,
            [(0..8, "Title".to_string())]
        );
        assert_eq!(
            run("‹a\nb›", numbers, None).replace(['‹', '›'], ""),
            "1. a\n2. b"
        );
        assert_eq!(
            run("‹- a\n- b›", bullets, None).replace(['‹', '›'], ""),
            "a\nb"
        );
        assert_eq!(
            run("‹1. a\n2. b›", checks, None).replace(['‹', '›'], ""),
            "- [ ] a\n- [ ] b"
        );
    }

    #[test]
    fn inserts() {
        let settings = oxide_workbench::settings::Settings::default();
        let cx = CommandCx {
            root: std::path::Path::new(""),
            path: std::path::Path::new("a.md"),
            text: "Intro\n",
            selection: 5..5,
            clipboard: None,
            settings: &settings,
        };
        let e = insert_table(&cx, 2, 2).unwrap();
        assert_eq!(
            e.edits,
            [(
                5..5,
                "\n\n|     |     |\n|-----|-----|\n|     |     |".to_string()
            )]
        );
        let img = image(
            &cx,
            &[
                "img/a b.png".into(),
                "".into(),
                "".into(),
                "".into(),
                "pic".into(),
                "false".into(),
            ],
        )
        .unwrap();
        assert_eq!(img.edits[0].1, "![pic](img/a%20b.png)");
        let img = image(
            &cx,
            &[
                "a.png".into(),
                "100".into(),
                "".into(),
                "".into(),
                "".into(),
                "false".into(),
            ],
        )
        .unwrap();
        assert_eq!(img.edits[0].1, "<img src=\"a.png\" width=\"100\" />");
        let doc = "# A\n\n## B <!-- omit from toc -->\n\n## C\n";
        let cx = CommandCx {
            root: std::path::Path::new(""),
            text: doc,
            selection: 0..0,
            ..cx
        };
        let e = table_of_contents(&cx).unwrap();
        assert!(
            e.edits[0]
                .1
                .contains("<!-- TOC -->\n- [A](#a)\n  - [C](#c)\n<!-- TOC -->"),
            "{:?}",
            e.edits
        );
    }

    #[test]
    fn table_actions() {
        let t = "| a | b |\n|---|---|\n| 1‹› | 2 |\n";
        assert_eq!(
            run(t, row_below, None),
            "| a   | b   |\n|-----|-----|\n| 1   | 2   |\n| ‹›    |     |\n"
        );
        assert_eq!(
            run(t, column_right, None),
            "| a   |     | b   |\n|-----|-----|-----|\n| 1   | ‹›    | 2   |\n"
        );
        assert_eq!(run(t, remove_column, None), "| b   |\n|-----|\n| ‹›2   |\n");
        assert_eq!(
            run(t, align_right, None),
            "|   a | b   |\n|----:|-----|\n|   ‹›1 | 2   |\n"
        );
        assert_eq!(
            run(t, move_column_right, None),
            "| b   | a   |\n|-----|-----|\n| 2   | ‹›1   |\n"
        );
        // A heading's (S19): omit, then include again.
        let h = table_intentions("# A\n\n## Notes  \n", 8..8);
        assert_eq!(h[0].title, "Omit heading from table of contents");
        assert_eq!(
            h[0].edits,
            [(13..15, " <!-- omit from toc -->".to_string())]
        );
        let doc = "## Notes <!-- omit from toc -->\n";
        let h = table_intentions(doc, 2..2);
        assert_eq!(h[0].title, "Include heading in table of contents");
        assert_eq!(h[0].edits, [(8..31, String::new())]);
        assert!(table_intentions("#tag\n", 1..1).is_empty(), "not a heading");
        let intents = table_intentions("| a | b |\n|---|---|\n| 1 | 2 |\n", 22..22);
        assert!(intents.iter().any(|i| i.title == "Insert row above"));
    }
}
