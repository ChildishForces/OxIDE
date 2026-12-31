//! Frame description: plain data the renderer turns into draw calls.

use bytemuck::{Pod, Zeroable};

use crate::atlas::AtlasKind;

/// Axis-aligned rectangle in logical pixels.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    /// A clip rect large enough to never clip anything.
    pub const UNCLIPPED: Rect = Rect::new(-1.0e6, -1.0e6, 2.0e6, 2.0e6);

    pub fn intersect(&self, other: &Rect) -> Rect {
        let x0 = self.x.max(other.x);
        let y0 = self.y.max(other.y);
        let x1 = (self.x + self.w).min(other.x + other.w);
        let y1 = (self.y + self.h).min(other.y + other.h);
        Rect::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
    }
}

/// Straight-alpha sRGB color, components in `0.0..=1.0`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const TRANSPARENT: Color = Color::rgba(0.0, 0.0, 0.0, 0.0);

    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    /// `0xRRGGBB`, fully opaque.
    pub const fn hex(rgb: u32) -> Self {
        Self::rgba(
            ((rgb >> 16) & 0xff) as f32 / 255.0,
            ((rgb >> 8) & 0xff) as f32 / 255.0,
            (rgb & 0xff) as f32 / 255.0,
            1.0,
        )
    }

    pub const fn with_alpha(self, a: f32) -> Self {
        Self::rgba(self.r, self.g, self.b, a)
    }
}

/// Never thinner than a device pixel (D-1054): a plain fill thinner than
/// one on an axis (a 1 px divider at a scale of 0.8, 80% zoom on a 1×
/// screen) is one device pixel there, on whole pixels, rather than smeared
/// faintly over two; a border thinner than one is one. The pixel is the
/// one the line's centre is in, so it stays inside the pixels the line
/// touched (damage rounds out to those).
fn hairline(quad: &mut Quad, scale: f32) {
    if scale <= 0.0 {
        return;
    }
    let px = 1.0 / scale;
    if quad.border_width > 0.0 && quad.border_width < px {
        quad.border_width = px;
    }
    if quad.blur > 0.0 || quad.corner_radius > 0.0 {
        return;
    }
    let b = &mut quad.bounds;
    if b.w > 0.0 && b.w < px {
        b.x = ((b.x + b.w / 2.0) * scale).floor() / scale;
        b.w = px;
    }
    if b.h > 0.0 && b.h < px {
        b.y = ((b.y + b.h / 2.0) * scale).floor() / scale;
        b.h = px;
    }
}

/// A rounded, optionally bordered rectangle. With `blur > 0` it renders as a
/// soft shadow whose falloff spans `blur` pixels either side of the edge.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct Quad {
    pub bounds: Rect,
    pub clip: Rect,
    pub background: Color,
    pub border_color: Color,
    pub border_width: f32,
    pub corner_radius: f32,
    pub blur: f32,
    pub _pad: f32,
}

impl Quad {
    pub fn fill(bounds: Rect, color: Color) -> Self {
        Self {
            bounds,
            clip: Rect::UNCLIPPED,
            background: color,
            ..Default::default()
        }
    }

    pub fn rounded(mut self, radius: f32) -> Self {
        self.corner_radius = radius;
        self
    }

    pub fn border(mut self, width: f32, color: Color) -> Self {
        self.border_width = width;
        self.border_color = color;
        self
    }

    pub fn blur(mut self, blur: f32) -> Self {
        self.blur = blur;
        self
    }

    pub fn clip(mut self, clip: Rect) -> Self {
        self.clip = clip;
        self
    }
}

/// A textured rectangle sampled from a glyph atlas: a coverage mask tinted
/// with `color`, or a color bitmap multiplied by `color` (white = as-is).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct Sprite {
    /// Destination in physical pixels (already snapped).
    pub bounds: Rect,
    /// Clip in physical pixels.
    pub clip: Rect,
    /// Source rectangle in atlas texels.
    pub uv: Rect,
    pub color: Color,
}

/// A progressive backdrop blur (D-138), as macOS 26's scroll edge effect:
/// what's already drawn under `bounds` is blurred, most at the top edge
/// (`radius` logical px) and not at all at the bottom, and tinted toward
/// `tint` (its alpha at the top, fading to nothing at the bottom). It
/// starts a new layer, so whatever is drawn after it paints sharply over
/// it (a header's title).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Backdrop {
    pub bounds: Rect,
    pub clip: Rect,
    pub radius: f32,
    pub tint: Color,
    /// A plain colour gradient over the blur: this colour at its alpha at
    /// the top edge, fading linearly to transparent at the bottom.
    pub overlay: Color,
    /// Upside down (D-223): strongest at the bottom edge, none at the top
    /// (content running on below a panel's bottom).
    pub from_bottom: bool,
    /// How much of the effect shows, 0 to 1 (D-224): blur, tint and
    /// overlay scale with it, for fading it in and out.
    pub strength: f32,
    /// Glass instead of a strip: `bounds` is what it reads, and `tint`,
    /// `overlay` and `from_bottom` are unused (see [`Scene::glass`]).
    pub glass: Option<Glass>,
}

/// A piece of glass (D-1798329864), as macOS 26's controls without
/// the refraction: what's already drawn under `bounds` is frosted and
/// tinted, and its edge picks up the colours around it (within `reach`)
/// as a glow just inside and in its rim's highlight, which is brightest
/// facing a light from the top left and, less so, opposite; with tight
/// corners it gathers at those corners, not along the edges. Like a
/// [`Backdrop`], it starts a new layer: draw its content after it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Glass {
    pub bounds: Rect,
    /// Half its height for a capsule.
    pub corner_radius: f32,
    /// How far what's under it is blurred (logical px).
    pub blur: f32,
    /// How far past its bounds it reads the colours around it (logical
    /// px). Everything in [`Glass::area`] must be repainted with it.
    pub reach: f32,
    /// Over what's under it, straight alpha.
    pub tint: Color,
    /// The rim's highlight, where nothing around it colours it.
    pub highlight: Color,
    /// A hairline around it, which sets it off from a surface like itself.
    pub outline: Color,
    /// How much of the glow and highlight shows, 0 to 1 (less: disabled).
    pub strength: f32,
    /// How far round the light has gone from the top left, clockwise
    /// (radians): moved as it's hovered, the highlight runs along the rim.
    pub turn: f32,
    /// How lit up the whole rim is besides, 0 (at rest) to 1 (pressed).
    pub shine: f32,
    /// Drawn this much larger about its centre (0.04: 4 %). What it reads
    /// stays the same, so animating it is cheap and steady.
    pub grow: f32,
}

impl Glass {
    /// What it reads: its bounds grown by its reach.
    pub fn area(&self) -> Rect {
        let (b, r) = (self.bounds, self.reach);
        Rect::new(b.x - r, b.y - r, b.w + 2.0 * r, b.h + 2.0 * r)
    }
}

/// A group (D-266): what's drawn between [`Scene::push_group`] and
/// [`Scene::pop_group`] is rendered into a texture of its own, then
/// composited into what's under it as one image, at `opacity` and moved by
/// `offset`, as a browser does a layer with `opacity` or a transform.
/// Overlapping content inside it fades together (no see-through between
/// its own parts), unlike lowering each colour's alpha.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Group {
    /// What the group covers (logical px), before its offset; content
    /// outside isn't shown.
    pub bounds: Rect,
    /// The clip in effect when it was pushed: the composite is clipped to
    /// it (after the offset).
    pub clip: Rect,
    pub opacity: f32,
    /// Logical px the composite is moved by (a row rising as it fades in).
    pub offset: (f32, f32),
    /// How much the composite is scaled by, about `anchor` (a menu growing
    /// from its corner as it opens, D-1139): 1 for none.
    pub scale: f32,
    /// The point it scales about (logical px, before the offset).
    pub anchor: (f32, f32),
    /// The group it's inside, if any.
    pub parent: Option<u32>,
    /// 1 for a group in the frame itself, 2 inside one, and so on.
    pub depth: u32,
}

/// A surface drawn into `bounds` (D-333; see [`crate::surface`]):
/// scaled to fit, at `params[0]` opacity with `params[1]` corner radius.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct SurfaceQuad {
    pub bounds: Rect,
    pub clip: Rect,
    pub params: [f32; 4],
}

#[derive(Default)]
pub(crate) struct Layer {
    pub quads: Vec<Quad>,
    /// Surfaces, drawn after the quads, before the glyphs: each its id.
    pub surfaces: Vec<(crate::surface::SurfaceId, SurfaceQuad)>,
    pub sprites: Vec<Sprite>,
    pub color_sprites: Vec<Sprite>,
    /// Applied before anything in this layer is drawn.
    pub backdrops: Vec<Backdrop>,
    /// The group it's drawn into (`None`: the target itself).
    pub group: Option<u32>,
}

/// A place in a [`Scene`]: what's drawn after it is above what was drawn
/// before (see [`Scene::covered_since`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneMark {
    layer: usize,
    quads: usize,
    surfaces: usize,
}

/// One frame's worth of primitives, organised into back-to-front layers.
pub struct Scene {
    pub(crate) layers: Vec<Layer>,
    pub(crate) groups: Vec<Group>,
    group_stack: Vec<u32>,
    clip_stack: Vec<Rect>,
    /// The rects this frame repaints (logical px, a little grown), and
    /// the same in physical px: what's drawn clear of them all is dropped
    /// as it's submitted (D-366). Empty: everything is kept.
    damage: Vec<Rect>,
    damage_px: Vec<Rect>,
    /// The rects as given, for [`shows`](Self::shows).
    damage_exact: Vec<Rect>,
    /// Logical → physical pixel ratio.
    pub scale: f32,
    /// Added to every position given (logical px; whole device pixels):
    /// what's drawn in one window's coordinates shown in another, a popup
    /// window's overlay (D-427).
    origin: (f32, f32),
}

/// Whether `a` and `b` share any area.
fn overlap(a: &Rect, b: &Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

impl Scene {
    pub fn new(scale: f32) -> Self {
        Self {
            layers: vec![Layer::default()],
            groups: Vec::new(),
            group_stack: Vec::new(),
            clip_stack: Vec::new(),
            damage: Vec::new(),
            damage_px: Vec::new(),
            damage_exact: Vec::new(),
            scale,
            origin: (0.0, 0.0),
        }
    }

    /// Move everything drawn from now on by `origin` (logical px; keep it
    /// whole device pixels, or text loses its snapping): quads and their
    /// clips, text, icons, clips, backdrops, surfaces and groups (D-427).
    /// `clear` resets it.
    pub fn set_origin(&mut self, origin: (f32, f32)) {
        self.origin = origin;
    }

    pub fn origin(&self) -> (f32, f32) {
        self.origin
    }

    /// `r` moved by the origin.
    fn moved(&self, r: Rect) -> Rect {
        if self.origin == (0.0, 0.0) || r == Rect::UNCLIPPED {
            return r;
        }
        Rect::new(r.x + self.origin.0, r.y + self.origin.1, r.w, r.h)
    }

    pub fn clear(&mut self, scale: f32) {
        self.layers.truncate(1);
        self.layers[0].quads.clear();
        self.layers[0].surfaces.clear();
        self.layers[0].sprites.clear();
        self.layers[0].color_sprites.clear();
        self.layers[0].backdrops.clear();
        self.layers[0].group = None;
        self.groups.clear();
        self.group_stack.clear();
        self.clip_stack.clear();
        self.damage.clear();
        self.damage_px.clear();
        self.damage_exact.clear();
        self.scale = scale;
        self.origin = (0.0, 0.0);
    }

    /// Start a new layer that paints above everything submitted so far.
    pub fn push_layer(&mut self) {
        self.layers.push(Layer {
            group: self.group_stack.last().copied(),
            ..Default::default()
        });
    }

    /// Draw what follows above the text drawn so far: within a layer, glyphs
    /// are above every quad, whichever came first. A new layer, unless this
    /// one has no text yet.
    pub fn above_text(&mut self) {
        if self
            .layers
            .last()
            .is_some_and(|l| !l.sprites.is_empty() || !l.color_sprites.is_empty())
        {
            self.push_layer();
        }
    }

    /// Draw what follows, until [`pop_group`](Self::pop_group), as one
    /// image composited at `opacity`, moved by `offset` (logical px), and
    /// shown only within `bounds` (see [`Group`]). Groups nest.
    pub fn push_group(&mut self, bounds: Rect, opacity: f32, offset: (f32, f32)) {
        self.push_group_scaled(bounds, opacity, offset, 1.0, (0.0, 0.0));
    }

    /// [`push_group`](Self::push_group), its composite also scaled by
    /// `scale` about `anchor` (logical px; D-1139).
    pub fn push_group_scaled(
        &mut self,
        bounds: Rect,
        opacity: f32,
        offset: (f32, f32),
        scale: f32,
        anchor: (f32, f32),
    ) {
        let bounds = self.moved(bounds);
        let anchor = (anchor.0 + self.origin.0, anchor.1 + self.origin.1);
        let parent = self.group_stack.last().copied();
        let depth = parent.map_or(1, |p| self.groups[p as usize].depth + 1);
        self.groups.push(Group {
            bounds,
            clip: self.current_clip(),
            opacity: opacity.clamp(0.0, 1.0),
            offset,
            scale: scale.max(0.01),
            anchor,
            parent,
            depth,
        });
        self.group_stack.push(self.groups.len() as u32 - 1);
        self.push_layer();
    }

    /// End the group [`push_group`](Self::push_group) began: what's drawn
    /// next paints over its composite.
    pub fn pop_group(&mut self) {
        if self.group_stack.pop().is_some() {
            self.push_layer();
        }
    }

    pub fn group_count(&self) -> usize {
        self.groups.len()
    }

    /// Clip subsequent primitives to `rect` (logical px), intersected with the
    /// current clip.
    /// Blur what's been drawn under `b.bounds` (see [`Backdrop`]); what's
    /// drawn next goes on a new layer above it.
    pub fn backdrop(&mut self, mut b: Backdrop) {
        b.bounds = self.moved(b.bounds);
        b.clip = self.current_clip();
        self.push_layer();
        self.layers.last_mut().unwrap().backdrops.push(b);
    }

    /// Draw a piece of glass over what's been drawn (see [`Glass`]); what's
    /// drawn next goes on a new layer above it.
    pub fn glass(&mut self, mut g: Glass) {
        g.bounds = self.moved(g.bounds);
        let clip = self.current_clip();
        self.push_layer();
        self.layers.last_mut().unwrap().backdrops.push(Backdrop {
            bounds: g.area(),
            clip,
            radius: g.blur,
            strength: g.strength,
            glass: Some(g),
            ..Default::default()
        });
    }

    /// Every piece of glass, back to front (for tests).
    pub fn glasses(&self) -> impl Iterator<Item = &Glass> {
        self.layers
            .iter()
            .flat_map(|l| l.backdrops.iter().filter_map(|b| b.glass.as_ref()))
    }

    pub fn backdrop_count(&self) -> usize {
        self.layers.iter().map(|l| l.backdrops.len()).sum()
    }

    pub fn push_clip(&mut self, rect: Rect) {
        let clip = self.current_clip().intersect(&self.moved(rect));
        self.clip_stack.push(clip);
    }

    pub fn pop_clip(&mut self) {
        self.clip_stack.pop();
    }

    pub fn current_clip(&self) -> Rect {
        self.clip_stack.last().copied().unwrap_or(Rect::UNCLIPPED)
    }

    /// This frame repaints only `rects` (logical px; the renderer's
    /// scissors): quads and sprites that reach none of them are dropped
    /// when submitted instead of being built, uploaded and scissored away
    /// (D-366). A widget repainted for a caret's row draws all it shows;
    /// most of that is outside the damage. Call after [`clear`](Self::clear),
    /// before drawing; not at all for a full redraw.
    pub fn set_damage(&mut self, rects: &[Rect]) {
        // Grown past anti-aliased edges and the scissors' rounding out to
        // device pixels.
        const MARGIN: f32 = 2.0;
        let s = self.scale;
        self.damage.clear();
        self.damage_px.clear();
        self.damage_exact.clear();
        self.damage_exact.extend_from_slice(rects);
        for r in rects {
            let g = Rect::new(
                r.x - MARGIN,
                r.y - MARGIN,
                r.w + 2.0 * MARGIN,
                r.h + 2.0 * MARGIN,
            );
            self.damage.push(g);
            self.damage_px
                .push(Rect::new(g.x * s, g.y * s, g.w * s, g.h * s));
        }
    }

    /// Whether culling by damage applies here: not inside a group, whose
    /// content is drawn elsewhere than it's shown (its offset).
    fn culls(&self) -> bool {
        !self.damage.is_empty() && self.group_stack.is_empty()
    }

    /// Whether anything drawn in `area` (logical px) could show this
    /// frame: for widgets to skip work for what's outside the damage.
    /// Against the rects exactly: an area that only touches one (a row
    /// beside the minimap's column) doesn't show. Give `area` any margin
    /// what's drawn there needs.
    pub fn shows(&self, area: Rect) -> bool {
        !self.culls() || self.damage_exact.iter().any(|d| overlap(d, &area))
    }

    pub fn quad(&mut self, mut quad: Quad) {
        hairline(&mut quad, self.scale);
        quad.bounds = self.moved(quad.bounds);
        quad.clip = self.moved(quad.clip).intersect(&self.current_clip());
        if self.culls() {
            let b = quad.blur;
            let area = Rect::new(
                quad.bounds.x - b,
                quad.bounds.y - b,
                quad.bounds.w + 2.0 * b,
                quad.bounds.h + 2.0 * b,
            );
            if !self
                .damage
                .iter()
                .any(|d| overlap(d, &area) && overlap(d, &quad.clip))
            {
                return;
            }
        }
        self.layers.last_mut().unwrap().quads.push(quad);
    }

    /// Draw surface `id`'s latest frame into `bounds` (logical px; snap
    /// it to device pixels for a crisp 1:1 frame), scaled to fit, at
    /// `opacity`, its corners rounded by `radius` (D-333). Over this
    /// layer's quads, under its text.
    pub fn surface(
        &mut self,
        id: crate::surface::SurfaceId,
        bounds: Rect,
        opacity: f32,
        radius: f32,
    ) {
        let quad = SurfaceQuad {
            bounds: self.moved(bounds),
            clip: self.current_clip(),
            params: [opacity.clamp(0.0, 1.0), radius.max(0.0), 0.0, 0.0],
        };
        self.layers.last_mut().unwrap().surfaces.push((id, quad));
    }

    pub fn surface_count(&self) -> usize {
        self.layers.iter().map(|l| l.surfaces.len()).sum()
    }

    pub(crate) fn sprite(&mut self, kind: AtlasKind, mut sprite: Sprite) {
        // Physical px: the origin scaled (whole device pixels).
        sprite.bounds.x += (self.origin.0 * self.scale).round();
        sprite.bounds.y += (self.origin.1 * self.scale).round();
        if self.culls()
            && !self
                .damage_px
                .iter()
                .any(|d| overlap(d, &sprite.bounds) && overlap(d, &sprite.clip))
        {
            return;
        }
        let layer = self.layers.last_mut().unwrap();
        match kind {
            AtlasKind::Mask => layer.sprites.push(sprite),
            AtlasKind::Color => layer.color_sprites.push(sprite),
        }
    }

    /// This point in the frame. `None` inside a group: what's drawn there
    /// isn't in the frame itself yet.
    pub fn mark(&self) -> Option<SceneMark> {
        let l = self.layers.last()?;
        self.group_stack.is_empty().then_some(SceneMark {
            layer: self.layers.len() - 1,
            quads: l.quads.len(),
            surfaces: l.surfaces.len(),
        })
    }

    /// Whether anything with an area of its own (a fill, a border, a
    /// picture, a blur; not glyphs) was drawn over `area` (logical px)
    /// since `mark`.
    pub fn covered_since(&self, mark: SceneMark, area: Rect) -> bool {
        let quad = |q: &Quad| {
            let b = q.blur;
            let grown = Rect::new(
                q.bounds.x - b,
                q.bounds.y - b,
                q.bounds.w + 2.0 * b,
                q.bounds.h + 2.0 * b,
            );
            if !overlap(&grown.intersect(&q.clip), &area) {
                return false;
            }
            // A frame around it (a field's focus border) isn't over it.
            let w = q.border_width;
            let inside = area.x >= q.bounds.x + w
                && area.y >= q.bounds.y + w
                && area.x + area.w <= q.bounds.x + q.bounds.w - w
                && area.y + area.h <= q.bounds.y + q.bounds.h - w;
            q.background.a > 0.0 || (w > 0.0 && q.border_color.a > 0.0 && !inside)
        };
        self.layers[mark.layer.min(self.layers.len())..]
            .iter()
            .enumerate()
            .any(|(i, l)| {
                let (q, s) = if i == 0 {
                    (mark.quads, mark.surfaces)
                } else {
                    (0, 0)
                };
                l.quads.iter().skip(q).any(quad)
                    || l.surfaces
                        .iter()
                        .skip(s)
                        .any(|(_, s)| overlap(&s.bounds.intersect(&s.clip), &area))
                    || (i > 0
                        && l.backdrops
                            .iter()
                            .any(|b| overlap(&b.bounds.intersect(&b.clip), &area)))
            })
    }

    pub fn quad_count(&self) -> usize {
        self.layers.iter().map(|l| l.quads.len()).sum()
    }

    /// Every quad, back to front (for tests that check what was drawn).
    pub fn quads(&self) -> impl Iterator<Item = &Quad> {
        self.layers.iter().flat_map(|l| l.quads.iter())
    }

    pub fn sprite_count(&self) -> usize {
        self.layers
            .iter()
            .map(|l| l.sprites.len() + l.color_sprites.len())
            .sum()
    }
}

#[cfg(test)]
mod tests {
    /// D-1054: below a device pixel, a line is one, on whole pixels.
    #[test]
    fn hairlines_are_never_thinner_than_a_device_pixel() {
        let mut q = Quad::fill(
            Rect::new(10.3, 0.0, 1.0, 50.0),
            Color::rgba(1.0, 1.0, 1.0, 1.0),
        );
        super::hairline(&mut q, 0.8);
        assert_eq!(q.bounds.w, 1.25);
        assert_eq!(
            q.bounds.x * 0.8,
            (q.bounds.x * 0.8).round(),
            "on a whole pixel"
        );
        assert_eq!(q.bounds.h, 50.0, "the long axis untouched");
        // Already a device pixel or more: unchanged.
        let mut q = Quad::fill(
            Rect::new(10.3, 0.0, 1.0, 50.0),
            Color::rgba(1.0, 1.0, 1.0, 1.0),
        );
        super::hairline(&mut q, 2.0);
        assert_eq!(q.bounds, Rect::new(10.3, 0.0, 1.0, 50.0));
        // A border: one device pixel at least.
        let mut q = Quad::fill(
            Rect::new(0.0, 0.0, 40.0, 20.0),
            Color::rgba(0.0, 0.0, 0.0, 0.0),
        )
        .border(1.0, Color::rgba(1.0, 1.0, 1.0, 1.0));
        super::hairline(&mut q, 0.8);
        assert_eq!(q.border_width, 1.25);
    }

    use super::*;

    /// An origin (D-427) moves quads, their clips and pushed clips; the
    /// unclipped stays unclipped; `clear` resets it.
    #[test]
    fn an_origin_moves_what_is_drawn() {
        let mut s = Scene::new(2.0);
        s.set_origin((-100.0, -20.0));
        s.quad(Quad::fill(
            Rect::new(110.0, 30.0, 5.0, 5.0),
            Color::rgba(1.0, 1.0, 1.0, 1.0),
        ));
        s.push_clip(Rect::new(100.0, 20.0, 50.0, 50.0));
        s.quad(
            Quad::fill(
                Rect::new(120.0, 40.0, 5.0, 5.0),
                Color::rgba(1.0, 1.0, 1.0, 1.0),
            )
            .clip(Rect::new(100.0, 20.0, 10.0, 10.0)),
        );
        let q: Vec<&Quad> = s.quads().collect();
        assert_eq!((q[0].bounds.x, q[0].bounds.y), (10.0, 10.0));
        assert_eq!(q[0].clip, Rect::UNCLIPPED);
        assert_eq!((q[1].bounds.x, q[1].bounds.y), (20.0, 20.0));
        assert_eq!(q[1].clip, Rect::new(0.0, 0.0, 10.0, 10.0));
        assert_eq!(s.current_clip(), Rect::new(0.0, 0.0, 50.0, 50.0));
        s.clear(2.0);
        assert_eq!(s.origin(), (0.0, 0.0));
    }
}
