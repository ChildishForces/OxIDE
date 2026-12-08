//! Syntax styles by tree-sitter capture name (D-077, D-079), from the
//! theme's `[syntax]` table (D-339). Names are the tree-sitter convention,
//! shared by every grammar, so this names no language. A longer name falls back to its prefix
//! (`function.method` → `function`); unknown captures use the default text
//! style. Semantic tokens from language servers map to the same names
//! (`LanguageServer::semantic_capture`).
//!
//! A style's colour may be `None`: it keeps the colour of the layer below
//! (markdown emphasis inside a doc comment stays doc-comment green, in
//! italics).

use oxide_editor::SpanStyle;
use oxide_render::Color;
use oxide_ui::theme;

/// A capture's look. `color: None` inherits.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Highlight {
    pub color: Option<Color>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikethrough: bool,
    /// Layers above can't change it: plain comments, so semantic tokens
    /// a step behind an edit (a newly opened `/*`) never colour words
    /// inside a comment.
    pub protect: bool,
}

impl Highlight {
    /// `self` painted over `below`: colour if it has one, styles combined
    /// (unless `below` is protected).
    pub fn over(self, below: Option<Highlight>) -> Highlight {
        let Some(b) = below else { return self };
        if b.protect {
            return b;
        }
        Highlight {
            color: self.color.or(b.color),
            bold: self.bold || b.bold,
            italic: self.italic || b.italic,
            underline: self.underline || b.underline,
            strikethrough: self.strikethrough || b.strikethrough,
            protect: self.protect,
        }
    }

    pub fn span_style(self) -> SpanStyle {
        SpanStyle {
            color: self.color.unwrap_or(theme::CODE.get()),
            bold: self.bold,
            italic: self.italic,
            underline: self.underline,
            strikethrough: self.strikethrough,
            family: None,
        }
    }
}

/// Styles for rows from highlight layers (the document's grammar first,
/// then injections): each layer painted over the ones before, keeping
/// their colour where it has none (D-080).
pub fn layer_styles(
    layers: Vec<oxide_syntax::Layer>,
    rows: usize,
) -> Vec<Vec<(std::ops::Range<usize>, Highlight)>> {
    layer_styles_in(theme::current(), layers, rows)
}

/// [`layer_styles`] in `theme`, not the current one (the documentation's
/// code exported in both themes, D-1046).
pub fn layer_styles_in(
    theme: &theme::Theme,
    layers: Vec<oxide_syntax::Layer>,
    rows: usize,
) -> Vec<Vec<(std::ops::Range<usize>, Highlight)>> {
    let mut out = vec![Vec::new(); rows];
    for (n, layer) in layers.into_iter().enumerate() {
        let names = layer.grammar.capture_names();
        for (line, spans) in out.iter_mut().zip(layer.rows) {
            let styled: Vec<_> = spans
                .into_iter()
                .filter_map(|s| {
                    capture_style_in(theme, names[s.capture as usize]).map(|h| (s.bytes, h))
                })
                .collect();
            *line = if n == 0 {
                styled
            } else {
                crate::semantic::overlay(line, &styled, |below, top| top.over(below))
            };
        }
    }
    out
}

/// The capture's colour, if it has its own.
pub fn capture_color(name: &str) -> Option<Color> {
    capture_style(name).and_then(|h| h.color)
}

/// How many colours semantic highlighting (S21) has: the theme's
/// `variable.rainbow.1` to `.8`.
pub const RAINBOW: usize = 8;

/// A local's colour from its name (S21, IntelliJ's semantic
/// highlighting): the same name always the same one of the theme's
/// [`RAINBOW`] colours.
pub fn rainbow(name: &str) -> Color {
    // FNV-1a, stable across runs.
    let mut h: u32 = 0x811c_9dc5;
    for b in name.bytes() {
        h = (h ^ u32::from(b)).wrapping_mul(0x0100_0193);
    }
    let key = format!("variable.rainbow.{}", (h as usize % RAINBOW) + 1);
    capture_style(&key)
        .and_then(|h| h.color)
        .unwrap_or_else(|| oxide_ui::theme::CODE.get())
}

/// The capture's style; `None` for names with no style (default text).
pub fn capture_style(name: &str) -> Option<Highlight> {
    capture_style_in(theme::current(), name)
}

/// [`capture_style`] in `theme`.
pub fn capture_style_in(theme: &theme::Theme, name: &str) -> Option<Highlight> {
    let mut n = name;
    loop {
        if let Some(s) = theme.syntax(n) {
            return s.map(|s| Highlight {
                color: s.color,
                bold: s.bold,
                italic: s.italic,
                underline: s.underline,
                strikethrough: s.strikethrough,
                // Plain comments can't be painted over (see `protect`).
                protect: n == "comment",
            });
        }
        n = &n[..n.rfind('.')?];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Semantic highlighting's colours (S21): the same name, the same one
    /// of the theme's eight; different names spread over them.
    #[test]
    fn rainbow_colours_follow_the_name() {
        assert_eq!(rainbow("count"), rainbow("count"));
        let key = |c: Color| [c.r, c.g, c.b].map(|v| (v * 255.0) as u32);
        let all: std::collections::HashSet<[u32; 3]> = [
            "a", "b", "count", "total", "i", "j", "x", "value", "name", "path",
        ]
        .iter()
        .map(|n| key(rainbow(n)))
        .collect();
        assert!(all.len() >= 4, "{}", all.len());
        assert!(!all.contains(&key(oxide_ui::theme::CODE.get())));
    }

    /// Named themes, not the current one: the theme is the test process's
    /// global, and another test may have switched it (D-1099).
    #[test]
    fn longer_names_fall_back_to_their_prefix() {
        let light = theme::builtin("Light").unwrap();
        let color = |t, n| capture_style_in(t, n).and_then(|h| h.color);
        let own = |t: &theme::Theme, n| t.syntax(n).flatten().and_then(|s| s.color);
        assert_eq!(color(light, "function.method.call"), own(light, "function"));
        assert!(color(light, "keyword").is_some());
        assert_eq!(color(light, "punctuation.bracket"), None, "default colour");
        assert_eq!(color(light, "something.unknown"), None);
        assert!(
            capture_style_in(light, "variable.mutable")
                .unwrap()
                .underline
        );
        assert_eq!(capture_style_in(light, "variable.parameter"), None);
        // Dark colours punctuation (Material Ocean's, D-1079): brackets
        // take it from their prefix.
        let dark = theme::builtin("Dark").unwrap();
        assert!(own(dark, "punctuation").is_some());
        assert_eq!(color(dark, "punctuation.bracket"), own(dark, "punctuation"));
    }

    #[test]
    fn plain_comments_keep_their_colour_under_other_layers() {
        let comment = capture_style("comment");
        let keyword = capture_style("keyword").unwrap();
        assert_eq!(keyword.over(comment), comment.unwrap());
        // Doc comments stay open (doctests are coloured over them).
        let doc = capture_style("comment.documentation");
        assert_eq!(keyword.over(doc).color, keyword.color);
    }

    #[test]
    fn styles_layer_over_inherited_colours() {
        // Light's emphasis has no colour of its own (Dark's has).
        let light = theme::builtin("Light").unwrap();
        let doc = capture_style_in(light, "comment.documentation");
        let emphasis = capture_style_in(light, "markup.italic").unwrap().over(doc);
        assert_eq!(
            emphasis.color,
            doc.unwrap().color,
            "keeps the comment colour"
        );
        assert!(emphasis.italic);
        assert_eq!(
            Some(emphasis.span_style().color),
            doc.unwrap().color,
            "drawn in it"
        );
        assert_eq!(Highlight::default().span_style().color, theme::CODE.get());
    }
}
