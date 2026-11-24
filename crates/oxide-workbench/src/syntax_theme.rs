//! Syntax styles by tree-sitter capture name (D-077, D-079), IntelliJ
//! Darcula. Names are the tree-sitter convention, shared by every grammar,
//! so this names no language. A longer name falls back to its prefix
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
    const fn color(c: Color) -> Self {
        Self {
            color: Some(c),
            bold: false,
            italic: false,
            underline: false,
            strikethrough: false,
            protect: false,
        }
    }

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
            color: self.color.unwrap_or(theme::TEXT),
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
    let mut out = vec![Vec::new(); rows];
    for (n, layer) in layers.into_iter().enumerate() {
        let names = layer.grammar.capture_names();
        for (line, spans) in out.iter_mut().zip(layer.rows) {
            let styled: Vec<_> = spans
                .into_iter()
                .filter_map(|s| capture_style(names[s.capture as usize]).map(|h| (s.bytes, h)))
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

/// The capture's style; `None` for names with no style (default text).
pub fn capture_style(name: &str) -> Option<Highlight> {
    let mut n = name;
    loop {
        if let Some(h) = exact(n) {
            return h;
        }
        n = &n[..n.rfind('.')?];
    }
}

/// `Some(None)`: known, default style. `None`: unknown name.
fn exact(name: &str) -> Option<Option<Highlight>> {
    let c = |hex| Some(Highlight::color(Color::hex(hex)));
    Some(match name {
        "keyword" | "variable.builtin" | "escape" | "storageclass" | "conditional" | "repeat"
        | "include" => Some(Highlight::color(theme::KEYWORD)),
        "string" | "character" => Some(Highlight::color(theme::STRING)),
        "comment" => Some(Highlight {
            protect: true,
            ..Highlight::color(theme::COMMENT)
        }),
        "comment.documentation" => c(0x629755),
        "number" | "float" | "constant.builtin" | "boolean" => {
            Some(Highlight::color(theme::NUMBER))
        }
        "function" | "function.method" | "method" => Some(Highlight::color(theme::FUNCTION)),
        "function.macro" | "macro" => c(0x4eade5),
        "type" | "type.builtin" | "constructor" => Some(Highlight::color(theme::TYPE)),
        "constant" | "property" | "field" => c(0x9876aa),
        // IntelliJ: statics in italics.
        "constant.static" => Some(Highlight {
            italic: true,
            ..Highlight::color(Color::hex(0x9876aa))
        }),
        "attribute" | "annotation" => c(0xbbb529),
        // Element selectors and the like (Darcula's CSS and HTML tags; D-328).
        "tag" => c(0xe8bf6a),
        "label" | "lifetime" | "type.parameter" => c(0x20999d),
        // Unresolved references and invalid escapes (Darcula's red).
        "error" => c(0xbc3f3c),
        // IntelliJ underlines mutable bindings.
        "variable.mutable" => Some(Highlight {
            underline: true,
            ..Highlight::default()
        }),
        // Markup, e.g. Markdown in doc comments.
        "markup.heading" => Some(Highlight {
            bold: true,
            ..Highlight::default()
        }),
        "markup.italic" => Some(Highlight {
            italic: true,
            ..Highlight::default()
        }),
        "markup.strong" => Some(Highlight {
            bold: true,
            ..Highlight::default()
        }),
        "markup.strikethrough" => Some(Highlight {
            strikethrough: true,
            ..Highlight::default()
        }),
        "markup.raw" => c(0xa9b7c6),
        "markup.link" | "markup.link.url" => c(0x287bde),
        "markup.link.label" | "markup.link.text" => Some(Highlight {
            underline: true,
            ..Highlight::default()
        }),
        // The same in nvim's older names (tree-sitter-md's queries).
        "text.title" => Some(Highlight {
            bold: true,
            ..Highlight::default()
        }),
        "text.emphasis" => Some(Highlight {
            italic: true,
            ..Highlight::default()
        }),
        "text.strong" => Some(Highlight {
            bold: true,
            ..Highlight::default()
        }),
        "text.literal" => c(0xa9b7c6),
        "text.uri" => c(0x287bde),
        "text.reference" => Some(Highlight {
            underline: true,
            ..Highlight::default()
        }),
        "string.escape" => Some(Highlight::color(theme::KEYWORD)),
        "punctuation.special" => Some(Highlight::color(theme::KEYWORD)),
        "punctuation" | "operator" | "variable" | "variable.parameter" | "module" | "markup"
        | "none" => None,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn longer_names_fall_back_to_their_prefix() {
        assert_eq!(capture_color("function.method.call"), Some(theme::FUNCTION));
        assert_eq!(capture_color("keyword"), Some(theme::KEYWORD));
        assert_eq!(capture_color("punctuation.bracket"), None, "default colour");
        assert_eq!(capture_color("something.unknown"), None);
        assert!(capture_style("variable.mutable").unwrap().underline);
        assert_eq!(capture_style("variable.parameter"), None);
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
        let doc = capture_style("comment.documentation");
        let emphasis = capture_style("markup.italic").unwrap().over(doc);
        assert_eq!(
            emphasis.color,
            doc.unwrap().color,
            "keeps the comment colour"
        );
        assert!(emphasis.italic);
        assert_eq!(emphasis.span_style().color, Color::hex(0x629755));
        assert_eq!(Highlight::default().span_style().color, theme::TEXT);
    }
}
