//! SVG pictures bigger than icons (D-384): a diagram in a document. Parsed
//! once with the bundled fonts (text is laid out by usvg, not the system),
//! then rasterized at whatever width it's shown at, into a [`Frame`] for a
//! [`Surface`](crate::Surface).

use std::sync::{Arc, OnceLock};

use resvg::usvg;

use crate::surface::Frame;

/// The fonts SVG text may use: the bundled UI font (Inter), for every
/// family a picture names.
fn options() -> &'static usvg::Options<'static> {
    static O: OnceLock<usvg::Options<'static>> = OnceLock::new();
    O.get_or_init(|| {
        let mut db = usvg::fontdb::Database::new();
        for data in [
            &include_bytes!("../fonts/Inter-Regular.ttf")[..],
            &include_bytes!("../fonts/Inter-Medium.ttf")[..],
            &include_bytes!("../fonts/Inter-Bold.ttf")[..],
        ] {
            db.load_font_data(data.to_vec());
        }
        db.set_sans_serif_family("Inter");
        let mut o = usvg::Options {
            font_family: "Inter".into(),
            ..Default::default()
        };
        o.fontdb = Arc::new(db);
        o
    })
}

/// A parsed SVG picture.
pub struct SvgImage {
    tree: usvg::Tree,
}

impl std::fmt::Debug for SvgImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (w, h) = self.size();
        write!(f, "SvgImage({w}x{h})")
    }
}

impl SvgImage {
    pub fn parse(svg: &str) -> Result<Self, String> {
        usvg::Tree::from_str(svg, options())
            .map(|tree| Self { tree })
            .map_err(|e| e.to_string())
    }

    /// Parsed with `fonts` (font files' bytes) as the only fonts its text
    /// may use (D-532: a font file's samples, drawn in that font).
    pub fn parse_with_fonts(svg: &str, fonts: &[Vec<u8>]) -> Result<Self, String> {
        let mut db = usvg::fontdb::Database::new();
        for f in fonts {
            db.load_font_data(f.clone());
        }
        let family = db
            .faces()
            .next()
            .and_then(|f| f.families.first().map(|(n, _)| n.clone()))
            .unwrap_or_default();
        let mut o = usvg::Options {
            font_family: family,
            ..Default::default()
        };
        o.fontdb = Arc::new(db);
        usvg::Tree::from_str(svg, &o)
            .map(|tree| Self { tree })
            .map_err(|e| e.to_string())
    }

    /// Its own size (CSS px).
    pub fn size(&self) -> (f32, f32) {
        let s = self.tree.size();
        (s.width(), s.height())
    }

    /// Rasterized to `width` pixels wide (its height in proportion), as a
    /// straight-alpha RGBA frame over a transparent background.
    pub fn rasterize(&self, width: u32) -> Option<Frame> {
        let (w, h) = self.size();
        if w <= 0.0 || h <= 0.0 || width == 0 {
            return None;
        }
        let scale = width as f32 / w;
        let height = ((h * scale).ceil() as u32).max(1);
        let mut pm = resvg::tiny_skia::Pixmap::new(width, height)?;
        resvg::render(
            &self.tree,
            resvg::tiny_skia::Transform::from_scale(scale, scale),
            &mut pm.as_mut(),
        );
        // tiny-skia's pixels are premultiplied; frames are straight.
        let mut px = pm.take();
        for p in px.as_chunks_mut::<4>().0 {
            let a = p[3];
            if a != 0 && a != 255 {
                for c in &mut p[..3] {
                    *c = ((*c as u16 * 255 + a as u16 / 2) / a as u16).min(255) as u8;
                }
            }
        }
        Some(Frame {
            width,
            height,
            pixels: px.into(),
            dirty: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_svg_with_text_rasterizes() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="50" viewBox="0 0 200 50"><rect x="0" y="0" width="200" height="50" fill="#336699"/><text x="10" y="30" font-family="Inter" font-size="16" fill="#ffffff">Hello</text></svg>"##;
        let img = SvgImage::parse(svg).unwrap();
        assert_eq!(img.size(), (200.0, 50.0));
        let f = img.rasterize(400).unwrap();
        assert_eq!((f.width, f.height), (400, 100));
        // The text drew: some pixels are white-ish over the blue.
        let white = f
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] > 200 && p[1] > 200 && p[2] > 200)
            .count();
        assert!(white > 50, "{white} text pixels");
        assert!(SvgImage::parse("not svg").is_err());
    }
}

/// A font file's faces (D-532): each one's family, style (`Bold Italic`),
/// weight and whether it's monospaced. Empty if it isn't a font.
pub fn font_faces(data: &[u8]) -> Vec<FontFace> {
    let mut db = usvg::fontdb::Database::new();
    db.load_font_data(data.to_vec());
    db.faces()
        .map(|f| {
            let style = match f.style {
                usvg::fontdb::Style::Normal => "",
                usvg::fontdb::Style::Italic => "Italic",
                usvg::fontdb::Style::Oblique => "Oblique",
            };
            FontFace {
                family: f
                    .families
                    .first()
                    .map(|(n, _)| n.clone())
                    .unwrap_or_default(),
                post_script: f.post_script_name.clone(),
                weight: f.weight.0,
                style: style.to_string(),
                monospaced: f.monospaced,
            }
        })
        .collect()
}

/// One face of a font file (see [`font_faces`]).
#[derive(Clone, Debug, PartialEq)]
pub struct FontFace {
    pub family: String,
    pub post_script: String,
    /// 100 (thin) to 900 (black); 400 regular.
    pub weight: u16,
    /// `Italic`, `Oblique`, or empty.
    pub style: String,
    pub monospaced: bool,
}
