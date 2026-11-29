//! Files that want a viewer, not a text editor (D-532, PLAN.md §2.16
//! group 5), each opened in an editor tab of its own:
//!
//! - **Images** (PNG, JPEG, GIF, WebP, BMP, ICO; the `image` crate's pure
//!   Rust decoders): on a checkerboard where they're transparent, fitted to
//!   the tab when larger, else at 1:1; Zoom In, Zoom Out, Actual Size and
//!   Fit, and scrolling once zoomed past the tab. An info line: format,
//!   size in pixels, file size.
//! - **Fonts** (TTF, OTF, TTC): each face's family and style, and sample
//!   lines at several sizes drawn in the font itself (laid out by usvg with
//!   only that font).
//! - **Archives** (zip and its kin: jar, war, whl, nupkg, vsix, apk, aar,
//!   epub; tar, tar.gz/tgz): their entries as a tree, with sizes.
//! - **Anything else that isn't text:** a hex view, read only (offset, 16
//!   bytes, their ASCII), the first [`HEX_LIMIT`] bytes of a larger file.
//!
//! SVG opens as text (it's XML) with its picture beside it, through the XML
//! language's preview.
//!
//! Each viewer's tab is a container panel, so nothing that works on a text
//! editor's tab (saving, analysis, syntax) mistakes it for one; the hex
//! view's read-only editor is inside it.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use oxide_editor::EditorView;
use oxide_render::{Color, Quad, Rect};
use oxide_ui::kit::taffy::{Dimension, FlexDirection, LengthPercentage, Style};
use oxide_ui::kit::widgets::{IconBar, Label, Panel};
use oxide_ui::kit::{AccessCx, DrawCx, Event, EventCx, Widget, WidgetId, WidgetTree};
use oxide_ui::theme;
use oxide_ui::tree::{FileTree, Node, TreeView};

/// What a file is shown with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Image,
    Font,
    Archive,
    /// Bytes that aren't text: the hex view.
    Binary,
}

const IMAGES: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "bmp", "ico"];
const FONTS: &[&str] = &["ttf", "otf", "ttc"];
const ZIPS: &[&str] = &[
    "zip", "jar", "war", "ear", "whl", "nupkg", "vsix", "apk", "aar", "epub", "xpi",
];
/// The hex view shows at most this much of a file.
pub const HEX_LIMIT: usize = 4 << 20;

fn lower_ext(path: &Path) -> String {
    path.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

fn is_tar(path: &Path) -> bool {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    name.ends_with(".tar") || name.ends_with(".tar.gz") || name.ends_with(".tgz")
}

/// The viewer a file's name asks for (`None`: open it as text, unless its
/// bytes aren't: see [`is_binary`]).
pub fn kind_by_name(path: &Path) -> Option<Kind> {
    let ext = lower_ext(path);
    if IMAGES.contains(&ext.as_str()) {
        Some(Kind::Image)
    } else if FONTS.contains(&ext.as_str()) {
        Some(Kind::Font)
    } else if ZIPS.contains(&ext.as_str()) || is_tar(path) {
        Some(Kind::Archive)
    } else {
        None
    }
}

/// Whether a file's start isn't text: a NUL byte, or bytes that are
/// neither UTF-8 nor UTF-16 (what the text editor can't open).
pub fn is_binary(path: &Path) -> bool {
    let Ok(mut f) = std::fs::File::open(path) else {
        return false;
    };
    let mut head = vec![0u8; 8192];
    let n = f.read(&mut head).unwrap_or(0);
    head.truncate(n);
    let utf16 = head.starts_with(&[0xff, 0xfe]) || head.starts_with(&[0xfe, 0xff]);
    if utf16 {
        return false;
    }
    if head.contains(&0) {
        return true;
    }
    // A cut in the middle of a character at the end isn't binary.
    match std::str::from_utf8(&head) {
        Ok(_) => false,
        Err(e) => e.error_len().is_some(),
    }
}

/// A size as people read it: `512 B`, `12.4 KB`, `3.1 MB`.
pub fn bytes_text(n: u64) -> String {
    if n < 1024 {
        format!("{n} B")
    } else if n < 1024 * 1024 {
        format!("{:.1} KB", n as f64 / 1024.0)
    } else if n < 1024 * 1024 * 1024 {
        format!("{:.1} MB", n as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.1} GB", n as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

fn hex(c: Color) -> String {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", b(c.r), b(c.g), b(c.b))
}

// ── The picture view (images, fonts' samples) ─────────────────────────

/// What a [`Picture`] shows: an image's pixels (straight RGBA), or a
/// drawing made again when the theme changes (a font's samples).
enum Source {
    Pixels {
        rgba: Vec<u8>,
        width: u32,
        height: u32,
    },
    Drawn(Box<dyn Fn() -> Option<oxide_render::Frame>>),
}

/// The setting (D-543): a trackpad's scroll pans pictures instead of
/// zooming them. Off by default: a Magic Mouse and smoothed wheels scroll
/// in pixels as a trackpad does, and would never zoom.
pub const TRACKPAD_PANS_KEY: &str = "appearance.trackpad_pans_pictures";
static TRACKPAD_PANS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// From Settings (see [`TRACKPAD_PANS_KEY`]).
pub fn set_trackpad_pans(on: bool) {
    TRACKPAD_PANS.store(on, std::sync::atomic::Ordering::Relaxed);
}

fn trackpad_pans() -> bool {
    TRACKPAD_PANS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Room kept between the view's edges and the picture: when it's fitted,
/// and at the ends of panning when it's larger (D-540).
const PICTURE_PAD: f32 = 16.0;

/// Shows a picture: fitted (when larger) or zoomed, centred, scrolled or
/// dragged (panned) when it's bigger than the view. Transparent pixels show
/// a checkerboard (images); a drawing shows on the view's own background.
pub struct Picture {
    source: Source,
    checker: bool,
    /// Its size in logical px at 100%.
    size: (f32, f32),
    /// The frame shown and the theme's checker colours it was made with.
    surface: Option<oxide_render::Surface>,
    made_for: Option<(Color, Color)>,
    /// The picture at full size.
    full: Option<oxide_render::Frame>,
    /// Then halved again and again (each by area averaging, D-541), made on
    /// a worker the first time it's shown smaller: where a smaller copy is
    /// shrunk from, and what stands in while it's made.
    levels: Arc<OnceLock<Vec<oxide_render::Frame>>>,
    /// The size (device px) of the frame the surface holds.
    shown: Option<(u32, u32)>,
    /// The size last wanted, and since when: shrinking exactly waits until
    /// it stops changing (a live resize).
    asked: Option<((u32, u32), Instant)>,
    /// The exact copy being made on a worker, for this size.
    job: Option<((u32, u32), std::sync::mpsc::Receiver<oxide_render::Frame>)>,
    /// `None`: fit (never larger than 100%).
    zoom: Option<f32>,
    /// Scrolled, when larger than the view (logical px).
    offset: (f32, f32),
    /// The zoom the last draw used (for Zoom In/Out from Fit).
    shown_zoom: f32,
    /// At the view's top left, not centred (a font's samples, read from the
    /// top as a page).
    top_left: bool,
    label: String,
    /// The view's bounds at the last draw (zooming keeps its centre).
    view: Rect,
    /// Larger than the view on either axis: it can be panned.
    pannable: bool,
    /// Panning: where the mouse went down, and the offset then.
    drag: Option<((f32, f32), (f32, f32))>,
    /// Where the pointer is (window px), for the wheel's zoom.
    pointer: Option<(f32, f32)>,
}

impl Picture {
    fn new(source: Source, size: (f32, f32), checker: bool, label: String) -> Self {
        Self {
            source,
            checker,
            size,
            surface: None,
            made_for: None,
            full: None,
            levels: Arc::default(),
            shown: None,
            asked: None,
            job: None,
            zoom: None,
            offset: (0.0, 0.0),
            shown_zoom: 1.0,
            top_left: !checker,
            label,
            view: Rect::new(0.0, 0.0, 0.0, 0.0),
            pannable: false,
            drag: None,
            pointer: None,
        }
    }

    /// The frame for the current theme: an image over the checkerboard.
    fn make(&mut self) {
        let colors = (theme::CHECKER_LIGHT.get(), theme::CHECKER_DARK.get());
        if self.surface.is_some() && (!self.checker || self.made_for == Some(colors)) {
            return;
        }
        let frame = match &self.source {
            Source::Pixels {
                rgba,
                width,
                height,
            } => Some(checkered(rgba, *width, *height, colors)),
            Source::Drawn(draw) => draw(),
        };
        self.full = frame;
        self.levels = Arc::default();
        self.surface = Some(oxide_render::Surface::new());
        self.shown = None;
        self.asked = None;
        self.job = None;
        self.made_for = Some(colors);
    }

    /// The surface holds the picture at `target` device px, when that's
    /// smaller than the picture: averaged down to exactly that size on a
    /// worker, so fine lines fade rather than vanish (D-541). Until it's
    /// ready the nearest halved copy (or the picture) stands in, scaled by
    /// the GPU; while the size keeps changing (a live resize) nothing is
    /// made until it settles. `Some(when)` asks for a redraw then.
    fn show_at(&mut self, target: (u32, u32)) -> Option<Instant> {
        let (Some(surface), Some(full)) = (&self.surface, &self.full) else {
            return None;
        };
        let want = if target.0 >= full.width || target.1 >= full.height {
            (full.width, full.height)
        } else {
            (target.0.max(1), target.1.max(1))
        };
        if self.shown == Some(want) {
            return None;
        }
        let now = Instant::now();
        if let Some((size, rx)) = &self.job {
            if *size == want {
                match rx.try_recv() {
                    Ok(f) => {
                        surface.set_frame(f);
                        self.shown = Some(want);
                        self.job = None;
                        return None;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => return Some(now + SHRINK_POLL),
                    Err(_) => {
                        self.job = None;
                        return None;
                    }
                }
            }
            // For a size no longer wanted: its result is dropped.
            self.job = None;
        }
        // What stands in: the smallest ready copy at least as large.
        let stand_in = self
            .levels
            .get()
            .and_then(|ls| {
                ls.iter()
                    .rev()
                    .find(|l| l.width >= want.0 && l.height >= want.1)
            })
            .unwrap_or(full);
        let stand_size = (stand_in.width, stand_in.height);
        if self.shown != Some(stand_size) {
            surface.set_frame(stand_in.clone());
            self.shown = Some(stand_size);
        }
        if stand_size == want {
            return None;
        }
        match self.asked {
            Some((size, since)) if size == want => {
                if now.duration_since(since) < SHRINK_SETTLE {
                    return Some(since + SHRINK_SETTLE);
                }
            }
            before => {
                // Right away after a pause (a zoom, the first draw); after
                // the size settles while it's changing.
                let quiet = before.is_none_or(|(_, at)| now.duration_since(at) >= SHRINK_SETTLE);
                self.asked = Some((want, now));
                if !quiet {
                    return Some(now + SHRINK_SETTLE);
                }
            }
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let (full, levels) = (full.clone(), self.levels.clone());
        std::thread::spawn(move || {
            let levels = levels.get_or_init(|| halvings(full));
            let from = levels
                .iter()
                .rev()
                .find(|l| l.width >= want.0 && l.height >= want.1)
                .unwrap_or(&levels[0]);
            tx.send(shrink(from, want.0, want.1)).ok();
        });
        self.job = Some((want, rx));
        Some(now + SHRINK_POLL)
    }

    /// The zoom it's at: as set, else as fitted at the last draw (zoom
    /// steps before the next draw build on each other).
    fn current_zoom(&self) -> f32 {
        self.zoom.unwrap_or(self.shown_zoom)
    }

    pub fn zoom_by(&mut self, factor: f32) {
        self.zoom_about(self.current_zoom() * factor, None);
    }

    pub fn actual_size(&mut self) {
        self.zoom_about(1.0, None);
    }

    /// Zoom to `z` (kept within 5 % and 3,200 %), keeping what's at
    /// `anchor` (window px; the view's centre when `None`) under it: a
    /// wheel or a pinch zooms in on what's under the pointer (D-542).
    fn zoom_about(&mut self, z: f32, anchor: Option<(f32, f32)>) {
        let z = z.clamp(0.05, 32.0);
        let b = self.view;
        let r = self.placed(b);
        let anchor = anchor.unwrap_or((b.x + b.w / 2.0, b.y + b.h / 2.0));
        let axis = |at: f32, start: f32, from: f32, shown: f32, size: f32| {
            // The share of the picture under the anchor now (past its
            // edges when the anchor's in the room around it).
            let f = if shown > 0.0 {
                (at - from) / shown
            } else {
                0.5
            };
            // The offset that puts that share under it at the new size
            // (clamped by the next layout).
            PICTURE_PAD - (at - start) + f * size * z
        };
        self.offset = (
            axis(anchor.0, b.x, r.x, r.w, self.size.0),
            axis(anchor.1, b.y, r.y, r.h, self.size.1),
        );
        self.zoom = Some(z);
    }

    pub fn fit(&mut self) {
        self.zoom = None;
        self.offset = (0.0, 0.0);
    }

    /// Where the picture goes in `b`, at the zoom shown.
    /// With [`PICTURE_PAD`] inside the view: fitted within it, centred in
    /// it, and panned up to it at either end (D-540).
    fn placed(&mut self, b: Rect) -> Rect {
        self.view = b;
        let (w, h) = self.size;
        let inner = (
            (b.w - 2.0 * PICTURE_PAD).max(1.0),
            (b.h - 2.0 * PICTURE_PAD).max(1.0),
        );
        let z = match self.zoom {
            Some(z) => z,
            // A page (a font's samples) fits its width and scrolls down.
            None if w > 0.0 && self.top_left => (inner.0 / w).min(1.0),
            None if w > 0.0 && h > 0.0 => (inner.0 / w).min(inner.1 / h).min(1.0),
            None => 1.0,
        };
        self.shown_zoom = z;
        let (sw, sh) = (w * z, h * z);
        // Centred when it fits; panned (offset clamped) when it doesn't,
        // with the pad at either end.
        let max = (
            (sw + 2.0 * PICTURE_PAD - b.w).max(0.0),
            (sh + 2.0 * PICTURE_PAD - b.h).max(0.0),
        );
        self.offset.0 = self.offset.0.clamp(0.0, max.0);
        self.offset.1 = self.offset.1.clamp(0.0, max.1);
        self.pannable = max.0 > 0.0 || max.1 > 0.0;
        let place = |start: f32, view: f32, size: f32, max: f32, offset: f32| {
            if max > 0.0 {
                start + PICTURE_PAD - offset
            } else if self.top_left {
                start + PICTURE_PAD
            } else {
                start + (view - size) / 2.0
            }
        };
        let x = place(b.x, b.w, sw, max.0, self.offset.0);
        let y = place(b.y, b.h, sh, max.1, self.offset.1);
        Rect::new(x.round(), y.round(), sw.round(), sh.round())
    }

    /// The cursor for where it is: a hand when it can be panned.
    fn set_cursor(&self, cx: &mut EventCx) {
        use winit::window::CursorIcon;
        let icon = match (self.drag.is_some(), self.pannable) {
            (true, _) => CursorIcon::Grabbing,
            (false, true) => CursorIcon::Grab,
            _ => CursorIcon::Default,
        };
        if let Some(w) = cx.window() {
            w.set_cursor(icon);
        }
    }
}

/// How long the size a picture is drawn at must hold before it's shrunk
/// exactly (D-541): a live resize changes it every frame.
const SHRINK_SETTLE: std::time::Duration = std::time::Duration::from_millis(120);
/// How often a picture looks for its exact copy while a worker makes it
/// (tens of ms for a large image).
const SHRINK_POLL: std::time::Duration = std::time::Duration::from_millis(16);

/// `full`, then halved again and again down to about 64 px.
fn halvings(full: oxide_render::Frame) -> Vec<oxide_render::Frame> {
    let mut out = Vec::new();
    let mut f = full;
    while f.width > 64 && f.height > 64 {
        let half = shrink(&f, f.width.div_ceil(2), f.height.div_ceil(2));
        out.push(f);
        f = half;
    }
    out.push(f);
    out
}

/// `src` shrunk to `w`×`h` by area averaging (D-541): each pixel is the
/// average of the source pixels it covers (partly covered ones in part),
/// in linear light and premultiplied by alpha, so a 1 px line shrunk four
/// times is a quarter as strong, never skipped as a sampling filter would.
/// Separable: rows, then columns.
fn shrink(src: &oxide_render::Frame, w: u32, h: u32) -> oxide_render::Frame {
    use std::sync::OnceLock;
    static TABLES: OnceLock<(Vec<f32>, Vec<u8>)> = OnceLock::new();
    const OUT: usize = 4096;
    let (to_linear, to_srgb) = TABLES.get_or_init(|| {
        let lin = |c: f32| {
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        let srgb = |l: f32| {
            if l <= 0.003_130_8 {
                l * 12.92
            } else {
                1.055 * l.powf(1.0 / 2.4) - 0.055
            }
        };
        (
            (0..256).map(|i| lin(i as f32 / 255.0)).collect(),
            (0..OUT)
                .map(|i| (srgb(i as f32 / (OUT - 1) as f32) * 255.0).round() as u8)
                .collect(),
        )
    });
    // Each output pixel's source pixels and their shares, along an axis.
    let spans = |from: u32, to: u32| -> Vec<(usize, Vec<f32>)> {
        let k = from as f64 / to as f64;
        (0..to)
            .map(|i| {
                let (a, b) = (i as f64 * k, ((i + 1) as f64 * k).min(from as f64));
                let first = a.floor() as usize;
                let last = (b.ceil() as usize).min(from as usize).max(first + 1);
                let weights = (first..last)
                    .map(|p| ((b.min(p as f64 + 1.0) - a.max(p as f64)) / (b - a)) as f32)
                    .collect();
                (first, weights)
            })
            .collect()
    };
    let (sw, sh) = (src.width as usize, src.height as usize);
    let (cols, rows) = (spans(src.width, w), spans(src.height, h));
    // Rows first: every source row, `w` wide, premultiplied linear.
    let mut tmp = vec![0.0f32; w as usize * sh * 4];
    let mut line = vec![0.0f32; sw * 4];
    for y in 0..sh {
        let row = &src.pixels[y * sw * 4..(y + 1) * sw * 4];
        for x in 0..sw {
            let a = row[x * 4 + 3] as f32 / 255.0;
            for c in 0..3 {
                line[x * 4 + c] = to_linear[row[x * 4 + c] as usize] * a;
            }
            line[x * 4 + 3] = a;
        }
        let out = &mut tmp[y * w as usize * 4..(y + 1) * w as usize * 4];
        for (x, (first, weights)) in cols.iter().enumerate() {
            let mut acc = [0.0f32; 4];
            for (j, wt) in weights.iter().enumerate() {
                let p = &line[(first + j) * 4..(first + j) * 4 + 4];
                for c in 0..4 {
                    acc[c] += p[c] * wt;
                }
            }
            out[x * 4..x * 4 + 4].copy_from_slice(&acc);
        }
    }
    // Then columns, back to straight sRGB.
    let wu = w as usize;
    let mut px = vec![0u8; wu * h as usize * 4];
    let mut acc = vec![0.0f32; wu * 4];
    for (y, (first, weights)) in rows.iter().enumerate() {
        acc.fill(0.0);
        // Whole rows at a time, in memory's order.
        for (j, wt) in weights.iter().enumerate() {
            let row = &tmp[(first + j) * wu * 4..(first + j + 1) * wu * 4];
            for (a, p) in acc.iter_mut().zip(row) {
                *a += p * wt;
            }
        }
        for x in 0..wu {
            let acc = &acc[x * 4..x * 4 + 4];
            let o = &mut px[(y * wu + x) * 4..(y * wu + x) * 4 + 4];
            let a = acc[3];
            for c in 0..3 {
                let l = if a > 0.0 {
                    (acc[c] / a).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                o[c] = to_srgb[(l * (OUT - 1) as f32).round() as usize];
            }
            o[3] = (a.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }
    oxide_render::Frame {
        width: w,
        height: h,
        pixels: px.into(),
        dirty: None,
    }
}

/// Straight RGBA over a checkerboard of 8 px squares (opaque, so it can be
/// scaled as one picture).
fn checkered(
    rgba: &[u8],
    width: u32,
    height: u32,
    (light, dark): (Color, Color),
) -> oxide_render::Frame {
    let mut px = Vec::with_capacity(rgba.len());
    let to = |c: f32| c.clamp(0.0, 1.0) * 255.0;
    for y in 0..height {
        for x in 0..width {
            let i = ((y * width + x) * 4) as usize;
            let bg = if ((x / 8) + (y / 8)) % 2 == 0 {
                light
            } else {
                dark
            };
            let a = rgba[i + 3] as f32 / 255.0;
            let mix = |c: u8, b: f32| (c as f32 * a + to(b) * (1.0 - a)).round() as u8;
            px.extend_from_slice(&[
                mix(rgba[i], bg.r),
                mix(rgba[i + 1], bg.g),
                mix(rgba[i + 2], bg.b),
                255,
            ]);
        }
    }
    oxide_render::Frame {
        width,
        height,
        pixels: px.into(),
        dirty: None,
    }
}

impl Widget for Picture {
    fn style(&self) -> Style {
        Style {
            flex_grow: 1.0,
            min_size: oxide_ui::kit::taffy::Size {
                width: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
                height: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        self.make();
        let r = self.placed(b);
        let s = cx.scale;
        let target = ((r.w * s).round() as u32, (r.h * s).round() as u32);
        if let Some(at) = self.show_at(target) {
            cx.set_needs_display_at(at);
        }
        if let Some(s) = &self.surface {
            cx.scene.surface(s.id(), r, 1.0, 0.0);
        }
        if self.checker {
            // A hairline round an image, as IntelliJ's viewer has.
            cx.scene.quad(
                Quad::fill(
                    Rect::new(r.x - 1.0, r.y - 1.0, r.w + 2.0, r.h + 2.0),
                    Color::TRANSPARENT,
                )
                .border(1.0, theme::BORDER.get()),
            );
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            // Scrolling zooms on what's under the pointer, 1.2× a wheel's
            // notch (40 px), whatever scrolls (D-542, D-543); with the
            // setting on, a trackpad's two fingers (precise) pan instead.
            Event::Scroll { dx, dy, precise } if *precise && trackpad_pans() => {
                self.offset.0 += dx;
                self.offset.1 += dy;
                cx.set_needs_display();
                true
            }
            Event::Scroll { dy, .. } => {
                let notches = -dy / 40.0;
                if notches != 0.0 {
                    self.zoom_about(self.current_zoom() * 1.2f32.powf(notches), self.pointer);
                    cx.set_needs_display();
                }
                true
            }
            // A trackpad's pinch zooms on what's between the fingers.
            Event::Magnify { pos, delta } => {
                self.zoom_about(self.current_zoom() * (1.0 + delta), Some(*pos));
                cx.set_needs_display();
                true
            }
            Event::MouseMoved { pos } => {
                self.pointer = Some(*pos);
                self.set_cursor(cx);
                false
            }
            Event::MouseEntered => {
                self.set_cursor(cx);
                false
            }
            Event::MouseExited => {
                if self.drag.is_none()
                    && let Some(w) = cx.window()
                {
                    w.set_cursor(winit::window::CursorIcon::Default);
                }
                false
            }
            Event::MouseDown { pos, .. } => {
                let id = cx.id();
                cx.focus(id);
                // Dragged to pan (D-540), when larger than the view.
                if self.pannable {
                    self.drag = Some((*pos, self.offset));
                    self.set_cursor(cx);
                    return true;
                }
                false
            }
            Event::MouseDragged { pos } => {
                let Some((from, offset)) = self.drag else {
                    return false;
                };
                // Whole device pixels, as scrolling's.
                let s = cx.scale();
                let to = (
                    (((offset.0 - (pos.0 - from.0)) * s).round()) / s,
                    (((offset.1 - (pos.1 - from.1)) * s).round()) / s,
                );
                if to != self.offset {
                    self.offset = to;
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseUp { .. } if self.drag.is_some() => {
                self.drag = None;
                self.set_cursor(cx);
                true
            }
            _ => false,
        }
    }

    fn theme_changed(&mut self) {
        // Made again on the next draw, in the new colours.
        self.surface = None;
    }

    fn clips_to_bounds(&self) -> bool {
        true
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Image);
        cx.node.set_label(self.label.as_str());
    }

    oxide_ui::impl_as_any!();
}

// ── Opening ───────────────────────────────────────────────────────────

/// A viewer for `path`: its tab's container, and what the info line says.
pub fn open(tree: &mut WidgetTree, path: &Path, kind: Kind) -> Result<WidgetId, String> {
    match open_as(tree, path, kind) {
        Ok(tab) => Ok(tab),
        // A file its viewer can't read (broken, empty, cut short) still
        // opens (D-539): what was wrong, and its bytes.
        Err(e) if kind != Kind::Binary => unreadable(tree, path, kind, &e),
        Err(e) => Err(e),
    }
}

/// The tab for a file its viewer couldn't read: why, then its bytes in the
/// hex view.
fn unreadable(
    tree: &mut WidgetTree,
    path: &Path,
    kind: Kind,
    error: &str,
) -> Result<WidgetId, String> {
    let mut f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let len = f.metadata().map_err(|e| e.to_string())?.len();
    let mut data = Vec::new();
    f.by_ref()
        .take(HEX_LIMIT as u64)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    let what = match kind {
        Kind::Image => "an image",
        Kind::Font => "a font",
        Kind::Archive => "an archive",
        Kind::Binary => "a file",
    };
    let info = if len == 0 {
        "Empty file \u{b7} 0 B".to_string()
    } else {
        // Decoders' errors run long (a chunk's whole debug form): the
        // start of it.
        let mut why: String = error.trim_end_matches('.').chars().take(90).collect();
        if why.len() < error.trim_end_matches('.').len() {
            why.push('\u{2026}');
        }
        format!(
            "Can't read this as {what}: {why} \u{b7} {} \u{b7} shown as bytes",
            bytes_text(len)
        )
    };
    let view = EditorView::new(&hex_dump(&data), None, Box::new(|_| Vec::new()))
        .read_only()
        .no_scroll_past_end();
    Ok(with_bar(
        tree,
        &info,
        None,
        Some(Other::Editor(Box::new(view))),
    ))
}

fn open_as(tree: &mut WidgetTree, path: &Path, kind: Kind) -> Result<WidgetId, String> {
    let name = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let len = std::fs::metadata(path)
        .map(|m| m.len())
        .map_err(|e| e.to_string())?;
    match kind {
        Kind::Image => {
            let data = std::fs::read(path).map_err(|e| e.to_string())?;
            let format = image::guess_format(&data).map_err(|e| e.to_string())?;
            let img =
                image::load_from_memory_with_format(&data, format).map_err(|e| e.to_string())?;
            let (width, height) = (img.width(), img.height());
            let rgba = img.into_rgba8().into_raw();
            let info = format!(
                "{} \u{b7} {width}\u{d7}{height} px \u{b7} {}",
                format
                    .extensions_str()
                    .first()
                    .map_or("image", |e| e)
                    .to_uppercase(),
                bytes_text(len)
            );
            let picture = Picture::new(
                Source::Pixels {
                    rgba,
                    width,
                    height,
                },
                (width as f32, height as f32),
                true,
                format!("Image {name}"),
            );
            Ok(with_bar(tree, &info, Some(picture), None))
        }
        Kind::Font => {
            let data = std::fs::read(path).map_err(|e| e.to_string())?;
            let faces = oxide_render::font_faces(&data);
            let Some(first) = faces.first().cloned() else {
                return Err("not a font this viewer can read".into());
            };
            let style = face_style(&first);
            let mut info = if faces.len() == 1 {
                format!("{} {style} \u{b7} {}", first.family, bytes_text(len))
            } else {
                format!(
                    "{} \u{b7} {} faces \u{b7} {}",
                    first.family,
                    faces.len(),
                    bytes_text(len)
                )
            };
            // A collection: each face's name and a few lines, up to
            // MAX_FACES of them (D-539).
            let shown: Vec<_> = faces.iter().take(MAX_FACES).cloned().collect();
            if faces.len() > MAX_FACES {
                info.push_str(&format!(" \u{b7} the first {MAX_FACES} shown"));
            }
            let width = 1800.0_f32;
            let height = if shown.len() == 1 {
                samples_height()
            } else {
                collection_height(shown.len())
            };
            let svg_for = move || {
                let (text, muted) = (hex(theme::TEXT.get()), hex(theme::TEXT_MUTED.get()));
                if shown.len() == 1 {
                    samples_svg(&shown[0], width, text, muted)
                } else {
                    collection_svg(&shown, width, &text, &muted)
                }
            };
            let drawn = Source::Drawn(Box::new(move || {
                let svg = svg_for();
                oxide_render::SvgImage::parse_with_fonts(&svg, std::slice::from_ref(&data))
                    .ok()?
                    .rasterize((width * 2.0) as u32)
            }));
            let picture = Picture::new(
                drawn,
                (width, height),
                false,
                format!("Font {}", first.family),
            );
            Ok(with_bar(tree, &info, Some(picture), None))
        }
        Kind::Archive => {
            let entries = archive_entries(path)?;
            let files = entries.iter().filter(|e| !e.0.ends_with('/')).count();
            let total: u64 = entries.iter().map(|e| e.1).sum();
            let info = format!(
                "{} \u{b7} {files} file{} \u{b7} {} unpacked",
                bytes_text(len),
                if files == 1 { "" } else { "s" },
                bytes_text(total)
            );
            let (tree_nodes, details) = archive_tree(&name, &entries);
            let mut list = TreeView::new(FileTree {
                root: PathBuf::new(),
                nodes: tree_nodes,
            });
            list.set_hide_root(true);
            list.set_indent_guides(true);
            list.set_node_details(details);
            // A small archive opens with everything shown.
            if entries.len() <= 200 {
                list.expand_all();
            }
            Ok(with_bar(
                tree,
                &info,
                None,
                Some(Other::Tree(Box::new(list))),
            ))
        }
        Kind::Binary => {
            let mut f = std::fs::File::open(path).map_err(|e| e.to_string())?;
            let mut data = Vec::new();
            f.by_ref()
                .take(HEX_LIMIT as u64)
                .read_to_end(&mut data)
                .map_err(|e| e.to_string())?;
            let mut info = format!("Binary \u{b7} {}", bytes_text(len));
            if len as usize > HEX_LIMIT {
                info.push_str(&format!(
                    " \u{b7} the first {} shown",
                    bytes_text(HEX_LIMIT as u64)
                ));
            }
            let view = EditorView::new(&hex_dump(&data), None, Box::new(|_| Vec::new()))
                .read_only()
                .no_scroll_past_end();
            Ok(with_bar(
                tree,
                &info,
                None,
                Some(Other::Editor(Box::new(view))),
            ))
        }
    }
}

/// `Bold Italic`, `Regular`…
fn face_style(f: &oxide_render::FontFace) -> String {
    let weight = match f.weight {
        0..=150 => "Thin",
        151..=250 => "ExtraLight",
        251..=350 => "Light",
        351..=450 => "Regular",
        451..=550 => "Medium",
        551..=650 => "SemiBold",
        651..=750 => "Bold",
        751..=850 => "ExtraBold",
        _ => "Black",
    };
    match (weight, f.style.as_str()) {
        ("Regular", "") => "Regular".into(),
        ("Regular", s) => s.into(),
        (w, "") => w.into(),
        (w, s) => format!("{w} {s}"),
    }
}

const SAMPLE: &str = "The quick brown fox jumps over the lazy dog";
const SAMPLE_SIZES: &[f32] = &[12.0, 18.0, 24.0, 36.0, 48.0, 64.0];

fn samples_height() -> f32 {
    // Two alphabets and the digits, then each size's line.
    16.0 + 3.0 * 40.0 + SAMPLE_SIZES.iter().map(|s| s * 1.4 + 8.0).sum::<f32>() + 16.0
}

/// A font's samples as SVG text in that font.
fn samples_svg(face: &oxide_render::FontFace, width: f32, text: String, muted: String) -> String {
    let family = xml_escape(&face.family);
    let mut y = 16.0;
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{}\">",
        samples_height()
    );
    let mut line = |x: f32, size: f32, fill: &str, s: &str, y: f32| {
        out.push_str(&format!(
            "<text x=\"{x}\" y=\"{y}\" font-family=\"{family}\" font-size=\"{size}\" font-weight=\"{}\" font-style=\"{}\" fill=\"{fill}\">{}</text>",
            face.weight,
            if face.style.is_empty() { "normal" } else { "italic" },
            xml_escape(s)
        ));
    };
    for s in [
        "ABCDEFGHIJKLMNOPQRSTUVWXYZ",
        "abcdefghijklmnopqrstuvwxyz",
        "0123456789 !?&@#%*()[]{}<>+-=/",
    ] {
        y += 40.0;
        line(16.0, 28.0, &text, s, y);
    }
    // Each size's line, its size in a column before it.
    for size in SAMPLE_SIZES {
        y += size * 1.4 + 8.0;
        line(16.0, 12.0, &muted, &format!("{size}"), y);
        line(56.0, *size, &text, SAMPLE, y);
    }
    out.push_str("</svg>");
    out
}

/// A collection shows at most this many faces (its picture's raster grows
/// with each).
const MAX_FACES: usize = 8;
/// Each face's part of a collection: its name, the alphabet, two sizes.
const FACE_SIZES: &[f32] = &[18.0, 28.0];

fn face_height() -> f32 {
    28.0 + 36.0 + FACE_SIZES.iter().map(|s| s * 1.4 + 8.0).sum::<f32>() + 20.0
}

fn collection_height(faces: usize) -> f32 {
    16.0 + faces as f32 * face_height()
}

/// A collection's faces, one after another, each in itself.
fn collection_svg(faces: &[oxide_render::FontFace], width: f32, text: &str, muted: &str) -> String {
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{}\">",
        collection_height(faces.len())
    );
    let mut y = 16.0;
    for face in faces {
        let family = xml_escape(&face.family);
        let mut line = |size: f32, fill: &str, s: &str, y: f32, own: bool| {
            let font = if own {
                format!(
                    "font-family=\"{family}\" font-weight=\"{}\" font-style=\"{}\"",
                    face.weight,
                    if face.style.is_empty() {
                        "normal"
                    } else {
                        "italic"
                    }
                )
            } else {
                String::new()
            };
            out.push_str(&format!(
                "<text x=\"16\" y=\"{y}\" {font} font-size=\"{size}\" fill=\"{fill}\">{}</text>",
                xml_escape(s)
            ));
        };
        y += 28.0;
        let name = format!("{} {}", face.family, face_style(face));
        line(18.0, muted, &name, y, false);
        y += 36.0;
        line(
            24.0,
            text,
            "ABCDEFGHIJKLM abcdefghijklm 0123456789",
            y,
            true,
        );
        for size in FACE_SIZES {
            y += size * 1.4 + 8.0;
            line(*size, text, SAMPLE, y, true);
        }
        y += 20.0;
    }
    out.push_str("</svg>");
    out
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// An archive's entries: path (folders end in `/`) and unpacked size.
pub fn archive_entries(path: &Path) -> Result<Vec<(String, u64)>, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    if is_tar(path) {
        let gz = !path.to_string_lossy().to_lowercase().ends_with(".tar");
        let reader: Box<dyn Read> = if gz {
            Box::new(flate2::read::GzDecoder::new(file))
        } else {
            Box::new(file)
        };
        let mut a = tar::Archive::new(reader);
        let mut out = Vec::new();
        for e in a.entries().map_err(|e| e.to_string())? {
            let e = e.map_err(|e| e.to_string())?;
            let mut name = e
                .path()
                .map_err(|e| e.to_string())?
                .to_string_lossy()
                .into_owned();
            if e.header().entry_type().is_dir() && !name.ends_with('/') {
                name.push('/');
            }
            out.push((name, e.header().size().unwrap_or(0)));
        }
        return Ok(out);
    }
    let mut z = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    (0..z.len())
        .map(|i| {
            let e = z.by_index(i).map_err(|e| e.to_string())?;
            Ok((e.name().map_err(|e| e.to_string())?.into_owned(), e.size()))
        })
        .collect()
}

/// The entries as a tree (folders first, by name), and each node's size.
fn archive_tree(root: &str, entries: &[(String, u64)]) -> (Vec<Node>, Vec<Option<Vec<String>>>) {
    use std::collections::BTreeMap;
    #[derive(Default)]
    struct Dir {
        dirs: BTreeMap<String, Dir>,
        files: BTreeMap<String, u64>,
    }
    let mut top = Dir::default();
    for (name, size) in entries {
        let parts: Vec<&str> = name.split('/').filter(|p| !p.is_empty()).collect();
        let Some((last, dirs)) = parts.split_last() else {
            continue;
        };
        let mut d = &mut top;
        for p in dirs {
            d = d.dirs.entry(p.to_string()).or_default();
        }
        if name.ends_with('/') {
            d.dirs.entry(last.to_string()).or_default();
        } else {
            d.files.insert(last.to_string(), *size);
        }
    }
    let mut nodes = vec![node(root, 0, 0, true)];
    let mut details = vec![None];
    fn add(
        d: &Dir,
        parent: u32,
        depth: u16,
        nodes: &mut Vec<Node>,
        details: &mut Vec<Option<Vec<String>>>,
    ) {
        for (name, sub) in &d.dirs {
            let id = nodes.len() as u32;
            nodes[parent as usize].children.push(id);
            nodes.push(node(name, parent, depth, true));
            details.push(None);
            add(sub, id, depth + 1, nodes, details);
        }
        for (name, size) in &d.files {
            let id = nodes.len() as u32;
            nodes[parent as usize].children.push(id);
            nodes.push(node(name, parent, depth, false));
            details.push(Some(vec![bytes_text(*size)]));
        }
    }
    add(&top, 0, 1, &mut nodes, &mut details);
    (nodes, details)
}

fn node(name: &str, parent: u32, depth: u16, is_dir: bool) -> Node {
    Node {
        name: name.into(),
        parent,
        children: Vec::new(),
        is_dir,
        depth,
        kind: None,
        unloaded: false,
    }
}

/// `00000010  48 65 6c 6c 6f 0a …  Hello.` lines, 16 bytes each.
pub fn hex_dump(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len() * 5);
    for (i, row) in data.chunks(16).enumerate() {
        out.push_str(&format!("{:08x}  ", i * 16));
        for k in 0..16 {
            match row.get(k) {
                Some(b) => out.push_str(&format!("{b:02x} ")),
                None => out.push_str("   "),
            }
            if k == 7 {
                out.push(' ');
            }
        }
        out.push(' ');
        out.extend(row.iter().map(|&b| {
            if (0x20..0x7f).contains(&b) {
                b as char
            } else {
                '.'
            }
        }));
        out.push('\n');
    }
    out
}

/// What a zoom button does to its picture.
type ZoomAct = fn(&mut Picture);

/// A viewer that isn't a picture.
enum Other {
    Tree(Box<TreeView>),
    Editor(Box<EditorView>),
}

/// The tab's container: an info line (with the picture's zoom buttons),
/// then the picture or the other view.
fn with_bar(
    tree: &mut WidgetTree,
    info: &str,
    picture: Option<Picture>,
    other: Option<Other>,
) -> WidgetId {
    let host = tree.add(Panel::new(Style {
        flex_direction: FlexDirection::Column,
        size: oxide_ui::kit::taffy::Size {
            width: Dimension::percent(1.0),
            height: Dimension::percent(1.0),
        },
        ..Default::default()
    }));
    let pad = LengthPercentage::length;
    let bar = tree.add_child(
        host,
        Panel::new(Style {
            flex_direction: FlexDirection::Row,
            flex_shrink: 0.0,
            align_items: oxide_ui::kit::taffy::AlignItems::CENTER,
            gap: oxide_ui::kit::taffy::Size {
                width: pad(4.0),
                height: pad(0.0),
            },
            padding: oxide_ui::kit::taffy::Rect {
                left: pad(12.0),
                right: pad(8.0),
                top: pad(4.0),
                bottom: pad(4.0),
            },
            ..Default::default()
        }),
    );
    tree.add_child(
        bar,
        Label::new(info).color(theme::TEXT_MUTED).with_style(Style {
            flex_grow: 1.0,
            ..Default::default()
        }),
    );
    // A hairline under the bar (D-544).
    tree.add_child(
        host,
        Panel::new(Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(1.0),
            },
            ..Default::default()
        })
        .background(theme::BORDER),
    );
    match (picture, other) {
        (Some(p), _) => {
            let view = tree.add_child(host, p);
            // Small icon buttons, with their names as tooltips (D-544).
            let acts: [ZoomAct; 4] = [
                |p| p.zoom_by(1.0 / 1.25),
                |p| p.zoom_by(1.25),
                Picture::actual_size,
                Picture::fit,
            ];
            tree.add_child(
                bar,
                IconBar::new(vec![
                    (
                        oxide_ui::icons::general_zoom_out().clone(),
                        "Zoom Out".into(),
                    ),
                    (oxide_ui::icons::general_zoom_in().clone(), "Zoom In".into()),
                    (
                        oxide_ui::icons::general_actual_zoom().clone(),
                        "Actual Size".into(),
                    ),
                    (oxide_ui::icons::general_fit_content().clone(), "Fit".into()),
                ])
                .small_hover()
                .on_click(move |cx, i| {
                    if let Some(p) = cx.widget_mut::<Picture>(view) {
                        acts[i](p);
                    }
                }),
            );
        }
        (None, Some(Other::Tree(t))) => {
            tree.add_child(host, *t);
        }
        (None, Some(Other::Editor(e))) => {
            tree.add_child(host, *e);
        }
        (None, None) => {}
    }
    host
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_by_name_and_content() {
        assert_eq!(kind_by_name(Path::new("a/logo.PNG")), Some(Kind::Image));
        assert_eq!(kind_by_name(Path::new("Inter.ttf")), Some(Kind::Font));
        assert_eq!(kind_by_name(Path::new("lib.jar")), Some(Kind::Archive));
        assert_eq!(kind_by_name(Path::new("src.tar.gz")), Some(Kind::Archive));
        assert_eq!(kind_by_name(Path::new("main.rs")), None);
        let dir = std::env::temp_dir().join("oxide-viewers-kinds");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.bin"), [0x7f, b'E', b'L', b'F', 0, 1, 2]).unwrap();
        std::fs::write(dir.join("a.txt"), "héllo\n").unwrap();
        std::fs::write(dir.join("w.txt"), [0xff, 0xfe, b'h', 0]).unwrap();
        assert!(is_binary(&dir.join("a.bin")));
        assert!(!is_binary(&dir.join("a.txt")));
        assert!(!is_binary(&dir.join("w.txt")), "UTF-16 is text");
    }

    #[test]
    fn hex_rows() {
        let d = hex_dump(b"Hello, world!\n\x00\x01\x02\xff");
        let lines: Vec<&str> = d.lines().collect();
        assert_eq!(
            lines[0],
            "00000000  48 65 6c 6c 6f 2c 20 77  6f 72 6c 64 21 0a 00 01  Hello, world!..."
        );
        assert!(lines[1].starts_with("00000010  02 ff "), "{}", lines[1]);
        assert!(lines[1].ends_with("  .."), "{}", lines[1]);
        assert_eq!(lines[1].len(), lines[0].len() - 14, "the hex column padded");
    }

    #[test]
    fn archives_list_their_entries() {
        let dir = std::env::temp_dir().join("oxide-viewers-zip");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.zip");
        {
            let f = std::fs::File::create(&path).unwrap();
            let mut z = zip::ZipWriter::new(f);
            let o = zip::write::SimpleFileOptions::default();
            z.add_directory("src/", o).unwrap();
            z.start_file("src/main.rs", o).unwrap();
            std::io::Write::write_all(&mut z, b"fn main() {}\n").unwrap();
            z.start_file("README.md", o).unwrap();
            std::io::Write::write_all(&mut z, b"# A\n").unwrap();
            z.finish().unwrap();
        }
        let entries = archive_entries(&path).unwrap();
        assert_eq!(entries.len(), 3);
        let (nodes, details) = archive_tree("a.zip", &entries);
        let names: Vec<&str> = nodes.iter().map(|n| &*n.name).collect();
        assert_eq!(names, ["a.zip", "src", "main.rs", "README.md"]);
        assert_eq!(details[2].as_ref().unwrap()[0], "13 B");
    }

    #[test]
    fn images_decode_over_the_checkerboard() {
        let rgba = vec![255, 0, 0, 255, 0, 0, 0, 0];
        let f = checkered(&rgba, 2, 1, (Color::hex(0xffffff), Color::hex(0x000000)));
        assert_eq!(&f.pixels[..4], &[255, 0, 0, 255], "opaque red stays");
        assert_eq!(
            &f.pixels[4..],
            &[255, 255, 255, 255],
            "transparent: the light square"
        );
        assert_eq!(bytes_text(512), "512 B");
        assert_eq!(bytes_text(12_700), "12.4 KB");
    }

    /// A broken or empty file still opens (D-539): a tab saying why, with
    /// its bytes.
    #[test]
    fn unreadable_files_open_with_why() {
        let dir = std::env::temp_dir().join(format!("oxide-viewers-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut tree = WidgetTree::new();
        for (name, data, kind) in [
            ("broken.png", &b"\x89PNG\r\n\x1a\njunk"[..], Kind::Image),
            ("empty.png", &b""[..], Kind::Image),
            ("broken.zip", &b"PK\x03\x04truncated"[..], Kind::Archive),
            ("broken.ttf", &b"\0\x01\0\0\xff\xff"[..], Kind::Font),
        ] {
            let path = dir.join(name);
            std::fs::write(&path, data).unwrap();
            assert!(open_as(&mut tree, &path, kind).is_err(), "{name} is broken");
            let tab = open(&mut tree, &path, kind).expect(name);
            // The info bar's label: the tab's first child's first.
            let bar = tree.children(tab)[0];
            let info = tree.children(bar)[0];
            let label = tree
                .get_mut_quiet::<Label>(info)
                .map(|l| l.text().to_string())
                .unwrap_or_default();
            if data.is_empty() {
                assert!(label.starts_with("Empty file"), "{label}");
            } else {
                assert!(label.starts_with("Can't read this as "), "{label}");
            }
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Fitted inside the pad; panned up to the pad at either end; zooming
    /// keeps the view's centre (D-540).
    #[test]
    fn pictures_pad_pan_and_zoom_about_the_centre() {
        let px = Source::Pixels {
            rgba: vec![0; 4],
            width: 1,
            height: 1,
        };
        let mut p = Picture::new(px, (1000.0, 500.0), true, "x".into());
        let view = Rect::new(0.0, 0.0, 532.0, 400.0);
        // Fit: 500 wide inside 16 px each side, centred.
        let r = p.placed(view);
        assert_eq!((r.x, r.w, r.h), (16.0, 500.0, 250.0));
        assert!(!p.pannable);
        // 1:1 is larger: centred on the picture's middle, pannable.
        p.actual_size();
        let r = p.placed(view);
        assert!(p.pannable);
        assert_eq!(r.x + r.w / 2.0, 266.0, "its middle at the view's");
        // Panned all the way left and up: the pad before its edges.
        p.offset = (-500.0, -500.0);
        let r = p.placed(view);
        assert_eq!((r.x, r.y), (16.0, 16.0));
        // And all the way right and down: the pad after them.
        p.offset = (1e6, 1e6);
        let r = p.placed(view);
        assert_eq!((r.x + r.w, r.y + r.h), (532.0 - 16.0, 400.0 - 16.0));
        // Zooming in keeps what's at the centre there.
        p.offset = (300.0, 100.0);
        let r = p.placed(view);
        let at = ((266.0 - r.x) / r.w, (200.0 - r.y) / r.h);
        p.zoom_by(2.0);
        let r = p.placed(view);
        let now = ((266.0 - r.x) / r.w, (200.0 - r.y) / r.h);
        assert!(
            (at.0 - now.0).abs() < 0.002 && (at.1 - now.1).abs() < 0.002,
            "{at:?} {now:?}"
        );
        // About a point (a wheel, a pinch): what's under it stays there.
        let (px, py) = (120.0, 300.0);
        let r = p.placed(view);
        let at = ((px - r.x) / r.w, (py - r.y) / r.h);
        p.zoom_about(p.shown_zoom * 1.5, Some((px, py)));
        let r = p.placed(view);
        let now = ((px - r.x) / r.w, (py - r.y) / r.h);
        assert!(
            (at.0 - now.0).abs() < 0.002 && (at.1 - now.1).abs() < 0.002,
            "{at:?} {now:?}"
        );
        // The wheel zooms, a trackpad's scroll doesn't: through events.
        let mut tree = WidgetTree::new();
        let id = tree.add(p);
        tree.set_root(id);
        tree.layout((532.0, 400.0), 1.0, &mut oxide_render::TextSystem::new());
        let z0 = tree.get_mut_quiet::<Picture>(id).unwrap().shown_zoom;
        // The setting on: a trackpad's scroll pans.
        set_trackpad_pans(true);
        tree.scroll((100.0, 100.0), 0.0, -40.0, true);
        set_trackpad_pans(false);
        assert_eq!(
            tree.get_mut_quiet::<Picture>(id).unwrap().zoom,
            Some(z0),
            "panned"
        );
        // Off (the default): it zooms, as the wheel does.
        tree.scroll((100.0, 100.0), 0.0, -40.0, true);
        let zt = tree.get_mut_quiet::<Picture>(id).unwrap().zoom.unwrap();
        assert!(
            (zt / z0 - 1.2).abs() < 0.001,
            "a trackpad's 40 px: {z0} → {zt}"
        );
        tree.get_mut_quiet::<Picture>(id).unwrap().zoom = Some(z0);
        tree.scroll((100.0, 100.0), 0.0, -40.0, false);
        let z1 = tree.get_mut_quiet::<Picture>(id).unwrap().zoom.unwrap();
        assert!((z1 / z0 - 1.2).abs() < 0.001, "a notch: {z0} → {z1}");
        tree.magnify((100.0, 100.0), 0.5);
        let z2 = tree.get_mut_quiet::<Picture>(id).unwrap().zoom.unwrap();
        assert!((z2 / z1 - 1.5).abs() < 0.001, "a pinch: {z1} → {z2}");
    }

    /// Shrinking averages every source pixel in (D-541): a 1 px black
    /// line in white, shrunk 4×, is a grey column where a sampler might
    /// skip it; flat colour stays flat; the halved copies go down to 64 px.
    #[test]
    fn shrinking_keeps_fine_lines() {
        let (w, h) = (64u32, 8u32);
        let mut px = vec![255u8; (w * h * 4) as usize];
        for y in 0..h {
            let i = ((y * w + 9) * 4) as usize;
            px[i..i + 3].copy_from_slice(&[0, 0, 0]);
        }
        let f = oxide_render::Frame {
            width: w,
            height: h,
            pixels: px.into(),
            dirty: None,
        };
        let s = shrink(&f, 16, 2);
        let at = |x: usize| s.pixels[x * 4];
        assert_eq!(at(0), 255, "white stays white");
        // Column 2 covers source 8..12, one of them black: 3/4 of white's
        // light, in sRGB.
        assert!((220..=228).contains(&at(2)), "the line: {}", at(2));
        assert_eq!(s.pixels[3], 255, "opaque stays opaque");

        let mut p = Picture::new(
            Source::Pixels {
                rgba: vec![200; 1000 * 600 * 4],
                width: 1000,
                height: 600,
            },
            (1000.0, 600.0),
            true,
            "x".into(),
        );
        p.make();
        // The first draw: the picture stands in while a worker shrinks it.
        assert!(p.show_at((300, 180)).is_some());
        assert_eq!(p.shown, Some((1000, 600)));
        let (_, rx) = p.job.take().expect("a worker shrinks it");
        let exact = rx.recv().unwrap();
        assert_eq!((exact.width, exact.height), (300, 180));
        let sizes: Vec<_> = p
            .levels
            .get()
            .unwrap()
            .iter()
            .map(|l| (l.width, l.height))
            .collect();
        assert_eq!(sizes.first(), Some(&(1000, 600)));
        assert_eq!(sizes.last(), Some(&(63, 38)));
    }

    /// A collection shows each face, each in itself.
    #[test]
    fn collections_show_every_face() {
        let face = |weight, style: &str| oxide_render::FontFace {
            family: "Fam".into(),
            post_script: String::new(),
            weight,
            style: style.into(),
            monospaced: false,
        };
        let faces = [face(400, ""), face(700, ""), face(400, "Italic")];
        let svg = collection_svg(&faces, 800.0, "#fff", "#888");
        for name in ["Fam Regular", "Fam Bold", "Fam Italic"] {
            assert!(svg.contains(name), "{name}: {svg}");
        }
        assert!(svg.contains("font-weight=\"700\""));
        assert!(svg.contains("font-style=\"italic\""));
        assert!(oxide_render::SvgImage::parse(&svg).is_ok());
    }
}
