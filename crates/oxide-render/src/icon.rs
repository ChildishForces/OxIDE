//! SVG icons (D-112): parsed once, rasterized at the exact device size they
//! are drawn at, into the color atlas, and drawn as color sprites (the
//! glyph pipeline: no new primitive).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

use crate::atlas::{AtlasKind, GlyphEntry};
use crate::scene::{Color, Rect, Scene, Sprite};
use crate::text::TextSystem;

/// An icon: a parsed SVG. Cheap to clone; compare by `id`.
#[derive(Clone)]
pub struct Icon {
    id: u64,
    tree: Arc<resvg::usvg::Tree>,
    /// The source, re-parsed with the theme's colours swapped in
    /// (`set_icon_palette`, D-339).
    svg: Arc<[u8]>,
}

/// Colour swaps for every icon (`0xRRGGBB` → `0xRRGGBB`), from the theme.
static PALETTE: RwLock<Vec<(u32, u32)>> = RwLock::new(Vec::new());
static PALETTE_GENERATION: AtomicU64 = AtomicU64::new(0);

/// Swap colours in every icon (D-339): a light theme recolours the dark
/// icon set. Icons re-rasterize when next drawn.
pub fn set_icon_palette(palette: Vec<(u32, u32)>) {
    let mut p = PALETTE.write().unwrap_or_else(|e| e.into_inner());
    if *p != palette {
        *p = palette;
        PALETTE_GENERATION.fetch_add(1, Ordering::AcqRel);
    }
}

pub(crate) fn icon_palette_generation() -> u64 {
    PALETTE_GENERATION.load(Ordering::Acquire)
}

/// `svg` with each `#rrggbb` in `palette` swapped (any case).
fn recolor(svg: &[u8], palette: &[(u32, u32)]) -> Vec<u8> {
    let mut out = svg.to_vec();
    let mut i = 0;
    while i + 7 <= out.len() {
        if out[i] == b'#'
            && out[i + 1..i + 7].iter().all(u8::is_ascii_hexdigit)
            && out.get(i + 7).is_none_or(|b| !b.is_ascii_hexdigit())
            && let Some(v) = std::str::from_utf8(&out[i + 1..i + 7])
                .ok()
                .and_then(|h| u32::from_str_radix(h, 16).ok())
            && let Some((_, to)) = palette.iter().find(|(from, _)| *from == v)
        {
            out[i + 1..i + 7].copy_from_slice(format!("{to:06X}").as_bytes());
            i += 7;
        } else {
            i += 1;
        }
    }
    out
}

impl std::fmt::Debug for Icon {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Icon({:016x})", self.id)
    }
}

impl PartialEq for Icon {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

/// FNV-1a: an icon's id from its source.
fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |h, b| {
        (h ^ *b as u64).wrapping_mul(0x100000001b3)
    })
}

/// How an icon's SVG is parsed: an `<image>` may embed its picture as a
/// `data:` URL, but never names a file. Icons come from plugins too, and a
/// path such as `/dev/zero` would be read without end.
fn options() -> resvg::usvg::Options<'static> {
    resvg::usvg::Options {
        image_href_resolver: resvg::usvg::ImageHrefResolver {
            resolve_data: resvg::usvg::ImageHrefResolver::default_data_resolver(),
            resolve_string: Box::new(|_, _| None),
        },
        ..Default::default()
    }
}

impl Icon {
    /// Parse SVG source. `None` if it isn't valid SVG.
    pub fn from_svg(svg: &[u8]) -> Option<Self> {
        let tree = resvg::usvg::Tree::from_data(svg, &options()).ok()?;
        Some(Self {
            id: fnv(svg),
            tree: Arc::new(tree),
            svg: svg.into(),
        })
    }

    /// Its own size (the SVG's viewport), logical px.
    pub fn size(&self) -> (f32, f32) {
        let s = self.tree.size();
        (s.width(), s.height())
    }

    /// Rasterize at `px` × `px` device pixels: straight-alpha RGBA. With
    /// `mono` (`0xRRGGBB`), its shape all in that colour.
    pub(crate) fn rasterize(&self, px: u32, mono: Option<u32>) -> Option<Vec<u8>> {
        let mut pixmap = resvg::tiny_skia::Pixmap::new(px, px)?;
        let palette = PALETTE.read().unwrap_or_else(|e| e.into_inner()).clone();
        let recolored = (!palette.is_empty())
            .then(|| resvg::usvg::Tree::from_data(&recolor(&self.svg, &palette), &options()).ok())
            .flatten();
        let tree = recolored.as_ref().unwrap_or(&self.tree);
        let s = tree.size();
        let scale = px as f32 / s.width().max(s.height());
        resvg::render(
            tree,
            resvg::tiny_skia::Transform::from_scale(scale, scale),
            &mut pixmap.as_mut(),
        );
        // tiny-skia is premultiplied; the color atlas is straight alpha.
        let mut data = pixmap.take();
        for p in data.as_chunks_mut::<4>().0 {
            let a = p[3] as u32;
            if a > 0 && a < 255 {
                for c in &mut p[..3] {
                    *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
                }
            }
            if let Some(c) = mono {
                p[..3].copy_from_slice(&c.to_be_bytes()[1..]);
            }
        }
        Some(data)
    }
}

impl TextSystem {
    /// Draw `icon` in a `size` × `size` logical px square at `origin`
    /// (top-left, snapped to device pixels), multiplied by `opacity`.
    pub fn paint_icon(
        &mut self,
        scene: &mut Scene,
        icon: &Icon,
        origin: (f32, f32),
        size: f32,
        opacity: f32,
    ) {
        self.icon_sprite(scene, icon, origin, size, None, opacity);
    }

    /// `paint_icon` with all of the icon in `color` (its alpha the
    /// opacity), whatever its own colours: on a fill they'd vanish on.
    pub fn paint_icon_in(
        &mut self,
        scene: &mut Scene,
        icon: &Icon,
        origin: (f32, f32),
        size: f32,
        color: Color,
    ) {
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
        let rgb = byte(color.r) << 16 | byte(color.g) << 8 | byte(color.b);
        self.icon_sprite(scene, icon, origin, size, Some(rgb), color.a);
    }

    fn icon_sprite(
        &mut self,
        scene: &mut Scene,
        icon: &Icon,
        origin: (f32, f32),
        size: f32,
        mono: Option<u32>,
        opacity: f32,
    ) {
        // Faded out: nothing to draw.
        if opacity <= 0.0 {
            return;
        }
        let scale = scene.scale;
        let px = (size * scale).round().max(1.0) as u32;
        let key = (icon.id, px, icon_palette_generation(), mono);
        let entry = match self.icons.get_mut(&key) {
            Some(e) => {
                if let Some(e) = e {
                    e.used = self.frame;
                }
                *e
            }
            None => {
                let e = icon.rasterize(px, mono).and_then(|data| {
                    let (uv, alloc) = self.place(AtlasKind::Color, px, px, data)?;
                    Some(GlyphEntry {
                        kind: AtlasKind::Color,
                        uv,
                        left: 0,
                        top: 0,
                        alloc,
                        used: self.frame,
                    })
                });
                // Not cached when the atlas is full: retried after reset.
                if e.is_some() || !self.color_atlas.overflowed {
                    self.icons.insert(key, e);
                }
                e
            }
        };
        let Some(entry) = entry else { return };
        let x = (origin.0 * scale).round();
        let y = (origin.1 * scale).round();
        let clip = scene.current_clip();
        let clip_px = Rect::new(
            clip.x * scale,
            clip.y * scale,
            clip.w * scale,
            clip.h * scale,
        );
        scene.sprite(
            AtlasKind::Color,
            Sprite {
                bounds: Rect::new(x, y, entry.uv.w, entry.uv.h),
                clip: clip_px,
                uv: entry.uv,
                color: Color::rgba(1.0, 1.0, 1.0, opacity),
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_icon_in_one_color_keeps_its_shape() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><circle cx="8" cy="8" r="5" fill="#CED0D6"/><rect width="4" height="4" fill="#ff0000"/></svg>"##;
        let icon = Icon::from_svg(svg).unwrap();
        let own = icon.rasterize(16, None).unwrap();
        let white = icon.rasterize(16, Some(0xfffffe)).unwrap();
        assert_ne!(own, white);
        for (o, w) in own.chunks(4).zip(white.chunks(4)) {
            assert_eq!(o[3], w[3], "the same shape");
            assert_eq!(w[..3], [0xff, 0xff, 0xfe]);
        }
    }

    #[test]
    fn an_icon_never_reads_a_file_it_names() {
        // `/dev/zero` never ends: reading it would hang the parse.
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="16" height="16"><image href="/dev/zero" width="16" height="16"/><image xlink:href="file:///dev/zero" width="16" height="16"/><rect width="4" height="4" fill="white"/></svg>"#;
        let icon = Icon::from_svg(svg).expect("still an icon");
        assert!(icon.rasterize(16, None).is_some());
    }

    #[test]
    fn recolors_whole_hex_colours_in_any_case() {
        let svg =
            br##"<path fill="#CED0D6" stroke="#ced0d6"/><path fill="#CED0D6AA" stop="#548AF7"/>"##;
        let out = recolor(svg, &[(0xced0d6, 0x6c707e)]);
        assert_eq!(
            std::str::from_utf8(&out).unwrap(),
            r##"<path fill="#6C707E" stroke="#6C707E"/><path fill="#CED0D6AA" stop="#548AF7"/>"##
        );
    }

    const DOT: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16"><circle cx="8" cy="8" r="6" fill="#ff0000" fill-opacity="0.5"/></svg>"##;

    #[test]
    fn rasterizes_at_device_size_in_straight_alpha() {
        let icon = Icon::from_svg(DOT).unwrap();
        assert_eq!(icon.size(), (16.0, 16.0));
        let px = icon.rasterize(32, None).unwrap();
        assert_eq!(px.len(), 32 * 32 * 4);
        // The centre: red at half alpha, un-premultiplied (not 128,0,0).
        let c = &px[(16 * 32 + 16) * 4..][..4];
        assert_eq!((c[0], c[1], c[2]), (255, 0, 0));
        assert!((120..=135).contains(&c[3]), "{c:?}");
        assert!(Icon::from_svg(b"not svg").is_none());
    }

    #[test]
    fn painting_caches_one_raster_per_device_size() {
        let mut text = TextSystem::new();
        let icon = Icon::from_svg(DOT).unwrap();
        let mut scene = Scene::new(2.0);
        text.paint_icon(&mut scene, &icon, (10.3, 4.0), 16.0, 1.0);
        text.paint_icon(&mut scene, &icon, (40.0, 4.0), 16.0, 1.0);
        assert_eq!(text.icons.len(), 1, "same size: one raster");
        assert_eq!(scene.sprite_count(), 2);
        let mut scene1 = Scene::new(1.0);
        text.paint_icon(&mut scene1, &icon, (0.0, 0.0), 16.0, 1.0);
        assert_eq!(text.icons.len(), 2, "another scale: its own raster");
    }
}
