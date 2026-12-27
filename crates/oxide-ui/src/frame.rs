//! Where a top-level window is on the desktop, to put it back there the
//! next time it opens.

use winit::dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize};
use winit::window::{Fullscreen, Window, WindowAttributes};

/// How much of a window's top must be on a screen for the window to be
/// within reach (enough of the title bar to drag it by).
const REACH: (f64, f64) = (100.0, 20.0);

/// A top-level window's place and size, in the desktop's units: points on
/// macOS (one space over all its screens, whatever their scales), physical
/// px elsewhere. Full screen or maximized, they're those it goes back to.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TopFrame {
    /// The outer top left; `None` where the system doesn't say (Wayland).
    pub position: Option<(f64, f64)>,
    /// The content's size.
    pub size: (f64, f64),
    pub fullscreen: bool,
    /// Never on macOS, where a zoomed window is one of that size.
    pub maximized: bool,
}

/// winit's physical px in the desktop's units.
fn desktop(v: (f64, f64), scale: f64) -> (f64, f64) {
    if cfg!(target_os = "macos") {
        (v.0 / scale, v.1 / scale)
    } else {
        v
    }
}

/// A screen: x, y, width, height, in the desktop's units.
type Screen = [f64; 4];

/// The screens connected, the main one first.
fn screens(event_loop: &winit::event_loop::ActiveEventLoop) -> Vec<Screen> {
    let main = event_loop.primary_monitor();
    let rest = event_loop
        .available_monitors()
        .filter(|m| Some(m) != main.as_ref());
    main.clone()
        .into_iter()
        .chain(rest)
        .map(|m| {
            let (p, s) = (m.position(), m.size());
            let (x, y) = desktop((p.x.into(), p.y.into()), m.scale_factor());
            let (w, h) = desktop((s.width.into(), s.height.into()), m.scale_factor());
            [x, y, w, h]
        })
        .collect()
}

/// How far `a..a + al` and `b..b + bl` overlap.
fn overlap(a: f64, al: f64, b: f64, bl: f64) -> f64 {
    ((a + al).min(b + bl) - a.max(b)).max(0.0)
}

impl TopFrame {
    /// Take `window`'s place and size as they are now; full screen,
    /// maximized or minimized, those it had before stand.
    pub(crate) fn note(&mut self, window: &Window) {
        self.fullscreen = window.fullscreen().is_some();
        self.maximized = !cfg!(target_os = "macos") && window.is_maximized();
        if self.fullscreen || self.maximized || window.is_minimized() == Some(true) {
            return;
        }
        let scale = window.scale_factor();
        let size = window.inner_size();
        self.size = desktop((size.width.into(), size.height.into()), scale);
        self.position = window
            .outer_position()
            .ok()
            .map(|p| desktop((p.x.into(), p.y.into()), scale));
    }

    /// The frame to open at on `screens` (the main one first): this one
    /// while its title bar can be reached, else moved, and made smaller if
    /// it must be, onto the screen it was most on, or the main one (the
    /// screen it was on is gone, or has another resolution).
    fn on_screens(mut self, screens: &[Screen]) -> Self {
        let Some((x, y)) = self.position else {
            return self;
        };
        let (w, h) = self.size;
        let reachable = screens.iter().any(|s| {
            overlap(x, w, s[0], s[2]) >= REACH.0 && overlap(y, REACH.1, s[1], s[3]) >= REACH.1
        });
        let area = |s: &Screen| overlap(x, w, s[0], s[2]) * overlap(y, h, s[1], s[3]);
        let Some(mut to) = screens.first() else {
            return self;
        };
        if reachable {
            return self;
        }
        for s in screens {
            if area(s) > area(to) {
                to = s;
            }
        }
        self.size = (w.min(to[2]), h.min(to[3]));
        self.position = Some((
            x.clamp(to[0], to[0] + to[2] - self.size.0),
            y.clamp(to[1], to[1] + to[3] - self.size.1),
        ));
        self
    }

    /// `attrs` with this place and size, on a screen that's there.
    pub(crate) fn apply(
        self,
        attrs: WindowAttributes,
        event_loop: &winit::event_loop::ActiveEventLoop,
    ) -> WindowAttributes {
        let f = self.on_screens(&screens(event_loop));
        let (w, h) = f.size;
        if cfg!(target_os = "macos") {
            let attrs = attrs.with_inner_size(LogicalSize::new(w, h));
            match f.position {
                Some((x, y)) => attrs.with_position(LogicalPosition::new(x, y)),
                None => attrs,
            }
        } else {
            let attrs = attrs.with_inner_size(PhysicalSize::new(w, h));
            match f.position {
                Some((x, y)) => attrs.with_position(PhysicalPosition::new(x, y)),
                None => attrs,
            }
        }
    }

    /// Once `window` shows at its place: full screen or maximized again.
    /// (Made full screen, winit would forget the place to go back to.)
    pub(crate) fn enter(self, window: &Window) {
        if self.fullscreen {
            window.set_fullscreen(Some(Fullscreen::Borderless(None)));
        } else if self.maximized {
            window.set_maximized(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAIN: Screen = [0.0, 0.0, 1500.0, 900.0];
    /// To the left of the main one, and higher.
    const LEFT: Screen = [-1920.0, -200.0, 1920.0, 1080.0];

    fn at(x: f64, y: f64, w: f64, h: f64) -> TopFrame {
        TopFrame {
            position: Some((x, y)),
            size: (w, h),
            ..Default::default()
        }
    }

    #[test]
    fn a_frame_within_reach_stays() {
        for f in [
            at(10.0, 40.0, 800.0, 600.0),
            // On the second screen, and across both.
            at(-1900.0, -150.0, 1000.0, 700.0),
            at(-500.0, 100.0, 1400.0, 700.0),
            // Partly off the right and the bottom.
            at(1350.0, 700.0, 800.0, 600.0),
        ] {
            assert_eq!(f.on_screens(&[MAIN, LEFT]), f);
        }
    }

    #[test]
    fn a_frame_out_of_reach_comes_back() {
        // Its screen is gone: onto the main one, as near as it can be.
        assert_eq!(
            at(-1900.0, -150.0, 1000.0, 700.0).on_screens(&[MAIN]),
            at(0.0, 0.0, 1000.0, 700.0)
        );
        // Bigger than the screen left: made to fit.
        assert_eq!(
            at(-1920.0, -200.0, 1920.0, 1080.0).on_screens(&[MAIN]),
            at(0.0, 0.0, 1500.0, 900.0)
        );
        // Its title bar is above the screen it's on, not the main one.
        assert_eq!(
            at(-1800.0, -300.0, 800.0, 600.0).on_screens(&[MAIN, LEFT]),
            at(-1800.0, -200.0, 800.0, 600.0)
        );
    }

    #[test]
    fn nothing_to_go_by_changes_nothing() {
        let f = at(-5000.0, 0.0, 800.0, 600.0);
        assert_eq!(f.on_screens(&[]), f);
        let f = TopFrame {
            position: None,
            ..f
        };
        assert_eq!(f.on_screens(&[MAIN]), f);
    }
}
