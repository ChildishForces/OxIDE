//! Text shaping (parley) and glyph rasterization (swash) into the atlas.

use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;

use parley::{
    FontContext, FontData, FontFamily, FontStyle, FontWeight, LayoutContext, LineHeight,
    PositionedLayoutItem, StyleProperty,
};
use swash::FontRef;
use swash::scale::{Render, ScaleContext, Source, StrikeWith, image::Content};
use swash::zeno::{Angle, Format, Transform, Vector};

use crate::atlas::{Atlas, AtlasKind, GlyphEntry, GlyphKey};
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
    /// Multiple of font size; 0 for the font's own line height (ascent +
    /// descent + gap), as terminals use so box drawing joins up (D-135).
    pub line_height: f32,
    /// Put every character on a grid of whole device pixels (code in a
    /// monospace font, D-102): each cluster's advance is rounded, so every
    /// glyph lands at the same subpixel offset and the same letter always
    /// looks the same. Off for proportional UI text.
    pub cell_grid: bool,
    /// Font weight, CSS-style: 400 regular, 500 medium, 700 bold (D-128).
    pub weight: f32,
    /// The font's ligatures (`liga` and `calt`; JetBrains Mono's `->`
    /// arrows). Off sets both features off (D-589).
    pub ligatures: bool,
}

/// How a range of text looks: colour, font style and decorations.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SpanStyle {
    pub color: Color,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikethrough: bool,
    /// Another font family for the span (e.g. monospace inline code in
    /// prose); `None` keeps the style's.
    pub family: Option<&'static str>,
}

impl From<Color> for SpanStyle {
    fn from(color: Color) -> Self {
        Self {
            color,
            ..Self::default()
        }
    }
}

/// An underline or strikethrough, physical px relative to the line origin.
#[derive(Clone, Copy, Debug)]
struct Decoration {
    x0: f32,
    x1: f32,
    /// Centre of the stroke.
    y: f32,
    size: f32,
    color: Color,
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
    /// Synthetic italic (degrees) when the family has no italic face.
    skew: i8,
    /// Synthetic bold when the family has no bold face.
    embolden: bool,
    /// A variable font's instance (`TextSystem::coords`; 0: default).
    coords: u64,
}

/// Whether swash's emboldening would move this outline's edges inward:
/// its one-sum winding (all points chained) disagrees with the glyph's
/// real orientation (each closed contour's signed area, summed, as
/// FreeType's `FT_Outline_Get_Orientation`).
fn swash_thinks_reversed(points: &[swash::zeno::Point], verbs: &[swash::zeno::Verb]) -> bool {
    use swash::zeno::Verb;
    if points.is_empty() {
        return false;
    }
    // swash's sum (`compute_winding`): positive means winding 1.
    let mut naive = 0.0f32;
    let mut prev = points[points.len() - 1];
    for &p in points {
        naive += (p.y - prev.y) * (p.x + prev.x);
        prev = p;
    }
    // The same sum, contour by contour, each closed on itself.
    let mut real = 0.0f32;
    let (mut start, mut pos) = (0usize, 0usize);
    let close = |from: usize, to: usize, real: &mut f32| {
        if to > from + 1 {
            let pts = &points[from..to];
            let mut prev = pts[pts.len() - 1];
            for &p in pts {
                *real += (p.y - prev.y) * (p.x + prev.x);
                prev = p;
            }
        }
    };
    for v in verbs {
        match v {
            Verb::MoveTo => {
                close(start, pos, &mut real);
                start = pos;
                pos += 1;
            }
            Verb::LineTo => pos += 1,
            Verb::QuadTo => pos += 2,
            Verb::CurveTo => pos += 3,
            Verb::Close => {}
        }
    }
    close(start, pos.min(points.len()), &mut real);
    (naive > 0.0) != (real > 0.0)
}

/// Move a single line's clusters onto whole device pixels: each cluster
/// keeps its advance rounded (a monospace cell, 15.6 → 16 px at 2×; a
/// double-width character two of them). Glyphs and decorations move with
/// the cluster they start in. Assumes left-to-right text, as clusters do.
fn snap_to_grid(
    clusters: &mut [(u32, f32)],
    glyphs: &mut [ShapedGlyph],
    decorations: &mut [Decoration],
) {
    if clusters.len() < 2 {
        return;
    }
    let old: Vec<f32> = clusters.iter().map(|c| c.1).collect();
    let mut x = 0.0f32;
    for i in 0..clusters.len() {
        clusters[i].1 = x;
        if i + 1 < clusters.len() {
            x += (old[i + 1] - old[i]).round();
        }
    }
    // An old x → the new one: shifted with the cluster it falls in.
    let map = |ox: f32| {
        let i = old.partition_point(|&c| c <= ox + 0.01).saturating_sub(1);
        ox - old[i] + clusters[i].1
    };
    for g in glyphs.iter_mut() {
        g.x = map(g.x);
    }
    for d in decorations.iter_mut() {
        d.x0 = map(d.x0);
        d.x1 = map(d.x1);
    }
}

/// Text shaped once, to wrap at any width ([`TextSystem::prepare_block`],
/// D-268).
pub struct TextBlock {
    layout: parley::Layout<Color>,
    len: usize,
    /// Its text, for the widths its wrap holds at (`wrap_block_stable`).
    text: Box<str>,
    style: TextStyle,
    scale: f32,
}

impl TextBlock {
    /// The scale it was shaped at.
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// Its least width without breaking a word (its longest word, D-472)
    /// and its width on one line, in logical px. Words broken only where
    /// one can't fit (`prepare_block_breaking_words`) don't count: that's
    /// a last resort, not a width it wants.
    pub fn content_widths(&self) -> (f32, f32) {
        let w = self.layout.calculate_content_widths();
        let s = self.scale.max(f32::MIN_POSITIVE);
        (w.min / s, w.max / s)
    }
}

/// How much a glyph can be blurred (its Gaussian's sigma, physical px):
/// each step is a rasterization of its own, so a few, closer together
/// where the difference shows.
const BLURS: [f32; 9] = [0.0, 0.5, 1.0, 1.6, 2.4, 3.4, 4.6, 6.2, 8.0];
/// How many sigmas a blur reaches before there's nothing to see.
const BLUR_REACH: f32 = 2.5;

/// The step of [`BLURS`] nearest `sigma` (physical px).
fn blur_step(sigma: f32) -> u8 {
    (0..BLURS.len())
        .min_by(|a, b| {
            (BLURS[*a] - sigma)
                .abs()
                .total_cmp(&(BLURS[*b] - sigma).abs())
        })
        .unwrap_or(0) as u8
}

/// A `w`×`h` coverage mask blurred by a Gaussian: its new size, how much
/// it grew on each side, and the mask.
fn blurred(mask: &[u8], w: u32, h: u32, sigma: f32) -> (u32, u32, i32, Vec<u8>) {
    let pad = (sigma * BLUR_REACH).ceil() as usize;
    let (w, h) = (w as usize, h as usize);
    let (nw, nh) = (w + 2 * pad, h + 2 * pad);
    let mut kernel: Vec<f32> = (0..=2 * pad)
        .map(|i| (-(i as f32 - pad as f32).powi(2) / (2.0 * sigma * sigma)).exp())
        .collect();
    let sum: f32 = kernel.iter().sum();
    kernel.iter_mut().for_each(|k| *k /= sum);
    // Across, then down, spreading each pixel over its neighbors.
    let mut across = vec![0f32; nw * h];
    for y in 0..h {
        let row = &mut across[y * nw..][..nw];
        for x in 0..w {
            let v = mask[y * w + x] as f32;
            if v > 0.0 {
                for (o, k) in row[x..].iter_mut().zip(&kernel) {
                    *o += v * k;
                }
            }
        }
    }
    let mut out = vec![0f32; nw * nh];
    for y in 0..h {
        let row = &across[y * nw..][..nw];
        for (i, k) in kernel.iter().enumerate() {
            for (o, v) in out[(y + i) * nw..][..nw].iter_mut().zip(row) {
                *o += v * k;
            }
        }
    }
    let out = out.iter().map(|v| v.round().min(255.0) as u8).collect();
    (nw as u32, nh as u32, pad as i32, out)
}

/// One line of shaped text, in physical pixels at the scale it was shaped for.
#[derive(Clone, Debug)]
pub struct ShapedLine {
    glyphs: Vec<ShapedGlyph>,
    /// The scale it was shaped at (physical px per logical px).
    scale: f32,
    /// `(byte offset, x)` at the start of every cluster, in byte order, plus
    /// a final `(text.len(), width)` entry. Used for carets, selections and
    /// hit testing. Assumes left-to-right text (bidi is future work).
    clusters: Vec<(u32, f32)>,
    /// For wrapped blocks: each line's first byte and its top and bottom
    /// (physical px), for hit testing.
    rows: Vec<(u32, f32, f32)>,
    /// Each row's width (physical px), for selections that run to a
    /// wrapped row's end (D-359).
    row_widths: Vec<f32>,
    decorations: Vec<Decoration>,
    /// Physical px.
    pub width: f32,
    /// Physical px from the line top to the baseline.
    pub baseline: f32,
    /// Physical px.
    pub height: f32,
}

impl ShapedLine {
    /// Spread a monospace line's cells apart (a terminal's column width,
    /// S21): everything in the `n`th cell of width `cell` moved right by
    /// `n * extra` (physical px both).
    pub fn widen_cells(&mut self, cell: f32, extra: f32) {
        if cell <= 0.0 || extra == 0.0 {
            return;
        }
        let map = |x: f32| x + (x / cell + 0.01).floor().max(0.0) * extra;
        for c in &mut self.clusters {
            c.1 = map(c.1);
        }
        for g in &mut self.glyphs {
            g.x = map(g.x);
        }
        for d in &mut self.decorations {
            d.x0 = map(d.x0);
            d.x1 = map(d.x1);
        }
        self.width = map(self.width);
    }

    /// Its glyphs' ids, in order (tests of shaping).
    pub fn glyph_ids(&self) -> Vec<u32> {
        self.glyphs.iter().map(|g| g.id).collect()
    }

    /// X offset (physical px) of the caret before `byte`. Bytes inside a
    /// cluster map to the cluster's start.
    pub fn x_for_byte(&self, byte: usize) -> f32 {
        let i = self
            .clusters
            .partition_point(|&(b, _)| b as usize <= byte)
            .saturating_sub(1);
        self.clusters.get(i).map_or(0.0, |&(_, x)| x)
    }

    /// The byte under `(x, y)` (physical px from the block's origin) in a
    /// wrapped block: the line at `y`, then the cluster nearest `x`.
    pub fn byte_at(&self, x: f32, y: f32) -> usize {
        let row = self
            .rows
            .iter()
            .position(|&(_, top, bottom)| y >= top && y < bottom)
            .unwrap_or(self.rows.len().saturating_sub(1));
        let start = self.rows.get(row).map_or(0, |r| r.0);
        let end = self.rows.get(row + 1).map_or(u32::MAX, |r| r.0);
        let mut best = (f32::MAX, start as usize);
        for &(b, cx) in &self.clusters {
            if b >= start && b < end {
                let d = (cx - x).abs();
                if d < best.0 {
                    best = (d, b as usize);
                }
            }
        }
        best.1
    }

    /// The top and bottom (physical px) of the line holding `byte` in a
    /// wrapped block (the whole height for a single line).
    pub fn line_box(&self, byte: usize) -> (f32, f32) {
        let i = self
            .rows
            .partition_point(|r| r.0 as usize <= byte)
            .saturating_sub(1);
        self.rows.get(i).map_or((0.0, self.height), |r| (r.1, r.2))
    }

    /// The caret before `byte` (D-407): its x (physical px, from its
    /// row's start) and its row's top and bottom. Works for a single line
    /// and a wrapped block alike; at the end of a wrapped block it's after
    /// the last row's text (not at the widest row's end, as `x_for_byte`
    /// gives).
    pub fn caret_at(&self, byte: usize) -> (f32, f32, f32) {
        let (top, bottom) = self.line_box(byte);
        let len = self.clusters.last().map_or(0, |c| c.0 as usize);
        let x = if byte >= len && !self.rows.is_empty() {
            self.row_widths.last().copied().unwrap_or(self.width)
        } else {
            self.x_for_byte(byte)
        };
        (x, top, bottom)
    }

    /// How many rows a wrapped block has (1 for a single line).
    pub fn row_count(&self) -> usize {
        self.rows.len().max(1)
    }

    /// Where bytes `from..to` are, row by row (D-359: a selection):
    /// `(x0, x1, top, bottom)` in physical px from the block's origin; a
    /// range running on past a row's end takes the row to its end.
    pub fn spans(&self, from: usize, to: usize) -> Vec<(f32, f32, f32, f32)> {
        if from >= to {
            return Vec::new();
        }
        let len = self.clusters.last().map_or(0, |c| c.0 as usize);
        if self.rows.is_empty() {
            let x1 = if to >= len {
                self.width
            } else {
                self.x_for_byte(to)
            };
            return vec![(self.x_for_byte(from), x1, 0.0, self.height)];
        }
        let mut out = Vec::new();
        for (k, &(start, top, bottom)) in self.rows.iter().enumerate() {
            let start = start as usize;
            let end = self.rows.get(k + 1).map_or(usize::MAX, |r| r.0 as usize);
            let (s, e) = (from.max(start), to.min(end));
            if s >= e {
                continue;
            }
            let x0 = if s == start { 0.0 } else { self.x_for_byte(s) };
            let x1 = if e >= end || e >= len {
                self.row_widths.get(k).copied().unwrap_or(self.width)
            } else {
                self.x_for_byte(e)
            };
            out.push((x0, x1.max(x0), top, bottom));
        }
        out
    }

    /// Byte offset of the cluster boundary nearest to `x` (physical px).
    pub fn byte_for_x(&self, x: f32) -> usize {
        let mut best = (f32::MAX, 0);
        for &(b, cx) in &self.clusters {
            let d = (cx - x).abs();
            if d < best.0 {
                best = (d, b as usize);
            }
        }
        best.1
    }
}

/// How glyph outlines are rasterized (D-069). Changing it after glyphs are
/// cached needs a new `TextSystem`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlyphRendering {
    /// TrueType/CFF hinting (grid-fitting).
    pub hint: bool,
    /// Outline dilation, logical px, like macOS font smoothing.
    pub dilate: f32,
}

impl GlyphRendering {
    /// Match the platform's own text. On macOS that means Core Text: no
    /// hinting, and outlines dilated by 0.125 logical px (0.25 device px on
    /// Retina), measured against Core Text in `render-spike`'s
    /// `text-sample` (D-069). Elsewhere: hinted, undilated, until measured
    /// against those platforms' renderers.
    pub fn platform_default() -> Self {
        if cfg!(target_os = "macos") {
            Self {
                hint: false,
                dilate: 0.125,
            }
        } else {
            Self {
                hint: true,
                dilate: 0.0,
            }
        }
    }
}

pub struct TextSystem {
    /// See [`GlyphRendering`]; set before rendering anything.
    pub rendering: GlyphRendering,
    font_cx: FontContext,
    layout_cx: LayoutContext<Color>,
    scale_cx: ScaleContext,
    /// Font blobs seen during shaping, keyed by blob id, for rasterization.
    fonts: HashMap<u64, FontData>,
    /// Rasterization cache. `None` = glyph has no pixels (e.g. space).
    glyphs: HashMap<GlyphKey, Option<GlyphEntry>>,
    /// Rasterized icons (D-112) by (icon, device px), in the color atlas.
    /// Keyed by the icon palette's generation too (D-339).
    pub(crate) icons: HashMap<(u64, u32, u64, Option<u32>), Option<GlyphEntry>>,
    pub(crate) mask_atlas: Atlas,
    pub(crate) color_atlas: Atlas,
    /// Families registered from font files by [`TextSystem::register_font`].
    registered: std::collections::HashSet<String>,
    /// Variable fonts' instances by id (the hash of their normalized
    /// coordinates), for rasterizing their glyphs (D-557).
    coords: HashMap<u64, Vec<i16>>,
    /// Axis values for the next shaping only (`shape_line_varied`), as
    /// CSS's `font-variation-settings`.
    variations: Option<String>,
    /// Frames ended so far ([`end_frame`](Self::end_frame)): glyphs and
    /// icons note the one they were last drawn in, so a full atlas can
    /// evict those the current frame hasn't drawn (D-1083).
    pub(crate) frame: u64,
}

/// The installed font families whose regular face is fixed-pitch (the
/// font's own `post` table says so), sorted without case (D-589): the
/// editor font's choices. Read once, the first time it's asked (the
/// fonts' tables are memory-mapped, not parsed whole); [`warm_fonts`]
/// asks on a thread of its own so a Settings window opened later finds
/// it ready.
pub fn monospace_families() -> &'static [String] {
    static FAMILIES: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    FAMILIES.get_or_init(|| {
        let mut c = parley::fontique::Collection::new(Default::default());
        let names: Vec<String> = c.family_names().map(str::to_string).collect();
        let mut out: Vec<String> = names
            .into_iter()
            // System-private families (`.SF NS Mono`).
            .filter(|n| !n.starts_with('.'))
            .filter(|n| {
                let Some(family) = c.family_by_name(n) else {
                    return false;
                };
                let Some(font) = family.default_font() else {
                    return false;
                };
                let Some(blob) = font.load(None) else {
                    return false;
                };
                swash::FontRef::from_index(blob.as_ref(), font.index() as usize)
                    .is_some_and(|f| f.metrics(&[]).is_monospace)
            })
            .collect();
        out.sort_by_key(|n| n.to_lowercase());
        out.dedup();
        out
    })
}

/// Every installed font family (D-591), sorted without case, system-
/// private ones left out: the UI font's choices. Read once.
pub fn font_families() -> &'static [String] {
    static FAMILIES: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    FAMILIES.get_or_init(|| {
        let mut c = parley::fontique::Collection::new(Default::default());
        let mut out: Vec<String> = c
            .family_names()
            .filter(|n| !n.starts_with('.'))
            .map(str::to_string)
            .collect();
        out.sort_by_key(|n| n.to_lowercase());
        out.dedup();
        out
    })
}

/// Read [`monospace_families`] on a thread of its own (at startup).
pub fn warm_fonts() {
    let _ = std::thread::Builder::new().name("fonts".into()).spawn(|| {
        monospace_families();
    });
}

/// Fonts that ship with OxIDE (D-135): Inter, the UI font of IntelliJ's
/// New UI (SIL OFL 1.1, see `fonts/README.md`), so the UI looks the same
/// whether or not it's installed.
const BUNDLED_FONTS: [&[u8]; 3] = [
    include_bytes!("../fonts/Inter-Regular.ttf"),
    include_bytes!("../fonts/Inter-Medium.ttf"),
    include_bytes!("../fonts/Inter-Bold.ttf"),
];

/// A font that ships with OxIDE (S25: embedded in exported PDFs): Inter
/// Regular (0), Medium (1) or Bold (2).
pub fn bundled_font(i: usize) -> &'static [u8] {
    BUNDLED_FONTS[i.min(BUNDLED_FONTS.len() - 1)]
}

impl TextSystem {
    pub fn new() -> Self {
        let mut font_cx = FontContext::new();
        // parley forgets a font file not used in the last 128 layouts it
        // builds, and loads it again as a new blob: a new id, so its
        // shaping data and glyphs are made again (a fallback font, for ▸
        // or ⌥ in a line drawn now and then, took up to 300 ms each time).
        // A shared cache gives back the blob still held (`fonts` keeps
        // every one shaped with), id and all.
        font_cx.source_cache.make_shared();
        for data in BUNDLED_FONTS {
            font_cx
                .collection
                .register_fonts(parley::fontique::Blob::new(std::sync::Arc::new(data)), None);
        }
        Self {
            rendering: GlyphRendering::platform_default(),
            font_cx,
            layout_cx: LayoutContext::new(),
            scale_cx: ScaleContext::new(),
            fonts: HashMap::new(),
            glyphs: HashMap::new(),
            icons: HashMap::new(),
            mask_atlas: Atlas::new(2048, 1),
            color_atlas: Atlas::new(1024, 4),
            registered: std::collections::HashSet::new(),
            coords: HashMap::new(),
            variations: None,
            frame: 0,
        }
    }

    /// Make a font file's faces (`data`, one face: see [`font_face_bytes`]
    /// for a collection's) available to shape with as `family`, whatever
    /// the file calls itself, so it never mixes with an installed font of
    /// the same name (the font viewer, D-545). Once per family; later calls
    /// do nothing. Returns whether it registered any face.
    pub fn register_font(&mut self, family: &str, data: std::sync::Arc<Vec<u8>>) -> bool {
        if self.registered.contains(family) {
            return true;
        }
        let added = self.font_cx.collection.register_fonts(
            parley::fontique::Blob::new(data),
            Some(parley::fontique::FontInfoOverride {
                family_name: Some(family),
                ..Default::default()
            }),
        );
        self.registered.insert(family.to_string());
        !added.is_empty()
    }

    /// Small atlases, to exercise overflow handling in tests.
    #[doc(hidden)]
    pub fn with_atlas_sizes(mask: u32, color: u32) -> Self {
        let mut this = Self::new();
        this.mask_atlas = Atlas::new(mask, 1);
        this.color_atlas = Atlas::new(color, 4);
        this
    }

    /// Called by the renderer after a frame is submitted. If an atlas filled
    /// up during the frame, reset it so the next frame re-rasterizes only the
    /// glyphs it actually uses. Returns true if the caller should redraw
    /// (glyphs were missing from this frame).
    pub(crate) fn end_frame(&mut self) -> bool {
        self.frame += 1;
        let mut reset = false;
        for kind in [AtlasKind::Mask, AtlasKind::Color] {
            let atlas = match kind {
                AtlasKind::Mask => &mut self.mask_atlas,
                AtlasKind::Color => &mut self.color_atlas,
            };
            if atlas.overflowed {
                atlas.clear();
                self.glyphs.retain(|_, e| e.is_none_or(|e| e.kind != kind));
                if kind == AtlasKind::Color {
                    self.icons.clear();
                }
                reset = true;
            }
        }
        reset
    }

    /// For a scene painted and never rendered (a snapshot's frames while it
    /// waits, D-1083): as [`end_frame`](Self::end_frame) does after a
    /// rendered one, reset an atlas that filled up while painting it, so
    /// later frames find room. Returns whether one did (the scene is
    /// missing glyphs: paint it again before rendering it).
    pub fn discard_frame(&mut self) -> bool {
        self.end_frame()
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
        let spans: Vec<_> = spans
            .iter()
            .map(|(r, c)| (r.clone(), (*c).into()))
            .collect();
        self.shape_line_styled(text, &spans, default_color, style, scale)
    }

    /// Like [`shape_line`](Self::shape_line), with bold, italic and
    /// decorations too. A family without a bold or italic face gets
    /// synthetic ones.
    pub fn shape_line_styled(
        &mut self,
        text: &str,
        spans: &[(Range<usize>, SpanStyle)],
        default_color: Color,
        style: &TextStyle,
        scale: f32,
    ) -> ShapedLine {
        self.shape(text, spans, default_color, style, scale, None)
    }

    /// Like [`shape_line`](Self::shape_line), with a variable font's axes
    /// set (D-557): `variations` as CSS's `font-variation-settings`
    /// (`"wght" 650, "opsz" 32`). Its glyphs are rasterized at those
    /// values.
    pub fn shape_line_varied(
        &mut self,
        text: &str,
        color: Color,
        style: &TextStyle,
        variations: &str,
        scale: f32,
    ) -> ShapedLine {
        self.variations = (!variations.is_empty()).then(|| variations.to_string());
        let line = self.shape_line(text, &[], color, style, scale);
        self.variations = None;
        line
    }

    /// Shape a paragraph wrapped to `max_width` (logical px): one
    /// `ShapedLine` holding every line, `height` covering them all. For
    /// drawing only (carets and hit testing assume a single line).
    pub fn shape_block(
        &mut self,
        text: &str,
        spans: &[(Range<usize>, SpanStyle)],
        default_color: Color,
        style: &TextStyle,
        scale: f32,
        max_width: f32,
    ) -> ShapedLine {
        self.shape(
            text,
            spans,
            default_color,
            style,
            scale,
            Some(max_width * scale),
        )
    }

    /// A block of text shaped once (D-268), to wrap at any width with
    /// [`wrap_block`](Self::wrap_block): only line breaking runs again when
    /// the width changes, not shaping (fonts, fallback, glyphs), which is
    /// most of the cost.
    pub fn prepare_block(
        &mut self,
        text: &str,
        spans: &[(Range<usize>, SpanStyle)],
        default_color: Color,
        style: &TextStyle,
        scale: f32,
    ) -> TextBlock {
        TextBlock {
            layout: self.build(text, spans, default_color, style, scale, false),
            len: text.len(),
            text: text.into(),
            style: style.clone(),
            scale,
        }
    }

    /// [`prepare_block`](Self::prepare_block) whose words break where one
    /// is too long for a line of its own (CSS's `overflow-wrap:
    /// break-word`): a table's cell, which mustn't run into the next one.
    pub fn prepare_block_breaking_words(
        &mut self,
        text: &str,
        spans: &[(Range<usize>, SpanStyle)],
        default_color: Color,
        style: &TextStyle,
        scale: f32,
    ) -> TextBlock {
        TextBlock {
            layout: self.build(text, spans, default_color, style, scale, true),
            len: text.len(),
            text: text.into(),
            style: style.clone(),
            scale,
        }
    }

    /// [`wrap_block`](Self::wrap_block), and the widths (logical px) at
    /// which wrapping would give the same lines (D-286): an empty range if
    /// that can't be shown (a word broken mid-way).
    ///
    /// Greedy breaking keeps its breaks while every line still fits (down
    /// to the widest line's content) and no line could take the start of
    /// the next (up to a line's content plus the next line's first
    /// unbreakable stretch). That stretch is under-estimated, so the range
    /// is never wider than the truth: the next line's leading run of ASCII
    /// letters and digits (UAX #14 never breaks inside one), else its
    /// first cluster.
    pub fn wrap_block_stable(
        &mut self,
        block: &mut TextBlock,
        max_width: f32,
    ) -> (ShapedLine, Range<f32>) {
        let line = self.wrap_block(block, max_width);
        let s = block.scale;
        let none = max_width..max_width;
        let lines: Vec<_> = block.layout.lines().collect();
        let mut lo = 0.0f32;
        let mut hi = f32::INFINITY;
        for (i, l) in lines.iter().enumerate() {
            let m = l.metrics();
            let content = m.advance - m.hanging_advance;
            lo = lo.max(content);
            match l.break_reason() {
                parley::BreakReason::Emergency => return (line, none),
                parley::BreakReason::Regular => {
                    let Some(next) = lines.get(i + 1) else {
                        continue;
                    };
                    // The next line's clusters in order: its first one, then
                    // more while they're ASCII letters or digits.
                    let mut first = None;
                    let mut run = 0.0f32;
                    'items: for item in next.items() {
                        let parley::PositionedLayoutItem::GlyphRun(g) = item else {
                            break;
                        };
                        for c in g.run().visual_clusters() {
                            let r = c.text_range();
                            if !next.text_range().contains(&r.start) {
                                continue;
                            }
                            let alnum = block.text[r.clone()]
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric());
                            if first.is_none() {
                                first = Some(c.advance());
                            }
                            if !alnum {
                                break 'items;
                            }
                            run += c.advance();
                        }
                    }
                    let stretch = run.max(first.unwrap_or(0.0));
                    hi = hi.min(content + stretch);
                }
                _ => {}
            }
        }
        // Logical px; at least the width it was wrapped at.
        let (lo, hi) = (lo / s, hi / s);
        if !(lo <= max_width && max_width < hi) {
            return (line, none);
        }
        (line, lo..hi)
    }

    /// A prepared block wrapped to `max_width` (logical px), as
    /// [`shape_block`](Self::shape_block) would shape it.
    pub fn wrap_block(&mut self, block: &mut TextBlock, max_width: f32) -> ShapedLine {
        let w = Some(max_width * block.scale);
        self.extract(&mut block.layout, block.len, &block.style, block.scale, w)
    }

    fn shape(
        &mut self,
        text: &str,
        spans: &[(Range<usize>, SpanStyle)],
        default_color: Color,
        style: &TextStyle,
        scale: f32,
        max_width: Option<f32>,
    ) -> ShapedLine {
        let mut layout = self.build(text, spans, default_color, style, scale, false);
        self.extract(&mut layout, text.len(), style, scale, max_width)
    }

    /// `text` shaped with its styles: parley's layout, not yet broken
    /// into lines.
    fn build(
        &mut self,
        text: &str,
        spans: &[(Range<usize>, SpanStyle)],
        default_color: Color,
        style: &TextStyle,
        scale: f32,
        break_words: bool,
    ) -> parley::Layout<Color> {
        let mut builder = self
            .layout_cx
            .ranged_builder(&mut self.font_cx, text, scale, true);
        // Words and line breaks in scripts without spaces (D-1144).
        if crate::dictionaries::needed(text) {
            builder.set_dictionary_provider(
                crate::dictionaries::get().map(|d| d as &dyn parley::DictionaryProvider),
            );
        }
        builder.push_default(StyleProperty::FontFamily(FontFamily::Source(
            style.family.clone(),
        )));
        builder.push_default(StyleProperty::FontSize(style.size));
        // A variable font's axes (D-557).
        if let Some(v) = self.variations.take() {
            builder.push_default(StyleProperty::FontVariations(
                parley::FontVariations::Source(Cow::Owned(v)),
            ));
        }
        if style.weight != 400.0 {
            builder.push_default(StyleProperty::FontWeight(FontWeight::new(style.weight)));
        }
        // Ligatures off (D-589): both of the features fonts use for them.
        if !style.ligatures {
            builder.push_default(StyleProperty::FontFeatures(parley::FontFeatures::from(
                "\"liga\" 0, \"calt\" 0",
            )));
        }
        builder.push_default(StyleProperty::LineHeight(if style.line_height > 0.0 {
            LineHeight::FontSizeRelative(style.line_height)
        } else {
            LineHeight::MetricsRelative(1.0)
        }));
        builder.push_default(StyleProperty::Brush(default_color));
        if break_words {
            builder.push_default(StyleProperty::OverflowWrap(parley::OverflowWrap::BreakWord));
        }
        for (range, s) in spans {
            // Spans can be stale for a moment (an edit's line before its
            // re-parse lands, D-077): fit them to this text's characters
            // rather than slice inside one.
            let Some(range) = fit_to_chars(text, range) else {
                continue;
            };
            let range = &range;
            builder.push(StyleProperty::Brush(s.color), range.clone());
            if s.bold {
                builder.push(StyleProperty::FontWeight(FontWeight::BOLD), range.clone());
            }
            if s.italic {
                builder.push(StyleProperty::FontStyle(FontStyle::Italic), range.clone());
            }
            if s.underline {
                builder.push(StyleProperty::Underline(true), range.clone());
            }
            if s.strikethrough {
                builder.push(StyleProperty::Strikethrough(true), range.clone());
            }
            if let Some(f) = s.family {
                builder.push(
                    StyleProperty::FontFamily(FontFamily::Source(Cow::Borrowed(f))),
                    range.clone(),
                );
            }
        }
        builder.build(text)
    }

    /// A shaped layout broken into lines at `max_width` (physical px;
    /// `None`: one line), its glyphs, clusters and rows read out.
    fn extract(
        &mut self,
        layout: &mut parley::Layout<Color>,
        text_len: usize,
        style: &TextStyle,
        scale: f32,
        max_width: Option<f32>,
    ) -> ShapedLine {
        layout.break_all_lines(max_width);

        let mut glyphs = Vec::new();
        let mut clusters = Vec::new();
        let mut decorations = Vec::new();
        let mut rows = Vec::new();
        let mut row_widths = Vec::new();
        let mut top = 0.0f32;
        let mut last_run;
        let mut baseline = 0.0;
        let mut height = style.size * style.line_height * scale;
        for (n, line) in layout.lines().enumerate() {
            if n == 0 {
                baseline = line.metrics().baseline;
                height = line.metrics().line_height;
            }
            let lh = line.metrics().line_height;
            rows.push((line.text_range().start as u32, top, top + lh));
            row_widths.push(line.metrics().advance);
            top += lh;
            // A run wrapped over lines shows up on each with the same
            // index: record its clusters once per line.
            last_run = None;
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(run) = item else {
                    continue;
                };
                let color = run.style().brush;
                let font = run.run().font();
                let font_id = font.data.id();
                self.fonts.entry(font_id).or_insert_with(|| font.clone());
                let size_px = run.run().font_size();
                let synthesis = run.run().synthesis();
                let skew = synthesis.skew().unwrap_or(0.0).round() as i8;
                let embolden = synthesis.embolden();
                // A variable font's instance, by its coordinates (D-557).
                let normalized = run.run().normalized_coords();
                let coords = if normalized.iter().all(|c| c.to_bits() == 0) {
                    0
                } else {
                    let bits: Vec<i16> = normalized.iter().map(|c| c.to_bits()).collect();
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    std::hash::Hash::hash(&bits, &mut h);
                    let id = std::hash::Hasher::finish(&h) | 1;
                    self.coords.entry(id).or_insert(bits);
                    id
                };
                let metrics = run.run().font_metrics();
                let run_style = run.style();
                for (d, offset, size) in [
                    (
                        &run_style.underline,
                        metrics.underline_offset,
                        metrics.underline_size,
                    ),
                    (
                        &run_style.strikethrough,
                        metrics.strikethrough_offset,
                        metrics.strikethrough_size,
                    ),
                ] {
                    if let Some(d) = d {
                        let offset = d.offset.unwrap_or(offset);
                        let size = d.size.unwrap_or(size).max(1.0);
                        decorations.push(Decoration {
                            x0: run.offset(),
                            x1: run.offset() + run.advance(),
                            y: run.baseline() - offset,
                            size,
                            color: d.brush,
                        });
                    }
                }
                // A GlyphRun is one style span of a shaped Run, but
                // `run().visual_clusters()` walks the *whole* Run. Record
                // each Run's clusters once, starting at its first span.
                if last_run != Some(run.run().index()) {
                    last_run = Some(run.run().index());
                    let mut cx = run.offset();
                    for cluster in run.run().visual_clusters() {
                        clusters.push((cluster.text_range().start as u32, cx));
                        cx += cluster.advance();
                    }
                }
                for glyph in run.positioned_glyphs() {
                    glyphs.push(ShapedGlyph {
                        font: font_id,
                        font_index: font.index,
                        id: glyph.id,
                        x: glyph.x,
                        y: glyph.y,
                        size_px,
                        color,
                        skew,
                        embolden,
                        coords,
                    });
                }
            }
        }
        if max_width.is_some() {
            height = layout.height();
        }
        clusters.sort_by_key(|&(byte, _)| byte);
        clusters.push((text_len as u32, layout.width()));
        if style.cell_grid && max_width.is_none() {
            snap_to_grid(&mut clusters, &mut glyphs, &mut decorations);
        }
        let width = clusters.last().map_or(0.0, |c| c.1);
        ShapedLine {
            glyphs,
            scale,
            clusters,
            rows,
            row_widths,
            decorations,
            width,
            baseline,
            height,
        }
    }

    /// Emit sprites for `line` with its top-left at `origin` (logical px).
    pub fn paint_line(&mut self, scene: &mut Scene, line: &ShapedLine, origin: (f32, f32)) {
        self.paint_line_with_opacity(scene, line, origin, 1.0);
    }

    /// Like [`paint_line`](Self::paint_line), fading out to the right: in
    /// full up to `from`, then fading linearly to nothing at `to` (logical
    /// px), nothing after. Each device pixel's column is painted at its own
    /// opacity (its own clip), so the fade is smooth across a glyph and
    /// shows whatever is under the text, whatever its colour.
    pub fn paint_line_fading_out(
        &mut self,
        scene: &mut Scene,
        line: &ShapedLine,
        origin: (f32, f32),
        from: f32,
        to: f32,
    ) {
        let scale = scene.scale;
        let from = (from * scale).round() / scale;
        let to = ((to * scale).round() / scale).max(from);
        // Generous vertically: ink above and below the line box.
        let (top, h) = (origin.1 - line.height / scale, 3.0 * line.height / scale);
        let left = origin.0 - line.height / scale;
        scene.push_clip(Rect::new(left, top, (from - left).max(0.0), h));
        self.paint_line(scene, line, origin);
        scene.pop_clip();
        let steps = ((to - from) * scale).round() as usize;
        for i in 0..steps {
            let x = from + i as f32 / scale;
            // The column's middle, so the last one isn't quite nothing.
            let opacity = 1.0 - (i as f32 + 0.5) / steps as f32;
            scene.push_clip(Rect::new(x, top, 1.0 / scale, h));
            self.paint_line_with_opacity(scene, line, origin, opacity);
            scene.pop_clip();
        }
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
        self.paint_glyphs(scene, line, origin, 0.0, |_| (opacity, 0.0));
    }

    /// Like [`paint_line`](Self::paint_line), each glyph with the opacity
    /// and blur (its Gaussian's sigma, logical px, up to
    /// [`max_blur`](Self::max_blur)) that `look` gives for where it starts
    /// in the line (physical px, as `x_for_byte`): words coming into focus
    /// as they arrive. A blurred glyph is a rasterization of its own, at
    /// one of a few strengths; color glyphs (emoji) only fade.
    pub fn paint_line_focusing(
        &mut self,
        scene: &mut Scene,
        line: &ShapedLine,
        origin: (f32, f32),
        look: impl Fn(f32) -> (f32, f32),
    ) {
        let spread = BLURS[BLURS.len() - 1] * BLUR_REACH / scene.scale;
        self.paint_glyphs(scene, line, origin, spread, look);
    }

    /// The most a glyph is blurred at `scale` (sigma, logical px).
    pub fn max_blur(scale: f32) -> f32 {
        BLURS[BLURS.len() - 1] / scale
    }

    /// `spread`: how far past its usual ink a glyph may reach (logical px).
    fn paint_glyphs(
        &mut self,
        scene: &mut Scene,
        line: &ShapedLine,
        origin: (f32, f32),
        spread: f32,
        look: impl Fn(f32) -> (f32, f32),
    ) {
        let scale = scene.scale;
        // Wholly outside what this frame repaints (D-366): nothing to
        // submit. A margin of the line's height allows for ink past the
        // pen and above or below the line box.
        if line.width > 0.0 && line.height > 0.0 {
            let m = line.height / scale;
            let area = Rect::new(
                origin.0 - m - spread,
                origin.1 - m / 2.0 - spread,
                line.width / scale + 3.0 * m + 2.0 * spread,
                line.height / scale + m + 2.0 * spread,
            );
            if !scene.shows(area) {
                return;
            }
        }
        let clip = scene.current_clip();
        let clip_px = Rect::new(
            clip.x * scale,
            clip.y * scale,
            clip.w * scale,
            clip.h * scale,
        );
        let ox = origin.0 * scale;
        // The scene's origin moves sprites as they're added (D-427), and
        // the clip already: the clip test below needs the moved x.
        let shift = (scene.origin().0 * scale).round();
        // Snap the line vertically so baselines land on whole pixels.
        let oy = (origin.1 * scale).round();
        // Decorations: whole device pixels thick, on whole pixels.
        for d in &line.decorations {
            let opacity = look(d.x0).0;
            let size = d.size.round().max(1.0);
            let y = (oy + d.y - size / 2.0).round();
            let color = d.color.with_alpha(d.color.a * opacity);
            scene.quad(crate::scene::Quad::fill(
                Rect::new(
                    (ox + d.x0) / scale,
                    y / scale,
                    (d.x1 - d.x0) / scale,
                    size / scale,
                ),
                color,
            ));
        }
        for g in &line.glyphs {
            let x = ox + g.x;
            // Skip glyphs wholly outside the clip, allowing for ink on
            // either side of the pen: a contextual alternate (JetBrains
            // Mono's second `:` of `::`) draws left of its pen, and was
            // skipped when its pen was just past a partial redraw's edge
            // though its ink was inside (D-142).
            let sx = x + shift;
            let reach = spread * scale;
            if sx - g.size_px - reach > clip_px.x + clip_px.w
                || sx + g.size_px * 2.0 + reach < clip_px.x
            {
                continue;
            }
            let (opacity, blur) = look(g.x);
            if opacity <= 0.0 {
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
                dilate: (self.rendering.dilate * line.scale * 256.0).round() as u16,
                skew: g.skew,
                embolden: g.embolden,
                coords: g.coords,
                blur: if blur > 0.0 {
                    blur_step(blur * scale)
                } else {
                    0
                },
            };
            let entry = match self.glyphs.get_mut(&key) {
                Some(entry) => {
                    if let Some(e) = entry {
                        e.used = self.frame;
                    }
                    *entry
                }
                None => self.rasterize(key, g.size_px),
            };
            let Some(entry) = entry else { continue };
            let y = oy + g.y.round();
            // Color glyphs keep their own colors; only opacity applies.
            let color = match entry.kind {
                AtlasKind::Mask => g.color.with_alpha(g.color.a * opacity),
                AtlasKind::Color => Color::rgba(1.0, 1.0, 1.0, opacity),
            };
            scene.sprite(
                entry.kind,
                Sprite {
                    bounds: Rect::new(
                        x_floor + entry.left as f32,
                        y - entry.top as f32,
                        entry.uv.w,
                        entry.uv.h,
                    ),
                    clip: clip_px,
                    uv: entry.uv,
                    color,
                },
            );
        }
    }

    /// Rasterize `key` and place it in the right atlas. Caches the result,
    /// except when the atlas is full (so the glyph is retried after reset).
    fn rasterize(&mut self, key: GlyphKey, size_px: f32) -> Option<GlyphEntry> {
        let image = self.render_glyph(key, size_px)?;
        let p = image.placement;
        if p.width == 0 || p.height == 0 {
            self.glyphs.insert(key, None);
            return None;
        }
        let (kind, data) = match image.content {
            Content::Mask => (AtlasKind::Mask, image.data),
            Content::Color => (AtlasKind::Color, image.data),
            // Not requested (we render Format::Alpha); keep the green channel.
            Content::SubpixelMask => (
                AtlasKind::Mask,
                image
                    .data
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|px| px[1])
                    .collect(),
            ),
        };
        let sigma = BLURS[key.blur as usize];
        let (w, h, pad, data) = if sigma > 0.0 && kind == AtlasKind::Mask {
            blurred(&data, p.width, p.height, sigma)
        } else {
            (p.width, p.height, 0, data)
        };
        let (uv, alloc) = self.place(kind, w, h, data)?;
        let entry = GlyphEntry {
            kind,
            uv,
            left: p.left - pad,
            top: p.top + pad,
            alloc,
            used: self.frame,
        };
        self.glyphs.insert(key, Some(entry));
        Some(entry)
    }

    /// Room in `kind`'s atlas for a `w`×`h` image, its upload queued. When
    /// the atlas is full, the glyphs and icons this frame hasn't drawn are
    /// evicted to make room (D-1083): the old instances of a variable
    /// font's glyphs while its sliders move, text no longer on screen.
    /// Only if it's still full (this frame alone fills it) does it set
    /// `overflowed`, for the reset after the frame (D-019).
    pub(crate) fn place(
        &mut self,
        kind: AtlasKind,
        w: u32,
        h: u32,
        data: Vec<u8>,
    ) -> Option<(Rect, etagere::AllocId)> {
        let atlas = match kind {
            AtlasKind::Mask => &mut self.mask_atlas,
            AtlasKind::Color => &mut self.color_atlas,
        };
        let data = match atlas.allocate(w, h, data) {
            Ok(placed) => return Some(placed),
            Err(data) => data,
        };
        if atlas.overflowed {
            // Already evicted what it could this frame.
            return None;
        }
        // Nothing drawn this frame refers to an entry it hasn't drawn, and
        // frames already submitted read the atlas before new uploads land.
        let frame = self.frame;
        let mut evict = |e: &Option<GlyphEntry>| match e {
            Some(e) if e.kind == kind && e.used < frame => {
                atlas.deallocate(e.alloc);
                false
            }
            _ => true,
        };
        self.glyphs.retain(|_, e| evict(e));
        if kind == AtlasKind::Color {
            self.icons.retain(|_, e| evict(e));
        }
        match atlas.allocate(w, h, data) {
            Ok(placed) => Some(placed),
            Err(_) => {
                atlas.overflowed = true;
                None
            }
        }
    }

    /// The glyph's image from swash: offset to its subpixel bin, skewed,
    /// dilated (growing, whatever swash makes of its winding, D-103).
    fn render_glyph(&mut self, key: GlyphKey, size_px: f32) -> Option<swash::scale::image::Image> {
        let font = self.fonts.get(&key.font)?;
        let font_ref = FontRef::from_index(font.data.data(), key.font_index as usize)?;
        let hint = self.rendering.hint;
        // Synthetic bold: about 1/24 of the size, as browsers do.
        let mut embolden =
            key.dilate as f32 / 256.0 + if key.embolden { size_px / 24.0 } else { 0.0 };
        let coords = self.coords.get(&key.coords).cloned().unwrap_or_default();
        let mut scaler = self
            .scale_cx
            .builder(font_ref)
            .size(size_px)
            .hint(hint)
            .normalized_coords(coords.iter())
            .build();
        // swash decides which way is "outward" from one winding sum over
        // all points, contours chained together; for a glyph in pieces (an
        // `i`'s dot and stem) that can come out backwards and thin the
        // glyph instead (D-103). Where it disagrees with the real
        // orientation, flip the strength so it grows.
        if embolden != 0.0
            && let Some(outline) = scaler.scale_outline(key.glyph as u16)
            && swash_thinks_reversed(outline.points(), outline.verbs())
        {
            embolden = -embolden;
        }
        let offset = key.subpixel as f32 / SUBPIXEL_BINS as f32;
        Render::new(&[
            Source::ColorOutline(0),
            Source::ColorBitmap(StrikeWith::BestFit),
            Source::Outline,
        ])
        .format(Format::Alpha)
        .offset(Vector::new(offset, 0.0))
        .transform((key.skew != 0).then(|| {
            Transform::skew(
                Angle::from_degrees(key.skew as f32),
                Angle::from_degrees(0.0),
            )
        }))
        .embolden(embolden)
        .render(&mut scaler, key.glyph as u16)
    }

    /// Number of cached glyph rasterizations (including empty glyphs).
    pub fn atlas_glyphs(&self) -> usize {
        self.glyphs.len()
    }

    /// Mask atlas occupancy, `0.0..=1.0`.
    pub fn atlas_occupancy(&self) -> f32 {
        self.mask_atlas.occupancy()
    }
}

impl Default for TextSystem {
    fn default() -> Self {
        Self::new()
    }
}

/// `range` within `text`, widened to whole characters; `None` if empty.
fn fit_to_chars(text: &str, range: &Range<usize>) -> Option<Range<usize>> {
    let mut start = range.start.min(text.len());
    while !text.is_char_boundary(start) {
        start -= 1;
    }
    let mut end = range.end.min(text.len());
    while !text.is_char_boundary(end) {
        end += 1;
    }
    (start < end).then_some(start..end)
}

#[cfg(test)]
mod tests {
    /// The editor's font choices (D-589): fixed-pitch families only, in
    /// order. Menlo ships with macOS; Helvetica isn't fixed-pitch.
    #[test]
    fn monospace_families_are_fixed_pitch() {
        let all = monospace_families();
        let lower: Vec<String> = all.iter().map(|n| n.to_lowercase()).collect();
        assert!(lower.windows(2).all(|w| w[0] <= w[1]), "sorted");
        #[cfg(target_os = "macos")]
        {
            assert!(all.iter().any(|n| n == "Menlo"), "{all:?}");
            assert!(!all.iter().any(|n| n == "Helvetica"));
        }
    }

    /// Ligatures off (D-589): JetBrains Mono's `->` is drawn with other
    /// glyphs than with them on (where the font is installed).
    #[test]
    fn ligatures_can_be_turned_off() {
        let mut t = TextSystem::new();
        if !monospace_families().iter().any(|n| n == "JetBrains Mono") {
            return;
        }
        let mut style = TextStyle {
            family: "JetBrains Mono".into(),
            size: 13.0,
            line_height: 1.3,
            cell_grid: true,
            weight: 400.0,
            ligatures: true,
        };
        let white = Color::hex(0xffffff);
        let on = t.shape_line("a->b", &[], white, &style, 2.0);
        style.ligatures = false;
        let off = t.shape_line("a->b", &[], white, &style, 2.0);
        // Its arrows are contextual alternates: other glyphs, as many.
        assert_ne!(on.glyph_ids(), off.glyph_ids());
    }

    use super::*;

    /// A variable font (D-557): its axes read; heavier at 900 than at 100,
    /// in its advances (parley) and its ink (swash, at the instance's
    /// coordinates).
    #[test]
    fn variable_fonts_shape_and_draw_at_their_axes() {
        let data = include_bytes!("../../../fixtures/viewers/fonts/InterVariable.ttf").to_vec();
        let axes = crate::font_axes(&data, 0);
        let tags: Vec<_> = axes.iter().map(|a| a.tag.as_str()).collect();
        assert!(tags.contains(&"wght") && tags.contains(&"opsz"), "{tags:?}");
        let w = axes.iter().find(|a| a.tag == "wght").unwrap();
        assert_eq!((w.min, w.max), (100.0, 900.0));
        let mut text = TextSystem::new();
        assert!(text.register_font("VarTest", std::sync::Arc::new(data)));
        let style = TextStyle {
            family: "VarTest".into(),
            size: 40.0,
            line_height: 1.2,
            cell_grid: false,
            weight: 400.0,
            ligatures: true,
        };
        let thin =
            text.shape_line_varied("Wide", Color::hex(0xffffff), &style, "\"wght\" 100", 1.0);
        let bold =
            text.shape_line_varied("Wide", Color::hex(0xffffff), &style, "\"wght\" 900", 1.0);
        assert!(
            bold.width > thin.width + 4.0,
            "{} vs {}",
            thin.width,
            bold.width
        );
        assert!(bold.glyphs.iter().all(|g| g.coords != 0), "an instance");
        let ink = |text: &mut TextSystem, line: &ShapedLine| -> u64 {
            line.glyphs
                .iter()
                .map(|g| {
                    let key = GlyphKey {
                        font: g.font,
                        font_index: g.font_index,
                        glyph: g.id,
                        size_bits: g.size_px.to_bits(),
                        subpixel: 0,
                        dilate: 0,
                        skew: 0,
                        embolden: false,
                        coords: g.coords,
                        blur: 0,
                    };
                    text.render_glyph(key, g.size_px)
                        .map_or(0, |i| i.data.iter().map(|&b| b as u64).sum())
                })
                .sum()
        };
        let (a, b) = (ink(&mut text, &thin), ink(&mut text, &bold));
        assert!(b > a * 2, "ink {a} vs {b}");
    }

    /// A block shaped once and wrapped at several widths (D-268) gives
    /// what shaping it afresh at each width does, back and forth.
    #[test]
    fn a_prepared_block_wraps_as_shaping_afresh_does() {
        let mut ts = TextSystem::new();
        let text = "The state lives in an Arc<Mutex<_>>, shared by every handler, which is fine for a small service but would want a real store later on.";
        let spans = [(
            4..9,
            SpanStyle {
                bold: true,
                ..Default::default()
            },
        )];
        let white = Color::rgba(1.0, 1.0, 1.0, 1.0);
        let mut block = ts.prepare_block(text, &spans, white, &style(), 2.0);
        for w in [300.0, 120.0, 520.0, 300.0, 80.0] {
            let fresh = ts.shape_block(text, &spans, white, &style(), 2.0, w);
            let wrapped = ts.wrap_block(&mut block, w);
            assert_eq!(wrapped.rows, fresh.rows, "rows at {w}");
            assert_eq!(wrapped.clusters, fresh.clusters, "clusters at {w}");
            assert_eq!(wrapped.glyphs.len(), fresh.glyphs.len());
            assert!(
                wrapped
                    .glyphs
                    .iter()
                    .zip(&fresh.glyphs)
                    .all(|(a, b)| a.id == b.id && a.x == b.x && a.y == b.y)
            );
            assert_eq!((wrapped.width, wrapped.height), (fresh.width, fresh.height));
        }
    }

    /// Thai, written without spaces, wraps between its words (D-1144): the
    /// dictionaries are read from the file the build wrote. Without them
    /// the sentence has no break opportunity and stays on one row.
    #[test]
    fn thai_wraps_between_words() {
        let words = [
            "ภาษา",
            "ไทย",
            "ไม่",
            "มี",
            "การ",
            "เว้น",
            "วรรค",
            "ระหว่าง",
            "คำ",
        ];
        let text = words.concat();
        let starts: Vec<u32> = words
            .iter()
            .scan(0, |at, w| {
                let s = *at;
                *at += w.len() as u32;
                Some(s)
            })
            .collect();
        let mut ts = TextSystem::new();
        let white = Color::rgba(1.0, 1.0, 1.0, 1.0);
        let whole = ts.shape_line(&text, &[], white, &style(), 1.0);
        let wrapped = ts.shape_block(&text, &[], white, &style(), 1.0, whole.width / 2.5);
        assert!(wrapped.row_count() >= 3, "{} rows", wrapped.row_count());
        for (start, _, _) in &wrapped.rows {
            assert!(
                starts.contains(start),
                "a row starts at byte {start}, inside a word"
            );
        }
    }

    /// Wrapping anywhere in the range `wrap_block_stable` gives (D-286)
    /// yields the same lines as at the width it was asked for: swept over
    /// widths in half pixels, with words of all lengths, punctuation,
    /// hyphens, a URL, CJK, a code span in another font, bold, and a hard
    /// line break, in a proportional font and a monospaced one.
    #[test]
    fn a_wrap_holds_across_its_stable_widths() {
        let mut ts = TextSystem::new();
        let text = "The handler takes the shared state from an `Arc<Mutex<_>>`, locks it for as short a time as it can — well-behaved, mostly — and clones what it needs (see https://example.com/docs/state-management?x=1) before awaiting anything. 状态在处理程序之间共享，这对小型服务来说没问题。 Supercalifragilisticexpialidocious words and a1b2c3d4e5 numbers.\nA second line after a hard break.";
        let code = text.find("`Arc").unwrap();
        let spans = [
            (
                4..11,
                SpanStyle {
                    bold: true,
                    ..Default::default()
                },
            ),
            (
                code..code + 15,
                SpanStyle {
                    family: Some("Menlo"),
                    ..Default::default()
                },
            ),
        ];
        let white = Color::rgba(1.0, 1.0, 1.0, 1.0);
        let proportional = TextStyle {
            family: Cow::Borrowed("Inter, Helvetica, sans-serif"),
            size: 13.0,
            line_height: 1.5,
            cell_grid: false,
            weight: 400.0,
            ligatures: true,
        };
        let (mut checked, mut held) = (0, 0usize);
        for st in [proportional, style()] {
            let mut block = ts.prepare_block(text, &spans, white, &st, 2.0);
            let mut w = 40.0f32;
            while w < 900.0 {
                let (line, range) = ts.wrap_block_stable(&mut block, w);
                if !range.is_empty() {
                    assert!(range.contains(&w), "{range:?} holds {w}");
                    let top = (range.end - 0.01).min(range.start + 2000.0);
                    for other in [range.start, (range.start + top) / 2.0, top] {
                        let again = ts.wrap_block(&mut block, other);
                        assert_eq!(again.rows, line.rows, "{w} vs {other} in {range:?}");
                        assert_eq!(again.height, line.height);
                        assert_eq!(again.width, line.width);
                        checked += 1;
                    }
                    held += usize::from(range.end - range.start >= 1.0);
                }
                w += 0.5;
            }
        }
        assert!(checked > 1000, "checked {checked}");
        assert!(held > 500, "most widths hold for a pixel or more: {held}");
    }

    fn style() -> TextStyle {
        TextStyle {
            family: Cow::Borrowed("Menlo, monospace"),
            size: 13.0,
            line_height: 1.5,
            cell_grid: false,
            weight: 400.0,
            ligatures: true,
        }
    }

    /// A font file not used in parley's last 128 layouts comes back as the
    /// same blob: no new id, so no shaping data or glyphs made again (a
    /// help line with ▸ and ⌥ took up to 300 ms each time it was drawn
    /// after a while).
    #[test]
    fn a_font_unused_for_a_while_is_not_loaded_again() {
        let mut text = TextSystem::new();
        let line = "View ▸ Navigation Bar too; ⌥Home jumps to it. 日本語";
        let none: &[(Range<usize>, SpanStyle)] = &[];
        let white = Color::rgba(1.0, 1.0, 1.0, 1.0);
        text.shape_block(line, none, white, &style(), 2.0, 400.0);
        let fonts = text.fonts.len();
        for i in 0..200 {
            text.shape_block(&format!("plain {i}"), none, white, &style(), 2.0, 400.0);
        }
        text.shape_block(line, none, white, &style(), 2.0, 400.0);
        assert_eq!(text.fonts.len(), fonts, "a font loaded again");
    }

    /// Dilation (D-069) grows every glyph: the `i` once shrank, because
    /// swash judged its orientation from its dot and stem chained (D-103).
    #[test]
    fn dilation_grows_every_glyph() {
        let mut text = TextSystem::new();
        let ascii: String = (33u8..127).map(char::from).collect();
        let style = TextStyle {
            family: "JetBrains Mono, Menlo, monospace".into(),
            size: 13.0,
            line_height: 1.5,
            cell_grid: true,
            weight: 400.0,
            ligatures: true,
        };
        let line = text.shape_line(&ascii, &[], Color::hex(0xffffff), &style, 2.0);
        let ink = |text: &mut TextSystem, dilate: u16, g: &ShapedGlyph| -> u64 {
            let key = GlyphKey {
                font: g.font,
                font_index: g.font_index,
                glyph: g.id,
                size_bits: g.size_px.to_bits(),
                subpixel: 0,
                dilate,
                skew: 0,
                embolden: false,
                coords: 0,
                blur: 0,
            };
            text.render_glyph(key, g.size_px)
                .map_or(0, |i| i.data.iter().map(|&a| a as u64).sum())
        };
        let mut checked = 0;
        for (g, ch) in line.glyphs.clone().iter().zip(ascii.chars()) {
            let (plain, dilated) = (ink(&mut text, 0, g), ink(&mut text, 64, g));
            if plain == 0 {
                continue;
            }
            assert!(dilated > plain, "{ch:?}: {plain} → {dilated}");
            checked += 1;
        }
        assert!(checked > 90, "{checked}");
    }

    #[test]
    fn cell_grid_puts_every_character_on_whole_pixels() {
        let mut text = TextSystem::new();
        let mono = TextStyle {
            family: "JetBrains Mono, Menlo, monospace".into(),
            size: 13.0,
            line_height: 1.5,
            cell_grid: true,
            weight: 400.0,
            ligatures: true,
        };
        let s = "iiiiiiiiii info";
        let free = text.shape_line(
            s,
            &[],
            Color::hex(0xffffff),
            &TextStyle {
                cell_grid: false,
                weight: 400.0,
                ..mono.clone()
            },
            2.0,
        );
        let grid = text.shape_line(s, &[], Color::hex(0xffffff), &mono, 2.0);
        let cell = grid.x_for_byte(1);
        assert_eq!(cell, cell.round(), "a whole number of pixels: {cell}");
        for i in 0..=s.len() {
            assert_eq!(grid.x_for_byte(i), i as f32 * cell, "column {i}");
            // Within half a pixel per character of the font's own advance.
            assert!((grid.x_for_byte(i) - free.x_for_byte(i)).abs() <= 0.5 * i as f32 + 0.01);
        }
        assert_eq!(grid.width, s.len() as f32 * cell);
        // Every `i` starts at the same subpixel offset: on the grid, the
        // glyphs' x are whole pixels apart.
        let xs: Vec<f32> = grid.glyphs.iter().map(|g| g.x).collect();
        let frac = |x: f32| x - x.floor();
        assert!(
            xs.iter().all(|&x| (frac(x) - frac(xs[0])).abs() < 1e-3),
            "{xs:?}"
        );
        assert!(
            free.glyphs
                .iter()
                .any(|g| (frac(g.x) - frac(free.glyphs[0].x)).abs() > 0.1)
        );
    }

    /// A line fading out is whole up to the fade, each device pixel's
    /// column across it fainter than the last, and nothing past it.
    #[test]
    fn a_line_fades_out_column_by_column() {
        let mut text = TextSystem::new();
        let white = Color::hex(0xffffff);
        let line = text.shape_line("a long name cut off", &[], white, &style(), 2.0);
        let mut scene = Scene::new(2.0);
        text.paint_line_fading_out(&mut scene, &line, (0.0, 0.0), 20.0, 30.0);
        let sprites = &scene.layers[0].sprites;
        assert!(
            sprites
                .iter()
                .all(|s| s.clip.x + s.clip.w <= 60.0 && s.color.a > 0.0),
            "nothing past the fade's end (60 device px)"
        );
        let opacity_at = |x: f32| {
            sprites
                .iter()
                .filter(|s| s.clip.x <= x && x < s.clip.x + s.clip.w)
                .map(|s| s.color.a)
                .fold(None, |a: Option<f32>, b| Some(a.map_or(b, |a| a.max(b))))
        };
        assert_eq!(opacity_at(10.0), Some(1.0), "whole before the fade");
        let across: Vec<f32> = [41.0, 45.0, 50.0, 55.0, 59.0]
            .iter()
            .filter_map(|&x| opacity_at(x))
            .collect();
        assert_eq!(across.len(), 5, "every column across the fade is painted");
        assert!(
            across.windows(2).all(|w| w[1] < w[0]) && across[0] < 1.0,
            "fainter and fainter: {across:?}"
        );
    }

    /// A word coming into focus: its glyphs blurred (larger, about the
    /// same middle, as much ink) and faint, the others as ever.
    #[test]
    fn words_come_into_focus() {
        let mut text = TextSystem::new();
        let white = Color::hex(0xffffff);
        let line = text.shape_line("mm mm", &[], white, &style(), 2.0);
        let from = line.x_for_byte(3);
        let mut scene = Scene::new(2.0);
        text.paint_line_focusing(&mut scene, &line, (40.0, 40.0), |x| {
            if x < from { (1.0, 0.0) } else { (0.5, 2.0) }
        });
        let s = &scene.layers[0].sprites;
        assert_eq!(s.len(), 4);
        assert!(s[1].color.a == 1.0 && s[2].color.a == 0.5);
        let grown = 2.0 * (BLURS[blur_step(4.0) as usize] * BLUR_REACH).ceil();
        // (The two are at different subpixels: a pixel either way.)
        assert!((s[2].bounds.w - s[1].bounds.w - grown).abs() <= 1.0);
        assert_eq!(s[2].bounds.y, s[1].bounds.y - grown / 2.0);
        let mask = vec![200u8; 12 * 10];
        let (w, h, pad, out) = blurred(&mask, 12, 10, 1.6);
        assert_eq!((w, h, pad), (20, 18, 4));
        let ink = |m: &[u8]| m.iter().map(|v| *v as f32).sum::<f32>();
        assert!((ink(&out) / ink(&mask) - 1.0).abs() < 0.02);
        // Nothing of one that hasn't begun.
        let mut scene = Scene::new(2.0);
        text.paint_line_focusing(&mut scene, &line, (0.0, 0.0), |_| (0.0, 4.0));
        assert!(scene.layers[0].sprites.is_empty());
    }

    #[test]
    fn underline_and_strikethrough_paint_quads_under_their_range() {
        let mut text = TextSystem::new();
        let white = Color::hex(0xffffff);
        let styled = SpanStyle {
            color: white,
            underline: true,
            strikethrough: true,
            ..SpanStyle::default()
        };
        let line =
            text.shape_line_styled("let mut x = 1;", &[(4..7, styled)], white, &style(), 2.0);
        assert_eq!(line.decorations.len(), 2);
        let (x0, x1) = (line.x_for_byte(4), line.x_for_byte(7));
        for d in &line.decorations {
            assert_eq!((d.x0, d.x1), (x0, x1), "spans exactly `mut`");
        }
        let (under, strike) = (line.decorations[0], line.decorations[1]);
        assert!(under.y > line.baseline, "underline below the baseline");
        assert!(strike.y < line.baseline, "strikethrough above it");
        let mut scene = Scene::new(2.0);
        text.paint_line(&mut scene, &line, (0.0, 0.0));
        assert_eq!(scene.quad_count(), 2);
    }

    #[test]
    fn blocks_wrap_and_spans_change_family() {
        let mut text = TextSystem::new();
        let c = Color::hex(0xffffff);
        let words = "the quick brown fox jumps over the lazy dog again and again";
        let one = text.shape_line(words, &[], c, &style(), 2.0);
        let block = text.shape_block(words, &[], c, &style(), 2.0, 120.0);
        assert!(block.height >= one.height * 3.0, "wrapped to several lines");
        assert!(block.width <= 120.0 * 2.0 + 1.0);
        let mono = SpanStyle {
            family: Some("Courier New, monospace"),
            ..c.into()
        };
        let a = text.shape_line_styled("code", &[], c, &style(), 2.0);
        let b = text.shape_line_styled("code", &[(0..4, mono)], c, &style(), 2.0);
        assert_ne!(a.glyphs[0].font, b.glyphs[0].font, "another family");
        // Hit testing a wrapped block: the last word is on a later line.
        let last = words.rfind("again").unwrap();
        let x = block.x_for_byte(last) + 2.0;
        let y = block.height - 5.0;
        assert_eq!(block.byte_at(x, y), last);
        assert!(block.byte_at(2.0, 2.0) < 4, "the first line's start");
    }

    #[test]
    fn italic_and_bold_use_their_faces() {
        let mut text = TextSystem::new();
        let c = Color::hex(0xffffff);
        let fonts = |text: &mut TextSystem, s: SpanStyle| {
            let line = text.shape_line_styled("abc", &[(0..3, s)], c, &style(), 2.0);
            (
                line.glyphs[0].font,
                line.glyphs[0].font_index,
                line.glyphs[0].skew,
            )
        };
        let regular = fonts(&mut text, c.into());
        let italic = fonts(
            &mut text,
            SpanStyle {
                italic: true,
                ..c.into()
            },
        );
        let bold = fonts(
            &mut text,
            SpanStyle {
                bold: true,
                ..c.into()
            },
        );
        // Menlo has real italic and bold faces: no synthesis.
        assert_ne!(regular, italic);
        assert_ne!(regular, bold);
        assert_eq!(italic.2, 0);
    }

    #[test]
    fn shapes_and_paints_ascii() {
        let mut text = TextSystem::new();
        let mut scene = Scene::new(2.0);
        let line = text.shape_line("fn main() {}", &[], Color::hex(0xffffff), &style(), 2.0);
        assert!(line.width > 0.0);
        text.paint_line(&mut scene, &line, (0.0, 0.0));
        // 12 chars, 2 spaces produce no sprites.
        assert_eq!(scene.sprite_count(), 10);
    }

    #[test]
    fn cluster_positions_for_carets() {
        let mut text = TextSystem::new();
        let line = text.shape_line("abc", &[], Color::hex(0xffffff), &style(), 1.0);
        let (x0, x1, x3) = (line.x_for_byte(0), line.x_for_byte(1), line.x_for_byte(3));
        assert_eq!(x0, 0.0);
        assert!(x1 > 0.0 && x1 < x3);
        assert_eq!(x3, line.width);
        // Monospace: equal advances.
        assert!((line.x_for_byte(2) - 2.0 * x1).abs() < 0.01);
        assert_eq!(line.byte_for_x(x1 + 0.1), 1);
        assert_eq!(line.byte_for_x(1.0e6), 3);
        // Multi-byte: "é" is 2 bytes; the caret after it is at byte 2.
        let line = text.shape_line("éa", &[], Color::hex(0xffffff), &style(), 1.0);
        assert_eq!(line.x_for_byte(1), 0.0);
        assert!(line.x_for_byte(2) > 0.0);
    }

    #[test]
    fn cluster_positions_across_styled_runs() {
        let mut text = TextSystem::new();
        let red = Color::hex(0xff0000);
        let line = text.shape_line(
            "let abc = def(1);",
            &[(0..3, red), (10..13, red), (15..16, red)],
            Color::hex(0xffffff),
            &style(),
            1.0,
        );
        let w = line.x_for_byte(1);
        for b in 0..=17 {
            let x = line.x_for_byte(b);
            assert!(
                (x - b as f32 * w).abs() < 0.5,
                "byte {b}: x {x} expected {}",
                b as f32 * w
            );
        }
    }

    /// Stale spans (from another line's text) don't panic: they're fitted
    /// to whole characters, or dropped past the end.
    #[test]
    fn spans_inside_a_character_are_fitted() {
        assert_eq!(fit_to_chars("a日b", &(2..3)), Some(1..4));
        assert_eq!(fit_to_chars("a日b", &(0..2)), Some(0..4));
        assert_eq!(fit_to_chars("ab", &(5..9)), None);
        let mut text = TextSystem::new();
        let red = Color::hex(0xff0000);
        let line = text.shape_line(
            "日本",
            &[(0..2, red), (4..20, red)],
            Color::hex(0xffffff),
            &style(),
            1.0,
        );
        assert!(line.x_for_byte(6) > 0.0);
    }

    #[test]
    fn atlas_overflow_resets_after_frame() {
        // 64x64 holds only a handful of 26px glyphs.
        let mut text = TextSystem::with_atlas_sizes(64, 64);
        let mut scene = Scene::new(2.0);
        let line = text.shape_line(
            "abcdefghijklmnopqrstuvwxyz",
            &[],
            Color::hex(0xffffff),
            &style(),
            2.0,
        );
        text.paint_line(&mut scene, &line, (0.0, 0.0));
        let drawn = scene.sprite_count();
        assert!(drawn < 26, "atlas should have overflowed, drew {drawn}");
        assert!(text.mask_atlas.overflowed);

        assert!(text.end_frame(), "overflow must request a redraw");
        assert!(!text.mask_atlas.overflowed);
        assert_eq!(text.mask_atlas.occupancy(), 0.0);

        // A frame that needs fewer glyphs fits again.
        let mut scene = Scene::new(2.0);
        let short = text.shape_line("ab", &[], Color::hex(0xffffff), &style(), 2.0);
        text.paint_line(&mut scene, &short, (0.0, 0.0));
        assert_eq!(scene.sprite_count(), 2);
        assert!(!text.end_frame());
    }
    /// A full atlas makes room by evicting glyphs the frame hasn't drawn
    /// (D-1083): frame after frame of new glyphs (a variable font's
    /// slider moving) never leaves one out or resets the atlas, and the
    /// glyphs still drawn stay where they are.
    #[test]
    fn a_full_atlas_evicts_glyphs_not_drawn_this_frame() {
        // 128x128 holds one line's dozen 26 px glyphs, not two.
        let mut text = TextSystem::with_atlas_sizes(128, 128);
        let white = Color::hex(0xffffff);
        let kept = text.shape_line("x", &[], white, &style(), 2.0);
        let mut kept_uv = None;
        for (n, s) in [
            "abcdefghijkl",
            "mnopqrstuvwy",
            "ABCDEFGHIJKL",
            "MNOPQRSTUVWY",
        ]
        .iter()
        .enumerate()
        {
            let line = text.shape_line(s, &[], white, &style(), 2.0);
            let mut scene = Scene::new(2.0);
            text.paint_line(&mut scene, &kept, (0.0, 0.0));
            text.paint_line(&mut scene, &line, (0.0, 40.0));
            assert_eq!(scene.sprite_count(), 13, "frame {n}: every glyph drawn");
            let uv = scene.layers[0].sprites[0].uv;
            assert_eq!(*kept_uv.get_or_insert(uv), uv, "the kept glyph stays put");
            assert!(!text.end_frame(), "frame {n}: no reset, no redraw");
        }
        assert!(
            text.glyphs.len() < 4 * 12,
            "the earlier frames' glyphs were evicted"
        );
    }
}
