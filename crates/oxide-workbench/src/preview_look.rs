//! Previews' layout and look (S25, IntelliJ's Markdown settings, for
//! every rendered preview): beside the editor or below it, the preview's
//! font size (Increase, Decrease and Reset Preview Font Size), and custom
//! CSS, as a file and as rules, of which OxIDE's renderer takes the text's
//! size, families and colour and the page's background.

use oxide_render::Color;
use oxide_ui::kit::widgets::{Axis, DocLook};
use oxide_ui::kit::{Action, WidgetTree};

use crate::Workbench;
use crate::settings::{SettingDef, Settings};

pub const LAYOUT: &str = "editor.preview.layout";
pub const FONT_SIZE: &str = "editor.preview.font_size";
pub const CSS_FILE: &str = "editor.preview.css_file";
pub const CSS: &str = "editor.preview.css";

pub const INCREASE: Action = Action::new("preview.increaseFontSize");
pub const DECREASE: Action = Action::new("preview.decreaseFontSize");
pub const RESET: Action = Action::new("preview.resetFontSize");

const PAGE: &str = "Editor/Previews";

pub fn settings() -> Vec<SettingDef> {
    vec![
        SettingDef::choice(
            LAYOUT,
            "Preview layout",
            PAGE,
            &[("right", "Beside the editor"), ("below", "Below the editor")],
            "right",
        )
        .help("Where a file's rendered preview sits in its tab."),
        SettingDef::int(FONT_SIZE, "Preview font size", PAGE, 0, -6, 12)
            .help("Points added to the preview's text size (Increase and Decrease Preview Font Size change it)."),
        SettingDef::text(CSS_FILE, "Custom CSS file", PAGE, "")
            .help("A style sheet for previews, from the project's folder or a full path. Its `body` rule's `font-size`, `font-family`, `color` and `background`, and `code`'s or `pre`'s `font-family` and `font-size`, are used."),
        SettingDef::text(CSS, "Custom CSS rules", PAGE, "")
            .help("Rules added after the file's, e.g. `body { font-family: Georgia; }`."),
    ]
}

/// What the preview takes from CSS: the document's look and the page's
/// background.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    pub doc: DocLook,
    pub background: Option<Color>,
    pub below: bool,
}

/// A colour from its bytes (user CSS: not a theme colour).
fn rgb8(r: u8, g: u8, b: u8) -> Color {
    Color::hex(((r as u32) << 16) | ((g as u32) << 8) | b as u32)
}

/// `#rgb`, `#rrggbb`, `rgb(r, g, b)` or a few names.
fn color(v: &str) -> Option<Color> {
    let v = v.trim().to_ascii_lowercase();
    if let Some(h) = v.strip_prefix('#') {
        let h = if h.len() == 3 {
            h.chars().flat_map(|c| [c, c]).collect::<String>()
        } else {
            h.to_string()
        };
        if h.len() != 6 {
            return None;
        }
        let b = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
        return Some(rgb8(b(0)?, b(2)?, b(4)?));
    }
    if let Some(inner) = v.strip_prefix("rgb(").and_then(|s| s.strip_suffix(')')) {
        let n: Vec<u8> = inner
            .split(',')
            .filter_map(|p| p.trim().parse().ok())
            .collect();
        if let [r, g, b] = n[..] {
            return Some(rgb8(r, g, b));
        }
        return None;
    }
    Some(match v.as_str() {
        "black" => rgb8(0, 0, 0),
        "white" => rgb8(255, 255, 255),
        "gray" | "grey" => rgb8(128, 128, 128),
        _ => return None,
    })
}

/// A size in points from `16px`, `12pt`, `1.2em` (of 13 px).
fn size(v: &str) -> Option<f32> {
    let v = v.trim();
    let num = |s: &str| s.trim().parse::<f32>().ok();
    if let Some(n) = v.strip_suffix("px") {
        num(n)
    } else if let Some(n) = v.strip_suffix("pt") {
        num(n).map(|p| p * 4.0 / 3.0)
    } else if let Some(n) = v.strip_suffix("rem").or_else(|| v.strip_suffix("em")) {
        num(n).map(|e| e * oxide_ui::theme::UI_FONT_SIZE)
    } else {
        num(v)
    }
}

fn family(v: &str) -> String {
    v.split(',')
        .next()
        .unwrap_or("")
        .trim()
        .trim_matches(|c| c == '"' || c == '\'')
        .to_string()
}

/// The look `css` gives, over `base` points of text size.
pub fn from_css(css: &str) -> Look {
    let mut look = Look::default();
    // Comments out, then `selectors { declarations }`.
    let mut text = String::new();
    let mut rest = css;
    while let Some(i) = rest.find("/*") {
        text.push_str(&rest[..i]);
        rest = rest[i + 2..]
            .find("*/")
            .map_or("", |j| &rest[i + 2 + j + 2..]);
    }
    text.push_str(rest);
    for rule in text.split('}') {
        let Some((sel, body)) = rule.split_once('{') else {
            continue;
        };
        let sels: Vec<String> = sel
            .split(',')
            .map(|s| s.trim().to_ascii_lowercase())
            .collect();
        let page = sels
            .iter()
            .any(|s| matches!(s.as_str(), "body" | "html" | ":root" | "*"));
        let code = sels
            .iter()
            .any(|s| matches!(s.as_str(), "code" | "pre" | "pre code"));
        for decl in body.split(';') {
            let Some((k, v)) = decl.split_once(':') else {
                continue;
            };
            let (k, v) = (
                k.trim().to_ascii_lowercase(),
                v.trim().trim_end_matches("!important").trim(),
            );
            match (k.as_str(), page, code) {
                ("font-size", true, _) => {
                    if let Some(s) = size(v) {
                        look.doc.size = s - oxide_ui::theme::UI_FONT_SIZE;
                    }
                }
                ("font-family", true, _) => look.doc.family = Some(family(v)),
                ("color", true, _) => look.doc.color = color(v),
                ("background" | "background-color", true, _) => look.background = color(v),
                ("font-family", _, true) => look.doc.mono = Some(family(v)),
                ("font-size", _, true) => {
                    if let Some(s) = size(v) {
                        look.doc.mono_size = s - (oxide_ui::theme::UI_FONT_SIZE - 0.5);
                    }
                }
                _ => {}
            }
        }
    }
    look
}

/// The settings' look: the CSS file's, its rules', then the font size
/// setting on top.
pub fn current(s: &Settings, root: &std::path::Path) -> Look {
    let mut css = String::new();
    let file = s.text(CSS_FILE);
    if !file.trim().is_empty() {
        let p = std::path::Path::new(file.trim());
        let p = if p.is_absolute() {
            p.to_path_buf()
        } else {
            root.join(p)
        };
        css.push_str(&std::fs::read_to_string(p).unwrap_or_default());
        css.push('\n');
    }
    css.push_str(&s.text(CSS));
    let mut look = from_css(&css);
    look.doc.size += s.int(FONT_SIZE) as f32;
    look.below = s.text(LAYOUT) == "below";
    look
}

impl Workbench {
    /// The previews' look from the settings, applied to every open one
    /// (and kept for those opened later).
    pub(crate) fn apply_preview_look(&mut self, tree: &mut WidgetTree) {
        let look = current(&self.settings, &self.root_dir);
        let axis = if look.below {
            Axis::Vertical
        } else {
            Axis::Horizontal
        };
        self.editors
            .set_preview_look(tree, &look.doc, axis, look.background);
        for g in &mut self.other_groups {
            g.set_preview_look(tree, &look.doc, axis, look.background);
        }
    }

    /// Increase, Decrease or Reset Preview Font Size.
    pub(crate) fn preview_font_action(&mut self, tree: &mut WidgetTree, action: &Action) -> bool {
        let now = self.settings.int(FONT_SIZE);
        let to = if *action == INCREASE {
            (now + 1).min(12)
        } else if *action == DECREASE {
            (now - 1).max(-6)
        } else if *action == RESET {
            0
        } else {
            return false;
        };
        self.settings
            .set(FONT_SIZE, Some(to.into()), crate::settings::Scope::Global);
        self.save_settings();
        self.apply_preview_look(tree);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn css_read() {
        let l = from_css(
            "/* mine */ body { font-size: 16px; font-family: 'Georgia', serif; color: #ccc; background: #102030 }\npre, code { font-family: Menlo; font-size: 12pt }\nh1 { color: red }",
        );
        assert_eq!(l.doc.size, 16.0 - oxide_ui::theme::UI_FONT_SIZE);
        assert_eq!(l.doc.family.as_deref(), Some("Georgia"));
        assert_eq!(l.doc.color, Some(rgb8(0xcc, 0xcc, 0xcc)));
        assert_eq!(l.background, Some(rgb8(0x10, 0x20, 0x30)));
        assert_eq!(l.doc.mono.as_deref(), Some("Menlo"));
        assert_eq!(
            l.doc.mono_size,
            16.0 - (oxide_ui::theme::UI_FONT_SIZE - 0.5)
        );
        assert_eq!(from_css(""), Look::default());
        assert_eq!(color("rgb(1, 2, 3)"), Some(rgb8(1, 2, 3)));
    }
}
