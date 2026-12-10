//! A Markdown field's formatting toolbar (a pull request's comment box,
//! D-1148), as GitHub's: each button changes the selection (or the line
//! the caret is on) and says what to select afterwards.

use std::ops::Range;

/// A toolbar button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Heading,
    Bold,
    Italic,
    Quote,
    Code,
    Link,
    Numbered,
    Bulleted,
    Task,
    Mention,
    Reference,
}

impl Format {
    /// The toolbar's buttons in order, with their names (tooltips), in
    /// GitHub's three groups.
    pub const ALL: [(Format, &'static str); 11] = [
        (Format::Heading, "Heading"),
        (Format::Bold, "Bold"),
        (Format::Italic, "Italic"),
        (Format::Quote, "Quote"),
        (Format::Code, "Code"),
        (Format::Link, "Link"),
        (Format::Numbered, "Numbered List"),
        (Format::Bulleted, "Unordered List"),
        (Format::Task, "Task List"),
        (Format::Mention, "Mention"),
        (Format::Reference, "Reference an Issue or Pull Request"),
    ];
    pub const GROUPS: [usize; 3] = [6, 3, 2];

    pub fn icon(self) -> &'static oxide_render::Icon {
        use oxide_ui::icons as i;
        match self {
            Format::Heading => i::md_heading(),
            Format::Bold => i::md_bold(),
            Format::Italic => i::md_italic(),
            Format::Quote => i::md_quote(),
            Format::Code => i::md_code(),
            Format::Link => i::md_link(),
            Format::Numbered => i::md_list_numbered(),
            Format::Bulleted => i::md_list_bulleted(),
            Format::Task => i::md_list_task(),
            Format::Mention => i::md_mention(),
            Format::Reference => i::md_reference(),
        }
    }
}

/// An edit: replace `range` (bytes of the old text) with `text`, then
/// select `select` (bytes of the new text).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub range: Range<usize>,
    pub text: String,
    pub select: Range<usize>,
}

/// What `f` does to `text` with `sel` selected.
pub fn apply(f: Format, text: &str, sel: Range<usize>) -> Edit {
    let picked = &text[sel.clone()];
    match f {
        Format::Bold => wrap(sel, picked, "**", "**"),
        Format::Italic => wrap(sel, picked, "_", "_"),
        Format::Code if picked.contains('\n') => {
            // A block: fenced on lines of its own.
            let before = if sel.start == 0 || text[..sel.start].ends_with('\n') {
                ""
            } else {
                "\n"
            };
            let open = format!("{before}```\n");
            let body = format!("{open}{picked}\n```");
            let start = sel.start + open.len();
            Edit {
                select: start..start + picked.len(),
                range: sel,
                text: body,
            }
        }
        Format::Code => wrap(sel, picked, "`", "`"),
        Format::Link => {
            // `[text](url)`, the url selected to type over.
            let body = format!("[{picked}](url)");
            let url = sel.start + picked.len() + 3;
            let select = if picked.is_empty() {
                sel.start + 1..sel.start + 1
            } else {
                url..url + 3
            };
            Edit {
                range: sel,
                text: body,
                select,
            }
        }
        Format::Mention => insert(sel, "@"),
        Format::Reference => insert(sel, "#"),
        Format::Heading => prefix_lines(text, sel, |_| "### ".to_string()),
        Format::Quote => prefix_lines(text, sel, |_| "> ".to_string()),
        Format::Bulleted => prefix_lines(text, sel, |_| "- ".to_string()),
        Format::Task => prefix_lines(text, sel, |_| "- [ ] ".to_string()),
        Format::Numbered => prefix_lines(text, sel, |i| format!("{}. ", i + 1)),
    }
}

/// `open` and `close` around the selection, which stays selected; with
/// none, the caret between them.
fn wrap(sel: Range<usize>, picked: &str, open: &str, close: &str) -> Edit {
    let start = sel.start + open.len();
    Edit {
        text: format!("{open}{picked}{close}"),
        range: sel,
        select: start..start + picked.len(),
    }
}

fn insert(sel: Range<usize>, s: &str) -> Edit {
    let at = sel.start + s.len();
    Edit {
        range: sel,
        text: s.to_string(),
        select: at..at,
    }
}

/// Each line the selection touches (the caret's, with none) starts with
/// `prefix(i)`; the lines stay selected (the caret after the prefix, with
/// no selection).
fn prefix_lines(text: &str, sel: Range<usize>, prefix: impl Fn(usize) -> String) -> Edit {
    let start = text[..sel.start].rfind('\n').map_or(0, |i| i + 1);
    let end = text[sel.end..]
        .find('\n')
        .map_or(text.len(), |i| sel.end + i);
    let lines: Vec<String> = text[start..end]
        .split('\n')
        .enumerate()
        .map(|(i, l)| format!("{}{l}", prefix(i)))
        .collect();
    let body = lines.join("\n");
    let select = if sel.is_empty() {
        let at = sel.start + prefix(0).len();
        at..at
    } else {
        start..start + body.len()
    };
    Edit {
        range: start..end,
        text: body,
        select,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The text after `f`, with `[` `]` marking the selection (or `|` the
    /// caret), from text marked the same way.
    fn run(f: Format, marked: &str) -> String {
        let (text, sel) = parse(marked);
        let e = apply(f, &text, sel);
        let mut out = text.clone();
        out.replace_range(e.range, &e.text);
        if e.select.is_empty() {
            out.insert(e.select.start, '|');
        } else {
            out.insert(e.select.end, ']');
            out.insert(e.select.start, '[');
        }
        out
    }

    fn parse(marked: &str) -> (String, Range<usize>) {
        if let Some(at) = marked.find('|') {
            return (marked.replacen('|', "", 1), at..at);
        }
        let a = marked.find('[').unwrap();
        let b = marked.find(']').unwrap() - 1;
        (marked.replacen('[', "", 1).replacen(']', "", 1), a..b)
    }

    #[test]
    fn inline_formats_wrap_the_selection() {
        assert_eq!(run(Format::Bold, "say [hi] now"), "say **[hi]** now");
        assert_eq!(run(Format::Bold, "say |"), "say **|**");
        assert_eq!(run(Format::Italic, "[hi]"), "_[hi]_");
        assert_eq!(run(Format::Code, "use [x]"), "use `[x]`");
        assert_eq!(run(Format::Link, "see [docs]"), "see [docs]([url])");
        assert_eq!(run(Format::Link, "see |"), "see [|](url)");
        assert_eq!(run(Format::Mention, "hi |"), "hi @|");
        assert_eq!(run(Format::Reference, "fixes |"), "fixes #|");
    }

    #[test]
    fn line_formats_prefix_each_line() {
        assert_eq!(run(Format::Heading, "a\nTi|tle\nb"), "a\n### Ti|tle\nb");
        assert_eq!(run(Format::Quote, "[one\ntwo]"), "[> one\n> two]");
        assert_eq!(run(Format::Numbered, "x\n[a\nb]"), "x\n[1. a\n2. b]");
        assert_eq!(run(Format::Bulleted, "|"), "- |");
        assert_eq!(run(Format::Task, "do [it]"), "[- [ ] do it]");
    }

    #[test]
    fn code_over_lines_is_fenced() {
        assert_eq!(run(Format::Code, "see\n[a\nb]"), "see\n```\n[a\nb]\n```");
        assert_eq!(run(Format::Code, "x [a\nb]"), "x \n```\n[a\nb]\n```");
    }
}
