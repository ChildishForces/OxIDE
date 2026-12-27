//! The progressive backdrop blur (D-138) on a real GPU: the top of the
//! strip is blurred and tinted, its bottom row is the content as drawn,
//! what's drawn after it stays sharp, and a partial redraw of the strip
//! matches a full one.

use oxide_render::{Backdrop, Color, GpuContext, Quad, Rect, Renderer, Scene, TextSystem};

const W: u32 = 200;
const H: u32 = 100;

/// One-pixel black and white stripes (worst case for a blur), a strip
/// over the top 40 px with a backdrop, and a sharp red bar drawn after it.
fn scene(scale: f32) -> Scene {
    let mut s = Scene::new(scale);
    for x in 0..W {
        let c = if x % 2 == 0 {
            Color::rgba(0.0, 0.0, 0.0, 1.0)
        } else {
            Color::rgba(1.0, 1.0, 1.0, 1.0)
        };
        s.quad(Quad::fill(Rect::new(x as f32, 0.0, 1.0, H as f32), c));
    }
    s.backdrop(Backdrop {
        bounds: Rect::new(0.0, 0.0, W as f32, 40.0),
        clip: Rect::UNCLIPPED,
        radius: 16.0,
        tint: Color::rgba(0.2, 0.2, 0.2, 0.5),
        overlay: Color::TRANSPARENT,
        from_bottom: false,
        strength: 1.0,
        glass: None,
    });
    s.quad(Quad::fill(
        Rect::new(10.0, 5.0, 20.0, 4.0),
        Color::rgba(1.0, 0.0, 0.0, 1.0),
    ));
    s
}

fn px(rgba: &[u8], x: u32, y: u32) -> [u8; 4] {
    let i = ((y * W + x) * 4) as usize;
    [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
}

#[test]
fn the_strip_blurs_progressively_and_partial_redraws_match() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let gpu = pollster::block_on(GpuContext::new(instance, None));
    let mut text = TextSystem::new();
    let mut renderer = Renderer::new(&gpu, wgpu::TextureFormat::Rgba8Unorm, &text);
    let full = renderer.snapshot(
        &gpu,
        &scene(1.0),
        &mut text,
        (W, H),
        Color::rgba(0.0, 0.0, 0.0, 1.0),
    );

    // Near the top: stripes blurred to grey (neighbours nearly equal), and
    // pulled toward the tint.
    let (a, b) = (px(&full, 100, 2), px(&full, 101, 2));
    assert!(
        (a[0] as i32 - b[0] as i32).abs() < 24,
        "blurred: {a:?} {b:?}"
    );
    assert!((60..200).contains(&a[0]), "grey, not black or white: {a:?}");
    // The bottom row of the strip: the stripes as drawn (no seam).
    assert_eq!(px(&full, 100, 39)[0], 0);
    assert_eq!(px(&full, 101, 39)[0], 255);
    // Below the strip: untouched.
    assert_eq!(px(&full, 101, 60)[0], 255);
    // Drawn after the backdrop: sharp.
    assert_eq!(px(&full, 15, 6), [255, 0, 0, 255]);

    // A partial redraw over a target that already holds the frame: the
    // strip redrawn (as the tree damages a whole strip) gives the same
    // pixels, not a blur of the old blur.
    let (target, view) = renderer.create_target(&gpu, (W, H));
    let s = scene(1.0);
    renderer.render_region(
        &gpu,
        &s,
        &mut text,
        &view,
        Some(&target),
        (W, H),
        Some(Color::rgba(0.0, 0.0, 0.0, 1.0)),
        None,
    );
    renderer.render_region(
        &gpu,
        &s,
        &mut text,
        &view,
        Some(&target),
        (W, H),
        None,
        Some(&[[0, 0, W, 40]]),
    );
    let partial = renderer.read_texture(&gpu, &target);
    let differing = full
        .chunks(4)
        .zip(partial.chunks(4))
        .filter(|(a, b)| a.iter().zip(*b).any(|(x, y)| x.abs_diff(*y) > 1))
        .count();
    assert_eq!(differing, 0, "partial redraw matches the full frame");
}

#[test]
fn the_overlay_is_a_linear_gradient_to_transparent() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let gpu = pollster::block_on(GpuContext::new(instance, None));
    let mut text = TextSystem::new();
    let mut renderer = Renderer::new(&gpu, wgpu::TextureFormat::Rgba8Unorm, &text);
    let mut s = Scene::new(1.0);
    let grey = Color::rgba(0.5, 0.5, 0.5, 1.0);
    s.quad(Quad::fill(Rect::new(0.0, 0.0, W as f32, H as f32), grey));
    s.backdrop(Backdrop {
        bounds: Rect::new(0.0, 0.0, W as f32, 40.0),
        clip: Rect::UNCLIPPED,
        radius: 16.0,
        tint: Color::TRANSPARENT,
        overlay: Color::rgba(1.0, 0.0, 0.0, 0.25),
        from_bottom: false,
        strength: 1.0,
        glass: None,
    });
    let img = renderer.snapshot(&gpu, &s, &mut text, (W, H), Color::rgba(0.0, 0.0, 0.0, 1.0));
    // Top row: a quarter of the way to red (the blur of flat grey is grey).
    let top = px(&img, 100, 0);
    assert!(
        (155..=162).contains(&top[0]) && (92..=99).contains(&top[1]),
        "{top:?}"
    );
    // Halfway down: about half that.
    let mid = px(&img, 100, 20);
    assert!((140..=147).contains(&mid[0]), "{mid:?}");
    // The bottom row: untouched grey.
    let bottom = px(&img, 100, 39);
    assert!(
        bottom[0].abs_diff(128) <= 2 && bottom[1].abs_diff(128) <= 2,
        "{bottom:?}"
    );
}

/// Upside down (D-223): the overlay strongest at the bottom edge, nothing
/// at the top.
#[test]
fn from_the_bottom_it_is_strongest_at_the_bottom() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let gpu = pollster::block_on(GpuContext::new(instance, None));
    let mut text = TextSystem::new();
    let mut renderer = Renderer::new(&gpu, wgpu::TextureFormat::Rgba8Unorm, &text);
    let mut s = Scene::new(1.0);
    let grey = Color::rgba(0.5, 0.5, 0.5, 1.0);
    s.quad(Quad::fill(Rect::new(0.0, 0.0, W as f32, H as f32), grey));
    s.backdrop(Backdrop {
        bounds: Rect::new(0.0, 0.0, W as f32, 40.0),
        clip: Rect::UNCLIPPED,
        radius: 16.0,
        tint: Color::TRANSPARENT,
        overlay: Color::rgba(1.0, 0.0, 0.0, 0.25),
        from_bottom: true,
        strength: 1.0,
        glass: None,
    });
    let img = renderer.snapshot(&gpu, &s, &mut text, (W, H), Color::rgba(0.0, 0.0, 0.0, 1.0));
    let bottom = px(&img, 100, 39);
    assert!((155..=162).contains(&bottom[0]), "{bottom:?}");
    let top = px(&img, 100, 0);
    assert!(top[0].abs_diff(128) <= 2, "{top:?}");
}

/// At strength 0 (D-224) it's the content as it was: nothing shows.
#[test]
fn at_strength_zero_nothing_shows() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let gpu = pollster::block_on(GpuContext::new(instance, None));
    let mut text = TextSystem::new();
    let mut renderer = Renderer::new(&gpu, wgpu::TextureFormat::Rgba8Unorm, &text);
    let mut s = Scene::new(1.0);
    for x in 0..W {
        let c = if x % 2 == 0 { 0.0 } else { 1.0 };
        s.quad(Quad::fill(
            Rect::new(x as f32, 0.0, 1.0, H as f32),
            Color::rgba(c, c, c, 1.0),
        ));
    }
    s.backdrop(Backdrop {
        bounds: Rect::new(0.0, 0.0, W as f32, 40.0),
        clip: Rect::UNCLIPPED,
        radius: 16.0,
        tint: Color::rgba(0.2, 0.2, 0.2, 0.5),
        overlay: Color::rgba(1.0, 0.0, 0.0, 0.25),
        from_bottom: false,
        strength: 0.0,
        glass: None,
    });
    let img = renderer.snapshot(&gpu, &s, &mut text, (W, H), Color::rgba(0.0, 0.0, 0.0, 1.0));
    for x in [100, 101] {
        let p = px(&img, x, 0);
        let want = if x % 2 == 0 { 0 } else { 255 };
        assert!(
            p[0].abs_diff(want) <= 2 && p[1].abs_diff(want) <= 2,
            "{x}: {p:?}"
        );
    }
}

/// GPU time for a 2400×1520 frame with and without one 2400×88 backdrop
/// (kit-spike's header at 2×). `cargo test --release -p oxide-render
/// --test backdrop -- --ignored --nocapture`.
#[test]
#[ignore]
fn measure_backdrop_cost() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let gpu = pollster::block_on(GpuContext::new(instance, None));
    let mut text = TextSystem::new();
    let mut renderer = Renderer::new(&gpu, wgpu::TextureFormat::Bgra8Unorm, &text);
    let size = (2400, 1520);
    let (target, view) = renderer.create_target(&gpu, size);
    let frame = |with: bool| {
        let mut s = Scene::new(2.0);
        for i in 0..300 {
            let y = (i * 5) as f32;
            s.quad(Quad::fill(
                Rect::new(0.0, y, 1200.0, 4.0),
                Color::rgba((i % 7) as f32 / 7.0, 0.3, 0.6, 1.0),
            ));
        }
        if with {
            s.backdrop(Backdrop {
                bounds: Rect::new(0.0, 0.0, 1200.0, 44.0),
                clip: Rect::UNCLIPPED,
                radius: 16.0,
                tint: Color::rgba(0.1, 0.1, 0.1, 0.6),
                overlay: Color::rgba(0.1, 0.1, 0.1, 0.25),
                from_bottom: false,
                strength: 1.0,
                glass: None,
            });
        }
        s
    };
    for with in [false, true, false, true] {
        let s = frame(with);
        let n = 200;
        let t = std::time::Instant::now();
        for _ in 0..n {
            renderer.render_region(
                &gpu,
                &s,
                &mut text,
                &view,
                Some(&target),
                size,
                Some(Color::rgba(0.0, 0.0, 0.0, 1.0)),
                None,
            );
            gpu.device
                .poll(wgpu::PollType::wait_indefinitely())
                .unwrap();
        }
        let ms = t.elapsed().as_secs_f64() * 1000.0 / n as f64;
        eprintln!("backdrop {with}: {ms:.3} ms per frame (CPU + GPU, waited)");
    }
}
