//! Groups (D-266) on a real GPU: a group at full opacity draws exactly
//! what its content would; at half, its parts fade together (what's under
//! one of its parts doesn't show through it); its offset moves it; nested
//! groups' opacities multiply; text in a group matches text without one;
//! and a partial redraw of a group matches the full frame.

use oxide_render::{Color, GpuContext, Quad, Rect, Renderer, Scene, TextStyle, TextSystem};

const W: u32 = 120;
const H: u32 = 80;
const BG: Color = Color::rgba(0.0, 0.0, 0.0, 1.0);

fn px(rgba: &[u8], x: u32, y: u32) -> [u8; 4] {
    let i = ((y * W + x) * 4) as usize;
    [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
}

fn differing(a: &[u8], b: &[u8]) -> usize {
    a.chunks(4)
        .zip(b.chunks(4))
        .filter(|(a, b)| a.iter().zip(*b).any(|(x, y)| x.abs_diff(*y) > 1))
        .count()
}

/// A red square, a blue one overlapping it, and a line of text.
fn content(s: &mut Scene, text: &mut TextSystem) {
    s.quad(Quad::fill(
        Rect::new(10.0, 10.0, 40.0, 40.0),
        Color::rgba(1.0, 0.0, 0.0, 1.0),
    ));
    s.quad(
        Quad::fill(
            Rect::new(30.0, 20.0, 40.0, 40.0),
            Color::rgba(0.0, 0.0, 1.0, 1.0),
        )
        .rounded(6.0),
    );
    let style = TextStyle {
        family: "Helvetica".into(),
        size: 13.0,
        line_height: 1.2,
        cell_grid: false,
        weight: 400.0,
        ligatures: true,
    };
    let line = text.shape_line(
        "Fade",
        &[],
        Color::rgba(1.0, 1.0, 1.0, 1.0),
        &style,
        s.scale,
    );
    text.paint_line(s, &line, (75.0, 60.0));
}

fn setup() -> (GpuContext, TextSystem, Renderer) {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let gpu = pollster::block_on(GpuContext::new(instance, None));
    let text = TextSystem::new();
    let renderer = Renderer::new(&gpu, wgpu::TextureFormat::Rgba8Unorm, &text);
    (gpu, text, renderer)
}

#[test]
fn a_whole_group_draws_what_its_content_would() {
    let (gpu, mut text, mut renderer) = setup();
    let mut plain = Scene::new(1.0);
    content(&mut plain, &mut text);
    let direct = renderer.snapshot(&gpu, &plain, &mut text, (W, H), BG);
    let mut grouped = Scene::new(1.0);
    grouped.push_group(Rect::new(0.0, 0.0, W as f32, H as f32), 1.0, (0.0, 0.0));
    content(&mut grouped, &mut text);
    grouped.pop_group();
    let via = renderer.snapshot(&gpu, &grouped, &mut text, (W, H), BG);
    assert_eq!(differing(&direct, &via), 0, "same pixels at full opacity");
}

#[test]
fn a_group_fades_as_one_image() {
    let (gpu, mut text, mut renderer) = setup();
    let mut s = Scene::new(1.0);
    // Grey under it, so a see-through would show.
    s.quad(Quad::fill(
        Rect::new(0.0, 0.0, W as f32, H as f32),
        Color::rgba(0.5, 0.5, 0.5, 1.0),
    ));
    s.push_group(Rect::new(0.0, 0.0, W as f32, H as f32), 0.5, (0.0, 0.0));
    content(&mut s, &mut text);
    s.pop_group();
    // Drawn after the group: on top, at full strength.
    s.quad(Quad::fill(
        Rect::new(100.0, 0.0, 10.0, 10.0),
        Color::rgba(0.0, 1.0, 0.0, 1.0),
    ));
    let img = renderer.snapshot(&gpu, &s, &mut text, (W, H), BG);
    // Where blue covers red: half blue, half grey; no red shows through.
    let overlap = px(&img, 40, 30);
    assert!(
        overlap[0].abs_diff(64) <= 2,
        "no red under the blue: {overlap:?}"
    );
    assert!(overlap[2].abs_diff(191) <= 2, "{overlap:?}");
    // Red alone: half red over grey.
    let red = px(&img, 15, 15);
    assert!(
        red[0].abs_diff(191) <= 2 && red[2].abs_diff(64) <= 2,
        "{red:?}"
    );
    // Outside the content: the grey, untouched.
    assert!(px(&img, 5, 75)[0].abs_diff(128) <= 1);
    assert_eq!(px(&img, 105, 5), [0, 255, 0, 255]);
}

#[test]
fn offsets_move_and_nested_opacities_multiply() {
    let (gpu, mut text, mut renderer) = setup();
    let white = Color::rgba(1.0, 1.0, 1.0, 1.0);
    let mut s = Scene::new(1.0);
    s.push_group(Rect::new(0.0, 0.0, W as f32, H as f32), 0.5, (0.0, 4.0));
    s.push_group(Rect::new(0.0, 0.0, W as f32, H as f32), 0.5, (0.0, 0.0));
    s.quad(Quad::fill(Rect::new(10.0, 10.0, 20.0, 20.0), white));
    s.pop_group();
    s.pop_group();
    let img = renderer.snapshot(&gpu, &s, &mut text, (W, H), BG);
    // A quarter of white, 4 px lower: rows 14..34.
    assert!(px(&img, 15, 12)[0] <= 1, "above it: moved down");
    assert!(
        px(&img, 15, 20)[0].abs_diff(64) <= 2,
        "{:?}",
        px(&img, 15, 20)
    );
    assert!(px(&img, 15, 32)[0].abs_diff(64) <= 2, "the moved bottom");
    assert!(px(&img, 15, 35)[0] <= 1);
}

#[test]
fn a_scaled_group_shrinks_about_its_anchor() {
    let (gpu, mut text, mut renderer) = setup();
    let white = Color::rgba(1.0, 1.0, 1.0, 1.0);
    let draw = |anchor: (f32, f32), text: &mut TextSystem, renderer: &mut Renderer| {
        let mut s = Scene::new(1.0);
        s.push_group_scaled(
            Rect::new(0.0, 0.0, W as f32, H as f32),
            1.0,
            (0.0, 0.0),
            0.5,
            anchor,
        );
        s.quad(Quad::fill(Rect::new(20.0, 20.0, 40.0, 40.0), white));
        s.pop_group();
        renderer.snapshot(&gpu, &s, text, (W, H), BG)
    };
    // About its top left: 20..40 on each side.
    let img = draw((20.0, 20.0), &mut text, &mut renderer);
    assert_eq!(px(&img, 25, 25), [255, 255, 255, 255]);
    assert_eq!(px(&img, 38, 38), [255, 255, 255, 255]);
    assert!(px(&img, 45, 45)[0] <= 1, "{:?}", px(&img, 45, 45));
    assert!(px(&img, 15, 15)[0] <= 1);
    // About its bottom right: 40..60.
    let img = draw((60.0, 60.0), &mut text, &mut renderer);
    assert_eq!(px(&img, 55, 55), [255, 255, 255, 255]);
    assert!(px(&img, 35, 35)[0] <= 1);
    assert!(px(&img, 65, 65)[0] <= 1);
}

#[test]
fn bounds_and_clips_limit_the_composite_and_partial_redraws_match() {
    let (gpu, mut text, mut renderer) = setup();
    let scene = |text: &mut TextSystem| {
        let mut s = Scene::new(2.0);
        // An opaque background, as the kit paints under any damage.
        s.quad(Quad::fill(Rect::new(0.0, 0.0, W as f32, H as f32), BG));
        s.push_clip(Rect::new(0.0, 0.0, 50.0, H as f32 / 2.0));
        s.push_group(Rect::new(0.0, 0.0, 40.0, H as f32 / 2.0), 0.75, (0.0, 0.0));
        content(&mut s, text);
        s.pop_group();
        s.pop_clip();
        s
    };
    let size = (W, H);
    let s = scene(&mut text);
    let full = renderer.snapshot(&gpu, &s, &mut text, size, BG);
    // Physical px (scale 2): the group shows inside x < 80 only.
    let inside = px(&full, 50, 30);
    assert!(inside[0] > 100, "{inside:?}");
    assert!(px(&full, 90, 70)[2] <= 1, "past its bounds: not shown");
    let (target, view) = renderer.create_target(&gpu, size);
    renderer.render_region(
        &gpu,
        &s,
        &mut text,
        &view,
        Some(&target),
        size,
        Some(BG),
        None,
    );
    renderer.render_region(
        &gpu,
        &s,
        &mut text,
        &view,
        Some(&target),
        size,
        None,
        Some(&[[20, 10, 30, 30]]),
    );
    let partial = renderer.read_texture(&gpu, &target);
    assert_eq!(differing(&full, &partial), 0, "partial redraw matches");
}

#[test]
fn a_frame_of_only_a_group_is_still_cleared() {
    let (gpu, mut text, mut renderer) = setup();
    let mut s = Scene::new(1.0);
    s.push_group(Rect::new(0.0, 0.0, 10.0, 10.0), 0.5, (0.0, 0.0));
    s.pop_group();
    let img = renderer.snapshot(&gpu, &s, &mut text, (W, H), Color::rgba(0.0, 0.0, 1.0, 1.0));
    assert_eq!(px(&img, 60, 40), [0, 0, 255, 255]);
}

/// What a group costs (D-266): a 2400×1520 frame of 2,000 quads and text,
/// with and without a 600×200 group fading in it, GPU waited each frame.
/// `cargo test --release -p oxide-render --test group -- --ignored --nocapture`
#[test]
#[ignore]
fn bench_a_group() {
    let (gpu, mut text, mut renderer) = setup();
    let size = (2400, 1520);
    let (target, view) = renderer.create_target(&gpu, size);
    let frame = |text: &mut TextSystem, group: bool| {
        let mut s = Scene::new(2.0);
        for i in 0..2000 {
            let (x, y) = ((i % 50) as f32 * 24.0, (i / 50) as f32 * 19.0);
            s.quad(Quad::fill(
                Rect::new(x, y, 20.0, 15.0),
                Color::rgba(0.2, 0.3, 0.4, 1.0),
            ));
        }
        if group {
            s.push_group(Rect::new(100.0, 100.0, 600.0, 200.0), 0.5, (0.0, 2.0));
        }
        content(&mut s, text);
        if group {
            s.pop_group();
        }
        s
    };
    for group in [false, true] {
        let s = frame(&mut text, group);
        let mut times = Vec::new();
        for _ in 0..200 {
            let t = std::time::Instant::now();
            renderer.render_region(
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
        }
        times.sort_by(f64::total_cmp);
        println!(
            "group {group}: median {:.3} ms, p95 {:.3} ms",
            times[100], times[190]
        );
    }
}

/// A caret (ADR 0030): text drawn before `above_text` doesn't cover what's
/// drawn after it, as it does within a layer.
#[test]
fn a_quad_drawn_above_text_covers_it() {
    let (gpu, mut text, mut renderer) = setup();
    let style = TextStyle {
        family: "Helvetica".into(),
        size: 40.0,
        line_height: 1.2,
        cell_grid: false,
        weight: 400.0,
        ligatures: true,
    };
    let red = Color::rgba(1.0, 0.0, 0.0, 1.0);
    let bar = Rect::new(20.0, 10.0, 30.0, 40.0);
    let mut not_red = |above: bool| {
        let mut s = Scene::new(1.0);
        let line = text.shape_line("MMM", &[], Color::rgba(1.0, 1.0, 1.0, 1.0), &style, 1.0);
        text.paint_line(&mut s, &line, (5.0, 5.0));
        if above {
            s.above_text();
        }
        s.quad(Quad::fill(bar, red));
        let rgba = renderer.snapshot(&gpu, &s, &mut text, (W, H), BG);
        (20..50)
            .flat_map(|x| (10..50).map(move |y| (x, y)))
            .filter(|&(x, y)| px(&rgba, x, y) != [255, 0, 0, 255])
            .count()
    };
    assert!(not_red(false) > 0, "glyphs are above a layer's quads");
    assert_eq!(not_red(true), 0);
}
