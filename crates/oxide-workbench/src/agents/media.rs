//! Pictures and videos in your messages, shown (D-1137): a message keeps
//! each attached picture or video as a link to its file
//! (`[shot.png](file:///…)`, as agents replay them too), and shows them as
//! thumbnails above its bubble. Click one to open the session's gallery
//! at it (`gallery.rs`, D-1797942146).
//!
//! Thumbnails are decoded on one worker, in the order asked, at most
//! [`MAX_PX`] on their longer side: pictures by the `image` crate's pure
//! Rust decoders (turned as their EXIF orientation says), else the
//! platform's (ImageIO on macOS: HEIC, TIFF), SVGs rasterized, and a
//! video's frame a second in from the platform (AVFoundation on macOS; a
//! tile with its name elsewhere). They're kept for the session, shared by
//! every chat, and made again when a file that has changed is shown again
//! ([`shown_again`]).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};

use oxide_render::{Frame, Quad, Rect};
use oxide_ui::kit::{AccessCx, DrawCx, Event, EventCx, MeasureCx, Widget, WidgetId, WidgetTree};
use oxide_ui::theme;

/// A thumbnail's most height (logical px).
pub(super) const THUMB_H: f32 = 120.0;
/// A thumbnail's most width (logical px).
pub(super) const THUMB_W: f32 = 240.0;
/// The least width a thumbnail is drawn at (a thin picture).
const MIN_W: f32 = 32.0;
/// Decoded at most this big (device px: twice the most logical size).
const MAX_PX: u32 = 480;
/// For a phone, at most this big: it shows it over its whole screen too.
const PHONE_PX: u32 = 1280;
/// For the gallery, at most this big (device px): a window's size on a
/// large Retina screen.
pub(super) const FULL_PX: u32 = 4096;
/// Pictures decoded for the gallery kept at once: the one shown and those
/// either side.
const FULL_KEPT: usize = 5;
/// Between thumbnails.
const GAP: f32 = 6.0;
/// A file shown by its name (a video with no frame, a picture that
/// can't be read).
const FILE_W: f32 = 180.0;
const FILE_H: f32 = 48.0;
pub(super) const RADIUS: f32 = 6.0;

/// What a file is, for a preview.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Picture,
    Video,
}

/// Pictures OxIDE shows a thumbnail of: what the image viewer reads,
/// SVG, and what the platform's decoders read (D-1137).
const PICTURES: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "svg", "heic", "heif", "tiff", "tif",
];
/// Videos: a frame where the platform decodes them, else a tile.
const VIDEOS: &[&str] = &["mp4", "m4v", "mov", "webm", "mkv", "avi"];

/// A picture or a video, by its name.
pub(super) fn kind(path: &Path) -> Option<Kind> {
    let ext = path.extension()?.to_string_lossy().to_lowercase();
    if PICTURES.contains(&ext.as_str()) {
        Some(Kind::Picture)
    } else if VIDEOS.contains(&ext.as_str()) {
        Some(Kind::Video)
    } else {
        None
    }
}

/// A file as a Markdown link, the way it's kept in your message: its
/// name, and its `file://` URL (spaces and brackets escaped).
pub(super) fn link(path: &Path) -> String {
    let name: String = path
        .file_name()
        .map_or_else(
            || path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        )
        .chars()
        .filter(|c| !matches!(c, '[' | ']'))
        .collect();
    let mut url = String::from("file://");
    for c in path.to_string_lossy().chars() {
        match c {
            '%' => url.push_str("%25"),
            ' ' => url.push_str("%20"),
            '(' => url.push_str("%28"),
            ')' => url.push_str("%29"),
            '\n' => url.push_str("%0A"),
            c => url.push(c),
        }
    }
    format!("[{name}]({url})")
}

/// A message's text without its links to pictures and videos, and the
/// files they name, in order (each once). Links an agent replays
/// (`[@shot.png](file:///…)`, the path as it was sent) count as well as
/// OxIDE's own.
pub(super) fn split(text: &str) -> (String, Vec<PathBuf>) {
    const OPEN: &str = "](file://";
    let mut out = String::with_capacity(text.len());
    let mut media: Vec<PathBuf> = Vec::new();
    let mut rest = text;
    while let Some(k) = rest.find(OPEN) {
        let line = rest[..k].rfind('\n').map_or(0, |n| n + 1);
        let after = &rest[k + OPEN.len()..];
        let start = rest[line..k].rfind('[').map(|o| line + o);
        // The link's end: the first `)` after a picture's or a video's
        // name (a path may hold a `)` of its own), before the line or
        // another link begins.
        let end = after
            .match_indices(')')
            .take_while(|(j, _)| !after[..*j].contains('\n') && !after[..*j].contains("]("))
            .find_map(|(j, _)| file_path(&after[..j]).map(|p| (j, p)));
        match (start, end) {
            (Some(start), Some((j, path))) => {
                out.push_str(&rest[..start]);
                if !media.contains(&path) {
                    media.push(path);
                }
                rest = &after[j + 1..];
            }
            _ => {
                out.push_str(&rest[..k + OPEN.len()]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    if media.is_empty() {
        return (text.to_string(), media);
    }
    // Lines left empty, or with only the separators between links, go.
    let mut tidy = String::with_capacity(out.len());
    let mut blank = 0;
    for l in out.lines() {
        let l = l.trim_end();
        let l = if l
            .trim_matches(|c: char| c.is_whitespace() || c == ',')
            .is_empty()
        {
            ""
        } else {
            l
        };
        if l.is_empty() {
            blank += 1;
            continue;
        }
        if !tidy.is_empty() {
            tidy.push_str(if blank > 0 { "\n\n" } else { "\n" });
        }
        blank = 0;
        tidy.push_str(l);
    }
    (tidy, media)
}

/// A message taken apart to be shown.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Message {
    /// What was typed.
    pub text: String,
    /// Its pictures and videos.
    pub media: Vec<PathBuf>,
    /// Its other attachments' names: files, selections, commits.
    pub files: Vec<String>,
}

/// A message's typed text apart from everything attached to it. Its other
/// attachments are on a line of their own after the text, or, in a session
/// an agent replays, links at its end (`[@main.rs](file:///…)`).
pub(super) fn message(text: &str) -> Message {
    use oxide_companion_proto::msg::split_attached;
    let (text, media) = split(text);
    let mut rest = text.as_str();
    let mut replayed = Vec::new();
    while let Some((before, name)) = replayed_link(rest) {
        replayed.insert(0, name.to_string());
        rest = before;
    }
    let (rest, mut files) = split_attached(rest);
    files.extend(replayed);
    let text = if files.is_empty() {
        rest.to_string()
    } else {
        rest.trim_end().to_string()
    };
    Message { text, media, files }
}

/// The link to a file an agent replayed at `text`'s end: what's before it,
/// and the file's name.
fn replayed_link(text: &str) -> Option<(&str, &str)> {
    let t = text.trim_end();
    let start = t.rfind("[@")?;
    let (name, url) = t[start + 2..].strip_suffix(')')?.split_once("](file://")?;
    (!name.is_empty() && !name.contains(['\n', ']']) && !url.contains(['\n', ')']))
        .then_some((&t[..start], name))
}

/// The file a `file://` URL's path names, if it's a picture or a video:
/// escapes undone, unless only the path as written exists.
fn file_path(url_path: &str) -> Option<PathBuf> {
    let url_path = url_path.strip_prefix("localhost").unwrap_or(url_path);
    if !url_path.starts_with('/') && !url_path.get(1..3).is_some_and(|s| s == ":/") {
        return None;
    }
    let decoded = PathBuf::from(percent_decode(url_path));
    let raw = PathBuf::from(url_path);
    let path = if !decoded.exists() && raw.exists() {
        raw
    } else {
        decoded
    };
    kind(&path).map(|_| path)
}

pub(super) fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let Some(h) = s.get(i + 1..i + 3)
            && let Ok(v) = u8::from_str_radix(h, 16)
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A picture sent inline (a replayed session's pasted image) kept as a
/// file, so it shows and opens as an attached one does: named by its
/// contents, in the folder pasted images go to, written on the worker
/// (before any thumbnail of it is decoded).
pub(super) fn keep_inline(mime: &str, data: Vec<u8>) -> PathBuf {
    use sha2::Digest;
    let ext = match mime {
        "image/jpeg" | "image/jpg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/heic" => "heic",
        "image/tiff" => "tiff",
        _ => "png",
    };
    let hash = sha2::Sha256::digest(&data);
    let name: String = hash[..8].iter().map(|b| format!("{b:02x}")).collect();
    let path = std::env::temp_dir()
        .join("oxide-agent-images")
        .join(format!("inline-{name}.{ext}"));
    THUMBS.with(|t| t.send(Job::Write(path.clone(), data)));
    path
}

/// A thumbnail: being decoded, decoded (the picture's own size in px and
/// its surface), or not decodable.
pub(super) enum Thumb {
    Loading,
    Ready {
        size: (f32, f32),
        surface: oxide_render::Surface,
    },
    Failed,
}

enum Job {
    /// A thumbnail, or (`true`) a picture for the gallery.
    Decode(PathBuf, Kind, bool),
    Write(PathBuf, Vec<u8>),
    /// A file's picture as a phone is sent it, to what sends it.
    Phone(PathBuf, Box<dyn FnOnce(Option<Vec<u8>>) + Send>),
}

/// What the worker decoded: the file, whether it's the gallery's, and its
/// frame and the picture's own size.
type Done = Arc<Mutex<Vec<(PathBuf, bool, Option<(Frame, (u32, u32))>)>>>;

/// The session's thumbnails (the UI thread's).
#[derive(Default)]
struct Thumbs {
    /// What each file was when it was last shown.
    stamps: RefCell<HashMap<PathBuf, Option<Stamp>>>,
    shown: RefCell<HashMap<PathBuf, Thumb>>,
    /// Pictures decoded for the gallery, the most recently asked for last.
    full: RefCell<Vec<(PathBuf, Thumb)>>,
    /// The gallery shown, drawn again as its pictures come.
    gallery: RefCell<Option<WidgetId>>,
    /// Every strip made and not found gone since, and the tile last
    /// pressed: where the gallery's picture comes from and goes back to.
    strips: RefCell<Vec<WidgetId>>,
    pressed: Cell<Option<WidgetId>>,
    /// Strips with a thumbnail still decoding.
    waiting: RefCell<Vec<WidgetId>>,
    done: Done,
    worker: RefCell<Option<mpsc::Sender<Job>>>,
    wake: Wake,
}

/// What tells a file from the one that was there before: when it was
/// written, and its size.
type Stamp = (std::time::SystemTime, u64);

fn stamp(path: &Path) -> Option<Stamp> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// Where the worker wakes the UI thread (set by the first poll).
type Wake = Arc<Mutex<Option<Arc<dyn Fn() + Send + Sync>>>>;

thread_local! {
    static THUMBS: Thumbs = Thumbs::default();
}

impl Thumbs {
    fn send(&self, job: Job) {
        let mut worker = self.worker.borrow_mut();
        let tx = worker.get_or_insert_with(|| {
            let (tx, rx) = mpsc::channel::<Job>();
            let done = self.done.clone();
            let wake = self.wake.clone();
            let _ = std::thread::Builder::new()
                .name("agent-thumbnails".into())
                .spawn(move || {
                    for job in rx {
                        match job {
                            Job::Write(path, data) => {
                                if !path.exists() {
                                    if let Some(dir) = path.parent() {
                                        let _ = std::fs::create_dir_all(dir);
                                    }
                                    let _ = std::fs::write(&path, data);
                                }
                            }
                            Job::Phone(path, reply) => reply(phone_picture(&path)),
                            Job::Decode(path, kind, full) => {
                                let max = if full { FULL_PX } else { MAX_PX };
                                let frame = decode(&path, kind, max);
                                done.lock().unwrap().push((path, full, frame));
                                if let Some(w) = wake.lock().unwrap().clone() {
                                    w();
                                }
                            }
                        }
                    }
                });
            tx
        });
        let _ = tx.send(job);
    }

    /// `path`'s thumbnail asked for, once.
    fn request(&self, path: &Path) {
        if self.shown.borrow().contains_key(path) {
            return;
        }
        let Some(kind) = kind(path) else { return };
        self.stamp(path);
        self.shown
            .borrow_mut()
            .insert(path.to_path_buf(), Thumb::Loading);
        self.send(Job::Decode(path.to_path_buf(), kind, false));
    }

    /// What `path` was when it was last shown (now, the first time).
    fn stamp(&self, path: &Path) -> Option<Stamp> {
        if let Some(s) = self.stamps.borrow().get(path) {
            return *s;
        }
        let s = stamp(path);
        self.stamps.borrow_mut().insert(path.to_path_buf(), s);
        s
    }

    /// `path` decoded for the gallery, asked for once while it's kept.
    fn request_full(&self, path: &Path) {
        let mut full = self.full.borrow_mut();
        if let Some(i) = full.iter().position(|(p, _)| p == path) {
            // Asked for again: kept longest.
            let e = full.remove(i);
            full.push(e);
            return;
        }
        if kind(path) != Some(Kind::Picture) {
            return;
        }
        full.push((path.to_path_buf(), Thumb::Loading));
        let over = full.len().saturating_sub(FULL_KEPT);
        full.drain(..over);
        drop(full);
        self.send(Job::Decode(path.to_path_buf(), Kind::Picture, true));
    }
}

/// `paths` are being shown, perhaps not for the first time: the thumbnails
/// of those whose files have changed since are made again, the old ones
/// staying until then, and so are the gallery's large pictures of them.
/// Those that had changed. A file that's gone keeps the picture it had.
pub(super) fn shown_again(paths: &[PathBuf]) -> Vec<PathBuf> {
    THUMBS.with(|t| {
        let mut changed = Vec::new();
        for path in paths {
            let was = t.stamp(path);
            let now = stamp(path);
            if now.is_none() || now == was {
                continue;
            }
            changed.push(path.clone());
            t.stamps.borrow_mut().insert(path.clone(), now);
            let Some(kind) = kind(path) else { continue };
            if t.shown.borrow().contains_key(path) {
                t.send(Job::Decode(path.clone(), kind, false));
            }
            if t.full.borrow().iter().any(|(p, _)| p == path) {
                t.send(Job::Decode(path.clone(), kind, true));
            }
        }
        changed
    })
}

/// What the gallery has of `path` to show: its picture decoded large
/// (`true`), else its thumbnail; its own size in px and its surface. `None`
/// while neither is ready; `Some(None)` when it can't be shown.
pub(super) fn picture_of(
    path: &Path,
    f: impl FnOnce(Option<(bool, (f32, f32), &oxide_render::Surface)>),
) -> bool {
    THUMBS.with(|t| {
        let full = t.full.borrow();
        if let Some((_, Thumb::Ready { size, surface })) = full.iter().find(|(p, _)| p == path) {
            f(Some((true, *size, surface)));
            return true;
        }
        match t.shown.borrow().get(path) {
            Some(Thumb::Ready { size, surface }) => {
                f(Some((false, *size, surface)));
                true
            }
            Some(Thumb::Failed) => {
                f(None);
                true
            }
            _ => false,
        }
    })
}

/// The gallery is showing `items` at `at`: their thumbnails asked for, the
/// picture shown and those either side decoded large, and `gallery` drawn
/// again as they come (`None`: it closed).
pub(super) fn gallery_wants(gallery: Option<WidgetId>, items: &[PathBuf], at: usize) {
    THUMBS.with(|t| {
        *t.gallery.borrow_mut() = gallery;
        if gallery.is_none() {
            t.full.borrow_mut().clear();
            return;
        }
        for p in items {
            t.request(p);
        }
        // The neighbours first, the one shown last: it's kept longest.
        for k in [at + 1, at.wrapping_sub(1), at] {
            if let Some(p) = items.get(k) {
                t.request_full(p);
            }
        }
    })
}

/// Gallery `id` is gone: its large pictures let go, unless another has
/// opened since.
pub(super) fn gallery_gone(id: WidgetId) {
    let its = THUMBS.with(|t| *t.gallery.borrow() == Some(id));
    if its {
        gallery_wants(None, &[], 0);
    }
}

/// The gallery on screen, if any (it may be closing).
pub(super) fn gallery_up() -> Option<WidgetId> {
    THUMBS.with(|t| *t.gallery.borrow())
}

/// `path`'s thumbnail, once it's decoded.
pub(super) fn thumbnail_of(path: &Path) -> Option<oxide_render::SurfaceId> {
    THUMBS.with(|t| match t.shown.borrow().get(path) {
        Some(Thumb::Ready { surface, .. }) => Some(surface.id()),
        _ => None,
    })
}

/// A thumbnail in sight in a chat.
#[derive(Clone, Copy, Debug)]
pub(super) struct Tile {
    pub strip: WidgetId,
    index: usize,
    /// Where it is, and what clips it there (window px).
    pub rect: Rect,
    pub clip: Rect,
}

/// `path`'s thumbnail in sight: in strip `first` if it's there, else in the
/// latest that has it. `None` when none is in sight, or it has no picture.
pub(super) fn tile_of(cx: &mut EventCx, path: &Path, first: Option<WidgetId>) -> Option<Tile> {
    thumbnail_of(path)?;
    let mut strips = THUMBS.with(|t| t.strips.take());
    strips.retain(|&s| cx.widget_mut_quiet::<MediaStrip>(s).is_some());
    let tile = first
        .into_iter()
        .chain(strips.iter().rev().copied())
        .find_map(|strip| {
            let s = cx.widget_mut_quiet::<MediaStrip>(strip)?;
            let index = s.items.iter().position(|p| p == path)?;
            let r = *s.tiles.get(index)?;
            let clip = cx.visible_frame(strip)?;
            let b = cx.frame_of(strip);
            let rect = Rect::new(b.x + r.x, b.y + r.y, r.w, r.h);
            let seen = rect.intersect(&clip);
            (seen.w > 0.0 && seen.h > 0.0).then_some(Tile {
                strip,
                index,
                rect,
                clip,
            })
        });
    THUMBS.with(|t| t.strips.replace(strips));
    tile
}

/// `tile`'s picture taken out of its strip (the gallery draws it), or put
/// back.
pub(super) fn lift(cx: &mut EventCx, tile: Tile, up: bool) {
    let to = up.then_some(tile.index);
    if let Some(s) = cx.widget_mut_quiet::<MediaStrip>(tile.strip)
        && s.lifted != to
    {
        s.lifted = to;
        let b = cx.frame_of(tile.strip);
        cx.invalidate(b);
    }
}

/// Every tile's picture back in its strip: the gallery went without
/// putting it back.
pub(super) fn none_lifted(tree: &mut WidgetTree) {
    for s in THUMBS.with(|t| t.strips.borrow().clone()) {
        if let Some(strip) = tree.get_mut_quiet::<MediaStrip>(s)
            && strip.lifted.take().is_some()
        {
            let r = tree.frame(s);
            tree.invalidate(r);
        }
    }
}

/// The strip whose tile was last pressed, once.
pub(super) fn take_pressed() -> Option<WidgetId> {
    THUMBS.with(|t| t.pressed.take())
}

/// What a phone calls a file in a message: the same each time while the
/// file is (it keeps the picture by it), and not saying where it is.
pub(super) fn phone_id(path: &Path) -> u64 {
    use sha2::Digest;
    let mut hash = sha2::Sha256::new_with_prefix(path.to_string_lossy().as_bytes());
    if let Some((written, size)) = THUMBS.with(|t| t.stamp(path)) {
        let written = written
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        hash.update([0]);
        hash.update(written.to_be_bytes());
        hash.update(size.to_be_bytes());
    }
    let hash = hash.finalize();
    u64::from_be_bytes(hash[..8].try_into().expect("a hash is 32 bytes"))
}

/// `path`'s picture for a phone, made on the worker and given to `reply`
/// there; `None` when it has none.
pub(super) fn for_phone(path: PathBuf, reply: Box<dyn FnOnce(Option<Vec<u8>>) + Send>) {
    THUMBS.with(|t| t.send(Job::Phone(path, reply)));
}

/// A picture, or a video's frame, as a phone is sent it: a JPEG (a PNG when
/// it has clear pixels), shrunk until it's small enough to send.
fn phone_picture(path: &Path) -> Option<Vec<u8>> {
    use image::{DynamicImage, ImageFormat, RgbaImage};
    let (f, _) = decode(path, kind(path)?, PHONE_PX)?;
    let mut img =
        DynamicImage::ImageRgba8(RgbaImage::from_raw(f.width, f.height, f.pixels.to_vec())?);
    let clear = f.pixels.as_chunks::<4>().0.iter().any(|p| p[3] != 255);
    if !clear {
        img = DynamicImage::ImageRgb8(img.into_rgb8());
    }
    let format = if clear {
        ImageFormat::Png
    } else {
        ImageFormat::Jpeg
    };
    let mut side = PHONE_PX;
    while side >= 160 {
        if img.width().max(img.height()) > side {
            img = img.thumbnail(side, side);
        }
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, format).ok()?;
        if out.get_ref().len() <= oxide_companion_proto::msg::MAX_THUMBNAIL {
            return Some(out.into_inner());
        }
        side = side * 2 / 3;
    }
    None
}

/// The thumbnails decoded, at most `max` px on their longer side, and the
/// picture's own size.
fn decode(path: &Path, kind: Kind, max: u32) -> Option<(Frame, (u32, u32))> {
    let frame = |f: Frame| {
        let size = (f.width, f.height);
        (f, size)
    };
    match kind {
        Kind::Video => oxide_ui::video_frame(path, max).map(frame),
        Kind::Picture
            if path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("svg")) =>
        {
            let text = std::fs::read_to_string(path).ok()?;
            let svg = oxide_render::SvgImage::parse(&text).ok()?;
            let (w, h) = svg.size();
            let px = if w >= h {
                (w.min(max as f32)).max(1.0)
            } else {
                (w * max as f32 / h).min(w).max(1.0)
            };
            let f = svg.rasterize(px.round() as u32)?;
            Some((f, (w.round() as u32, h.round() as u32)))
        }
        Kind::Picture => {
            decode_picture(path, max).or_else(|| oxide_ui::image_frame(path, max).map(frame))
        }
    }
}

/// A picture the `image` crate reads, turned upright and shrunk.
fn decode_picture(path: &Path, max: u32) -> Option<(Frame, (u32, u32))> {
    use image::ImageDecoder;
    let mut decoder = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?
        .into_decoder()
        .ok()?;
    let orientation = decoder
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = image::DynamicImage::from_decoder(decoder).ok()?;
    img.apply_orientation(orientation);
    let size = (img.width(), img.height());
    if img.width() > max || img.height() > max {
        img = img.thumbnail(max, max);
    }
    let rgba = img.into_rgba8();
    let (width, height) = rgba.dimensions();
    Some((
        Frame {
            width,
            height,
            pixels: rgba.into_raw().into(),
            dirty: None,
        },
        size,
    ))
}

/// Each frame (from the agents' poll): where to wake when a thumbnail is
/// decoded, and the strips showing thumbnails that came in measured and
/// drawn again.
pub(super) fn arrived(tree: &mut WidgetTree, wake: Option<&Arc<dyn Fn() + Send + Sync>>) {
    THUMBS.with(|t| {
        if let Some(w) = wake {
            let mut slot = t.wake.lock().unwrap();
            if slot.is_none() {
                *slot = Some(w.clone());
            }
        }
        let done: Vec<_> = t.done.lock().unwrap().drain(..).collect();
        if done.is_empty() {
            return;
        }
        let mut gallery = false;
        // A thumbnail made again: any strip may show it.
        let mut again = false;
        {
            let mut shown = t.shown.borrow_mut();
            let mut full = t.full.borrow_mut();
            for (path, large, frame) in done {
                let thumb = match frame {
                    Some((f, (w, h))) => {
                        let surface = oxide_render::Surface::new();
                        surface.set_frame(f);
                        Thumb::Ready {
                            size: (w.max(1) as f32, h.max(1) as f32),
                            surface,
                        }
                    }
                    None => Thumb::Failed,
                };
                gallery = true;
                if large {
                    // Kept only while the gallery still wants it.
                    if let Some(slot) = full.iter_mut().find(|(p, _)| *p == path) {
                        slot.1 = thumb;
                    }
                } else {
                    let old = shown.insert(path, thumb);
                    again |= !matches!(old, None | Some(Thumb::Loading));
                }
            }
        }
        let shown = *t.gallery.borrow();
        if gallery && let Some(g) = shown {
            // Only where its picture goes.
            match tree.get_mut_quiet::<super::gallery::Gallery>(g) {
                Some(g) => {
                    let r = g.stage();
                    tree.invalidate(r);
                }
                None => *t.gallery.borrow_mut() = None,
            }
        }
        let mut waiting: Vec<WidgetId> = t.waiting.borrow_mut().drain(..).collect();
        if again {
            waiting = t.strips.borrow().clone();
        }
        let mut still = Vec::new();
        for id in waiting {
            // Reached through `get_mut`: measured again (its size comes
            // from the thumbnails) and drawn.
            if let Some(strip) = tree.get_mut::<MediaStrip>(id)
                && strip.loading()
            {
                still.push(id);
            }
        }
        t.waiting.borrow_mut().extend(still);
    });
}

/// The thumbnails of a message's pictures and videos, wrapped in rows,
/// each opening its file when clicked.
pub(super) struct MediaStrip {
    items: Vec<PathBuf>,
    on_open: Box<dyn FnMut(PathBuf)>,
    hovered: Option<usize>,
    /// Each tile's rect at the last layout, from the strip's origin.
    tiles: Vec<Rect>,
    names: Vec<Option<oxide_render::ShapedLine>>,
    /// Rows against the left edge (what the agent showed, D-1797660549),
    /// not the right (your message's).
    left: bool,
    /// The tile whose picture the gallery is showing on its way from it or
    /// back: its place is left empty.
    lifted: Option<usize>,
}

impl MediaStrip {
    /// Its rows against the left edge, as the agent's side of the log is.
    pub(super) fn at_left(tree: &mut WidgetTree, strip: WidgetId) {
        if let Some(s) = tree.get_mut::<Self>(strip) {
            s.left = true;
        }
    }

    /// Added to `parent`, its thumbnails asked for.
    pub(super) fn add(
        tree: &mut WidgetTree,
        parent: WidgetId,
        items: Vec<PathBuf>,
        on_open: impl FnMut(PathBuf) + 'static,
    ) -> WidgetId {
        THUMBS.with(|t| items.iter().for_each(|p| t.request(p)));
        let names = items.iter().map(|_| None).collect();
        let strip = Self {
            items,
            on_open: Box::new(on_open),
            hovered: None,
            tiles: Vec::new(),
            names,
            left: false,
            lifted: None,
        };
        let loading = strip.loading();
        let id = tree.add_child(parent, strip);
        THUMBS.with(|t| t.strips.borrow_mut().push(id));
        if loading {
            THUMBS.with(|t| t.waiting.borrow_mut().push(id));
        }
        id
    }

    fn loading(&self) -> bool {
        THUMBS.with(|t| {
            let shown = t.shown.borrow();
            self.items
                .iter()
                .any(|p| matches!(shown.get(p), Some(Thumb::Loading)))
        })
    }

    /// Each tile's size: a picture fitted in [`THUMB_W`]×[`THUMB_H`],
    /// never larger than it is; a file without one by its name.
    fn sizes(&self) -> Vec<(f32, f32)> {
        THUMBS.with(|t| {
            let shown = t.shown.borrow();
            self.items
                .iter()
                .map(|p| match shown.get(p) {
                    Some(Thumb::Ready { size: (w, h), .. }) => {
                        let s = (THUMB_W / w).min(THUMB_H / h).min(1.0);
                        ((w * s).round().max(MIN_W), (h * s).round().max(MIN_W))
                    }
                    Some(Thumb::Loading) | None => (THUMB_H * 4.0 / 3.0, THUMB_H),
                    Some(Thumb::Failed) => (FILE_W, FILE_H),
                })
                .collect()
        })
    }

    /// Tiles in rows of at most `width` (one row with none), each row
    /// against the right edge, as your messages are (the left for what the
    /// agent showed).
    fn lay_out(&self, width: Option<f32>) -> (Vec<Rect>, (f32, f32)) {
        let sizes = self.sizes();
        let mut rects = Vec::with_capacity(sizes.len());
        let (mut x, mut y, mut row_h, mut max_w) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        // Where each row starts in `rects`, and its width.
        let mut rows: Vec<(usize, f32)> = Vec::new();
        for (w, h) in sizes {
            let w = width.map_or(w, |m| w.min(m.max(MIN_W)));
            if x > 0.0 && width.is_some_and(|m| x + w > m) {
                y += row_h + GAP;
                x = 0.0;
                row_h = 0.0;
            }
            if x == 0.0 {
                rows.push((rects.len(), 0.0));
            }
            rects.push(Rect::new(x, y, w, h));
            x += w + GAP;
            if let Some(row) = rows.last_mut() {
                row.1 = x - GAP;
            }
            row_h = row_h.max(h);
            max_w = max_w.max(x - GAP);
        }
        // The strip may be wider than its widest row: it's first measured
        // with everything in one.
        let edge = width.map_or(max_w, |m| m.max(max_w));
        for (k, &(start, w)) in rows.iter().enumerate().filter(|_| !self.left) {
            let end = rows.get(k + 1).map_or(rects.len(), |r| r.0);
            rects[start..end]
                .iter_mut()
                .for_each(|r| r.x += (edge - w).floor());
        }
        (rects, (max_w, y + row_h))
    }

    fn tile_at(&self, pos: (f32, f32), origin: (f32, f32)) -> Option<usize> {
        self.tiles.iter().position(|r| {
            let (x, y) = (pos.0 - origin.0, pos.1 - origin.1);
            x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
        })
    }

    #[cfg(test)]
    pub(super) fn loading_for_test(&self) -> bool {
        self.loading()
    }

    /// Where the tiles go in a strip `width` wide.
    #[cfg(test)]
    pub(super) fn tiles_for_test(&self, width: f32) -> Vec<Rect> {
        self.lay_out(Some(width)).0
    }

    #[cfg(test)]
    pub(super) fn lifted_for_test(&self) -> Option<usize> {
        self.lifted
    }

    #[cfg(test)]
    pub(super) fn sizes_for_test(&self) -> Vec<(f32, f32)> {
        self.sizes()
    }

    fn name(path: &Path) -> String {
        path.file_name().map_or_else(
            || path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        )
    }
}

impl Widget for MediaStrip {
    /// The pointing hand over a tile.
    fn mouse_cursor(&self, frame: Rect, pos: (f32, f32)) -> Option<winit::window::CursorIcon> {
        self.tile_at(pos, (frame.x, frame.y))
            .map(|_| winit::window::CursorIcon::Pointer)
    }

    fn style(&self) -> oxide_ui::kit::taffy::Style {
        oxide_ui::kit::taffy::Style {
            flex_shrink: 0.0,
            ..Default::default()
        }
    }

    fn measure(&mut self, _cx: &mut MeasureCx, width: Option<f32>) -> (f32, f32) {
        let (tiles, size) = self.lay_out(width);
        self.tiles = tiles;
        size
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        // Laid out again for the width it got.
        self.tiles = self.lay_out(Some(b.w)).0;
        let tiles: Vec<Rect> = self
            .tiles
            .iter()
            .map(|r| Rect::new(b.x + r.x, b.y + r.y, r.w, r.h))
            .collect();
        // The pictures first: a surface draws over its layer's quads, so
        // what goes over them (a badge, the edge) is in a layer above.
        let mut ready = vec![None; tiles.len()];
        for (k, &r) in tiles.iter().enumerate() {
            if self.lifted == Some(k) || !cx.scene.shows(r) {
                continue;
            }
            ready[k] = THUMBS.with(|t| match t.shown.borrow().get(&self.items[k]) {
                Some(Thumb::Ready { surface, .. }) => {
                    cx.scene
                        .quad(Quad::fill(r, theme::FILL_SUBTLE.get()).rounded(RADIUS));
                    cx.scene.surface(surface.id(), r, 1.0, RADIUS);
                    Some(true)
                }
                Some(Thumb::Failed) => Some(false),
                _ => None,
            });
        }
        cx.scene.push_layer();
        for (k, &r) in tiles.iter().enumerate() {
            if self.lifted == Some(k) || !cx.scene.shows(r) {
                continue;
            }
            let path = &self.items[k];
            let video = kind(path) == Some(Kind::Video);
            let hovered = self.hovered == Some(k);
            let ready = ready[k];
            match ready {
                Some(true) => {}
                // Still decoding: an empty tile.
                None => {
                    cx.scene
                        .quad(Quad::fill(r, theme::FILL_SUBTLE.get()).rounded(RADIUS));
                }
                // No picture: its icon and name.
                Some(false) => {
                    cx.scene
                        .quad(Quad::fill(r, theme::FILL_SUBTLE.get()).rounded(RADIUS));
                    let icon = if video {
                        oxide_ui::icons::run_run()
                    } else {
                        oxide_ui::icons::picture()
                    };
                    let iy = ((r.y + (r.h - 16.0) / 2.0) * s).round() / s;
                    cx.text
                        .paint_icon(cx.scene, icon, (r.x + 10.0, iy), 16.0, 1.0);
                    let name = self.names[k].get_or_insert_with(|| {
                        cx.text.shape_line(
                            &Self::name(path),
                            &[],
                            theme::UI_TEXT.get(),
                            &oxide_ui::kit::widgets::ui_style(12.0),
                            s,
                        )
                    });
                    let ty = ((r.y + (r.h - name.height / s) / 2.0) * s).round() / s;
                    let text_x = r.x + 34.0;
                    cx.scene.push_clip(Rect::new(
                        text_x,
                        r.y,
                        (r.x + r.w - 8.0 - text_x).max(0.0),
                        r.h,
                    ));
                    cx.text.paint_line(cx.scene, name, (text_x, ty));
                    cx.scene.pop_clip();
                }
            }
            // A video's frame: a play badge in its middle.
            if video && ready == Some(true) {
                let d = 32.0f32.min(r.w - 8.0).min(r.h - 8.0).max(0.0);
                let c = Rect::new(r.x + (r.w - d) / 2.0, r.y + (r.h - d) / 2.0, d, d);
                cx.scene
                    .quad(Quad::fill(c, theme::MEDIA_BADGE.get()).rounded(d / 2.0));
                let i = (d * 0.5).round();
                cx.text.paint_icon(
                    cx.scene,
                    oxide_ui::icons::run_run(),
                    (c.x + (d - i) / 2.0 + 1.0, c.y + (d - i) / 2.0),
                    i,
                    1.0,
                );
            }
            let edge = if hovered {
                theme::UI_TEXT_SUBTLE.get()
            } else {
                theme::BORDER.get()
            };
            cx.scene.quad(
                Quad::fill(r, oxide_render::Color::TRANSPARENT)
                    .rounded(RADIUS)
                    .border(1.0, edge),
            );
        }
    }

    fn theme_changed(&mut self) {
        // The names are shaped in the theme's text colour.
        self.names.iter_mut().for_each(|n| *n = None);
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        let b = cx.bounds();
        let origin = (b.x, b.y);
        match event {
            Event::MouseEntered | Event::MouseMoved { .. } => {
                let at = match event {
                    Event::MouseMoved { pos, .. } => self.tile_at(*pos, origin),
                    _ => None,
                };
                if at != self.hovered {
                    for k in [self.hovered, at].into_iter().flatten() {
                        if let Some(r) = self.tiles.get(k) {
                            cx.set_needs_display_in(Rect::new(b.x + r.x, b.y + r.y, r.w, r.h));
                        }
                    }
                    self.hovered = at;
                }
                false
            }
            Event::MouseExited => {
                if let Some(k) = self.hovered.take()
                    && let Some(r) = self.tiles.get(k)
                {
                    cx.set_needs_display_in(Rect::new(b.x + r.x, b.y + r.y, r.w, r.h));
                }
                false
            }
            Event::MouseDown { pos, .. } => match self.tile_at(*pos, origin) {
                Some(k) => {
                    THUMBS.with(|t| t.pressed.set(Some(cx.id())));
                    (self.on_open)(self.items[k].clone());
                    true
                }
                None => false,
            },
            Event::MouseUp { pos, .. } => self.tile_at(*pos, origin).is_some(),
            _ => false,
        }
    }

    fn tooltip(&self, pos: (f32, f32)) -> Option<String> {
        // `pos` is the window's; the tiles are laid out from the strip's
        // origin, which only drawing knows: the hovered tile's.
        let _ = pos;
        self.hovered.map(|k| Self::name(&self.items[k]))
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Group);
        let names: Vec<String> = self.items.iter().map(|p| Self::name(p)).collect();
        cx.node.set_label(format!("Attached: {}", names.join(", ")));
    }

    oxide_ui::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_by_name() {
        assert_eq!(kind(Path::new("/a/Shot.PNG")), Some(Kind::Picture));
        assert_eq!(kind(Path::new("/a/photo.heic")), Some(Kind::Picture));
        assert_eq!(kind(Path::new("/a/clip.mov")), Some(Kind::Video));
        assert_eq!(kind(Path::new("/a/main.rs")), None);
        assert_eq!(kind(Path::new("/a/README")), None);
    }

    #[test]
    fn a_link_escapes_what_would_end_it_and_splits_back() {
        let p = Path::new("/tmp/My Shots (1)/a%b [x].png");
        let l = link(p);
        assert_eq!(
            l,
            "[a%b x.png](file:///tmp/My%20Shots%20%281%29/a%25b%20[x].png)"
        );
        let (text, media) = split(&format!("Look at this\n\n{l}"));
        assert_eq!(text, "Look at this");
        assert_eq!(media, vec![p.to_path_buf()]);
    }

    #[test]
    fn a_message_comes_apart_from_everything_attached() {
        let of = |text: &str| {
            let m = message(text);
            (m.text, m.media.len(), m.files.join("|"))
        };
        assert_eq!(
            of("Fix it\n\n📎 `main.rs`, `a.rs:3-9`\n\n[s.png](file:///tmp/s.png)"),
            ("Fix it".into(), 1, "main.rs|a.rs:3-9".into())
        );
        // Nothing typed.
        assert_eq!(of("\n\n📎 `main.rs`"), ("".into(), 0, "main.rs".into()));
        // As an agent replays it.
        assert_eq!(
            of(
                "Fix it[@main.rs](file:///p/main.rs)[@s.png](file:///tmp/s.png)[@b.rs](file:///p/b.rs)"
            ),
            ("Fix it".into(), 1, "main.rs|b.rs".into())
        );
        // Typed text stays as it is, links in it too.
        for text in ["See [@a](file:///a.rs) there", "📎 is a clip", "Plain\n"] {
            assert_eq!(of(text), (text.into(), 0, "".into()));
        }
    }

    #[test]
    fn splits_pictures_and_videos_from_the_text_only() {
        let (text, media) = split(
            "Fix the layout\n\n📎 `main.rs`\n\n[shot.png](file:///tmp/shot.png) [clip.mov](file:///tmp/clip.mov)",
        );
        assert_eq!(text, "Fix the layout\n\n📎 `main.rs`");
        assert_eq!(
            media,
            vec![
                PathBuf::from("/tmp/shot.png"),
                PathBuf::from("/tmp/clip.mov")
            ]
        );
        // Another file's link, a web picture's, and text stay.
        let t = "See [notes](file:///tmp/notes.md) and [logo](https://x.org/a.png)";
        assert_eq!(split(t), (t.to_string(), Vec::new()));
        // As Claude's adapter replays a link: `@`, the path unescaped,
        // straight after the text; each file once.
        let (text, media) = split(
            "What's wrong here?[@a b.png](file:///tmp/a b.png)[@a b.png](file:///tmp/a b.png)",
        );
        assert_eq!(text, "What's wrong here?");
        assert_eq!(media, vec![PathBuf::from("/tmp/a b.png")]);
        // A path with a `)` of its own.
        let (_, media) = split("[x](file:///tmp/v (2).mp4)");
        assert_eq!(media, vec![PathBuf::from("/tmp/v (2).mp4")]);
        // Only pictures: no text left.
        assert_eq!(split("[s.png](file:///s.png)").0, "");
    }

    #[test]
    fn an_inline_picture_is_kept_once_by_its_contents() {
        let a = keep_inline("image/png", vec![1, 2, 3]);
        let b = keep_inline("image/png", vec![1, 2, 3]);
        let c = keep_inline("image/jpeg", vec![4]);
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_eq!(a.extension().unwrap(), "png");
        assert_eq!(c.extension().unwrap(), "jpg");
    }

    #[test]
    fn decodes_pictures_upright_and_shrunk() {
        let dir = std::env::temp_dir().join(format!("oxide-media-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let big = dir.join("big.png");
        image::RgbaImage::from_pixel(1200, 600, image::Rgba([10, 200, 30, 255]))
            .save(&big)
            .unwrap();
        let (f, size) = decode(&big, Kind::Picture, MAX_PX).unwrap();
        assert_eq!(size, (1200, 600));
        assert_eq!((f.width, f.height), (480, 240));
        let svg = dir.join("dot.svg");
        std::fs::write(
            &svg,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><rect width="40" height="20" fill="red"/></svg>"#,
        )
        .unwrap();
        let (f, size) = decode(&svg, Kind::Picture, MAX_PX).unwrap();
        assert_eq!(size, (40, 20));
        assert_eq!((f.width, f.height), (40, 20));
        let broken = dir.join("broken.png");
        std::fs::write(&broken, b"not a picture").unwrap();
        assert!(decode(&broken, Kind::Picture, MAX_PX).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A file written over and shown again is a new picture, in every strip
    /// that has it and on the phone; shown again as it was, or gone, it's
    /// the same one.
    #[test]
    fn a_changed_file_shown_again_is_read_again() {
        let dir = std::env::temp_dir().join(format!("oxide-media-again-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let shot = dir.join("shot.png");
        let save = |w, h| {
            image::RgbaImage::from_pixel(w, h, image::Rgba([10, 200, 30, 255]))
                .save(&shot)
                .unwrap()
        };
        save(100, 50);
        let mut tree = WidgetTree::new();
        let root = tree.add(oxide_ui::kit::widgets::Panel::new(Default::default()));
        tree.set_root(root);
        let wait_for = |tree: &mut WidgetTree, strip: WidgetId, size: (f32, f32)| {
            let start = std::time::Instant::now();
            loop {
                arrived(tree, None);
                let s = tree.get_mut_quiet::<MediaStrip>(strip).unwrap();
                if !s.loading() && s.sizes() == [size] {
                    return;
                }
                assert!(start.elapsed().as_secs() < 10, "{:?}", s.sizes());
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        let items = vec![shot.clone()];
        assert!(shown_again(&items).is_empty(), "the first time");
        let first = MediaStrip::add(&mut tree, root, items.clone(), |_| {});
        wait_for(&mut tree, first, (100.0, 50.0));
        let id = phone_id(&shot);
        let surface = thumbnail_of(&shot);
        assert!(shown_again(&items).is_empty(), "as it was");
        // Written over: nothing changes until it's shown again.
        save(60, 90);
        assert_eq!(phone_id(&shot), id);
        assert_eq!(shown_again(&items), items);
        assert_ne!(phone_id(&shot), id);
        assert_eq!(thumbnail_of(&shot), surface, "the old one until then");
        let second = MediaStrip::add(&mut tree, root, items.clone(), |_| {});
        for strip in [second, first] {
            wait_for(&mut tree, strip, (60.0, 90.0));
        }
        assert_ne!(thumbnail_of(&shot), surface);
        // Written over while the gallery shows it: read again there too.
        let large = |tree: &mut WidgetTree, size: (f32, f32)| {
            let start = std::time::Instant::now();
            loop {
                arrived(tree, None);
                let mut now = None;
                picture_of(&shot, |p| now = p.map(|(full, size, _)| (full, size)));
                if now == Some((true, size)) {
                    return;
                }
                assert!(start.elapsed().as_secs() < 10, "{now:?}");
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        gallery_wants(Some(root), &items, 0);
        large(&mut tree, (60.0, 90.0));
        save(80, 40);
        assert_eq!(shown_again(&items), items);
        large(&mut tree, (80.0, 40.0));
        gallery_wants(None, &[], 0);
        // Gone: what it showed stays.
        let id = phone_id(&shot);
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(shown_again(&items).is_empty());
        assert_eq!(phone_id(&shot), id);
        assert!(thumbnail_of(&shot).is_some());
    }

    /// A phone gets a JPEG, or a PNG for a picture with clear pixels, that
    /// fits a message however much detail it has; nothing for a file that
    /// isn't there.
    #[test]
    fn a_phones_picture_fits_a_message() {
        use image::{ImageFormat, Rgba, RgbaImage};
        let dir = std::env::temp_dir().join(format!("oxide-media-phone-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let noise = |alpha: u8| {
            let mut n = 1u32;
            RgbaImage::from_fn(1600, 800, |_, _| {
                n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let [r, g, b, _] = n.to_be_bytes();
                Rgba([r, g, b, alpha])
            })
        };
        for (name, alpha, format) in [
            ("solid.png", 255, ImageFormat::Jpeg),
            ("clear.png", 128, ImageFormat::Png),
        ] {
            let path = dir.join(name);
            noise(alpha).save(&path).unwrap();
            let bytes = phone_picture(&path).unwrap();
            assert!(bytes.len() <= oxide_companion_proto::msg::MAX_THUMBNAIL);
            assert_eq!(image::guess_format(&bytes).unwrap(), format);
            let img = image::load_from_memory(&bytes).unwrap();
            assert!(img.width() <= PHONE_PX && img.width().abs_diff(2 * img.height()) <= 2);
        }
        assert!(phone_picture(&dir.join("gone.png")).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
