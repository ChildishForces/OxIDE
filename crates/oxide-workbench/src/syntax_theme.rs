//! Syntax colours by tree-sitter capture name (D-077), IntelliJ Darcula.
//! Names are the tree-sitter convention, shared by every grammar, so this
//! names no language. A longer name falls back to its prefix
//! (`function.method` → `function`); unknown captures use the default text
//! colour. Semantic tokens from language servers map to the same names
//! (`LanguageServer::semantic_capture`).

use oxide_render::Color;
use oxide_ui::theme;

pub fn capture_color(name: &str) -> Option<Color> {
    let mut n = name;
    loop {
        if let Some(c) = exact(n) {
            return c;
        }
        n = &n[..n.rfind('.')?];
    }
}

/// `Some(None)`: known, default colour. `None`: unknown name.
fn exact(name: &str) -> Option<Option<Color>> {
    Some(match name {
        "keyword" | "variable.builtin" | "escape" | "storageclass" | "conditional" | "repeat"
        | "include" => Some(theme::KEYWORD),
        "string" | "character" => Some(theme::STRING),
        "comment" => Some(theme::COMMENT),
        "comment.documentation" => Some(Color::hex(0x629755)),
        "number" | "float" | "constant.builtin" | "boolean" => Some(theme::NUMBER),
        "function" | "function.method" | "method" => Some(theme::FUNCTION),
        "function.macro" | "macro" => Some(Color::hex(0x4eade5)),
        "type" | "type.builtin" | "constructor" => Some(theme::TYPE),
        "constant" | "property" | "field" => Some(Color::hex(0x9876aa)),
        "attribute" | "annotation" => Some(Color::hex(0xbbb529)),
        "label" | "lifetime" | "type.parameter" => Some(Color::hex(0x20999d)),
        // Unresolved references and invalid escapes (Darcula's red).
        "error" => Some(Color::hex(0xbc3f3c)),
        "punctuation" | "operator" | "variable" | "variable.parameter" | "module" => None,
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
    }
}
