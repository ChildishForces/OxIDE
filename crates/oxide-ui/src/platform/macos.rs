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

/// The window's title bar (D-111, D-190): transparent and over the content
/// (set through winit), as tall as IntelliJ's header, its traffic lights
/// laid out as the JetBrains Runtime does. Returns its height (logical
/// px), for the app to keep clear.
pub fn configure_window(window: &winit::window::Window) -> f32 {
    set_title_bar(window, crate::theme::metrics().header)
}

type Constraints = Vec<objc2::rc::Retained<objc2_app_kit::NSLayoutConstraint>>;

thread_local! {
    /// The constraints laying out each window's title bar now (replaced on
    /// a change), by its `NSWindow` (D-324: a titled Settings window beside
    /// the main one).
    static CONSTRAINTS: std::cell::RefCell<std::collections::HashMap<usize, Constraints>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

fn window_key(w: &objc2_app_kit::NSWindow) -> usize {
    w as *const objc2_app_kit::NSWindow as usize
}

/// Drop a closing window's title bar constraints (D-324).
pub fn forget_title_bar(window: &winit::window::Window) {
    if let Some(w) = ns_window(window) {
        CONSTRAINTS.with(|c| c.borrow_mut().remove(&window_key(&w)));
    }
}

/// Lay out the title bar as the JetBrains Runtime's custom title bar
/// (`AWTWindow.m`, `setUpCustomTitleBar`; D-190): no toolbar; the title
/// bar's container pinned to the window's top, `height` tall; each traffic
/// light centred vertically in it, the first `height / 2` from the left and
/// each next one 20 px on (macOS's toolbar layout spaces them wider).
/// `height` 0 restores AppKit's own layout (full screen). Returns the
/// title bar's height.
fn title_bar(ns_window: &objc2_app_kit::NSWindow, height: f64) -> f32 {
    use objc2_app_kit::{NSLayoutConstraint, NSWindowButton};
    use objc2_foundation::NSArray;
    ns_window.setToolbar(None);
    let key = window_key(ns_window);
    CONSTRAINTS.with(|c| {
        if let Some(old) = c.borrow_mut().remove(&key)
            && !old.is_empty()
        {
            NSLayoutConstraint::deactivateConstraints(&NSArray::from_retained_slice(&old));
        }
    });
    let buttons = [
        NSWindowButton::CloseButton,
        NSWindowButton::MiniaturizeButton,
        NSWindowButton::ZoomButton,
    ]
    .map(|b| ns_window.standardWindowButton(b));
    let [Some(close), Some(mini), Some(zoom)] = buttons else {
        return 0.0;
    };
    let Some(titlebar) = (unsafe { close.superview() }) else {
        return 0.0;
    };
    let Some(container) = (unsafe { titlebar.superview() }) else {
        return 0.0;
    };
    let Some(theme_frame) = (unsafe { container.superview() }) else {
        return 0.0;
    };
    if height <= 0.0 {
        // AppKit's layout again, as JBR's `resetCustomTitleBar` does: our
        // constraints went above, and the views take their frames from
        // AppKit again. Left without either, the bar had no layout in
        // full screen: no traffic lights when it slid down, and the
        // content kept clear of a bar ~265 px tall (D-284). In full screen
        // macOS hides the bar and slides it over the content, so there's
        // nothing to keep clear.
        for v in [&*container, &*titlebar] {
            v.setTranslatesAutoresizingMaskIntoConstraints(true);
        }
        for b in [&close, &mini, &zoom] {
            b.setTranslatesAutoresizingMaskIntoConstraints(true);
        }
        container.setNeedsLayout(true);
        return 0.0;
    }
    let mut all: Vec<objc2::rc::Retained<NSLayoutConstraint>> = Vec::new();
    container.setTranslatesAutoresizingMaskIntoConstraints(false);
    all.push(
        container
            .leftAnchor()
            .constraintEqualToAnchor(&theme_frame.leftAnchor()),
    );
    all.push(
        container
            .widthAnchor()
            .constraintEqualToAnchor(&theme_frame.widthAnchor()),
    );
    all.push(
        container
            .topAnchor()
            .constraintEqualToAnchor(&theme_frame.topAnchor()),
    );
    all.push(container.heightAnchor().constraintEqualToConstant(height));
    titlebar.setTranslatesAutoresizingMaskIntoConstraints(false);
    all.push(
        titlebar
            .leftAnchor()
            .constraintEqualToAnchor(&container.leftAnchor()),
    );
    all.push(
        titlebar
            .rightAnchor()
            .constraintEqualToAnchor(&container.rightAnchor()),
    );
    all.push(
        titlebar
            .topAnchor()
            .constraintEqualToAnchor(&container.topAnchor()),
    );
    all.push(
        titlebar
            .bottomAnchor()
            .constraintEqualToAnchor(&container.bottomAnchor()),
    );
    // JBR's spacing; it shrinks the buttons below a 28 px bar (not ours).
    const PITCH: f64 = 20.0;
    for (i, button) in [close, mini, zoom].iter().enumerate() {
        button.setTranslatesAutoresizingMaskIntoConstraints(false);
        all.push(
            button
                .widthAnchor()
                .constraintLessThanOrEqualToAnchor_multiplier(&container.heightAnchor(), 0.5),
        );
        // Round icons: macOS adds 2 px to their frames' height.
        all.push(
            button
                .heightAnchor()
                .constraintEqualToAnchor_multiplier_constant(
                    &button.widthAnchor(),
                    14.0 / 12.0,
                    -2.0,
                ),
        );
        all.push(
            button
                .centerYAnchor()
                .constraintEqualToAnchor(&container.centerYAnchor()),
        );
        all.push(button.centerXAnchor().constraintEqualToAnchor_constant(
            &container.leftAnchor(),
            height / 2.0 + i as f64 * PITCH,
        ));
    }
    NSLayoutConstraint::activateConstraints(&NSArray::from_retained_slice(&all));
    CONSTRAINTS.with(|c| c.borrow_mut().insert(key, all));
    height as f32
}

/// The `NSWindow` behind a winit window.
fn ns_window(
    window: &winit::window::Window,
) -> Option<objc2::rc::Retained<objc2_app_kit::NSWindow>> {
    use objc2_app_kit::NSView;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = window.window_handle().ok()?;
    let RawWindowHandle::AppKit(h) = handle.as_raw() else {
        return None;
    };
    // SAFETY: winit's NSView for this window, alive while the window is.
    let view: &NSView = unsafe { h.ns_view.cast().as_ref() };
    view.window()
}

/// Where the mouse is in `window`'s content (logical px from its top
/// left), asked of AppKit: a file dragged in from the Finder moves no
/// cursor events, so the last `CursorMoved` is stale when it drops
/// (D-277).
pub fn mouse_in_window(window: &winit::window::Window) -> Option<(f32, f32)> {
    let w = ns_window(window)?;
    let p = w.mouseLocationOutsideOfEventStream();
    let h = w.contentView()?.frame().size.height;
    Some((p.x as f32, (h - p.y) as f32))
}

/// Let the user pick files to attach, in a sheet on `window` (D-285).
/// It returns at once; `done` gets the chosen paths (none if cancelled)
/// from AppKit's completion handler, on the main thread, outside winit's
/// event handler. A modal run loop (`runModal`) would re-enter that
/// handler, which winit doesn't allow.
/// `types`: the file extensions it may choose (none: any).
pub fn choose_files(
    window: &winit::window::Window,
    prompt: &str,
    types: &[&str],
    done: impl FnOnce(Vec<std::path::PathBuf>) + 'static,
) {
    use objc2_app_kit::NSOpenPanel;
    use objc2_foundation::{MainThreadMarker, NSString};
    let (Some(w), Some(mtm)) = (ns_window(window), MainThreadMarker::new()) else {
        done(Vec::new());
        return;
    };
    let panel = NSOpenPanel::openPanel(mtm);
    panel.setCanChooseFiles(true);
    panel.setCanChooseDirectories(false);
    panel.setAllowsMultipleSelection(true);
    panel.setPrompt(Some(&NSString::from_str(prompt)));
    if !types.is_empty() {
        let types: Vec<_> = types.iter().map(|t| NSString::from_str(t)).collect();
        // Extensions rather than UTTypes: no UniformTypeIdentifiers binding
        // for one filter (D-287).
        #[allow(deprecated)]
        panel.setAllowedFileTypes(Some(&objc2_foundation::NSArray::from_retained_slice(
            &types,
        )));
    }
    let done = std::cell::RefCell::new(Some(done));
    let p = panel.clone();
    let handler = block2::RcBlock::new(move |response: isize| {
        // NSModalResponseOK
        let paths = if response == 1 {
            p.URLs()
                .iter()
                .filter_map(|u| u.path().map(|s| std::path::PathBuf::from(s.to_string())))
                .collect()
        } else {
            Vec::new()
        };
        if let Some(f) = done.borrow_mut().take() {
            f(paths);
        }
    });
    panel.beginSheetModalForWindow_completionHandler(&w, &handler);
}

/// The pasteboard's image as PNG data, if it holds one (a screenshot
/// copied with ⌃⇧⌘4; D-285).
pub fn clipboard_png() -> Option<Vec<u8>> {
    use objc2_app_kit::{NSPasteboard, NSPasteboardTypePNG};
    let pb = NSPasteboard::generalPasteboard();
    let data = pb.dataForType(unsafe { NSPasteboardTypePNG })?;
    Some(data.to_vec())
}

/// A secondary window (ADR 0013): no title bar buttons (it has no
/// system frame; it's closed by Escape or a click back in the IDE, and
/// dragged by its header).
pub fn configure_popup(window: &winit::window::Window) {
    use objc2_app_kit::NSWindowButton;
    let Some(w) = ns_window(window) else { return };
    for b in [
        NSWindowButton::CloseButton,
        NSWindowButton::MiniaturizeButton,
        NSWindowButton::ZoomButton,
    ] {
        if let Some(button) = w.standardWindowButton(b) {
            button.setHidden(true);
        }
    }
}

/// Work a borderless window's shadow out again from its pixels (their
/// alpha: rounded corners), after it drew at a new size (D-201).
pub fn invalidate_shadow(window: &winit::window::Window) {
    if let Some(w) = ns_window(window) {
        w.invalidateShadow();
    }
}

/// Put `window` just above `owner` (an owned window: above the IDE's, as
/// IntelliJ's popups are, without moving with it; ADR 0013).
pub fn order_above(window: &winit::window::Window, owner: &winit::window::Window) {
    use objc2_app_kit::NSWindowOrderingMode;
    let (Some(w), Some(o)) = (ns_window(window), ns_window(owner)) else {
        return;
    };
    w.orderWindow_relativeTo(NSWindowOrderingMode::Above, o.windowNumber());
}

/// Remake the title bar `height` tall (IntelliJ's header: it changes with
/// the density), or AppKit's own with 0 (full screen). Returns its height.
pub fn set_title_bar(window: &winit::window::Window, height: f32) -> f32 {
    use objc2_app_kit::NSView;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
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
    title_bar(&ns_window, height as f64)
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

/// The local time zone's offset from UTC now, in seconds.
/// Move `path` to the Trash (D-244), as Finder would.
pub(super) fn trash(path: &std::path::Path) -> bool {
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
    let fm = NSFileManager::defaultManager();
    fm.trashItemAtURL_resultingItemURL_error(&url, None).is_ok()
}

pub(super) fn utc_offset() -> i32 {
    objc2_foundation::NSTimeZone::localTimeZone().secondsFromGMT() as i32
}
