//! Pictures drawn for the site in place of a page's text drawings.
//!
//! OxIDE's pages draw some things in a `text` block (box-drawing characters),
//! which is what its Documentation window can show. The site shows a picture
//! instead: an SVG in OxIDE's own colours, light or dark with the docs'
//! theme (`.tw` in `global.css`). A drawing is matched by its text exactly,
//! so when OxIDE changes one the page shows the new text until the picture
//! is redrawn (`the_figures_are_current` in the tests says so).

/// A text drawing and the picture shown for it.
pub struct Figure {
    /// The page it's on.
    pub page: &'static str,
    /// The drawing, as the page's fenced block has it.
    pub drawing: &'static str,
    pub svg: &'static str,
}

pub const FIGURES: &[Figure] = &[Figure {
    page: "tool-windows",
    drawing: include_str!("figures/tool-windows.txt"),
    svg: include_str!("figures/tool-windows.svg"),
}];

/// The picture for a fenced block, as HTML, if it's one of the drawings.
pub fn figure_html(lang: &str, code: &str) -> Option<String> {
    if !matches!(lang, "" | "text") {
        return None;
    }
    let code = normalize(code);
    FIGURES
        .iter()
        .find(|f| normalize(f.drawing) == code)
        .map(|f| format!("<figure class=\"figure\">{}</figure>", f.svg.trim()))
}

/// Lines without their trailing spaces, without blank lines around them.
fn normalize(s: &str) -> String {
    s.lines()
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n")
        .trim_matches('\n')
        .to_string()
}
