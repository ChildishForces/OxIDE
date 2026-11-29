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

    /// A collection's faces come out as fonts of their own (D-545): a
    /// `ttcf` of Inter's three, each face back with its weight and its
    /// characters.
    #[test]
    fn collections_split_into_faces() {
        let fonts: Vec<&[u8]> = vec![
            include_bytes!("../fonts/Inter-Regular.ttf"),
            include_bytes!("../fonts/Inter-Medium.ttf"),
            include_bytes!("../fonts/Inter-Bold.ttf"),
        ];
        // As `fixtures/viewers/generate.py` builds one.
        let head = 12 + 4 * fonts.len();
        let mut body = Vec::new();
        let mut offsets = Vec::new();
        for f in &fonts {
            let base = (head + body.len()) as u32;
            offsets.push(base);
            let mut d = f.to_vec();
            let n = u16::from_be_bytes([d[4], d[5]]) as usize;
            for i in 0..n {
                let at = 12 + 16 * i + 8;
                let off = u32::from_be_bytes(d[at..at + 4].try_into().unwrap());
                d[at..at + 4].copy_from_slice(&(off + base).to_be_bytes());
            }
            body.extend_from_slice(&d);
            body.resize(body.len().div_ceil(4) * 4, 0);
        }
        let mut ttc = b"ttcf".to_vec();
        ttc.extend_from_slice(&[0, 1, 0, 0]);
        ttc.extend_from_slice(&(fonts.len() as u32).to_be_bytes());
        for o in offsets {
            ttc.extend_from_slice(&o.to_be_bytes());
        }
        ttc.extend_from_slice(&body);
        assert_eq!(font_faces(&ttc).len(), 3);
        for (i, weight) in [400, 500, 700].into_iter().enumerate() {
            let face = font_face_bytes(&ttc, i).expect("a face");
            let faces = font_faces(&face);
            assert_eq!(faces.len(), 1);
            assert_eq!(faces[0].weight, weight);
            assert!(font_characters(&face, 0).contains(&'Ä'));
        }
        assert!(font_face_bytes(&ttc, 3).is_none());
    }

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

/// Face `index` of a font file as a font file of its own: a collection's
/// (`ttcf`) face with its tables copied out (D-545), so it can be
/// registered alone; any other file is itself (face 0 only).
pub fn font_face_bytes(data: &[u8], index: usize) -> Option<Vec<u8>> {
    let u32_at = |at: usize| -> Option<u32> {
        Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
    };
    let u16_at = |at: usize| -> Option<u16> {
        Some(u16::from_be_bytes(data.get(at..at + 2)?.try_into().ok()?))
    };
    if data.get(0..4) != Some(b"ttcf") {
        return (index == 0).then(|| data.to_vec());
    }
    let count = u32_at(8)? as usize;
    if index >= count {
        return None;
    }
    let start = u32_at(12 + 4 * index)? as usize;
    let tables = u16_at(start + 4)? as usize;
    // The header and table records, then each table, 4-byte aligned, at
    // its new offset.
    let head = 12 + 16 * tables;
    let mut out = data.get(start..start + head)?.to_vec();
    for i in 0..tables {
        let record = start + 12 + 16 * i;
        let (offset, len) = (u32_at(record + 8)? as usize, u32_at(record + 12)? as usize);
        let at = out.len();
        out.extend_from_slice(data.get(offset..offset + len)?);
        out.resize(out.len().div_ceil(4) * 4, 0);
        out[12 + 16 * i + 8..12 + 16 * i + 12].copy_from_slice(&(at as u32).to_be_bytes());
    }
    Some(out)
}

/// The characters a font file's face `index` has glyphs for, in order
/// (the font viewer's repertoire, D-545).
pub fn font_characters(data: &[u8], index: usize) -> Vec<char> {
    let Some(font) = swash::FontRef::from_index(data, index) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    font.charmap().enumerate(|c, glyph| {
        if glyph != 0
            && let Some(c) = char::from_u32(c)
        {
            out.push(c);
        }
    });
    out.sort_unstable();
    out.dedup();
    out
}

/// A variable font's axis (D-557): its tag (`wght`), its name in the font
/// ("Weight"), and its range and default.
#[derive(Clone, Debug, PartialEq)]
pub struct FontAxis {
    pub tag: String,
    pub name: String,
    pub min: f32,
    pub default: f32,
    pub max: f32,
}

/// A font file's face `index`'s variation axes (none for a static font),
/// hidden ones left out.
pub fn font_axes(data: &[u8], index: usize) -> Vec<FontAxis> {
    let Some(font) = swash::FontRef::from_index(data, index) else {
        return Vec::new();
    };
    font.variations()
        .filter(|v| !v.is_hidden())
        .map(|v| {
            let tag = String::from_utf8_lossy(&v.tag().to_be_bytes()).to_string();
            let named = font
                .localized_strings()
                .find_by_id(v.name_id(), None)
                .map(|s| s.to_string())
                .filter(|s| !s.trim().is_empty());
            let name = named.unwrap_or_else(|| {
                match tag.as_str() {
                    "wght" => "Weight",
                    "wdth" => "Width",
                    "opsz" => "Optical size",
                    "slnt" => "Slant",
                    "ital" => "Italic",
                    other => other,
                }
                .to_string()
            });
            FontAxis {
                tag,
                name,
                min: v.min_value(),
                default: v.default_value(),
                max: v.max_value(),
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
