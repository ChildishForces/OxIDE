//! The UI's zoom (Zoom IDE, D-591): everything drawn bigger or smaller by
//! one factor, as a browser zooms. Windows lay out and draw at the OS's
//! scale times the zoom, so a UI unit is an OS logical point divided by
//! it: sizes and places handed to the OS are multiplied by the zoom, and
//! those read from it divided.

use std::sync::atomic::{AtomicU32, Ordering};

static ZOOM: AtomicU32 = AtomicU32::new(0x3f80_0000); // 1.0

/// The zoom's range.
pub const MIN: f32 = 0.5;
pub const MAX: f32 = 3.0;

/// The UI's zoom (1 for 100%).
pub fn zoom() -> f32 {
    f32::from_bits(ZOOM.load(Ordering::Relaxed))
}

/// Set the zoom (kept within [`MIN`]..[`MAX`]); the host lays its
/// windows out again at their next frame. Returns whether it changed.
pub fn set_zoom(z: f32) -> bool {
    let z = clamp(z);
    let old = ZOOM.swap(z.to_bits(), Ordering::Relaxed);
    old != z.to_bits()
}

fn clamp(z: f32) -> f32 {
    z.clamp(MIN, MAX)
}

/// The scale `window` draws at: its screen's, times the zoom.
pub fn ui_scale(window: &winit::window::Window) -> f32 {
    window.scale_factor() as f32 * zoom()
}

/// A length in UI units as the OS's logical points.
pub fn to_os(v: f32) -> f64 {
    (v * zoom()) as f64
}

/// A rect in UI units as the OS's logical points (D-1043: native layers
/// placed over the content).
pub fn rect_to_os(r: oxide_render::Rect) -> oxide_render::Rect {
    rect_at(r, zoom())
}

/// `r` in UI units as OS points at zoom `z`.
fn rect_at(r: oxide_render::Rect, z: f32) -> oxide_render::Rect {
    oxide_render::Rect::new(r.x * z, r.y * z, r.w * z, r.h * z)
}

/// The OS's logical points as UI units.
pub fn from_os(v: f64) -> f32 {
    (v / zoom() as f64) as f32
}

/// The visible screen around `window` in its content's UI units (D-427).
pub(crate) fn screen_around(window: &winit::window::Window) -> Option<oxide_render::Rect> {
    let z = zoom();
    crate::platform::screen_around(window)
        .map(|r| oxide_render::Rect::new(r.x / z, r.y / z, r.w / z, r.h / z))
}

/// Where the mouse is in `window`'s content, in UI units (D-277).
pub(crate) fn mouse_in_window(window: &winit::window::Window) -> Option<(f32, f32)> {
    let z = zoom();
    crate::platform::mouse_in_window(window).map(|(x, y)| (x / z, y / z))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Within its range, and an OS point is a UI unit times the zoom.
    /// (The global is left alone: other tests run beside this one.)
    #[test]
    fn zoom_is_kept_in_range_and_converts() {
        assert_eq!(clamp(10.0), MAX);
        assert_eq!(clamp(0.1), MIN);
        assert_eq!(clamp(1.25), 1.25);
        assert_eq!(zoom(), 1.0, "100% unless set");
        assert_eq!(to_os(10.0), 10.0);
    }

    /// A native layer's rect (D-1043): its place and size both scaled, so
    /// at 125% a preview centred in its pane stays centred.
    #[test]
    fn rects_scale_place_and_size() {
        use oxide_render::Rect;
        let pane = Rect::new(1566.0, 92.0, 459.0, 1015.0);
        // Centred: 28.5 px either side.
        let phone = Rect::new(1594.5, 162.0, 402.0, 874.0);
        let (p, f) = (rect_at(pane, 1.25), rect_at(phone, 1.25));
        assert_eq!(f, Rect::new(1993.125, 202.5, 502.5, 1092.5));
        // Still centred in the pane, both sides scaled alike.
        assert_eq!(f.x - p.x, (p.x + p.w) - (f.x + f.w));
        assert_eq!(f.x - p.x, 28.5 * 1.25);
        assert_eq!(rect_at(phone, 1.0), phone);
        assert_eq!(rect_to_os(phone), phone, "100% unless set");
    }
}
