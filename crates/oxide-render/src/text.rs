//! Text shaping (parley) and glyph rasterization (swash) into the atlas.

use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;

use parley::{
    FontContext, FontData, FontFamily, LayoutContext, LineHeight, PositionedLayoutItem,
    StyleProperty,
};
use swash::FontRef;
use swash::scale::{Render, ScaleContext, Source, StrikeWith, image::Content};
use swash::zeno::{Format, Vector};

use crate::atlas::{GlyphAtlas, GlyphKey};
use crate::scene::{Color, Rect, Scene, Sprite};

/// Horizontal subpixel positions per pixel. 4 is what most editors use:
/// enough to keep monospace advances even without quadrupling atlas use.
const SUBPIXEL_BINS: u8 = 4;

#[derive(Clone, Debug)]
pub struct TextStyle {
    /// CSS-style family list, e.g. `"JetBrains Mono, Menlo, monospace"`.
    pub family: Cow<'static, str>,
    /// Logical pixels.
    pub size: f32,
    /// Multiple of font size.
    pub line_height: f32,
}

#[derive(Clone, Copy, Debug)]
struct ShapedGlyph {
    font: u64,
    font_index: u32,
    id: u32,
    /// Physical px, relative to the line origin.
    x: f32,
    y: f32,
    size_px: f32,
    color: Color,
}

/// One line of shaped text, in physical pixels at the scale it was shaped for.
#[derive(Clone, Debug)]
pub struct ShapedLine {
    glyphs: Vec<ShapedGlyph>,
    /// Physical px.
    pub width: f32,
    /// Physical px from the line top to the baseline.
    pub baseline: f32,
    /// Physical px.
    pub height: f32,
}

pub struct TextSystem {
    font_cx: FontContext,
    layout_cx: LayoutContext<Color>,
    scale_cx: ScaleContext,
    /// Font blobs seen during shaping, keyed by blob id, for rasterization.
    fonts: HashMap<u64, FontData>,
    pub(crate) atlas: GlyphAtlas,
}

impl TextSystem {
    pub fn new() -> Self {
        Self {
            font_cx: FontContext::new(),
            layout_cx: LayoutContext::new(),
            scale_cx: ScaleContext::new(),
            fonts: HashMap::new(),
            atlas: GlyphAtlas::new(2048),
        }
    }

    /// Shape a single line. `spans` assigns colors to byte ranges; bytes not
    /// covered use `default_color`.
    pub fn shape_line(
        &mut self,
        text: &str,
        spans: &[(Range<usize>, Color)],
        default_color: Color,
        style: &TextStyle,
        scale: f32,
    ) -> ShapedLine {
        let mut builder = self
            .layout_cx
            .ranged_builder(&mut self.font_cx, text, scale, true);
        builder.push_default(StyleProperty::FontFamily(FontFamily::Source(
            style.family.clone(),
        )));
        builder.push_default(StyleProperty::FontSize(style.size));
        builder.push_default(StyleProperty::LineHeight(LineHeight::FontSizeRelative(
            style.line_height,
        )));
        builder.push_default(StyleProperty::Brush(default_color));
        for (range, color) in spans {
            builder.push(StyleProperty::Brush(*color), range.clone());
        }
        let mut layout = builder.build(text);
        layout.break_all_lines(None);

        let mut glyphs = Vec::new();
        let mut baseline = 0.0;
        let mut height = style.size * style.line_height * scale;
        if let Some(line) = layout.lines().next() {
            baseline = line.metrics().baseline;
            height = line.metrics().line_height;
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(run) = item else {
                    continue;
                };
                let color = run.style().brush;
                let font = run.run().font();
                let font_id = font.data.id();
                self.fonts.entry(font_id).or_insert_with(|| font.clone());
                let size_px = run.run().font_size();
                for glyph in run.positioned_glyphs() {
                    glyphs.push(ShapedGlyph {
                        font: font_id,
                        font_index: font.index,
                        id: glyph.id,
                        x: glyph.x,
                        y: glyph.y,
                        size_px,
                        color,
                    });
                }
            }
        }
        ShapedLine {
            glyphs,
            width: layout.width(),
            baseline,
            height,
        }
    }

    /// Emit sprites for `line` with its top-left at `origin` (logical px).
    pub fn paint_line(&mut self, scene: &mut Scene, line: &ShapedLine, origin: (f32, f32)) {
        self.paint_line_with_opacity(scene, line, origin, 1.0);
    }

    /// Like [`paint_line`](Self::paint_line), multiplying every glyph's alpha
    /// by `opacity` (for fades).
    pub fn paint_line_with_opacity(
        &mut self,
        scene: &mut Scene,
        line: &ShapedLine,
        origin: (f32, f32),
        opacity: f32,
    ) {
        let scale = scene.scale;
        let clip = scene.current_clip();
        let clip_px = Rect::new(
            clip.x * scale,
            clip.y * scale,
            clip.w * scale,
            clip.h * scale,
        );
        let ox = origin.0 * scale;
        // Snap the line vertically so baselines land on whole pixels.
        let oy = (origin.1 * scale).round();
        for g in &line.glyphs {
            let x = ox + g.x;
            if x > clip_px.x + clip_px.w || x + g.size_px * 2.0 < clip_px.x {
                continue;
            }
            let x_floor = x.floor();
            let subpixel = (((x - x_floor) * SUBPIXEL_BINS as f32) as u8).min(SUBPIXEL_BINS - 1);
            let key = GlyphKey {
                font: g.font,
                font_index: g.font_index,
                glyph: g.id,
                size_bits: g.size_px.to_bits(),
                subpixel,
            };
            let entry = match self.atlas.get(&key) {
                Some(entry) => entry,
                None => self.rasterize(key, g.size_px),
            };
            let Some(entry) = entry else { continue };
            let y = oy + g.y.round();
            scene.sprite(Sprite {
                bounds: Rect::new(
                    x_floor + entry.left as f32,
                    y - entry.top as f32,
                    entry.uv.w,
                    entry.uv.h,
                ),
                clip: clip_px,
                uv: entry.uv,
                color: g.color.with_alpha(g.color.a * opacity),
            });
        }
    }

    fn rasterize(&mut self, key: GlyphKey, size_px: f32) -> Option<crate::atlas::GlyphEntry> {
        let font = self.fonts.get(&key.font)?;
        let font_ref = FontRef::from_index(font.data.data(), key.font_index as usize)?;
        let mut scaler = self
            .scale_cx
            .builder(font_ref)
            .size(size_px)
            .hint(true)
            .build();
        let offset = key.subpixel as f32 / SUBPIXEL_BINS as f32;
        let image = Render::new(&[
            Source::ColorOutline(0),
            Source::ColorBitmap(StrikeWith::BestFit),
            Source::Outline,
        ])
        .format(Format::Alpha)
        .offset(Vector::new(offset, 0.0))
        .render(&mut scaler, key.glyph as u16)?;
        let p = image.placement;
        let data = match image.content {
            Content::Mask => image.data,
            // Color glyphs (emoji) need an RGBA atlas; until then draw their
            // alpha as a mask so they at least show up.
            Content::Color => image.data.as_chunks::<4>().0.iter().map(|px| px[3]).collect(),
            Content::SubpixelMask => image.data.as_chunks::<4>().0.iter().map(|px| px[1]).collect(),
        };
        self.atlas
            .insert(key, p.width, p.height, p.left, p.top, data)
    }

    pub fn atlas_glyphs(&self) -> usize {
        self.atlas.glyph_count()
    }

    pub fn atlas_occupancy(&self) -> f32 {
        self.atlas.occupancy()
    }
}

impl Default for TextSystem {
    fn default() -> Self {
        Self::new()
    }
}
