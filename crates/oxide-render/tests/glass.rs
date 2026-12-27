//! Glass on a real GPU: what's under it is frosted and tinted, its edge
//! takes the colour of what's around it, and a partial redraw of what it
//! reads matches a full one.

use oxide_render::{Color, Glass, GpuContext, Quad, Rect, Renderer, Scene, TextSystem};

const W: u32 = 200;
const H: u32 = 100;
const BLACK: Color = Color::rgba(0.0, 0.0, 0.0, 1.0);

fn setup() -> (GpuContext, TextSystem, Renderer) {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let gpu = pollster::block_on(GpuContext::new(instance, None));
    let text = TextSystem::new();
    let renderer = Renderer::new(&gpu, wgpu::TextureFormat::Rgba8Unorm, &text);
    (gpu, text, renderer)
}

fn glass() -> Glass {
    Glass {
        bounds: Rect::new(50.0, 40.0, 100.0, 28.0),
        corner_radius: 14.0,
        blur: 8.0,
        reach: 20.0,
        tint: Color::rgba(0.12, 0.12, 0.13, 0.7),
        highlight: Color::rgba(1.0, 1.0, 1.0, 0.8),
        outline: Color::rgba(0.0, 0.0, 0.0, 0.3),
        strength: 1.0,
    }
}

fn px(rgba: &[u8], x: u32, y: u32) -> [i32; 4] {
    let i = ((y * W + x) * 4) as usize;
    [0, 1, 2, 3].map(|k| rgba[i + k] as i32)
}

/// Black, with `color` over the top 36 px: near the glass, never under it.
fn beside(color: Color) -> Scene {
    let mut s = Scene::new(1.0);
    s.quad(Quad::fill(Rect::new(0.0, 0.0, W as f32, H as f32), BLACK));
    s.quad(Quad::fill(Rect::new(0.0, 0.0, W as f32, 36.0), color));
    s
}

#[test]
fn its_edge_takes_the_colour_around_it() {
    let (gpu, mut text, mut renderer) = setup();
    let mut shot = |mut s: Scene| {
        s.glass(glass());
        renderer.snapshot(&gpu, &s, &mut text, (W, H), BLACK)
    };
    let teal = shot(beside(Color::rgba(0.1, 0.7, 0.7, 1.0)));
    let red = shot(beside(Color::rgba(0.8, 0.1, 0.1, 1.0)));
    // Just inside the top edge, past the rim.
    let (t, r) = (px(&teal, 100, 43), px(&red, 100, 43));
    assert!(t[1] > t[0] + 15 && t[2] > t[0] + 15, "teal glow: {t:?}");
    assert!(r[0] > r[1] + 15 && r[0] > r[2] + 15, "red glow: {r:?}");
    // The rim itself, brighter than the glow.
    let rim = px(&teal, 100, 41);
    assert!(rim[1] > t[1] + 15, "a rim {rim:?} over the glow {t:?}");
    // The far edge has nothing colourful near it.
    let b = px(&teal, 100, 64);
    assert!((b[1] - b[0]).abs() < 12, "the bottom stays grey: {b:?}");
    // Outside the capsule nothing changes: its corner, and beside it.
    assert_eq!(px(&teal, 51, 66), [0, 0, 0, 255]);
    assert_eq!(px(&teal, 48, 54), [0, 0, 0, 255]);
}

/// The light is at the top left: that end's rim is brighter than the
/// bottom left's, and the bottom right's, opposite, catches it again.
#[test]
fn its_rim_is_lit_from_the_top_left_and_opposite() {
    let (gpu, mut text, mut renderer) = setup();
    let mut s = Scene::new(1.0);
    s.quad(Quad::fill(
        Rect::new(0.0, 0.0, W as f32, H as f32),
        Color::rgba(0.1, 0.1, 0.1, 1.0),
    ));
    s.glass(glass());
    let img = renderer.snapshot(&gpu, &s, &mut text, (W, H), BLACK);
    // The brightest pixel along a cap's diagonal, for each corner.
    let brightest = |sx: i32, sy: i32| {
        (8..15)
            .flat_map(|k| (8..15).map(move |j| (k, j)))
            .map(|(k, j)| {
                let cx = if sx < 0 { 64 } else { 135 };
                let cy = if sy < 0 { 54 } else { 53 };
                px(&img, (cx + sx * k) as u32, (cy + sy * j) as u32)[1]
            })
            .max()
            .unwrap()
    };
    let (tl, br) = (brightest(-1, -1), brightest(1, 1));
    let (tr, bl) = (brightest(1, -1), brightest(-1, 1));
    assert!(tl > br && br > tr.max(bl) + 20, "{tl} {br} / {tr} {bl}");
}

#[test]
fn what_is_under_it_is_frosted_and_a_partial_redraw_matches() {
    let (gpu, mut text, mut renderer) = setup();
    let mut s = Scene::new(1.0);
    for x in 0..W {
        let c = if x % 2 == 0 { 0.0 } else { 1.0 };
        s.quad(Quad::fill(
            Rect::new(x as f32, 0.0, 1.0, H as f32),
            Color::rgba(c, c, c, 1.0),
        ));
    }
    let g = glass();
    s.glass(g);
    s.quad(Quad::fill(
        Rect::new(90.0, 50.0, 20.0, 4.0),
        Color::rgba(1.0, 0.0, 0.0, 1.0),
    ));
    let full = renderer.snapshot(&gpu, &s, &mut text, (W, H), BLACK);
    let (a, b) = (px(&full, 80, 54), px(&full, 81, 54));
    assert!((a[0] - b[0]).abs() < 8, "frosted: {a:?} {b:?}");
    assert!((40..130).contains(&a[0]), "tinted: {a:?}");
    assert_eq!(px(&full, 100, 52), [255, 0, 0, 255], "content is sharp");

    let (target, view) = renderer.create_target(&gpu, (W, H));
    let area = g.area();
    let area = [area.x, area.y, area.w, area.h].map(|v| v as u32);
    for (clear, scissor) in [(Some(BLACK), None), (None, Some([area]))] {
        renderer.render_region(
            &gpu,
            &s,
            &mut text,
            &view,
            Some(&target),
            (W, H),
            clear,
            scissor.as_ref().map(|s| &s[..]),
        );
    }
    let partial = renderer.read_texture(&gpu, &target);
    assert_eq!(full, partial, "a partial redraw matches the full frame");
}

/// In a group (a dialog fading in) it reads the group's content, not what
/// the group covers.
#[test]
fn in_a_group_it_reads_the_group() {
    let (gpu, mut text, mut renderer) = setup();
    let mut shot = |grouped: bool| {
        let mut s = Scene::new(1.0);
        let all = Rect::new(0.0, 0.0, W as f32, H as f32);
        s.quad(Quad::fill(all, Color::rgba(1.0, 0.0, 0.0, 1.0)));
        if grouped {
            s.push_group(all, 1.0, (0.0, 0.0));
        }
        s.quad(Quad::fill(all, Color::rgba(0.1, 0.2, 0.6, 1.0)));
        s.glass(glass());
        if grouped {
            s.pop_group();
        }
        renderer.snapshot(&gpu, &s, &mut text, (W, H), BLACK)
    };
    let (direct, grouped) = (shot(false), shot(true));
    let off = direct
        .iter()
        .zip(&grouped)
        .filter(|(a, b)| a.abs_diff(**b) > 1)
        .count();
    assert_eq!(off, 0);
}

/// Without a source to read (`render`), it's still there: its tint.
#[test]
fn without_a_source_it_is_its_tint() {
    let (gpu, mut text, mut renderer) = setup();
    let mut s = beside(Color::rgba(0.1, 0.7, 0.7, 1.0));
    s.glass(glass());
    let (target, view) = renderer.create_target(&gpu, (W, H));
    renderer.render(&gpu, &s, &mut text, &view, (W, H), BLACK);
    let img = renderer.read_texture(&gpu, &target);
    let p = px(&img, 100, 54);
    assert!(
        (p[0] - 31).abs() < 3 && (p[2] - 33).abs() < 3,
        "the tint: {p:?}"
    );
}

/// Frames of 2400×1520 at 2× with 0, 1, 4 and 20 glass buttons.
/// `cargo test --release -p oxide-render --test glass -- --ignored --nocapture`.
#[test]
#[ignore]
fn measure_glass_cost() {
    let (gpu, mut text, _) = setup();
    let mut renderer = Renderer::new(&gpu, wgpu::TextureFormat::Bgra8Unorm, &text);
    let size = (2400, 1520);
    let (target, view) = renderer.create_target(&gpu, size);
    for round in 0..2 {
        for count in [0, 1, 4, 20] {
            let mut s = Scene::new(2.0);
            for i in 0..300 {
                s.quad(Quad::fill(
                    Rect::new(0.0, (i * 5) as f32, 1200.0, 4.0),
                    Color::rgba((i % 7) as f32 / 7.0, 0.3, 0.6, 1.0),
                ));
            }
            for i in 0..count {
                s.glass(Glass {
                    bounds: Rect::new(
                        40.0 + (i % 5) as f32 * 120.0,
                        40.0 + (i / 5) as f32 * 60.0,
                        100.0,
                        28.0,
                    ),
                    ..glass()
                });
            }
            let mut times: Vec<f64> = (0..200)
                .map(|_| {
                    let t = std::time::Instant::now();
                    renderer.render_region(
                        &gpu,
                        &s,
                        &mut text,
                        &view,
                        Some(&target),
                        size,
                        Some(BLACK),
                        None,
                    );
                    gpu.device
                        .poll(wgpu::PollType::wait_indefinitely())
                        .unwrap();
                    t.elapsed().as_secs_f64() * 1000.0
                })
                .collect();
            times.sort_by(f64::total_cmp);
            if round == 1 {
                eprintln!(
                    "{count:2} glass: median {:.3} ms, p95 {:.3} ms (CPU + GPU, waited)",
                    times[100], times[190]
                );
            }
        }
    }
}
