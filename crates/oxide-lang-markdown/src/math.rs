//! TeX math in the preview (S25, IntelliJ's Markdown math): `$$…$$` and
//! ```` ```math ```` blocks drawn, as SVG, by `latex-rust` (pure Rust, its
//! own STIX Two Math outlines), in the preview's text colour.

use std::sync::OnceLock;

use latex_rust::{Color, Dim, MathFont, SvgOptions, latex_to_svg};
use oxide_workbench::language::DiagramColors;

/// The block's names (a code block's language, and the preview's `$$`).
pub const NAMES: [&str; 3] = ["math", "latex", "tex"];

fn font() -> Result<&'static MathFont, String> {
    static FONT: OnceLock<Result<MathFont, String>> = OnceLock::new();
    FONT.get_or_init(|| MathFont::stix_two_math().map_err(|e| e.to_string()))
        .as_ref()
        .map_err(Clone::clone)
}

/// `#rrggbb` as a colour (black if it isn't one).
fn color(hex: &str) -> Color {
    let h = hex.trim_start_matches('#');
    let byte = |i: usize| {
        h.get(i..i + 2)
            .and_then(|b| u8::from_str_radix(b, 16).ok())
            .unwrap_or(0)
    };
    Color::rgb(byte(0), byte(2), byte(4))
}

/// The formula as SVG, displayed (limits above and below), or why not.
pub fn render(source: &str, colors: &DiagramColors) -> Result<String, String> {
    let tex = source.trim();
    if tex.is_empty() {
        return Err("the formula is empty".into());
    }
    let options = SvgOptions {
        font_size_pt: Dim::from_i64(11),
        color: color(&colors.text),
        display: true,
    };
    latex_to_svg(tex, font()?, &options).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formulas_drawn() {
        let c = |s: &str| s.to_string();
        let colors = DiagramColors {
            dark: true,
            background: c("#1e1f22"),
            node: c("#000000"),
            node_border: c("#000000"),
            text: c("#a9b7c6"),
            line: c("#000000"),
            group: c("#000000"),
            note: c("#000000"),
            note_border: c("#000000"),
            accent: c("#000000"),
            font: c("Inter"),
        };
        let svg = render(r"\frac{a}{b} + \sum_{i=0}^n x_i", &colors).unwrap();
        assert!(svg.contains("<svg") && svg.contains("<path"), "{svg}");
        assert!(svg.to_ascii_lowercase().contains("#a9b7c6"), "its colour");
        assert!(render(r"\frac{a", &colors).is_err());
        assert!(render("  ", &colors).is_err());
    }
}
