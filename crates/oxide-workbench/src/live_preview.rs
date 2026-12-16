//! Live previews (D-333, ADR 0015): a file's previews (SwiftUI's
//! `#Preview`s, or any tool's) shown live beside its editor, made by a
//! process the profile runs and drawn as a surface.
//!
//! A profile contributes a [`LivePreviewContribution`]: how to find a
//! file's previews (markers, for the gutter and the pane's picker) and how
//! to start a [`PreviewSession`] for one. The session owns a
//! [`Surface`](oxide_render::Surface): it puts frames there from any
//! thread and wakes the UI; on the UI thread the pane polls it for
//! events, passes it the canvas's input, and tells it when the text was
//! saved (or typing paused) so it builds again. Dropping the session
//! stops whatever it runs.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use oxide_render::SurfaceId;
use oxide_ui::kit::widgets::SurfaceInput;

/// Wakes the UI (from any thread) when a session has something to poll.
pub type Wake = std::sync::Arc<dyn Fn() + Send + Sync>;

/// A preview in a file: where it is and what it's called.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewMarker {
    /// 0-based.
    pub line: usize,
    /// Its name (`Card`), else a stand-in (`Preview 2`).
    pub name: String,
}

/// What a session tells the pane.
#[derive(Clone, Debug, PartialEq)]
pub enum PreviewEvent {
    /// A new frame is in the surface: its size in pixels and its scale,
    /// and whether it's a window in the pane's room with its own edges
    /// drawn in (a Mac's preview, D-1067).
    Frame {
        width: u32,
        height: u32,
        scale: f32,
        staged: bool,
    },
    /// A picture of what shows, asked for with
    /// [`PreviewSession::picture`]: straight or premultiplied RGBA8, rows
    /// of `width * 4` bytes, top first.
    Picture {
        width: u32,
        height: u32,
        pixels: std::sync::Arc<[u8]>,
    },
    /// The preview's own layer, shown by the platform (D-347): its id and
    /// size in points. It replaces the frames until another comes.
    Layer { id: u32, width: f32, height: f32 },
    /// The device's screen: its corners' radius in points (an iPhone's
    /// rounded display, D-393; 0 for square ones). Frames and layers are
    /// shown rounded so.
    Screen { corner_radius: f32 },
    /// Building or starting (the last frame stays, dimmed): what's
    /// happening.
    Working(String),
    /// Up to date.
    Ready,
    /// It failed: why (a compile error, a crash).
    Failed(String),
}

/// What a session is started for.
pub struct PreviewRequest {
    pub file: PathBuf,
    /// The file's text now (maybe unsaved).
    pub text: String,
    /// Which of the file's previews (its index among the markers).
    pub index: usize,
    pub dark: bool,
    /// The device to show it on (one of the contribution's `devices`;
    /// `None`: its first, or the only one).
    pub device: Option<String>,
    /// Whether the pane can show the preview's own layer (D-347) rather
    /// than frames: in a window, where the platform supports it.
    pub layers: bool,
    /// Wake the UI when there's something to poll.
    pub wake: Wake,
}

/// A running preview.
pub trait PreviewSession {
    /// Where its frames are.
    fn surface(&self) -> SurfaceId;
    /// What happened since the last poll (UI thread).
    fn poll(&mut self) -> Vec<PreviewEvent>;
    /// Input on the canvas, in the frame's points.
    fn input(&mut self, input: &SurfaceInput);
    /// The file's text changed (saved, or typing paused): build again.
    fn refresh(&mut self, text: &str);
    /// Refresh asked for: built again from scratch (the tools' build
    /// too, D-357), not just the file.
    fn rebuild(&mut self, text: &str) {
        self.refresh(text);
    }
    /// Show the file's preview `index` instead.
    fn select(&mut self, index: usize);
    fn set_dark(&mut self, dark: bool);
    /// Take a picture of what shows now (for a phone):
    /// [`PreviewEvent::Picture`] follows, once any change just made shows.
    fn picture(&mut self);
    /// The room the pane has for it, in points (D-348): a preview shown
    /// as its own layer lays itself out in that (centred by its own
    /// toolkit), so a change of its size never waits on the pane.
    fn set_canvas(&mut self, width: f32, height: f32) {
        let _ = (width, height);
    }
}

pub type StartPreview = Rc<dyn Fn(PreviewRequest) -> Box<dyn PreviewSession>>;

/// The devices a preview can show on: ids and labels, for a project.
pub type Devices = fn(&Path) -> Vec<(String, String)>;

/// A profile's live previews, for files with these extensions.
#[derive(Clone)]
pub struct LivePreviewContribution {
    pub extensions: Vec<&'static str>,
    /// A file's previews, in order (plain text in: cheap, any thread).
    pub find: fn(&Path, &str) -> Vec<PreviewMarker>,
    /// The devices a preview can show on, for the pane's picker (ids and
    /// labels; the first is the default): `None` for one place only. Cheap
    /// (cached by the profile); the list may grow as it learns more.
    pub devices: Option<Devices>,
    pub start: StartPreview,
}

thread_local! {
    /// The device last chosen in a pane: new panes start on it (D-343).
    static CHOSEN_DEVICE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// The device last chosen in any pane (UI thread).
pub fn chosen_device() -> Option<String> {
    CHOSEN_DEVICE.with(|c| c.borrow().clone())
}

pub fn choose_device(id: Option<String>) {
    CHOSEN_DEVICE.with(|c| *c.borrow_mut() = id);
}

impl LivePreviewContribution {
    pub fn handles(&self, path: &Path) -> bool {
        let ext = crate::language::file_ext(path);
        let ext = ext.as_deref().unwrap_or("");
        self.extensions.iter().any(|x| x.eq_ignore_ascii_case(ext))
    }
}

/// A session that makes its own frames (for tests and verifiers): a
/// gradient with a square that moves with each click, a frame on every
/// input, refresh or selection, and its inputs and texts kept.
pub mod test_session {
    use std::cell::RefCell;
    use std::sync::Arc;

    use super::*;

    #[derive(Default)]
    pub struct Log {
        pub inputs: Vec<SurfaceInput>,
        pub texts: Vec<String>,
        pub selected: Vec<usize>,
        pub dark: Vec<bool>,
    }

    pub struct TestSession {
        surface: oxide_render::Surface,
        pub log: Rc<RefCell<Log>>,
        events: Vec<PreviewEvent>,
        clicks: u32,
        size: (u32, u32),
    }

    impl TestSession {
        pub fn new(log: Rc<RefCell<Log>>, size: (u32, u32)) -> Self {
            let mut s = Self {
                surface: oxide_render::Surface::new(),
                log,
                events: vec![PreviewEvent::Working("Building…".into())],
                clicks: 0,
                size,
            };
            s.frame();
            s
        }

        fn frame(&mut self) {
            let (w, h) = self.size;
            let mut p = Vec::with_capacity((w * h * 4) as usize);
            let sq = (self.clicks * 10) % w.max(1);
            for y in 0..h {
                for x in 0..w {
                    let inside = x >= sq && x < sq + 20 && y < 20;
                    if inside {
                        p.extend_from_slice(&[255, 255, 255, 255]);
                    } else {
                        p.extend_from_slice(&[(x * 255 / w) as u8, (y * 255 / h) as u8, 160, 255]);
                    }
                }
            }
            self.surface.set_frame(oxide_render::Frame {
                width: w,
                height: h,
                pixels: Arc::from(p),
                dirty: None,
            });
            self.events.push(PreviewEvent::Frame {
                width: w,
                height: h,
                scale: 2.0,
                staged: false,
            });
            self.events.push(PreviewEvent::Ready);
        }
    }

    impl PreviewSession for TestSession {
        fn surface(&self) -> SurfaceId {
            self.surface.id()
        }

        fn poll(&mut self) -> Vec<PreviewEvent> {
            std::mem::take(&mut self.events)
        }

        fn picture(&mut self) {
            if let Some(f) = oxide_render::surface_frame(self.surface.id()) {
                self.events.push(PreviewEvent::Picture {
                    width: f.width,
                    height: f.height,
                    pixels: f.pixels,
                });
            }
        }

        fn input(&mut self, input: &SurfaceInput) {
            self.log.borrow_mut().inputs.push(input.clone());
            if matches!(input, SurfaceInput::MouseDown { .. }) {
                self.clicks += 1;
                self.frame();
            }
        }

        fn refresh(&mut self, text: &str) {
            self.log.borrow_mut().texts.push(text.to_string());
            self.frame();
        }

        fn select(&mut self, index: usize) {
            self.log.borrow_mut().selected.push(index);
            self.frame();
        }

        fn set_dark(&mut self, dark: bool) {
            self.log.borrow_mut().dark.push(dark);
            self.frame();
        }
    }
}
