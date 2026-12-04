//! Typing HTML (D-907), IntelliJ's Smart Keys ▸ HTML/CSS: `>` ending a
//! start tag adds its closing tag after the caret ("Insert closing tag on
//! tag completion"), and `</` closes the element still open ("Auto-close
//! tag on typing '</'"). And Wrap with Tag, and Open in Browser.

use oxide_text::{Key, KeyHook, Typed};
use oxide_workbench::language::{
    CommandCx, CommandEdit, CommandRun, CommandsContribution, EditorCommand, FormField,
};
use oxide_workbench::settings::{SettingDef, Settings};
use ropey::Rope;

pub const CLOSE_ON_GT: &str = "html.smart_keys.close_tag";
pub const CLOSE_ON_SLASH: &str = "html.smart_keys.close_on_slash";
const PAGE: &str = "Editor/General/Smart Keys";

pub fn settings() -> Vec<SettingDef> {
    vec![
        SettingDef::bool(
            CLOSE_ON_GT,
            "HTML: insert closing tag on tag completion",
            PAGE,
            true,
        )
        .help("Typing the `>` that ends `<div class=\"x\"` adds `</div>` after the caret."),
        SettingDef::bool(
            CLOSE_ON_SLASH,
            "HTML: auto-close tag on typing '</'",
            PAGE,
            true,
        )
        .help("Typing `</` finishes the closing tag of the element still open."),
    ]
}

/// Elements with no closing tag.
const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr", "!doctype",
];

/// How far back to look for the tag being typed, and for open elements.
const LOOK_BACK: usize = 20_000;

fn is_name(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':' | '.')
}

/// The start tag the caret ends, if `>` typed at the end of `before`
/// would end one: its name.
fn open_tag_at_end(before: &str) -> Option<String> {
    let lt = before.rfind('<')?;
    let tag = &before[lt + 1..];
    // An unquoted `>` inside means the tag ended already; a `>` inside
    // quotes is the attribute's own.
    let mut quote: Option<char> = None;
    for c in tag.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (None, '"' | '\'') => quote = Some(c),
            (None, '>') => return None,
            _ => {}
        }
    }
    if quote.is_some() || tag.ends_with('/') {
        return None;
    }
    let name: String = tag.chars().take_while(|&c| is_name(c)).collect();
    if name.is_empty() || !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    // The name must end at a space or the caret, not some other character.
    let after = &tag[name.len()..];
    if !(after.is_empty() || after.starts_with(char::is_whitespace)) {
        return None;
    }
    (!VOID.contains(&name.to_ascii_lowercase().as_str())).then_some(name)
}

/// The elements open at the end of `text` (innermost last): start tags
/// not yet closed, skipping comments, void and self-closing elements, and
/// what's in `<script>` and `<style>`.
fn open_elements(text: &str) -> Vec<String> {
    let mut stack: Vec<String> = Vec::new();
    let mut rest = text;
    while let Some(lt) = rest.find('<') {
        rest = &rest[lt + 1..];
        if let Some(body) = rest.strip_prefix("!--") {
            match body.find("-->") {
                Some(end) => rest = &body[end + 3..],
                None => break,
            }
            continue;
        }
        let closing = rest.starts_with('/');
        let name_from = usize::from(closing);
        let name: String = rest[name_from..]
            .chars()
            .take_while(|&c| is_name(c))
            .collect();
        let Some(gt) = rest.find('>') else { break };
        let tag = &rest[..gt];
        rest = &rest[gt + 1..];
        if name.is_empty() {
            continue;
        }
        let lower = name.to_ascii_lowercase();
        if closing {
            if let Some(i) = stack.iter().rposition(|n| n.eq_ignore_ascii_case(&name)) {
                stack.truncate(i);
            }
        } else if !tag.ends_with('/') && !VOID.contains(&lower.as_str()) {
            // Raw text elements: skip to their end.
            if lower == "script" || lower == "style" {
                let end = format!("</{lower}");
                match rest.to_ascii_lowercase().find(&end) {
                    Some(at) => {
                        rest = &rest[at..];
                        continue;
                    }
                    None => {
                        stack.push(name);
                        break;
                    }
                }
            }
            stack.push(name);
        }
    }
    stack
}

/// The key hook: `>` and `/` as IntelliJ's HTML typing has them.
pub fn keys(s: &Settings) -> Option<KeyHook> {
    let (on_gt, on_slash) = (s.bool(CLOSE_ON_GT), s.bool(CLOSE_ON_SLASH));
    if !on_gt && !on_slash {
        return None;
    }
    Some(std::sync::Arc::new(move |rope: &Rope, sel, key| {
        let Key::Char(c) = key else { return None };
        if sel.start != sel.end || !(c == '>' && on_gt || c == '/' && on_slash) {
            return None;
        }
        let caret = sel.start;
        let from = caret.saturating_sub(LOOK_BACK);
        let before = rope.slice(from..caret).to_string();
        let after: String = rope
            .slice(caret..(caret + 64).min(rope.len_chars()))
            .to_string();
        match c {
            '>' => {
                let name = open_tag_at_end(&before)?;
                let close = format!("</{name}>");
                // Already closed right after (typing over a tag).
                if after.starts_with(&close) {
                    return None;
                }
                Some(Typed {
                    edits: vec![(caret..caret, format!(">{close}"))],
                    caret: caret + 1,
                })
            }
            _ => {
                if !before.ends_with('<') {
                    return None;
                }
                let name = open_elements(&before[..before.len() - 1]).pop()?;
                let text = format!("/{name}>");
                let n = text.chars().count();
                Some(Typed {
                    edits: vec![(caret..caret, text)],
                    caret: caret + n,
                })
            }
        }
    }))
}

pub const WRAP_WITH_TAG: oxide_ui::kit::Action = oxide_ui::kit::Action::new("html.wrapWithTag");
pub const OPEN_IN_BROWSER: oxide_ui::kit::Action = oxide_ui::kit::Action::new("html.openInBrowser");

fn tag_fields(_: &CommandCx) -> Vec<FormField> {
    vec![FormField {
        label: "Tag (with attributes)",
        value: "div".into(),
        toggle: false,
    }]
}

/// Wrap with Tag: the selection (else the caret's line) inside the tag
/// typed (`div class="x"`), its closing tag after; the selection stays on
/// what was wrapped.
fn wrap(cx: &CommandCx, values: &[String]) -> Option<CommandEdit> {
    let tag = values
        .first()?
        .trim()
        .trim_start_matches('<')
        .trim_end_matches('>')
        .trim();
    let name: String = tag.chars().take_while(|&c| is_name(c)).collect();
    if name.is_empty() {
        return None;
    }
    let (start, end) = if cx.selection.is_empty() {
        let at = cx.selection.start.min(cx.text.len());
        let s = cx.text[..at].rfind('\n').map_or(0, |i| i + 1);
        let e = cx.text[at..].find('\n').map_or(cx.text.len(), |i| at + i);
        // The line's text, not its indent.
        let indent = cx.text[s..e].len() - cx.text[s..e].trim_start().len();
        (s + indent, e)
    } else {
        (cx.selection.start, cx.selection.end)
    };
    let open = format!("<{tag}>");
    let close = format!("</{name}>");
    Some(CommandEdit {
        edits: vec![(start..start, open.clone()), (end..end, close)],
        selections: std::iter::once(start + open.len()..end + open.len()).collect(),
    })
}

/// The editor commands (D-907).
pub fn commands(extensions: Vec<&'static str>) -> CommandsContribution {
    CommandsContribution {
        extensions,
        commands: vec![
            EditorCommand {
                action: WRAP_WITH_TAG,
                title: "Wrap with Tag…",
                keys: None,
                icon: None,
                toolbar: None,
                insert: false,
                run: CommandRun::Form("Wrap with Tag", tag_fields, wrap),
                applies: None,
                menu: oxide_workbench::language::CommandMenu::None,
            },
            // Refactor ▸ Extract Include File… (S25).
            EditorCommand {
                action: crate::extract::EXTRACT_INCLUDE,
                title: "Extract Include File…",
                keys: None,
                icon: None,
                toolbar: None,
                insert: false,
                run: CommandRun::FormFiles(
                    "Extract Include File",
                    crate::extract::fields,
                    crate::extract::extract,
                ),
                applies: Some(crate::extract::applies),
                menu: oxide_workbench::language::CommandMenu::Refactor,
            },
            EditorCommand {
                action: OPEN_IN_BROWSER,
                title: "Open in Browser",
                // IntelliJ's ⌥F2.
                keys: Some("alt+f2"),
                icon: Some(browser_icon),
                toolbar: None,
                insert: false,
                run: CommandRun::Browse,
                applies: None,
                menu: oxide_workbench::language::CommandMenu::None,
            },
        ],
        hide_toolbar: None,
    }
}

pub fn browser_icon() -> oxide_render::Icon {
    static ICON: std::sync::OnceLock<oxide_render::Icon> = std::sync::OnceLock::new();
    ICON.get_or_init(|| {
        oxide_render::Icon::from_svg(include_bytes!("../icons/browser.svg"))
            .expect("the browser icon")
    })
    .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(text: &str, at: &str, c: char) -> Option<String> {
        let caret = text.find(at).unwrap();
        let caret = text[..caret].chars().count();
        let mut defs = oxide_workbench::settings::platform();
        defs.extend(settings());
        let s = Settings::new(defs);
        let hook = keys(&s).unwrap();
        let rope = Rope::from_str(&text.replace(at, ""));
        let t = hook(&rope, caret..caret, Key::Char(c))?;
        let mut out = rope.clone();
        for (r, ins) in t.edits.iter().rev() {
            out.remove(r.clone());
            out.insert(r.start, ins);
        }
        out.insert_char(t.caret, '|');
        Some(out.to_string())
    }

    #[test]
    fn closing_tags_are_filled_in() {
        assert_eq!(
            typed("<div class=\"a\"^", "^", '>').as_deref(),
            Some("<div class=\"a\">|</div>")
        );
        assert_eq!(typed("<p^", "^", '>').as_deref(), Some("<p>|</p>"));
        // Void, self-closing, inside an attribute's quotes, a closing tag,
        // already closed: as typed.
        assert_eq!(typed("<br^", "^", '>'), None);
        assert_eq!(typed("<img src=x /^", "^", '>'), None);
        assert_eq!(typed("<a title=\"1 ^", "^", '>'), None);
        assert_eq!(typed("</div^", "^", '>'), None);
        assert_eq!(typed("<b^</b>", "^", '>'), None);
        assert_eq!(typed("a < b^", "^", '>'), None);
        // `</` closes what's open: the innermost, past void elements,
        // comments and closed ones.
        assert_eq!(
            typed("<ul><li><br><!-- <p> --><i>x</i><^", "^", '/').as_deref(),
            Some("<ul><li><br><!-- <p> --><i>x</i></li>|")
        );
        assert_eq!(
            typed("<script>if (a<b) {}</script><div><^", "^", '/').as_deref(),
            Some("<script>if (a<b) {}</script><div></div>|")
        );
        assert_eq!(typed("<p></p><^", "^", '/'), None);
    }

    #[test]
    fn wraps_with_a_tag() {
        let s = Settings::new(oxide_workbench::settings::platform());
        let cx = |text: &'static str, sel: std::ops::Range<usize>| CommandCx {
            path: std::path::Path::new("a.html"),
            root: std::path::Path::new("/"),
            text,
            selection: sel,
            clipboard: None,
            settings: &s,
        };
        let e = wrap(&cx("say hi", 4..6), &["span class=\"x\"".into()]).unwrap();
        assert_eq!(
            e.edits,
            [
                (4..4, "<span class=\"x\">".to_string()),
                (6..6, "</span>".to_string())
            ]
        );
        let e = wrap(&cx("  <b>x</b>\n", 3..3), &["<li>".into()]).unwrap();
        assert_eq!(
            e.edits,
            [(2..2, "<li>".to_string()), (10..10, "</li>".to_string())]
        );
        assert!(wrap(&cx("x", 0..1), &["  ".into()]).is_none());
    }
}
