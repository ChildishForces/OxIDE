//! Surfaces (D-333) on a real GPU: a frame drawn 1:1 is its pixels; a new
//! frame (or just its dirty rect) replaces it; a surface under text stays
//! under it; scaled down it's filtered; rounded corners show what's under
//! them; a dropped surface draws nothing. And an ignored bench: uploading
//! a phone-sized 2× frame.

use std::sync::Arc;

use oxide_render::{
    Color, Frame, GpuContext, Quad, Rect, Renderer, Scene, Surface, TextStyle, TextSystem,
};

const W: u32 = 64;
const H: u32 = 48;
const BG: Color = Color::rgba(0.0, 0.0, 0.0, 1.0);

fn setup() -> (GpuContext, TextSystem, Renderer) {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let gpu = pollster::block_on(GpuContext::new(instance, None));
    let text = TextSystem::new();
    let renderer = Renderer::new(&gpu, wgpu::TextureFormat::Rgba8Unorm, &text);
    (gpu, text, renderer)
}

fn px(rgba: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * w + x) * 4) as usize;
    [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
}

/// A `w`×`h` frame: each pixel's red its x, green its y, blue `b`.
fn gradient(w: u32, h: u32, b: u8) -> Arc<[u8]> {
    let mut p = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            p.extend_from_slice(&[x as u8, y as u8, b, 255]);
        }
    }
    p.into()
}

#[test]
fn frames_draw_one_to_one_and_update() {
    let (gpu, mut text, mut renderer) = setup();
    let surface = Surface::new();
    surface.set_frame(Frame {
        width: 32,
        height: 16,
        pixels: gradient(32, 16, 7),
        dirty: None,
    });
    let mut s = Scene::new(1.0);
    s.surface(surface.id(), Rect::new(10.0, 20.0, 32.0, 16.0), 1.0, 0.0);
    let img = renderer.snapshot(&gpu, &s, &mut text, (W, H), BG);
    assert_eq!(px(&img, W, 10, 20), [0, 0, 7, 255], "its first pixel");
    assert_eq!(px(&img, W, 41, 35), [31, 15, 7, 255], "its last pixel");
    assert_eq!(px(&img, W, 9, 20), [0, 0, 0, 255], "nothing outside");
    assert_eq!(px(&img, W, 42, 35), [0, 0, 0, 255]);
    // A new frame with only a rect changed: that rect updates.
    let mut p = gradient(32, 16, 7).to_vec();
    let i = ((3 * 32 + 5) * 4) as usize;
    p[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
    surface.set_frame(Frame {
        width: 32,
        height: 16,
        pixels: p.into(),
        dirty: Some([5, 3, 1, 1]),
    });
    let img = renderer.snapshot(&gpu, &s, &mut text, (W, H), BG);
    assert_eq!(px(&img, W, 15, 23), [255, 255, 255, 255]);
    assert_eq!(px(&img, W, 16, 23), [6, 3, 7, 255]);
    // Gone: nothing drawn.
    let id = surface.id();
    drop(surface);
    let mut s = Scene::new(1.0);
    s.surface(id, Rect::new(10.0, 20.0, 32.0, 16.0), 1.0, 0.0);
    let img = renderer.snapshot(&gpu, &s, &mut text, (W, H), BG);
    assert_eq!(px(&img, W, 10, 20), [0, 0, 0, 255]);
}

#[test]
fn over_quads_under_text_and_clipped() {
    let (gpu, mut text, mut renderer) = setup();
    let surface = Surface::new();
    let white: Arc<[u8]> = vec![255u8; 40 * 40 * 4].into();
    surface.set_frame(Frame {
        width: 40,
        height: 40,
        pixels: white,
        dirty: None,
    });
    let mut s = Scene::new(1.0);
    s.quad(Quad::fill(
        Rect::new(0.0, 0.0, 64.0, 48.0),
        Color::hex(0x00ff00),
    ));
    s.push_clip(Rect::new(0.0, 0.0, 30.0, 48.0));
    s.surface(surface.id(), Rect::new(0.0, 0.0, 40.0, 40.0), 1.0, 0.0);
    s.pop_clip();
    let style = TextStyle {
        family: "Helvetica".into(),
        size: 13.0,
        line_height: 1.2,
        cell_grid: false,
        weight: 700.0,
        ligatures: true,
    };
    let line = text.shape_line("MM", &[], Color::rgba(0.0, 0.0, 0.0, 1.0), &style, 1.0);
    text.paint_line(&mut s, &line, (2.0, 2.0));
    let img = renderer.snapshot(&gpu, &s, &mut text, (W, H), BG);
    assert_eq!(px(&img, W, 25, 35), [255, 255, 255, 255], "over the quad");
    assert_eq!(px(&img, W, 35, 35), [0, 255, 0, 255], "clipped");
    let dark = (0..14).any(|y| (2..20).any(|x| px(&img, W, x, y)[0] < 64));
    assert!(dark, "the text paints over it");
}

#[test]
fn scaled_rounded_and_faded() {
    let (gpu, mut text, mut renderer) = setup();
    let surface = Surface::new();
    // Black and white columns, scaled to half: grey.
    let mut p = Vec::new();
    for _ in 0..32 {
        for x in 0..32 {
            let v = if x % 2 == 0 { 255 } else { 0 };
            p.extend_from_slice(&[v, v, v, 255]);
        }
    }
    surface.set_frame(Frame {
        width: 32,
        height: 32,
        pixels: p.into(),
        dirty: None,
    });
    let mut s = Scene::new(1.0);
    s.surface(surface.id(), Rect::new(0.0, 0.0, 16.0, 16.0), 1.0, 6.0);
    s.surface(surface.id(), Rect::new(32.0, 0.0, 32.0, 32.0), 0.5, 0.0);
    let img = renderer.snapshot(&gpu, &s, &mut text, (W, H), BG);
    let mid = px(&img, W, 8, 8)[0];
    assert!((100..=155).contains(&mid), "filtered to grey: {mid}");
    assert_eq!(px(&img, W, 0, 0), [0, 0, 0, 255], "a rounded corner");
    assert_eq!(px(&img, W, 32, 5)[0], 128, "half opacity over black");
}

/// `cargo test --release -p oxide-render --test surface -- --ignored --nocapture`
#[test]
#[ignore]
fn bench_a_phone_frame() {
    let (gpu, mut text, mut renderer) = setup();
    let (fw, fh) = (1206, 2622); // iPhone 17 Pro, 3×
    let size = (2400, 1520);
    let (target, view) = renderer.create_target(&gpu, size);
    let surface = Surface::new();
    let mut s = Scene::new(2.0);
    s.surface(surface.id(), Rect::new(100.0, 20.0, 330.0, 717.0), 1.0, 0.0);
    for dirty in [None, Some([100, 200, 400, 120])] {
        let mut times = Vec::new();
        for i in 0..120u32 {
            surface.set_frame(Frame {
                width: fw,
                height: fh,
                pixels: gradient(fw, fh, i as u8),
                dirty,
            });
            let t = std::time::Instant::now();
            let stats = renderer.render_region(
                &gpu,
                &s,
                &mut text,
                &view,
                Some(&target),
                size,
                Some(BG),
                None,
            );
            gpu.device
                .poll(wgpu::PollType::wait_indefinitely())
                .unwrap();
            times.push(t.elapsed().as_secs_f64() * 1000.0);
            assert!(stats.surface_upload_bytes > 0);
        }
        times.sort_by(f64::total_cmp);
        println!(
            "{fw}x{fh} frame, dirty {dirty:?}: median {:.2} ms, p95 {:.2} ms (upload + draw, GPU waited)",
            times[times.len() / 2],
            times[times.len() * 95 / 100]
        );
    }
}
