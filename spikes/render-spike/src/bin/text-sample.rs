//! Headless text sample for comparing our text rendering with Core Text
//! (D-069): the same lines, font, size, colours and scale as
//! `tools/coretext-sample.js` draws natively.
//!
//! ```text
//! text-sample out.png [FONT_SIZE] [SCALE] [--hint 0|1] [--dilate LOGICAL_PX]
//! ```
//! Without flags it uses the platform default (`GlyphRendering`).

use oxide_render::{Color, GpuContext, Renderer, Scene, TextStyle, TextSystem};
use std::borrow::Cow;

pub const LINES: &[&str] = &[
    "fn list(&self, q: &ListQuery) -> Vec<Todo> {",
    "    let todos = self.todos.read().unwrap();",
    "    out.sort_by(|a, b| a.title.cmp(&b.title)); // 0O1lI|",
    "The quick brown fox jumps over the lazy dog 0123456789",
];

fn main() {
    let all: Vec<String> = std::env::args().skip(1).collect();
    let flag = |name: &str| {
        all.iter()
            .position(|a| a == name)
            .and_then(|i| all.get(i + 1))
            .cloned()
    };
    let mut args = all.iter().take_while(|a| !a.starts_with("--")).cloned();
    let out = args.next().unwrap_or_else(|| "text-sample.png".into());
    let size: f32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(13.0);
    let scale: f32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(2.0);
    let (bg, fg) = (Color::hex(0x2b2b2b), Color::hex(0xa9b7c6));
    let logical = (620.0f32, 20.0 + LINES.len() as f32 * size * 1.5);
    let px = ((logical.0 * scale) as u32, (logical.1 * scale) as u32);

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let gpu = pollster::block_on(GpuContext::new(instance, None));
    let mut text = TextSystem::new();
    if let Some(h) = flag("--hint") {
        text.rendering.hint = h != "0";
    }
    if let Some(d) = flag("--dilate").and_then(|d| d.parse().ok()) {
        text.rendering.dilate = d;
    }
    let mut renderer = Renderer::new(&gpu, wgpu::TextureFormat::Bgra8Unorm, &text);
    let mut scene = Scene::new(scale);
    let style = TextStyle {
        family: Cow::Borrowed("JetBrains Mono"),
        size,
        line_height: 1.5,
        cell_grid: false,
        weight: 400.0,
        ligatures: true,
    };
    for (i, l) in LINES.iter().enumerate() {
        let line = text.shape_line(l, &[], fg, &style, scale);
        // Baseline-aligned rows at a fixed pitch, as the native sample does.
        let y = 10.0 + i as f32 * size * 1.5;
        text.paint_line(&mut scene, &line, (10.0, y));
    }
    let rgba = renderer.snapshot(&gpu, &scene, &mut text, px, bg);
    let file = std::io::BufWriter::new(std::fs::File::create(&out).expect("create png"));
    let mut enc = png::Encoder::new(file, px.0, px.1);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(&rgba).unwrap();
    println!(
        "wrote {out} ({}x{}, JetBrains Mono {size} pt at {scale}x, {:?})",
        px.0, px.1, text.rendering
    );
}
