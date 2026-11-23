//! macOS: CAMetalLayer settings for artifact-free live resize
//! (DECISIONS.md D-048).
//!
//! During a live resize AppKit resizes the window immediately, but our next
//! frame only arrives later. In between, Core Animation shows the *old*
//! drawable stretched to the new size, so content appears to shrink or
//! grow for a frame. Two fixes, as Zed/GPUI do:
//! - contents gravity top-left: a stale drawable is shown at its real size,
//!   pinned to the top-left, never scaled;
//! - while resizing, `presentsWithTransaction`: the frame we render inside
//!   the resize event is presented in the same Core Animation transaction
//!   as the window's new size, so they appear together.

use objc2_quartz_core::kCAGravityTopLeft;

/// The window's title bar (D-111): transparent and over the content (set
/// through winit), with an empty toolbar in the compact unified style,
/// which insets the traffic lights further than a plain title bar. Returns
/// the title bar's height (logical px), for the app to keep clear.
pub fn configure_window(window: &winit::window::Window) -> f32 {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSView;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Some(mtm) = MainThreadMarker::new() else {
        return 0.0;
    };
    let Ok(handle) = window.window_handle() else {
        return 0.0;
    };
    let RawWindowHandle::AppKit(h) = handle.as_raw() else {
        return 0.0;
    };
    // SAFETY: winit's NSView for this window, alive while the window is.
    let view: &NSView = unsafe { h.ns_view.cast().as_ref() };
    let Some(ns_window) = view.window() else {
        return 0.0;
    };
    title_bar(mtm, &ns_window, false)
}

/// The title bar for IntelliJ's header (D-188): a unified compact
/// toolbar's (40 px) by default; in compact mode none, so the plain title
/// bar (under its 32 px). Returns its height.
fn title_bar(
    mtm: objc2::MainThreadMarker,
    ns_window: &objc2_app_kit::NSWindow,
    compact: bool,
) -> f32 {
    use objc2_app_kit::{NSToolbar, NSWindowToolbarStyle};
    if compact {
        ns_window.setToolbar(None);
    } else {
        let toolbar = NSToolbar::new(mtm);
        ns_window.setToolbar(Some(&toolbar));
        ns_window.setToolbarStyle(NSWindowToolbarStyle::UnifiedCompact);
    }
    // The title bar is what the content's layout rect leaves out at the top.
    let frame = ns_window.frame();
    let layout = ns_window.contentLayoutRect();
    (frame.size.height - layout.size.height).max(0.0) as f32
}

/// Remake the title bar for the density; returns its height.
pub fn set_title_bar(window: &winit::window::Window, compact: bool) -> f32 {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSView;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Some(mtm) = MainThreadMarker::new() else {
        return 0.0;
    };
    let Ok(handle) = window.window_handle() else {
        return 0.0;
    };
    let RawWindowHandle::AppKit(h) = handle.as_raw() else {
        return 0.0;
    };
    // SAFETY: winit's NSView for this window, alive while the window is.
    let view: &NSView = unsafe { h.ns_view.cast().as_ref() };
    let Some(ns_window) = view.window() else {
        return 0.0;
    };
    title_bar(mtm, &ns_window, compact)
}

fn with_layer(surface: &wgpu::Surface<'_>, f: impl FnOnce(&objc2_quartz_core::CAMetalLayer)) {
    // SAFETY: we only touch layer properties, never resources wgpu owns.
    let Some(hal) = (unsafe { surface.as_hal::<wgpu::hal::api::Metal>() }) else {
        return;
    };
    let layer = hal.render_layer().lock();
    f(&layer);
}

/// One-time layer setup after the surface is created.
pub fn configure_layer(surface: &wgpu::Surface<'_>) {
    with_layer(surface, |layer| {
        // SAFETY: a valid static CoreAnimation string constant.
        layer.setContentsGravity(unsafe { kCAGravityTopLeft });
    });
}

/// Synchronize presents with Core Animation transactions (on during live
/// resize; off otherwise, since it adds latency).
pub fn set_presents_with_transaction(surface: &wgpu::Surface<'_>, on: bool) {
    with_layer(surface, |layer| layer.setPresentsWithTransaction(on));
}
