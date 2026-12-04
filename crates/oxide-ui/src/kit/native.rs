//! Native layers (D-347): content another process draws, shown by the
//! platform's compositor over the window's own drawing instead of being
//! copied into it frame by frame (a live preview: every frame it draws
//! shows, at no cost to us).
//!
//! A widget says where its layer goes ([`Widget::native_layer`]); the tree
//! works out the part of it that shows ([`WidgetTree::native_layers`]):
//! inside every clipping ancestor, and around anything drawn above it
//! (popups), since nothing we draw can cover a native layer. The window
//! hands the result to the platform (`platform::sync_native_layers`).
//!
//! [`Widget::native_layer`]: super::Widget::native_layer
//! [`WidgetTree::native_layers`]: super::WidgetTree::native_layers

use oxide_render::Rect;

/// A layer another process draws, as a widget places it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NativeLayer {
    /// The platform's id for it (on macOS a Core Animation context's id).
    pub id: u32,
    /// Where its content goes (window px, in UI units: the platform turns
    /// them into its points with the IDE's zoom, D-1043): it's scaled from
    /// `size` to fit.
    pub rect: Rect,
    /// Its own size, in points.
    pub size: (f32, f32),
    pub opacity: f32,
    /// Its corners' radius in its own points (a device's rounded screen,
    /// D-393), on a continuous curve; 0 for square.
    pub corner_radius: f32,
}

/// A layer and the parts of it that show (window px): its rect clipped by
/// its ancestors, less what's above it.
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedLayer {
    pub layer: NativeLayer,
    pub pieces: Vec<Rect>,
}

/// Whether native layers can be shown: on this platform (macOS: through
/// Core Animation's private `CALayerHost`, if it's there), in a window
/// that's seen (not a headless snapshot, which has only what we draw).
/// Where they can't, producers send frames instead.
pub fn supported() -> bool {
    !crate::host::headless() && crate::platform::native_layers_supported()
}

fn empty(r: &Rect) -> bool {
    r.w <= 0.0 || r.h <= 0.0
}

/// `r` less `hole`: up to four rects (above, below, left, right).
pub fn subtract(r: Rect, hole: Rect) -> Vec<Rect> {
    let i = r.intersect(&hole);
    if empty(&i) {
        return vec![r];
    }
    let (r1, i1) = (r.y + r.h, i.y + i.h);
    let out = [
        Rect::new(r.x, r.y, r.w, i.y - r.y),
        Rect::new(r.x, i1, r.w, r1 - i1),
        Rect::new(r.x, i.y, i.x - r.x, i.h),
        Rect::new(i.x + i.w, i.y, r.x + r.w - (i.x + i.w), i.h),
    ];
    out.into_iter().filter(|p| !empty(p)).collect()
}

/// What shows of `visible` with `holes` above it.
pub fn pieces(visible: Rect, holes: &[Rect]) -> Vec<Rect> {
    let mut out = if empty(&visible) {
        Vec::new()
    } else {
        vec![visible]
    };
    for h in holes {
        out = out.into_iter().flat_map(|p| subtract(p, *h)).collect();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holes_are_cut_out() {
        let r = Rect::new(0.0, 0.0, 100.0, 100.0);
        // Nothing above: all of it.
        assert_eq!(pieces(r, &[]), vec![r]);
        // A popup over its middle: four pieces around it, the same area.
        let p = pieces(r, &[Rect::new(20.0, 30.0, 10.0, 10.0)]);
        assert_eq!(p.len(), 4);
        let area: f32 = p.iter().map(|p| p.w * p.h).sum();
        assert_eq!(area, 100.0 * 100.0 - 100.0);
        // Over a corner and past it: two.
        let p = pieces(r, &[Rect::new(80.0, -10.0, 50.0, 30.0)]);
        assert_eq!(
            p,
            vec![
                Rect::new(0.0, 20.0, 100.0, 80.0),
                Rect::new(0.0, 0.0, 80.0, 20.0)
            ]
        );
        // Covered: nothing.
        assert!(pieces(r, &[Rect::new(-1.0, -1.0, 200.0, 200.0)]).is_empty());
        // Elsewhere: untouched.
        assert_eq!(pieces(r, &[Rect::new(200.0, 0.0, 5.0, 5.0)]), vec![r]);
    }
}
