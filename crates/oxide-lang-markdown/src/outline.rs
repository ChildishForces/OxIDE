//! Headings as symbols (D-670): Structure, File Structure and
//! breadcrumbs list a document's sections by their headings, nested by
//! level, and each section folds.

/// The kinds a section is told apart by: its heading's level.
pub const LEVELS: [&str; 6] = ["h1", "h2", "h3", "h4", "h5", "h6"];

/// A section's label and its heading's level as its kind
/// ([`oxide_syntax::LabelOf`]): the heading's text; `None` for a section
/// with no heading (the text before the first).
pub fn section_label(
    kind: &str,
    first_child: Option<&str>,
    head: &str,
) -> Option<(String, Option<&'static str>)> {
    // tree-sitter-md makes sections of ATX headings only: a setext
    // heading is a symbol of its own, holding nothing.
    if kind == "setext_heading" {
        let (text, level) = setext(head)?;
        return Some((text, Some(LEVELS[level - 1])));
    }
    if kind != "section" {
        return None;
    }
    let (text, level) = match first_child? {
        "atx_heading" => atx(head.lines().next()?)?,
        "setext_heading" => setext(head)?,
        _ => return None,
    };
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    Some((text, Some(LEVELS[level - 1])))
}

/// An ATX heading line's text and level (`## Title ##`).
pub fn atx(line: &str) -> Option<(String, usize)> {
    let t = line.trim_start();
    if line.len() - t.len() > 3 {
        return None;
    }
    let level = t.bytes().take_while(|b| *b == b'#').count();
    if !(1..=6).contains(&level) {
        return None;
    }
    let rest = &t[level..];
    if !(rest.is_empty() || rest.starts_with([' ', '\t'])) {
        return None;
    }
    let rest = rest.trim();
    // A closing run of `#`s after a space.
    let closed = rest.trim_end_matches('#');
    let rest = if closed.is_empty() || closed.ends_with([' ', '\t']) {
        closed.trim_end()
    } else {
        rest
    };
    Some((rest.to_string(), level))
}

/// A setext heading's text (its lines before the underline) and level.
fn setext(head: &str) -> Option<(String, usize)> {
    let mut text = Vec::new();
    for line in head.lines() {
        let t = line.trim();
        if !t.is_empty() && t.chars().all(|c| c == '=') {
            return Some((text.join(" "), 1));
        }
        if !t.is_empty() && t.chars().all(|c| c == '-') {
            return Some((text.join(" "), 2));
        }
        text.push(t.to_string());
    }
    // The head was cut before the underline: its first line will do.
    Some((text.first()?.clone(), 1))
}

/// A heading's icon in Structure and breadcrumbs.
pub fn symbol_icon(kind: &str, _parent: Option<&str>) -> Option<oxide_render::Icon> {
    use std::sync::OnceLock;
    static ICON: OnceLock<oxide_render::Icon> = OnceLock::new();
    LEVELS.contains(&kind).then(|| {
        ICON.get_or_init(|| {
            oxide_render::Icon::from_svg(include_bytes!("../icons/heading.svg"))
                .expect("bundled icon is valid SVG")
        })
        .clone()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atx_headings() {
        assert_eq!(atx("# Title"), Some(("Title".into(), 1)));
        assert_eq!(atx("### Deep ###"), Some(("Deep".into(), 3)));
        assert_eq!(atx("## C# notes"), Some(("C# notes".into(), 2)));
        assert_eq!(atx("#hashtag"), None);
        assert_eq!(atx("####### seven"), None);
        assert_eq!(atx("#"), Some(("".into(), 1)));
    }

    #[test]
    fn labels() {
        assert_eq!(
            section_label("section", Some("atx_heading"), "## Install  it\nbody"),
            Some(("Install it".into(), Some("h2")))
        );
        assert_eq!(
            section_label("section", Some("setext_heading"), "Usage\n-----\n"),
            Some(("Usage".into(), Some("h2")))
        );
        assert_eq!(section_label("section", Some("paragraph"), "Intro"), None);
    }
}
