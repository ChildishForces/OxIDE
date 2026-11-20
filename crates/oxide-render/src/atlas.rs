//! Single-channel glyph atlas: CPU-side allocation plus deferred GPU uploads.

use std::collections::HashMap;

use etagere::{AtlasAllocator, size2};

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
}

/// Where a rasterized glyph lives in the atlas, and how to place it relative
/// to the pen position.
#[derive(Clone, Copy, Debug)]
pub(crate) struct GlyphEntry {
    pub uv: Rect,
    pub left: i32,
    pub top: i32,
}

pub(crate) struct PendingUpload {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
}

pub(crate) struct GlyphAtlas {
    pub size: u32,
    allocator: AtlasAllocator,
    /// `None` caches glyphs with no coverage (spaces) so we don't re-rasterize.
    entries: HashMap<GlyphKey, Option<GlyphEntry>>,
    pub pending: Vec<PendingUpload>,
}

/// Padding around each glyph so bilinear-free sampling never bleeds.
const PAD: i32 = 1;

impl GlyphAtlas {
    pub fn new(size: u32) -> Self {
        Self {
            size,
            allocator: AtlasAllocator::new(size2(size as i32, size as i32)),
            entries: HashMap::new(),
            pending: Vec::new(),
        }
    }

    pub fn get(&self, key: &GlyphKey) -> Option<Option<GlyphEntry>> {
        self.entries.get(key).copied()
    }

    /// Insert a rasterized coverage mask. Returns `None` (and caches the
    /// miss) when the atlas is full; eviction is future work.
    pub fn insert(
        &mut self,
        key: GlyphKey,
        w: u32,
        h: u32,
        left: i32,
        top: i32,
        data: Vec<u8>,
    ) -> Option<GlyphEntry> {
        if w == 0 || h == 0 {
            self.entries.insert(key, None);
            return None;
        }
        let alloc = self
            .allocator
            .allocate(size2(w as i32 + PAD * 2, h as i32 + PAD * 2));
        let Some(alloc) = alloc else {
            self.entries.insert(key, None);
            return None;
        };
        let x = (alloc.rectangle.min.x + PAD) as u32;
        let y = (alloc.rectangle.min.y + PAD) as u32;
        self.pending.push(PendingUpload { x, y, w, h, data });
        let entry = GlyphEntry {
            uv: Rect::new(x as f32, y as f32, w as f32, h as f32),
            left,
            top,
        };
        self.entries.insert(key, Some(entry));
        Some(entry)
    }

    pub fn glyph_count(&self) -> usize {
        self.entries.len()
    }

    /// Fraction of atlas area allocated, `0.0..=1.0`.
    pub fn occupancy(&self) -> f32 {
        let total = (self.size * self.size) as f32;
        let free = self.allocator.free_space() as f32;
        1.0 - free / total
    }
}
