//! Surfaces (D-333): images that change often (a live preview's frames, a
//! video), drawn with [`Scene::surface`](crate::Scene::surface).
//!
//! A scene stays plain data: it only says "draw surface N here". The
//! pixels go into a process-wide registry, keyed by the surface's id, each
//! frame with a new generation; a renderer uploads a surface's texture when
//! the generation it last uploaded is older (just the frame's dirty rect
//! when that's all that changed since, else all of it). A [`Surface`] is
//! the producer's handle: dropping it removes the surface, and renderers
//! let its texture go on their next frame.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// A surface's id, as scenes refer to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SurfaceId(pub(crate) u64);

/// One frame: straight-alpha RGBA8 (sRGB, as everything OxIDE draws),
/// rows of `width * 4` bytes, top first.
#[derive(Clone, Debug)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub pixels: Arc<[u8]>,
    /// The part that changed since the previous frame of the same size
    /// (`x, y, w, h` in pixels), if the producer knows it.
    pub dirty: Option<[u32; 4]>,
}

pub(crate) struct Entry {
    pub frame: Frame,
    pub generation: u64,
    /// The union of dirty rects since each generation (for a renderer
    /// that missed some): `(generation, rect)`, the last few.
    pub history: Vec<(u64, Option<[u32; 4]>)>,
}

fn registry() -> &'static Mutex<HashMap<u64, Entry>> {
    static R: std::sync::OnceLock<Mutex<HashMap<u64, Entry>>> = std::sync::OnceLock::new();
    R.get_or_init(Default::default)
}

/// A producer's handle on a surface. Not `Clone`: dropping it removes the
/// surface.
#[derive(Debug)]
pub struct Surface {
    id: SurfaceId,
}

impl Default for Surface {
    fn default() -> Self {
        Self::new()
    }
}

impl Surface {
    pub fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            id: SurfaceId(NEXT.fetch_add(1, Ordering::Relaxed)),
        }
    }

    pub fn id(&self) -> SurfaceId {
        self.id
    }

    /// Show `frame` from now on. Panics if the pixels don't fill it.
    pub fn set_frame(&self, frame: Frame) {
        assert_eq!(
            frame.pixels.len(),
            (frame.width * frame.height * 4) as usize,
            "a frame's pixels fill it"
        );
        let mut r = registry().lock().unwrap();
        match r.get_mut(&self.id.0) {
            Some(e) => {
                let same = e.frame.width == frame.width && e.frame.height == frame.height;
                e.generation += 1;
                e.history
                    .push((e.generation, if same { frame.dirty } else { None }));
                if e.history.len() > 8 {
                    e.history.remove(0);
                }
                e.frame = frame;
            }
            None => {
                r.insert(
                    self.id.0,
                    Entry {
                        frame,
                        generation: 1,
                        history: vec![(1, None)],
                    },
                );
            }
        }
    }

    /// The current frame's size, if one was set.
    pub fn size(&self) -> Option<(u32, u32)> {
        registry()
            .lock()
            .unwrap()
            .get(&self.id.0)
            .map(|e| (e.frame.width, e.frame.height))
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        registry().lock().unwrap().remove(&self.id.0);
    }
}

/// What a renderer must upload for surface `id`, having uploaded
/// generation `have` (0: nothing): the frame, the generation, and the
/// rect to upload (`None`: all of it). `None` if it's up to date or gone.
pub(crate) fn update(id: SurfaceId, have: u64) -> Option<(Frame, u64, Option<[u32; 4]>)> {
    let r = registry().lock().unwrap();
    let e = r.get(&id.0)?;
    if e.generation == have {
        return None;
    }
    // The dirty rects since `have`, merged; unknown or too old: all.
    let since: Vec<&(u64, Option<[u32; 4]>)> =
        e.history.iter().filter(|(g, _)| *g > have).collect();
    let complete = have > 0 && since.len() as u64 == e.generation - have;
    let rect = if complete {
        since.iter().try_fold(None::<[u32; 4]>, |acc, (_, d)| {
            let d = (*d)?;
            Some(Some(match acc {
                None => d,
                Some(a) => union(a, d),
            }))
        })
    } else {
        None
    };
    Some((e.frame.clone(), e.generation, rect.flatten()))
}

/// The frame surface `id` shows, if it has one (its pixels are shared, not
/// copied).
pub fn frame(id: SurfaceId) -> Option<Frame> {
    registry()
        .lock()
        .unwrap()
        .get(&id.0)
        .map(|e| e.frame.clone())
}

/// Whether surface `id` still exists.
pub(crate) fn exists(id: u64) -> bool {
    registry().lock().unwrap().contains_key(&id)
}

fn union(a: [u32; 4], b: [u32; 4]) -> [u32; 4] {
    let x0 = a[0].min(b[0]);
    let y0 = a[1].min(b[1]);
    let x1 = (a[0] + a[2]).max(b[0] + b[2]);
    let y1 = (a[1] + a[3]).max(b[1] + b[3]);
    [x0, y0, x1 - x0, y1 - y0]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(w: u32, h: u32, dirty: Option<[u32; 4]>) -> Frame {
        Frame {
            width: w,
            height: h,
            pixels: vec![0u8; (w * h * 4) as usize].into(),
            dirty,
        }
    }

    #[test]
    fn renderers_upload_what_changed_since_their_last() {
        let s = Surface::new();
        assert!(update(s.id(), 0).is_none(), "no frame yet");
        s.set_frame(frame(4, 4, None));
        let (_, g1, rect) = update(s.id(), 0).unwrap();
        assert_eq!((g1, rect), (1, None), "first: all of it");
        assert!(update(s.id(), g1).is_none(), "up to date");
        s.set_frame(frame(4, 4, Some([1, 1, 1, 1])));
        s.set_frame(frame(4, 4, Some([2, 2, 2, 1])));
        let (_, g3, rect) = update(s.id(), g1).unwrap();
        assert_eq!((g3, rect), (3, Some([1, 1, 3, 2])), "dirty rects merged");
        // A frame without a dirty rect, or a new size: all of it.
        s.set_frame(frame(4, 4, None));
        assert_eq!(update(s.id(), g3).unwrap().2, None);
        s.set_frame(frame(8, 4, Some([0, 0, 1, 1])));
        assert_eq!(update(s.id(), 4).unwrap().2, None);
        let id = s.id();
        drop(s);
        assert!(!exists(id.0));
    }
}
