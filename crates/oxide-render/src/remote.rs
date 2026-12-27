//! Frames over a wire (ADR 0023's frame-streaming spike, A2): a
//! [`Scene`] and the glyphs a frame added to the atlases, written by a
//! headless OxIDE and read by a thin window that renders them with its own
//! renderer. The client never rasterizes or allocates atlas space: the
//! server's atlases are the truth, and their uploads are replayed at the
//! same texels.
//!
//! Little-endian, no versioning (a spike's format). Surfaces (D-333:
//! previews, images from other processes) aren't carried; they're counted.

use crate::atlas::{Atlas, PendingUpload};
use crate::scene::{Backdrop, Color, Glass, Group, Layer, Quad, Rect, Scene, Sprite};
use crate::text::TextSystem;

fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn put_f32(out: &mut Vec<u8>, v: f32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn put_pod<T: bytemuck::Pod>(out: &mut Vec<u8>, items: &[T]) {
    put_u32(out, items.len() as u32);
    out.extend_from_slice(bytemuck::cast_slice(items));
}

fn put_rect(out: &mut Vec<u8>, r: Rect) {
    put_pod(out, &[r]);
}

/// A cursor over a received buffer.
pub struct Reader<'a> {
    buf: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        Self { buf, at: 0 }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self.at.checked_add(n).filter(|&e| e <= self.buf.len());
        let end = end.ok_or("frame cut short")?;
        let s = &self.buf[self.at..end];
        self.at = end;
        Ok(s)
    }

    pub fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    pub fn u64(&mut self) -> Result<u64, String> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }

    pub fn f32(&mut self) -> Result<f32, String> {
        Ok(f32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    pub fn bytes(&mut self) -> Result<&'a [u8], String> {
        let n = self.u32()? as usize;
        self.take(n)
    }

    fn pod<T: bytemuck::Pod>(&mut self) -> Result<Vec<T>, String> {
        let n = self.u32()? as usize;
        let size = std::mem::size_of::<T>();
        let raw = self.take(n.checked_mul(size).ok_or("bad count")?)?;
        // The buffer needn't be aligned for `T`: copy out.
        Ok(raw
            .chunks_exact(size)
            .map(bytemuck::pod_read_unaligned)
            .collect())
    }

    pub fn rect(&mut self) -> Result<Rect, String> {
        self.pod::<Rect>()?
            .into_iter()
            .next()
            .ok_or_else(|| "no rect".into())
    }

    pub fn done(&self) -> bool {
        self.at >= self.buf.len()
    }
}

/// Writers for the protocol's other parts (the host's messages).
pub fn write_u32(out: &mut Vec<u8>, v: u32) {
    put_u32(out, v);
}

pub fn write_u64(out: &mut Vec<u8>, v: u64) {
    out.extend_from_slice(&v.to_le_bytes());
}

pub fn write_f32(out: &mut Vec<u8>, v: f32) {
    put_f32(out, v);
}

pub fn write_bytes(out: &mut Vec<u8>, b: &[u8]) {
    put_u32(out, b.len() as u32);
    out.extend_from_slice(b);
}

pub fn write_rect(out: &mut Vec<u8>, r: Rect) {
    put_rect(out, r);
}

fn put_color(out: &mut Vec<u8>, c: Color) {
    put_pod(out, &[c]);
}

fn read_color(r: &mut Reader) -> Result<Color, String> {
    r.pod::<Color>()?
        .into_iter()
        .next()
        .ok_or_else(|| "no color".into())
}

/// What a scene held that the wire doesn't carry.
#[derive(Clone, Copy, Debug, Default)]
pub struct Dropped {
    pub surfaces: usize,
}

impl Scene {
    /// The scene's layers and groups, for [`Scene::decode`] at the other
    /// end. The damage isn't included (the host sends its own).
    pub fn encode(&self, out: &mut Vec<u8>) -> Dropped {
        let mut dropped = Dropped::default();
        put_f32(out, self.scale);
        put_u32(out, self.layers.len() as u32);
        for l in &self.layers {
            put_u32(out, l.group.unwrap_or(u32::MAX));
            put_pod(out, &l.quads);
            put_pod(out, &l.sprites);
            put_pod(out, &l.color_sprites);
            dropped.surfaces += l.surfaces.len();
            put_u32(out, l.backdrops.len() as u32);
            for b in &l.backdrops {
                put_rect(out, b.bounds);
                put_rect(out, b.clip);
                put_f32(out, b.radius);
                put_color(out, b.tint);
                put_color(out, b.overlay);
                put_u32(out, u32::from(b.from_bottom));
                put_f32(out, b.strength);
                put_u32(out, u32::from(b.glass.is_some()));
                if let Some(g) = &b.glass {
                    put_rect(out, g.bounds);
                    put_f32(out, g.corner_radius);
                    put_f32(out, g.blur);
                    put_f32(out, g.reach);
                    put_color(out, g.tint);
                    put_color(out, g.highlight);
                    put_color(out, g.outline);
                    put_f32(out, g.strength);
                    put_f32(out, g.turn);
                    put_f32(out, g.shine);
                    put_f32(out, g.grow);
                }
            }
        }
        put_u32(out, self.groups.len() as u32);
        for g in &self.groups {
            put_rect(out, g.bounds);
            put_rect(out, g.clip);
            put_f32(out, g.opacity);
            put_f32(out, g.offset.0);
            put_f32(out, g.offset.1);
            put_f32(out, g.scale);
            put_f32(out, g.anchor.0);
            put_f32(out, g.anchor.1);
            put_u32(out, g.parent.unwrap_or(u32::MAX));
            put_u32(out, g.depth);
        }
        dropped
    }

    /// Replace the scene's contents with an encoded one.
    pub fn decode(&mut self, r: &mut Reader) -> Result<(), String> {
        let scale = r.f32()?;
        self.clear(scale);
        let n = r.u32()? as usize;
        let mut layers = Vec::with_capacity(n);
        for _ in 0..n {
            let group = r.u32()?;
            let quads = r.pod::<Quad>()?;
            let sprites = r.pod::<Sprite>()?;
            let color_sprites = r.pod::<Sprite>()?;
            let nb = r.u32()? as usize;
            let mut backdrops = Vec::with_capacity(nb);
            for _ in 0..nb {
                backdrops.push(Backdrop {
                    bounds: r.rect()?,
                    clip: r.rect()?,
                    radius: r.f32()?,
                    tint: read_color(r)?,
                    overlay: read_color(r)?,
                    from_bottom: r.u32()? != 0,
                    strength: r.f32()?,
                    glass: match r.u32()? {
                        0 => None,
                        _ => Some(Glass {
                            bounds: r.rect()?,
                            corner_radius: r.f32()?,
                            blur: r.f32()?,
                            reach: r.f32()?,
                            tint: read_color(r)?,
                            highlight: read_color(r)?,
                            outline: read_color(r)?,
                            strength: r.f32()?,
                            turn: r.f32()?,
                            shine: r.f32()?,
                            grow: r.f32()?,
                        }),
                    },
                });
            }
            layers.push(Layer {
                quads,
                surfaces: Vec::new(),
                sprites,
                color_sprites,
                backdrops,
                group: (group != u32::MAX).then_some(group),
            });
        }
        if layers.is_empty() {
            layers.push(Layer::default());
        }
        self.layers = layers;
        let ng = r.u32()? as usize;
        self.groups.clear();
        for _ in 0..ng {
            let bounds = r.rect()?;
            let clip = r.rect()?;
            let opacity = r.f32()?;
            let offset = (r.f32()?, r.f32()?);
            let scale = r.f32()?;
            let anchor = (r.f32()?, r.f32()?);
            let parent = r.u32()?;
            let depth = r.u32()?;
            self.groups.push(Group {
                bounds,
                clip,
                opacity,
                offset,
                scale,
                anchor,
                parent: (parent != u32::MAX).then_some(parent),
                depth,
            });
        }
        Ok(())
    }
}

fn put_uploads(out: &mut Vec<u8>, atlas: &mut Atlas) -> usize {
    put_u32(out, atlas.pending.len() as u32);
    let mut bytes = 0;
    for up in atlas.pending.drain(..) {
        put_u32(out, up.x);
        put_u32(out, up.y);
        put_u32(out, up.w);
        put_u32(out, up.h);
        bytes += up.data.len();
        write_bytes(out, &up.data);
    }
    bytes
}

fn read_uploads(r: &mut Reader, atlas: &mut Atlas) -> Result<(), String> {
    let n = r.u32()?;
    for _ in 0..n {
        let (x, y, w, h) = (r.u32()?, r.u32()?, r.u32()?, r.u32()?);
        let data = r.bytes()?.to_vec();
        atlas.pending.push(PendingUpload { x, y, w, h, data });
    }
    Ok(())
}

/// Read past a frame's glyph uploads (a frame drawn again).
pub fn skip_uploads(r: &mut Reader) -> Result<(), String> {
    for _ in 0..2 {
        let n = r.u32()?;
        for _ in 0..n {
            for _ in 0..4 {
                r.u32()?;
            }
            r.bytes()?;
        }
    }
    Ok(())
}

impl TextSystem {
    /// The glyph pixels rasterized since the last call (both atlases), for
    /// a client's atlases; then, as a renderer does after a frame, an
    /// atlas that filled up is reset. Returns the pixel bytes written and
    /// whether the frame missed glyphs (draw it again, whole).
    pub fn encode_uploads(&mut self, out: &mut Vec<u8>) -> (usize, bool) {
        let a = put_uploads(out, &mut self.mask_atlas);
        let b = put_uploads(out, &mut self.color_atlas);
        let reset = self.end_frame();
        (a + b, reset)
    }

    /// Queue a server's glyph pixels for this text system's atlases: the
    /// renderer uploads them with the next frame.
    pub fn decode_uploads(&mut self, r: &mut Reader) -> Result<(), String> {
        read_uploads(r, &mut self.mask_atlas)?;
        read_uploads(r, &mut self.color_atlas)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scene_survives_the_wire() {
        let mut s = Scene::new(2.0);
        s.quad(Quad::fill(Rect::new(1.0, 2.0, 30.0, 40.0), Color::hex(0x336699)).rounded(4.0));
        s.push_group(Rect::new(0.0, 0.0, 50.0, 50.0), 0.5, (0.0, 3.0));
        s.quad(Quad::fill(
            Rect::new(5.0, 5.0, 10.0, 10.0),
            Color::hex(0xff0000),
        ));
        s.pop_group();
        s.glass(Glass {
            bounds: Rect::new(10.0, 10.0, 72.0, 28.0),
            corner_radius: 14.0,
            blur: 8.0,
            reach: 20.0,
            tint: Color::hex(0x112233),
            highlight: Color::hex(0xffffff),
            outline: Color::hex(0x445566),
            strength: 0.5,
            turn: 0.1,
            shine: 0.2,
            grow: 0.03,
        });
        let mut buf = Vec::new();
        s.encode(&mut buf);
        let mut back = Scene::new(1.0);
        let mut r = Reader::new(&buf);
        back.decode(&mut r).unwrap();
        assert!(r.done());
        assert_eq!(back.scale, 2.0);
        assert_eq!(back.layers.len(), s.layers.len());
        assert_eq!(back.groups, s.groups);
        for (a, b) in back.layers.iter().zip(&s.layers) {
            assert_eq!(a.group, b.group);
            assert_eq!(a.backdrops, b.backdrops);
            assert_eq!(
                bytemuck::cast_slice::<Quad, u8>(&a.quads),
                bytemuck::cast_slice::<Quad, u8>(&b.quads)
            );
        }
        // The text system's uploads go across too.
        let mut text = TextSystem::new();
        let style = crate::TextStyle {
            family: std::borrow::Cow::Borrowed("Menlo, monospace"),
            size: 13.0,
            line_height: 1.5,
            cell_grid: false,
            weight: 400.0,
            ligatures: true,
        };
        let line = text.shape_line("Hi", &[], Color::hex(0xffffff), &style, 2.0);
        text.paint_line(&mut s, &line, (0.0, 0.0));
        let mut up = Vec::new();
        let (bytes, reset) = text.encode_uploads(&mut up);
        assert!(bytes > 0 && !reset);
        let mut other = TextSystem::new();
        other.decode_uploads(&mut Reader::new(&up)).unwrap();
        assert_eq!(other.mask_atlas.pending.len(), 2);
    }
}
