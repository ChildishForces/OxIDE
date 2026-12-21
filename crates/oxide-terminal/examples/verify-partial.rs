//! Headless check of the terminal's partial redraws (D-1797339683): it
//! scrolls by the pixel, moving what's drawn (`scroll_rect`) and repainting
//! only what a scroll exposes. Each step renders only the damage over the
//! last frame (blits included) and compares it with a full redraw; any
//! differing pixel is a bug.
//!
//! `cargo run --release -p oxide-terminal --example verify-partial`
//! (`OXIDE_VERIFY_PNG_DIR=dir` saves each step's frames.)

use std::sync::Arc;
use std::time::{Duration, Instant};

use oxide_render::{GpuContext, Rect, Renderer, Scene, TextSystem};
use oxide_terminal::{Session, TerminalView};
use oxide_ui::kit::widgets::Panel;
use oxide_ui::kit::{WidgetId, WidgetTree, taffy};
use oxide_ui::theme;
use winit::event::MouseButton;

type Step = Box<dyn Fn(&mut WidgetTree)>;

/// Wait for the program's output and repaint what it changed, as the
/// workbench does on a wake.
fn output(t: &mut WidgetTree, id: WidgetId) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let rects = t.get_mut_quiet::<TerminalView>(id).unwrap().poll();
        if !rects.is_empty() {
            for r in rects {
                t.invalidate(r);
            }
            // The rest of it, if it came in pieces.
            std::thread::sleep(Duration::from_millis(100));
            for r in t.get_mut_quiet::<TerminalView>(id).unwrap().poll() {
                t.invalidate(r);
            }
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("no output");
}

/// The room over the terminal, `h` high.
fn room_style(h: f32) -> taffy::Style {
    taffy::Style {
        flex_shrink: 0.0,
        size: taffy::Size {
            width: taffy::Dimension::percent(1.0),
            height: taffy::Dimension::length(h),
        },
        ..Default::default()
    }
}

fn main() {
    // `cat` echoes what's written and prints it back: output as a shell's
    // arrives, without the user's shell or its configuration.
    let session = Session::spawn_program(
        &std::env::temp_dir(),
        "/bin/cat",
        &[],
        &[],
        "verify",
        None,
        Arc::new(|| {}),
    )
    .expect("spawn cat");

    let mut tree = WidgetTree::new();
    let root = tree.add(Panel::new(taffy::Style {
        flex_direction: taffy::FlexDirection::Column,
        size: taffy::Size {
            width: taffy::Dimension::percent(1.0),
            height: taffy::Dimension::percent(1.0),
        },
        ..Default::default()
    }));
    tree.set_root(root);
    // Room over it, taken and given back as a bottom panel's edge is dragged.
    let mut panel = Panel::new(room_style(0.0));
    panel.background = Some(theme::BG.into());
    let room = tree.add_child(root, panel);
    let term = tree.add_child(root, TerminalView::new(session));

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let gpu = pollster::block_on(GpuContext::new(instance, None));
    let mut text = TextSystem::new();
    let mut renderer = Renderer::new(&gpu, wgpu::TextureFormat::Bgra8Unorm, &text);
    let (logical, scale) = ((900.0, 600.0), 2.0f32);
    let px = (1800, 1200);
    let mut scene = Scene::new(scale);
    let (incremental, inc_view) = renderer.create_target(&gpu, px);
    let (reference, ref_view) = renderer.create_target(&gpu, px);
    let (scratch, _) = renderer.create_target(&gpu, px);

    // A first frame fits the grid to the view; then a scrollback of
    // coloured lines, backgrounds and prompts' separators' rows among them.
    tree.layout(logical, scale, &mut text);
    scene.clear(scale);
    tree.paint(&mut scene, &mut text);
    {
        let v = tree.get_mut_quiet::<TerminalView>(term).unwrap();
        let mut out = String::new();
        for i in 0..400 {
            let fg = 31 + i % 7;
            let bg = if i % 5 == 0 { "\x1b[44m" } else { "" };
            out.push_str(&format!(
                "\x1b[{fg}m{bg}line {i:>3}\x1b[0m the quick brown fox jumps over the lazy dog {}\r\n",
                "·".repeat(i % 40)
            ));
        }
        v.session.print(&out);
    }
    tree.invalidate_all();
    tree.layout(logical, scale, &mut text);
    scene.clear(scale);
    assert_eq!(tree.paint(&mut scene, &mut text), None);
    renderer.render_region(
        &gpu,
        &scene,
        &mut text,
        &inc_view,
        Some(&incremental),
        px,
        Some(theme::BG.get()),
        None,
    );

    let f = tree.frame(term);
    let at = (f.x + 200.0, f.y + 200.0);
    let scroll = move |dy: f32| -> Step {
        Box::new(move |t: &mut WidgetTree| {
            t.scroll(at, 0.0, dy, true);
        })
    };
    let mut steps: Vec<(&str, Step)> = vec![
        ("scroll 1 px up", scroll(-1.0)),
        ("scroll 1 px more", scroll(-1.0)),
        ("scroll 7 px up", scroll(-7.0)),
        ("scroll 16.5 px up", scroll(-16.5)),
        ("scroll 3 px down", scroll(3.0)),
        ("scroll 230.3 px up", scroll(-230.3)),
        (
            "select across rows",
            Box::new(move |t: &mut WidgetTree| {
                t.mouse_down((f.x + 60.0, f.y + 40.0), MouseButton::Left, 1);
                t.mouse_moved((f.x + 300.0, f.y + 140.0));
                t.mouse_up((f.x + 300.0, f.y + 140.0), MouseButton::Left);
            }),
        ),
        ("scroll the selection 5 px", scroll(-5.0)),
        (
            "wheel notch",
            Box::new(move |t: &mut WidgetTree| {
                t.scroll(at, 0.0, -40.0, false);
                t.update(1.0 / 120.0);
            }),
        ),
    ];
    for _ in 0..6 {
        steps.push((
            "wheel glide frame",
            Box::new(|t: &mut WidgetTree| {
                t.update(1.0 / 120.0);
            }),
        ));
    }
    steps.extend::<Vec<(&str, Step)>>(vec![
        (
            "wheel glide settles",
            Box::new(|t: &mut WidgetTree| while t.update(1.0 / 120.0) {}),
        ),
        (
            "scrollbar: page up",
            Box::new(move |t: &mut WidgetTree| {
                let x = f.x + f.w - 4.0;
                // Near the edge the bar shows; its track above the thumb.
                t.mouse_moved((x, f.y + 100.0));
                t.mouse_down((x, f.y + 10.0), MouseButton::Left, 1);
                t.mouse_up((x, f.y + 10.0), MouseButton::Left);
            }),
        ),
        (
            "output while scrolled up",
            Box::new(move |t: &mut WidgetTree| {
                let v = t.get_mut_quiet::<TerminalView>(term).unwrap();
                v.session.write(b"more output\n".to_vec());
                output(t, term);
            }),
        ),
        ("back to the bottom", scroll(100_000.0)),
        ("scroll 5 px up from the bottom", scroll(-5.0)),
        (
            "output part a line up",
            Box::new(move |t: &mut WidgetTree| {
                let v = t.get_mut_quiet::<TerminalView>(term).unwrap();
                v.session.write(b"and more\n".to_vec());
                output(t, term);
            }),
        ),
        (
            "typing goes back to the bottom",
            Box::new(move |t: &mut WidgetTree| {
                t.get_mut_quiet::<TerminalView>(term)
                    .unwrap()
                    .type_text("typed\n");
                output(t, term);
            }),
        ),
        ("scroll 9 px up", scroll(-9.0)),
        ("scroll to the top", scroll(-1_000_000.0)),
        ("scroll 2 px down from the top", scroll(2.0)),
        (
            "scrollbar: grab the thumb at the top",
            Box::new(move |t: &mut WidgetTree| {
                let x = f.x + f.w - 4.0;
                t.mouse_moved((x, f.y + 100.0));
                t.mouse_down((x, f.y + 4.0), MouseButton::Left, 1);
            }),
        ),
        (
            "scrollbar: drag the thumb 1 px",
            Box::new(move |t: &mut WidgetTree| {
                t.mouse_moved((f.x + f.w - 4.0, f.y + 5.0));
            }),
        ),
        (
            "scrollbar: drag the thumb 37.3 px",
            Box::new(move |t: &mut WidgetTree| {
                t.mouse_moved((f.x + f.w - 4.0, f.y + 42.3));
            }),
        ),
        (
            "scrollbar: let go",
            Box::new(move |t: &mut WidgetTree| {
                t.mouse_up((f.x + f.w - 4.0, f.y + 42.3), MouseButton::Left);
            }),
        ),
    ]);
    // A tool window at the bottom (D-1797855126): its rows on its bottom edge, its
    // top edge dragged, the scrollback showing over the top row.
    let drag = move |h: f32| -> Step {
        Box::new(move |t: &mut WidgetTree| {
            t.get_mut::<Panel>(room).unwrap().style = room_style(h);
        })
    };
    steps.extend::<Vec<(&str, Step)>>(vec![
        ("back to the bottom again", scroll(100_000.0)),
        (
            "rows on the bottom edge",
            Box::new(move |t: &mut WidgetTree| {
                let v = t.get_mut_quiet::<TerminalView>(term).unwrap();
                for r in v.set_bottom_aligned(true) {
                    t.invalidate(r);
                }
            }),
        ),
        ("top edge dragged 0.5 px", drag(0.5)),
        ("top edge dragged 1 px", drag(1.5)),
        ("top edge dragged 7 px", drag(8.5)),
        ("top edge dragged 100 px", drag(108.5)),
        ("bottom: scroll 1 px up", scroll(-1.0)),
        ("bottom: scroll 12 px up", scroll(-12.0)),
        ("bottom: scroll 230.3 px up", scroll(-230.3)),
        ("bottom: edge dragged, scrolled up", drag(97.0)),
        ("bottom: scroll 5 px down", scroll(5.0)),
        ("bottom: scroll to the end", scroll(100_000.0)),
        (
            "bottom: output",
            Box::new(move |t: &mut WidgetTree| {
                let v = t.get_mut_quiet::<TerminalView>(term).unwrap();
                v.session.write(b"at the bottom\n".to_vec());
                output(t, term);
            }),
        ),
        (
            "bottom: typed, no new line",
            Box::new(move |t: &mut WidgetTree| {
                let v = t.get_mut_quiet::<TerminalView>(term).unwrap();
                v.session.write(b"abc".to_vec());
                output(t, term);
            }),
        ),
        ("bottom: scroll to the top", scroll(-1_000_000.0)),
        ("bottom: scroll 2 px down from it", scroll(2.0)),
        ("bottom: edge dragged up", drag(40.0)),
    ]);

    let to_px = |r: Rect, round: bool| {
        let f = |v: f32, up: bool| {
            if round {
                (v * scale).round()
            } else if up {
                (v * scale).ceil()
            } else {
                (v * scale).floor()
            }
        };
        let (x0, y0, x1, y1) = (
            f(r.x, false),
            f(r.y, false),
            f(r.x + r.w, true),
            f(r.y + r.h, true),
        );
        [x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32]
    };
    let save = |name: String, pixels: &[u8]| {
        if let Ok(dir) = std::env::var("OXIDE_VERIFY_PNG_DIR") {
            let file =
                std::io::BufWriter::new(std::fs::File::create(format!("{dir}/{name}")).unwrap());
            let mut enc = png::Encoder::new(file, px.0, px.1);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header()
                .unwrap()
                .write_image_data(pixels)
                .unwrap();
        }
    };
    let mut ok = true;
    println!("== terminal partial-redraw verification ==");
    for (n, (name, step)) in steps.into_iter().enumerate() {
        step(&mut tree);
        tree.layout(logical, scale, &mut text);
        scene.clear(scale);
        let damage = tree.paint(&mut scene, &mut text);
        let blits = tree.take_blits();
        if damage.is_some() {
            for b in &blits {
                renderer.blit(
                    &gpu,
                    &incremental,
                    &scratch,
                    to_px(b.rect, true),
                    (b.dx * scale).round() as i32,
                    (b.dy * scale).round() as i32,
                );
            }
        }
        let scissors: Option<Vec<[u32; 4]>> = damage
            .as_ref()
            .map(|rects| rects.iter().map(|r| to_px(*r, false)).collect());
        renderer.render_region(
            &gpu,
            &scene,
            &mut text,
            &inc_view,
            Some(&incremental),
            px,
            damage.is_none().then_some(theme::BG.get()),
            scissors.as_deref(),
        );
        tree.invalidate_all();
        scene.clear(scale);
        tree.paint(&mut scene, &mut text);
        renderer.render_region(
            &gpu,
            &scene,
            &mut text,
            &ref_view,
            Some(&reference),
            px,
            Some(theme::BG.get()),
            None,
        );
        let a = renderer.read_texture(&gpu, &incremental);
        let b = renderer.read_texture(&gpu, &reference);
        save(format!("terminal-{n:02}.png"), &a);
        save(format!("terminal-{n:02}-ref.png"), &b);
        let mut differing = 0;
        let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
        for (i, (p, q)) in a
            .as_chunks::<4>()
            .0
            .iter()
            .zip(b.as_chunks::<4>().0)
            .enumerate()
        {
            if p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > 1) {
                differing += 1;
                let (x, y) = (i as u32 % px.0, i as u32 / px.0);
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
            }
        }
        if differing > 0 {
            println!(
                "    differing within logical ({:.0},{:.0})–({:.0},{:.0}); damage {:?}",
                x0 as f32 / scale,
                y0 as f32 / scale,
                x1 as f32 / scale,
                y1 as f32 / scale,
                damage
            );
        }
        if std::env::var_os("OXIDE_VERIFY_DAMAGE").is_some() {
            println!("    damage {damage:?}");
        }
        let area = match &damage {
            None => 100.0,
            Some(r) => {
                r.iter().map(|r| r.w * r.h).sum::<f32>() / (logical.0 * logical.1) * 100.0 + 0.0
            }
        };
        println!(
            "{name:<38} repainted {area:>5.1}%{} · {differing} differing pixels",
            if blits.is_empty() {
                String::new()
            } else {
                format!(" + {} blit(s)", blits.len())
            }
        );
        ok &= differing == 0;
    }
    println!("{}", if ok { "OK" } else { "FAILED" });
    std::process::exit(if ok { 0 } else { 1 });
}
