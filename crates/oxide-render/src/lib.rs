//! OxIDE renderer: an instanced-quad + glyph-atlas renderer on wgpu.
//!
//! The renderer draws exactly the primitives an IDE needs: rounded/bordered
//! rectangles with soft shadows, and text glyphs rasterized into an atlas.
//! Scenes are rebuilt every frame and drawn layer by layer, so later layers
//! (popups, overlays) always paint over earlier ones.
//!
//! The full walkthrough is in `docs/rendering.md`.

mod atlas;
pub mod dictionaries;
mod gpu;
mod icon;
pub mod remote;
mod renderer;
mod scene;
pub mod shader_preview;
pub mod surface;
mod svg_image;
pub use svg_image::{
    FontAxis, FontFace, SvgImage, font_axes, font_characters, font_face_bytes, font_faces,
};
mod text;

pub use gpu::GpuContext;
pub use icon::{Icon, set_icon_palette};
pub use renderer::{FrameStats, Renderer};
pub use scene::{Backdrop, Color, Glass, Group, Quad, Rect, Scene, SceneMark, Sprite, SurfaceQuad};
pub use surface::{Frame, Surface, SurfaceId, frame as surface_frame};
pub use text::{
    GlyphRendering, ShapedLine, SpanStyle, TextBlock, TextStyle, TextSystem, bundled_font,
    font_families, monospace_families, warm_fonts,
};
