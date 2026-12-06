//! The documentation's screenshots (D-1045): pictures of OxIDE that pages
//! show, each made twice, in the light and the dark theme, at 2x.
//!
//! - **A page names one** as an image whose target is `screenshot:NAME`
//!   (`![The Commit tool window](screenshot:commit-window)`); the alt text is
//!   what it shows, for screen readers and while it loads.
//! - **They're kept beside the page's source**, in an `images/` folder
//!   (`NAME.light.png`, `NAME.dark.png`), and listed in a `shots.rs` there
//!   that `tools/docs-screenshots` writes when it takes them. A crate's pages
//!   take theirs with [`DocPage::with_screenshots`](super::DocPage::with_screenshots):
//!   the platform's from `docs/shots.rs`, a language's from its own crate.
//! - **The Documentation window** shows the one for the theme in effect,
//!   decoded off the UI thread ([`Loader`]); `oxide docs export` writes them
//!   for the website, which shows the one for its own theme.
//! - **Some are videos too** (D-1064): a shot that records the feature
//!   working keeps `NAME.light.mp4` and `NAME.dark.mp4` beside its pictures.
//!   The binary doesn't carry them (the Documentation window plays no video,
//!   and shows the picture, the video's poster); `video` says which folder of
//!   the repository has them, for `oxide docs export` to copy to the website.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use oxide_ui::kit::widgets::{DocImage, ImageLoader};

/// What a page's image target starts with to name a screenshot.
pub const SCHEME: &str = "screenshot:";

/// The density the pictures are made at: shown at half their pixels' size.
pub const SCALE: f32 = 2.0;

/// A screenshot, in both themes (PNG).
#[derive(Clone, Copy)]
pub struct Screenshot {
    /// The page that shows it (`git`).
    pub page: &'static str,
    /// Its name, unique among every page's (`commit-window`).
    pub name: &'static str,
    pub light: &'static [u8],
    pub dark: &'static [u8],
    /// Where its videos are (`NAME.light.mp4`, `NAME.dark.mp4`), as a folder
    /// of OxIDE's repository from its root, if it has them (D-1064).
    pub video: Option<&'static str>,
}

impl std::fmt::Debug for Screenshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Screenshot({}#{})", self.page, self.name)
    }
}

impl PartialEq for Screenshot {
    fn eq(&self, other: &Self) -> bool {
        self.page == other.page && self.name == other.name
    }
}

impl Screenshot {
    /// Its video for a theme, from the repository at `root` (where
    /// `oxide docs export` runs), if it has one.
    pub fn video_path(&self, root: &std::path::Path, dark: bool) -> Option<std::path::PathBuf> {
        let theme = if dark { "dark" } else { "light" };
        self.video
            .map(|dir| root.join(dir).join(format!("{}.{theme}.mp4", self.name)))
    }

    /// The picture for a theme.
    pub fn png(&self, dark: bool) -> &'static [u8] {
        if dark { self.dark } else { self.light }
    }

    /// Its size in pixels (the light one's; both are the same size), read
    /// from the PNG's header.
    pub fn pixels(&self) -> Option<(u32, u32)> {
        png_size(self.light)
    }
}

/// A PNG's width and height, from its `IHDR`.
pub fn png_size(png: &[u8]) -> Option<(u32, u32)> {
    const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
    if png.len() < 24 || &png[..8] != SIGNATURE || &png[12..16] != b"IHDR" {
        return None;
    }
    let be = |b: &[u8]| u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    Some((be(&png[16..20]), be(&png[20..24])))
}

/// The screenshot a page's image target names (`screenshot:commit-window`
/// → `commit-window`).
pub fn name_of(target: &str) -> Option<&str> {
    target.strip_prefix(SCHEME).filter(|n| !n.is_empty())
}

/// Every `screenshot:` target in a page's Markdown, in order.
pub fn named_in(markdown: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = markdown;
    while let Some(i) = rest.find(&format!("]({SCHEME}")) {
        let after = &rest[i + 2 + SCHEME.len()..];
        let end = after.find([')', ' ', '"']).unwrap_or(after.len());
        out.push(after[..end].to_string());
        rest = &after[end..];
    }
    out
}

type Key = (&'static str, bool);
type Done = Arc<Mutex<Vec<(Key, Option<oxide_render::Frame>)>>>;

/// Decodes screenshots for the Documentation window, off the UI thread:
/// the first ask starts it and answers `None`; once decoded, [`take_done`]
/// says so (and `wake` brings a frame) so the page takes it in.
///
/// [`take_done`]: Loader::take_done
pub struct Loader {
    shots: HashMap<&'static str, Screenshot>,
    loaded: RefCell<HashMap<Key, Option<Rc<DocImage>>>>,
    done: Done,
    wake: Option<crate::live_preview::Wake>,
}

impl Loader {
    pub fn new(
        shots: impl IntoIterator<Item = Screenshot>,
        wake: Option<crate::live_preview::Wake>,
    ) -> Rc<Self> {
        Rc::new(Self {
            shots: shots.into_iter().map(|s| (s.name, s)).collect(),
            loaded: Default::default(),
            done: Default::default(),
            wake,
        })
    }

    /// The picture `target` names for the theme, if decoded; else starts
    /// decoding it.
    pub fn get(&self, target: &str, dark: bool) -> Option<Rc<DocImage>> {
        let shot = *self.shots.get(name_of(target)?)?;
        let key = (shot.name, dark);
        if let Some(image) = self.loaded.borrow().get(&key) {
            return image.clone();
        }
        self.loaded.borrow_mut().insert(key, None);
        let (done, wake) = (self.done.clone(), self.wake.clone());
        let png = shot.png(dark);
        let _ = std::thread::Builder::new()
            .name("docs-screenshot".into())
            .spawn(move || {
                let frame = decode(png);
                done.lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push((key, frame));
                if let Some(w) = wake {
                    w();
                }
            });
        None
    }

    /// Take in what was decoded: whether anything new came.
    pub fn take_done(&self) -> bool {
        let done: Vec<_> = self
            .done
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .drain(..)
            .collect();
        let any = !done.is_empty();
        for (key, frame) in done {
            let image = frame.map(|f| Rc::new(DocImage::Scaled(f, SCALE)));
            self.loaded.borrow_mut().insert(key, image);
        }
        any
    }

    /// For a page's text: the screenshot for the theme in effect now.
    pub fn image_loader(self: &Rc<Self>) -> ImageLoader {
        let me = self.clone();
        Rc::new(move |src| me.get(src, oxide_ui::theme::is_dark()))
    }
}

/// A PNG as pixels.
fn decode(png: &[u8]) -> Option<oxide_render::Frame> {
    let img = image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    let (width, height) = img.dimensions();
    Some(oxide_render::Frame {
        width,
        height,
        pixels: img.into_raw().into(),
        dirty: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 4x2 PNG, made once (`image` writes it).
    fn png(w: u32, h: u32, value: u8) -> &'static [u8] {
        let img = image::RgbaImage::from_pixel(w, h, image::Rgba([value, value, value, 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        Box::leak(out.into_inner().into_boxed_slice())
    }

    #[test]
    fn names_and_sizes() {
        assert_eq!(name_of("screenshot:commit-window"), Some("commit-window"));
        assert_eq!(name_of("screenshot:"), None);
        assert_eq!(name_of("logo.png"), None);
        assert_eq!(
            named_in(
                "Intro.\n\n![The window](screenshot:a-b)\n\nAnd ![x](screenshot:c \"t\") and ![y](pic.png)."
            ),
            ["a-b", "c"]
        );
        let shot = Screenshot {
            page: "git",
            name: "x",
            light: png(4, 2, 255),
            dark: png(4, 2, 0),
            video: None,
        };
        assert_eq!(shot.pixels(), Some((4, 2)));
        assert_eq!(shot.video_path(std::path::Path::new("/repo"), true), None);
        // A video's file: the folder from the repository's root, by theme.
        let filmed = Screenshot {
            video: Some("crates/x/docs/images"),
            ..shot
        };
        assert_eq!(
            filmed.video_path(std::path::Path::new("/repo"), true),
            Some(std::path::PathBuf::from(
                "/repo/crates/x/docs/images/x.dark.mp4"
            ))
        );
        assert_eq!(png_size(b"not a png at all, not at all"), None);
    }

    /// The theme's picture, decoded on a worker, then shown at half its
    /// pixels' size; the other theme's is another picture.
    #[test]
    fn loads_each_themes_picture() {
        let shot = Screenshot {
            page: "git",
            name: "x",
            light: png(4, 2, 255),
            dark: png(4, 2, 0),
            video: None,
        };
        let loader = Loader::new([shot], None);
        assert!(loader.get("screenshot:x", false).is_none(), "decoding");
        assert!(loader.get("screenshot:nope", false).is_none());
        let start = std::time::Instant::now();
        while !loader.take_done() {
            assert!(start.elapsed().as_secs() < 5, "never decoded");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let light = loader.get("screenshot:x", false).expect("decoded");
        assert_eq!(light.size(), (2.0, 1.0));
        let DocImage::Scaled(f, _) = &*light else {
            panic!("not scaled")
        };
        assert_eq!(f.pixels[0], 255);
        assert!(
            loader.get("screenshot:x", true).is_none(),
            "the dark one: decoding"
        );
    }
}
