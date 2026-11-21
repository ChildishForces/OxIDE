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
