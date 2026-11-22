//! SVG icons (D-112): parsed once, rasterized at the exact device size they
//! are drawn at, into the color atlas, and drawn as color sprites (the
//! glyph pipeline: no new primitive).

use std::sync::Arc;

use crate::atlas::{AtlasKind, GlyphEntry};
use crate::scene::{Color, Rect, Scene, Sprite};
use crate::text::TextSystem;

/// An icon: a parsed SVG. Cheap to clone; compare by `id`.
#[derive(Clone)]
pub struct Icon {
    id: u64,
    tree: Arc<resvg::usvg::Tree>,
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

impl Icon {
    /// Parse SVG source. `None` if it isn't valid SVG.
    pub fn from_svg(svg: &[u8]) -> Option<Self> {
        let tree = resvg::usvg::Tree::from_data(svg, &resvg::usvg::Options::default()).ok()?;
        Some(Self {
            id: fnv(svg),
            tree: Arc::new(tree),
        })
    }

    /// Its own size (the SVG's viewport), logical px.
    pub fn size(&self) -> (f32, f32) {
        let s = self.tree.size();
        (s.width(), s.height())
    }

    /// Rasterize at `px` × `px` device pixels: straight-alpha RGBA.
    pub(crate) fn rasterize(&self, px: u32) -> Option<Vec<u8>> {
        let mut pixmap = resvg::tiny_skia::Pixmap::new(px, px)?;
        let s = self.tree.size();
        let scale = px as f32 / s.width().max(s.height());
        resvg::render(
            &self.tree,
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
        let scale = scene.scale;
        let px = (size * scale).round().max(1.0) as u32;
        let entry = match self.icons.get(&(icon.id, px)) {
            Some(e) => *e,
            None => {
                let e = icon.rasterize(px).and_then(|data| {
                    let uv = self.color_atlas.allocate(px, px, data)?;
                    Some(GlyphEntry {
                        kind: AtlasKind::Color,
                        uv,
                        left: 0,
                        top: 0,
                    })
                });
                // Not cached when the atlas is full: retried after reset.
                if e.is_some() || !self.color_atlas.overflowed {
                    self.icons.insert((icon.id, px), e);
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

    const DOT: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16"><circle cx="8" cy="8" r="6" fill="#ff0000" fill-opacity="0.5"/></svg>"##;

    #[test]
    fn rasterizes_at_device_size_in_straight_alpha() {
        let icon = Icon::from_svg(DOT).unwrap();
        assert_eq!(icon.size(), (16.0, 16.0));
        let px = icon.rasterize(32).unwrap();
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
