//! Texture atlas space management: CPU-side allocation plus deferred GPU
//! uploads. One instance per atlas texture (coverage masks, color glyphs).
//! The glyph → location cache lives in `TextSystem`; see docs/rendering.md §4.

use etagere::{AllocId, AtlasAllocator, size2};

use crate::scene::Rect;

/// Identifies one rasterization of a glyph.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct GlyphKey {
    pub font: u64,
    pub font_index: u32,
    pub glyph: u32,
    /// Font size in physical pixels, as `f32::to_bits`.
    pub size_bits: u32,
    /// Horizontal subpixel bin, `0..SUBPIXEL_BINS`.
    pub subpixel: u8,
    /// Outline dilation in 1/256 physical px (D-069).
    pub dilate: u16,
    /// Synthetic italic, degrees.
    pub skew: i8,
    /// Synthetic bold.
    pub embolden: bool,
    /// A variable font's instance: its normalized coordinates' id in the
    /// text system (0: the font's default; D-557).
    pub coords: u64,
    /// Blurred: which of the text system's `BLURS` (0: sharp).
    pub blur: u8,
}

/// Which atlas texture a glyph lives in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AtlasKind {
    /// R8 coverage; tinted with the text color.
    Mask,
    /// RGBA8 straight-alpha bitmap (emoji); drawn as-is.
    Color,
}

/// Where a rasterized glyph lives, and how to place it relative to the pen.
#[derive(Clone, Copy, Debug)]
pub(crate) struct GlyphEntry {
    pub kind: AtlasKind,
    /// Source rectangle in texels.
    pub uv: Rect,
    pub left: i32,
    pub top: i32,
    /// Its space in the atlas, to free when it's evicted.
    pub alloc: AllocId,
    /// The text system's frame it was last drawn in: one not drawn in the
    /// current frame can be evicted to make room (D-1083).
    pub used: u64,
}

pub(crate) struct PendingUpload {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
}

pub(crate) struct Atlas {
    pub size: u32,
    pub bytes_per_pixel: u32,
    allocator: AtlasAllocator,
    pub pending: Vec<PendingUpload>,
    /// Set when an allocation failed this frame; the owner resets the atlas
    /// after the frame is submitted (resetting mid-frame would let new
    /// uploads overwrite texels that already-emitted sprites point at).
    pub overflowed: bool,
}

/// Padding around each entry so neighbours can never bleed into each other,
/// even if we later switch from texel loads to filtered sampling.
const PAD: i32 = 1;

impl Atlas {
    pub fn new(size: u32, bytes_per_pixel: u32) -> Self {
        Self {
            size,
            bytes_per_pixel,
            allocator: AtlasAllocator::new(size2(size as i32, size as i32)),
            pending: Vec::new(),
            overflowed: false,
        }
    }

    /// Reserve space for a `w`×`h` image and queue its upload. Returns the
    /// texel rectangle and its allocation, or gives `data` back if there's
    /// no room (the caller may evict and try again, else set `overflowed`).
    pub fn allocate(&mut self, w: u32, h: u32, data: Vec<u8>) -> Result<(Rect, AllocId), Vec<u8>> {
        debug_assert_eq!(data.len() as u32, w * h * self.bytes_per_pixel);
        let Some(alloc) = self
            .allocator
            .allocate(size2(w as i32 + PAD * 2, h as i32 + PAD * 2))
        else {
            return Err(data);
        };
        let x = (alloc.rectangle.min.x + PAD) as u32;
        let y = (alloc.rectangle.min.y + PAD) as u32;
        self.pending.push(PendingUpload { x, y, w, h, data });
        Ok((Rect::new(x as f32, y as f32, w as f32, h as f32), alloc.id))
    }

    /// Free an allocation. Its texels stay until something new is
    /// uploaded over them; nothing drawn from now on may refer to them.
    pub fn deallocate(&mut self, id: AllocId) {
        self.allocator.deallocate(id);
    }

    /// Forget every allocation. Stale texels stay in the texture but nothing
    /// references them any more.
    pub fn clear(&mut self) {
        self.allocator.clear();
        self.pending.clear();
        self.overflowed = false;
    }

    /// Fraction of atlas area allocated, `0.0..=1.0`.
    pub fn occupancy(&self) -> f32 {
        let total = (self.size * self.size) as f32;
        1.0 - self.allocator.free_space() as f32 / total
    }
}
