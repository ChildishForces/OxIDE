//! macOS: CAMetalLayer settings for artifact-free live resize
//! (D-048).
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

use objc2::runtime::NSObjectProtocol;
use objc2_app_kit::NSDraggingSource;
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
        CARETS.with(|c| c.borrow_mut().remove(&window_key(&w)));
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

// MARK: Dragging files out (D-1797977211)

thread_local! {
    /// Whether a drag of files begun here is under way.
    static OWN_DRAG: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

objc2::define_class!(
    /// Where a drag of files comes from: other apps may copy or link them,
    /// never move them out of the project.
    // SAFETY: NSObject has no subclassing requirements, and there's no Drop.
    #[unsafe(super(objc2::runtime::NSObject))]
    #[thread_kind = objc2::MainThreadOnly]
    #[name = "OxideFileDragSource"]
    struct FileDragSource;

    unsafe impl NSObjectProtocol for FileDragSource {}

    unsafe impl NSDraggingSource for FileDragSource {
        #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
        fn operations(
            &self,
            _session: &objc2_app_kit::NSDraggingSession,
            _context: objc2_app_kit::NSDraggingContext,
        ) -> objc2_app_kit::NSDragOperation {
            use objc2_app_kit::NSDragOperation;
            // Copy within OxIDE too: it's what winit's windows answer.
            NSDragOperation::Copy | NSDragOperation::Link
        }

        #[unsafe(method(draggingSession:endedAtPoint:operation:))]
        fn ended(
            &self,
            _session: &objc2_app_kit::NSDraggingSession,
            _at: objc2_foundation::NSPoint,
            _operation: objc2_app_kit::NSDragOperation,
        ) {
            OWN_DRAG.set(false);
        }
    }
);

/// Whether a press where the mouse is would reach `window` (or a popup of
/// its own), not another window in front of it or beside it.
pub fn pointer_over(window: &winit::window::Window) -> bool {
    use objc2_app_kit::{NSEvent, NSWindow};
    let (Some(w), Some(mtm)) = (ns_window(window), objc2_foundation::MainThreadMarker::new())
    else {
        return true;
    };
    let at =
        NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(NSEvent::mouseLocation(), 0, mtm);
    at == w.windowNumber()
        || w.childWindows()
            .is_some_and(|c| c.iter().any(|c| c.windowNumber() == at))
}

/// Whether the files dragged over a window are from a drag begun here.
pub fn own_file_drag() -> bool {
    OWN_DRAG.get()
}

/// Whether the mouse button is still down (a drag from another app sends
/// no mouse events).
pub fn file_drag_held() -> bool {
    objc2_app_kit::NSEvent::pressedMouseButtons() & 1 != 0
}

/// The system drags `files` on from where the mouse is, their icons under
/// it, to drop in any app. `false` if it can't (the button's up).
pub fn drag_files(window: &winit::window::Window, files: &[std::path::PathBuf]) -> bool {
    use objc2::runtime::ProtocolObject;
    use objc2::{AnyThread, MainThreadOnly, msg_send};
    use objc2_app_kit::{NSDraggingItem, NSEvent, NSEventType, NSWorkspace};
    use objc2_foundation::{
        MainThreadMarker, NSArray, NSPoint, NSProcessInfo, NSRect, NSSize, NSString, NSURL,
    };
    const ICON: f64 = 32.0;
    // Past this many the icons under the mouse are one pile anyway.
    const ICONS: usize = 10;
    let (Some(w), Some(mtm)) = (ns_window(window), MainThreadMarker::new()) else {
        return false;
    };
    let Some(view) = w.contentView() else {
        return false;
    };
    if files.is_empty() || !file_drag_held() {
        return false;
    }
    let at = w.convertPointFromScreen(NSEvent::mouseLocation());
    // Made, not `currentEvent`: that may be another kind, or another
    // window's (Chromium does the same).
    let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        NSEventType::LeftMouseDragged,
        at,
        NSEvent::modifierFlags_class(),
        NSProcessInfo::processInfo().systemUptime(),
        w.windowNumber(),
        None,
        0,
        1,
        1.0,
    );
    let Some(event) = event else {
        return false;
    };
    let p = view.convertPoint_fromView(at, None);
    let items: Vec<_> = files
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let path = NSString::from_str(&f.to_string_lossy());
            let url = NSURL::fileURLWithPath(&path);
            let item = NSDraggingItem::initWithPasteboardWriter(
                NSDraggingItem::alloc(),
                ProtocolObject::from_ref(&*url),
            );
            let off = 4.0 * i.min(ICONS) as f64;
            let frame = NSRect::new(
                NSPoint::new(p.x - ICON / 2.0 + off, p.y - ICON / 2.0 + off),
                NSSize::new(ICON, ICON),
            );
            let icon = (i < ICONS).then(|| {
                let icon = NSWorkspace::sharedWorkspace().iconForFile(&path);
                icon.setSize(NSSize::new(ICON, ICON));
                icon
            });
            // SAFETY: an `NSImage` is one of the contents it takes.
            unsafe { item.setDraggingFrame_contents(frame, icon.as_deref().map(|i| i.as_ref())) };
            item
        })
        .collect();
    let source = FileDragSource::alloc(mtm).set_ivars(());
    // SAFETY: `NSObject`'s `init`.
    let source: objc2::rc::Retained<FileDragSource> = unsafe { msg_send![super(source), init] };
    OWN_DRAG.set(true);
    // The session keeps its source until it ends.
    view.beginDraggingSessionWithItems_event_source(
        &NSArray::from_retained_slice(&items),
        &event,
        ProtocolObject::from_ref(&*source),
    );
    true
}

#[cfg(test)]
#[test]
fn dragged_file_urls_read_as_file_names() {
    // What winit's windows read a drop from: a drag's file URLs must come
    // back as names, or files dragged out and back in aren't taken.
    use objc2::runtime::ProtocolObject;
    use objc2_app_kit::{NSPasteboard, NSPasteboardWriting};
    use objc2_foundation::{NSArray, NSString, NSURL};
    let urls: Vec<_> = ["/private/tmp", "/private/etc"]
        .iter()
        .map(|p| {
            ProtocolObject::<dyn NSPasteboardWriting>::from_retained(NSURL::fileURLWithPath(
                &NSString::from_str(p),
            ))
        })
        .collect();
    let board = NSPasteboard::pasteboardWithUniqueName();
    assert!(board.writeObjects(&NSArray::from_retained_slice(&urls)));
    #[allow(deprecated)]
    // SAFETY: a static string AppKit defines.
    let kind = unsafe { objc2_app_kit::NSFilenamesPboardType };
    let names = board.propertyListForType(kind).expect("file names");
    let names = names.downcast::<NSArray>().expect("an array");
    assert_eq!(names.count(), 2);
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

/// Let the user pick a folder, in a sheet on `window` (File ▸ Open…,
/// D-375): `done` gets it, or `None` if cancelled (as `choose_files`).
pub fn choose_folder(
    window: &winit::window::Window,
    prompt: &str,
    done: impl FnOnce(Option<std::path::PathBuf>) + 'static,
) {
    use objc2_app_kit::NSOpenPanel;
    use objc2_foundation::{MainThreadMarker, NSString};
    let (Some(w), Some(mtm)) = (ns_window(window), MainThreadMarker::new()) else {
        done(None);
        return;
    };
    let panel = NSOpenPanel::openPanel(mtm);
    panel.setCanChooseFiles(false);
    panel.setCanChooseDirectories(true);
    panel.setCanCreateDirectories(true);
    panel.setAllowsMultipleSelection(false);
    panel.setPrompt(Some(&NSString::from_str(prompt)));
    let done = std::cell::RefCell::new(Some(done));
    let p = panel.clone();
    let handler = block2::RcBlock::new(move |response: isize| {
        let path = (response == 1)
            .then(|| p.URL())
            .flatten()
            .and_then(|u| u.path())
            .map(|s| std::path::PathBuf::from(s.to_string()));
        if let Some(f) = done.borrow_mut().take() {
            f(path);
        }
    });
    panel.beginSheetModalForWindow_completionHandler(&w, &handler);
}

/// Let the user pick where to save a file (D-667: Create Patch), in a
/// sheet on `window`, `name` suggested: `done` gets the path, or `None`
/// if cancelled (as `choose_files`).
pub fn choose_save_file(
    window: &winit::window::Window,
    prompt: &str,
    name: &str,
    done: impl FnOnce(Option<std::path::PathBuf>) + 'static,
) {
    use objc2_app_kit::NSSavePanel;
    use objc2_foundation::{MainThreadMarker, NSString};
    let (Some(w), Some(mtm)) = (ns_window(window), MainThreadMarker::new()) else {
        done(None);
        return;
    };
    let panel = NSSavePanel::savePanel(mtm);
    panel.setCanCreateDirectories(true);
    panel.setPrompt(Some(&NSString::from_str(prompt)));
    panel.setNameFieldStringValue(&NSString::from_str(name));
    let done = std::cell::RefCell::new(Some(done));
    let p = panel.clone();
    let handler = block2::RcBlock::new(move |response: isize| {
        let path = (response == 1)
            .then(|| p.URL())
            .flatten()
            .and_then(|u| u.path())
            .map(|s| std::path::PathBuf::from(s.to_string()));
        if let Some(f) = done.borrow_mut().take() {
            f(path);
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

/// Show `icon` now, whichever of the app's windows the mouse is over
/// (D-1798054933). A window's own cursor (winit's, a cursor rect) shows
/// only while it's key, which an overlay's window never is. Not while
/// another app is active: the cursor is its then. Icons AppKit has no
/// public cursor for are left to the window's.
pub fn show_cursor(icon: winit::window::CursorIcon) {
    use objc2_app_kit::{NSApplication, NSCursor};
    use winit::window::CursorIcon as C;
    let Some(mtm) = objc2_foundation::MainThreadMarker::new() else {
        return;
    };
    if !NSApplication::sharedApplication(mtm).isActive() {
        return;
    }
    #[allow(deprecated)]
    let cursor = match icon {
        C::Default => NSCursor::arrowCursor(),
        C::Pointer => NSCursor::pointingHandCursor(),
        C::Text => NSCursor::IBeamCursor(),
        C::Grab => NSCursor::openHandCursor(),
        C::Grabbing => NSCursor::closedHandCursor(),
        C::EwResize | C::ColResize => NSCursor::resizeLeftRightCursor(),
        C::NsResize | C::RowResize => NSCursor::resizeUpDownCursor(),
        _ => return,
    };
    cursor.set();
}

/// Overlay windows (their `NSWindow`s' addresses): never key or main.
static OVERLAY_WINDOWS: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(Vec::new());

/// A popup overlay's own window (D-427): it never becomes key or main, so
/// the IDE's window keeps the keys, its input method and its active look;
/// it's a child of `owner` (above it, moving with it, hidden with it); and
/// a tracking area sends it mouse moves though it isn't key (AppKit sends
/// those to the key window only), for hovering in a menu.
///
/// winit's window class answers yes to `canBecomeKeyWindow` and
/// `canBecomeMainWindow` for every window. Swapping an overlay's class for
/// a subclass trips AppKit's per-class property cache (an assertion in
/// `NSDP_getComputedPropertyValue`), so instead the class's two answers
/// are replaced, once, by ones that say no for the windows listed here
/// and yes (winit's answer) for the rest.
pub fn configure_overlay(
    window: &winit::window::Window,
    owner: &winit::window::Window,
    child: bool,
) {
    use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
    use objc2::sel;
    use objc2_app_kit::{NSTrackingArea, NSTrackingAreaOptions, NSWindowOrderingMode};
    use objc2_foundation::{MainThreadMarker, NSRect};
    let (Some(w), Some(o)) = (ns_window(window), ns_window(owner)) else {
        return;
    };
    extern "C-unwind" fn not_overlay(this: *const AnyObject, _sel: Sel) -> Bool {
        let overlays = OVERLAY_WINDOWS.lock().unwrap_or_else(|e| e.into_inner());
        Bool::new(!overlays.contains(&(this as usize)))
    }
    static SWAPPED: std::sync::Once = std::sync::Once::new();
    let class: &AnyClass = w.class();
    SWAPPED.call_once(|| {
        for name in [sel!(canBecomeKeyWindow), sel!(canBecomeMainWindow)] {
            if let Some(m) = class.instance_method(name) {
                // SAFETY: the same `-(BOOL)name` signature as winit's
                // methods, and as safe (it reads a locked list).
                unsafe {
                    let imp: Imp = std::mem::transmute(
                        not_overlay as extern "C-unwind" fn(*const AnyObject, Sel) -> Bool,
                    );
                    m.set_implementation(imp);
                }
            }
        }
    });
    let ptr = objc2::rc::Retained::as_ptr(&w) as usize;
    OVERLAY_WINDOWS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(ptr);
    if child {
        // SAFETY: both are live windows on the main thread.
        unsafe { o.addChildWindow_ordered(&w, NSWindowOrderingMode::Above) };
    } else {
        // Detached (D-917): above the IDE's window for now, then on its
        // own.
        w.orderWindow_relativeTo(NSWindowOrderingMode::Above, o.windowNumber());
    }
    if let (Some(view), Some(mtm)) = (w.contentView(), MainThreadMarker::new()) {
        let options = NSTrackingAreaOptions::MouseMoved
            | NSTrackingAreaOptions::ActiveInActiveApp
            | NSTrackingAreaOptions::InVisibleRect;
        // SAFETY: the view owns (and outlives) its tracking area.
        let area = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                mtm.alloc(),
                NSRect::ZERO,
                options,
                Some(&view),
                None,
            )
        };
        view.addTrackingArea(&area);
    }
}

/// The visible area of the screen `window` is on (less the menu bar and
/// Dock), in its content's logical px (top left 0, 0; y down), for
/// overlays in windows of their own to keep within (D-427).
pub fn screen_around(window: &winit::window::Window) -> Option<oxide_render::Rect> {
    let w = ns_window(window)?;
    let screen = w.screen()?;
    let vf = screen.visibleFrame();
    let content = w.contentRectForFrameRect(w.frame());
    // Cocoa's global coordinates grow upward from the bottom left.
    Some(oxide_render::Rect::new(
        (vf.origin.x - content.origin.x) as f32,
        ((content.origin.y + content.size.height) - (vf.origin.y + vf.size.height)) as f32,
        vf.size.width as f32,
        vf.size.height as f32,
    ))
}

/// An overlay's window is closing (D-427): off the list (its address may
/// be a new window's next).
pub fn forget_overlay(window: &winit::window::Window) {
    if let Some(w) = ns_window(window) {
        let ptr = objc2::rc::Retained::as_ptr(&w) as usize;
        OVERLAY_WINDOWS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|&p| p != ptr);
    }
}

/// Work a borderless window's shadow out again from its pixels (their
/// alpha: rounded corners), after it drew at a new size (D-201).
pub fn invalidate_shadow(window: &winit::window::Window) {
    if let Some(w) = ns_window(window) {
        w.invalidateShadow();
    }
}

/// Fade a whole window, its system shadow too (a menu in a window of its
/// own appearing, D-1139). Whether it could.
pub fn set_window_alpha(window: &winit::window::Window, alpha: f32) -> bool {
    let Some(w) = ns_window(window) else {
        return false;
    };
    w.setAlphaValue(f64::from(alpha.clamp(0.0, 1.0)));
    true
}

/// Borderless windows' corner radii in pt, by their `NSWindow`s'
/// addresses, for `_cornerMask` (D-443).
static CORNER_RADII: std::sync::Mutex<Vec<(usize, f64)>> = std::sync::Mutex::new(Vec::new());

/// What `_cornerMask` answered before ours (inherited from `NSWindow`),
/// for windows without a radius.
static CORNER_MASK_BEFORE: std::sync::OnceLock<Option<usize>> = std::sync::OnceLock::new();

thread_local! {
    /// The mask images made so far, by radius in 1/100 pt.
    static CORNER_MASKS: std::cell::RefCell<Vec<(u32, objc2::rc::Retained<objc2_app_kit::NSImage>)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// A stretchable rounded rectangle `radius` round its corners.
fn corner_mask_image(radius: f64) -> objc2::rc::Retained<objc2_app_kit::NSImage> {
    use objc2::runtime::Bool;
    use objc2_app_kit::{NSBezierPath, NSColor, NSImage, NSImageResizingMode};
    use objc2_foundation::{NSEdgeInsets, NSRect, NSSize};
    let side = radius * 2.0 + 1.0;
    let draw = block2::RcBlock::new(move |rect: NSRect| -> Bool {
        NSColor::blackColor().set();
        NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect, radius, radius).fill();
        Bool::YES
    });
    let image =
        NSImage::imageWithSize_flipped_drawingHandler(NSSize::new(side, side), false, &draw);
    image.setCapInsets(NSEdgeInsets {
        top: radius,
        left: radius,
        bottom: radius,
        right: radius,
    });
    // Stretch (1): the middle pixel row and column fill the edges.
    image.setResizingMode(NSImageResizingMode(1));
    image
}

/// Give a borderless window the shape of its drawn corners (D-443), or
/// AppKit's own with `None`. macOS draws such a window's dark outline and
/// shadow from its pixels' alpha cut at a threshold, so rounded corners
/// came out stair-stepped; a corner mask (`-[NSWindow _cornerMask]`, which
/// AppKit asks its windows for, as Chromium's frameless windows answer it)
/// gives the window server a smooth shape instead.
///
/// winit's window class doesn't answer `_cornerMask` itself, so ours is
/// added to it, once: the mask for windows listed here, `NSWindow`'s
/// answer for the rest.
pub fn set_corner_radius(window: &winit::window::Window, radius: Option<f32>) {
    use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
    use objc2::{msg_send, sel};
    use objc2_foundation::NSObjectProtocol;
    let Some(w) = ns_window(window) else { return };
    extern "C-unwind" fn corner_mask(this: *mut AnyObject, sel: Sel) -> *mut AnyObject {
        let radius = CORNER_RADII
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|(p, _)| *p == this as usize)
            .map(|&(_, r)| r);
        let Some(radius) = radius else {
            return match CORNER_MASK_BEFORE.get().copied().flatten() {
                Some(before) => {
                    // SAFETY: `NSWindow`'s `-(NSImage *)_cornerMask`, this
                    // method's own signature.
                    let before: extern "C-unwind" fn(*mut AnyObject, Sel) -> *mut AnyObject =
                        unsafe { std::mem::transmute(before) };
                    before(this, sel)
                }
                None => std::ptr::null_mut(),
            };
        };
        let key = (radius * 100.0).round() as u32;
        CORNER_MASKS.with_borrow_mut(|masks| {
            let image = match masks.iter().find(|(k, _)| *k == key) {
                Some((_, image)) => image.clone(),
                None => {
                    let image = corner_mask_image(radius);
                    masks.push((key, image.clone()));
                    image
                }
            };
            // +0, as a getter's: the cache keeps it alive.
            objc2::rc::Retained::as_ptr(&image) as *mut AnyObject
        })
    }
    let class: &AnyClass = w.class();
    CORNER_MASK_BEFORE.get_or_init(|| {
        let name = sel!(_cornerMask);
        let before = class
            .instance_method(name)
            .map(|m| m.implementation() as usize);
        // SAFETY: an `-(NSImage *)_cornerMask` method ("@@:") on the class
        // winit made, which doesn't define it (it would fail otherwise,
        // leaving AppKit's).
        unsafe {
            let imp: Imp = std::mem::transmute(
                corner_mask as extern "C-unwind" fn(*mut AnyObject, Sel) -> *mut AnyObject,
            );
            objc2::ffi::class_addMethod(
                class as *const AnyClass as *mut AnyClass,
                name,
                imp,
                c"@@:".as_ptr(),
            );
        }
        before
    });
    let ptr = objc2::rc::Retained::as_ptr(&w) as usize;
    {
        let mut radii = CORNER_RADII.lock().unwrap_or_else(|e| e.into_inner());
        radii.retain(|&(p, _)| p != ptr);
        if let Some(r) = radius {
            radii.push((ptr, r as f64));
        }
    }
    // Tell AppKit the shape changed, then work the shadow out again.
    let changed = sel!(_cornerMaskChanged);
    if w.respondsToSelector(changed) {
        // SAFETY: AppKit's `-(void)_cornerMaskChanged`, no arguments.
        let _: () = unsafe { msg_send![&*w, _cornerMaskChanged] };
    }
    w.invalidateShadow();
}

/// A borderless window is closing: its radius off the list (its address
/// may be a new window's next).
pub fn forget_corner_radius(window: &winit::window::Window) {
    if let Some(w) = ns_window(window) {
        let ptr = objc2::rc::Retained::as_ptr(&w) as usize;
        CORNER_RADII
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|&(p, _)| p != ptr);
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
    // Our title bar drags the window only from its empty space (D-560),
    // as the JetBrains Runtime's custom one: AppKit would start a drag from
    // a press anywhere in it, on a dropdown too. A press nothing takes
    // starts it instead (`KitWindow`, `drag_window`).
    ns_window.setMovable(height <= 0.0);
    // That wasn't enough for buttons (D-569): AppKit asks the view under a
    // press whether it can move the window (`mouseDownCanMoveWindow`, yes
    // for a view that isn't opaque, as winit's) and lets the window server
    // start the drag before the press reaches us. Dropdowns escaped only
    // because their list opened at once. winit's view class doesn't answer
    // it, so ours is added, once: no, for every view of that class (every
    // window's drag is `drag_window`, from a press nothing took).
    static NO_MOVE: std::sync::Once = std::sync::Once::new();
    NO_MOVE.call_once(|| {
        use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
        extern "C-unwind" fn no(_this: *const AnyObject, _sel: Sel) -> Bool {
            Bool::NO
        }
        let class: &AnyClass = view.class();
        #[cfg(target_arch = "aarch64")]
        let types = c"B@:";
        #[cfg(not(target_arch = "aarch64"))]
        let types = c"c@:";
        // SAFETY: a `-(BOOL)mouseDownCanMoveWindow` method on the class
        // winit made, which doesn't define it (if it did, this fails and
        // leaves winit's); BOOL's encoding per architecture.
        unsafe {
            let imp: Imp =
                std::mem::transmute(no as extern "C-unwind" fn(*const AnyObject, Sel) -> Bool);
            let added = objc2::ffi::class_addMethod(
                class as *const AnyClass as *mut AnyClass,
                objc2::sel!(mouseDownCanMoveWindow),
                imp,
                types.as_ptr(),
            );
            if !added.as_bool() {
                eprintln!("oxide: the view already answers mouseDownCanMoveWindow");
            }
        }
    });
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

// MARK: Native layers (D-347)

/// Whether native layers can be shown: Core Animation's `CALayerHost`
/// (private, as Xcode's previews use) is there.
pub fn native_layers_supported() -> bool {
    objc2::runtime::AnyClass::get(c"CALayerHost").is_some()
}

/// One piece of a native layer on screen: a clipping layer, and in it a
/// `CALayerHost` showing the other process's layer.
struct Piece {
    clip: objc2::rc::Retained<objc2_quartz_core::CALayer>,
    host: objc2::rc::Retained<objc2_quartz_core::CALayer>,
    id: u32,
}

struct NativeLayers {
    /// Over the window's own drawing (the view's last sublayer).
    container: objc2::rc::Retained<objc2_quartz_core::CALayer>,
    pieces: Vec<Piece>,
}

thread_local! {
    /// Each window's native layers, by its `NSWindow`.
    static NATIVE: std::cell::RefCell<std::collections::HashMap<usize, NativeLayers>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// Show `layers` over `window`'s content, as placed (window px), and no
/// others. Called after a frame is laid out; the change lands with Core
/// Animation's next commit, without animating.
pub fn sync_native_layers(window: &winit::window::Window, layers: &[crate::kit::PlacedLayer]) {
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::AnyClass;
    use objc2_app_kit::NSView;
    use objc2_core_foundation::{CGAffineTransform, CGPoint, CGRect, CGSize};
    use objc2_quartz_core::{CALayer, CATransaction};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let Some(host_class) = AnyClass::get(c"CALayerHost") else {
        return;
    };
    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::AppKit(h) = handle.as_raw() else {
        return;
    };
    // SAFETY: winit's NSView for this window, alive while the window is.
    let view: &NSView = unsafe { h.ns_view.cast().as_ref() };
    let Some(ns_window) = view.window() else {
        return;
    };
    let key = window_key(&ns_window);
    // SAFETY: `-[NSView layer]`, the view's backing layer (wgpu made it
    // layer-backed).
    let root: Option<Retained<CALayer>> = unsafe { msg_send![view, layer] };
    let Some(root) = root else { return };
    let rect = |x: f32, y: f32, w: f32, h: f32| {
        CGRect::new(
            CGPoint::new(x as f64, y as f64),
            CGSize::new(w as f64, h as f64),
        )
    };

    CATransaction::begin();
    CATransaction::setDisableActions(true);
    NATIVE.with(|n| {
        let mut all = n.borrow_mut();
        if layers.is_empty() {
            if let Some(old) = all.remove(&key) {
                old.container.removeFromSuperlayer();
            }
            return;
        }
        let state = all.entry(key).or_insert_with(|| {
            let container = CALayer::new();
            root.addSublayer(&container);
            NativeLayers {
                container,
                pieces: Vec::new(),
            }
        });
        // Kept on top, the size of the view.
        let b = root.bounds();
        state.container.setFrame(b);
        let height = b.size.height as f32;
        let flipped = state.container.contentsAreFlipped();
        // The layers' rects are in UI units: the OS's points are those
        // times the IDE's zoom (D-591, D-1043; zoomed out, a preview was
        // placed and sized as at 100%: too big, off to the right and down;
        // zoomed in, too small, up and to the left).
        let os = crate::zoom::rect_to_os;
        // Top-left window points → the container's own coordinates.
        let place = |r: oxide_render::Rect| {
            if flipped {
                rect(r.x, r.y, r.w, r.h)
            } else {
                rect(r.x, height - r.y - r.h, r.w, r.h)
            }
        };
        let wanted: Vec<(&crate::kit::PlacedLayer, oxide_render::Rect)> = layers
            .iter()
            .flat_map(|l| l.pieces.iter().map(move |p| (l, *p)))
            .collect();
        // As many pieces as wanted, reusing those there (same layer first).
        while state.pieces.len() > wanted.len() {
            if let Some(p) = state.pieces.pop() {
                p.clip.removeFromSuperlayer();
            }
        }
        while state.pieces.len() < wanted.len() {
            let clip = CALayer::new();
            clip.setMasksToBounds(true);
            // SAFETY: `CALayerHost` is a `CALayer` subclass; `new` gives a
            // +1 instance.
            let host: Retained<CALayer> = unsafe { msg_send![host_class, new] };
            host.setAnchorPoint(CGPoint::new(0.0, 0.0));
            // A device's rounded screen (D-393) is a continuous curve.
            // SAFETY: a constant Core Animation defines.
            host.setCornerCurve(unsafe { objc2_quartz_core::kCACornerCurveContinuous });
            clip.addSublayer(&host);
            state.container.addSublayer(&clip);
            state.pieces.push(Piece { clip, host, id: 0 });
        }
        for (piece, (placed, visible)) in state.pieces.iter_mut().zip(&wanted) {
            let mut l = placed.layer;
            l.rect = os(l.rect);
            let visible = &os(*visible);
            if piece.id != l.id {
                piece.id = l.id;
                // SAFETY: `-[CALayerHost setContextId:]` takes a uint32.
                let _: () = unsafe { msg_send![&*piece.host, setContextId: l.id] };
            }
            piece.clip.setFrame(place(*visible));
            piece.clip.setOpacity(l.opacity);
            // The content at its own size, scaled to its rect, placed
            // relative to this piece.
            let zoom = if l.size.0 > 0.0 {
                l.rect.w / l.size.0
            } else {
                1.0
            };
            piece.host.setBounds(rect(0.0, 0.0, l.size.0, l.size.1));
            // Rounded in its own points; the zoom scales it with it.
            piece.host.setCornerRadius(l.corner_radius as f64);
            piece.host.setMasksToBounds(l.corner_radius > 0.0);
            let (dx, dy) = (l.rect.x - visible.x, l.rect.y - visible.y);
            let y = if flipped {
                dy
            } else {
                visible.h - dy - l.rect.h
            };
            piece.host.setPosition(CGPoint::new(dx as f64, y as f64));
            piece.host.setAffineTransform(CGAffineTransform {
                a: zoom as f64,
                b: 0.0,
                c: 0.0,
                d: zoom as f64,
                tx: 0.0,
                ty: 0.0,
            });
        }
    });
    CATransaction::commit();
}

// MARK: The caret at rest (ADR 0030)

pub fn native_caret_supported() -> bool {
    true
}

thread_local! {
    /// Each window's caret layers, by its `NSWindow`.
    static CARETS: std::cell::RefCell<
        std::collections::HashMap<usize, Vec<objc2::rc::Retained<objc2_quartz_core::CALayer>>>,
    > = std::cell::RefCell::new(std::collections::HashMap::new());
}

/// Show `caret` over `window`'s content (its place in window px), hidden
/// in its off phase, or none. No frame of ours: Core Animation moves its
/// own layers.
pub fn sync_caret(window: &winit::window::Window, caret: Option<&crate::kit::caret::NativeCaret>) {
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2_app_kit::{NSColor, NSView};
    use objc2_core_foundation::{CGPoint, CGRect, CGSize};
    use objc2_quartz_core::{CALayer, CATransaction};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::AppKit(h) = handle.as_raw() else {
        return;
    };
    // SAFETY: winit's NSView for this window, alive while the window is.
    let view: &NSView = unsafe { h.ns_view.cast().as_ref() };
    let Some(ns_window) = view.window() else {
        return;
    };
    // SAFETY: `-[NSView layer]`, the view's backing layer.
    let root: Option<Retained<CALayer>> = unsafe { msg_send![view, layer] };
    let Some(root) = root else { return };
    let key = window_key(&ns_window);

    let Some(caret) = caret else {
        // In the event loop's own transaction, not one that lands now: the
        // frame with our caret is presented in it too.
        CATransaction::setDisableActions(true);
        for l in CARETS
            .with(|c| c.borrow_mut().remove(&key))
            .unwrap_or_default()
        {
            l.removeFromSuperlayer();
        }
        return;
    };

    CATransaction::begin();
    CATransaction::setDisableActions(true);
    CARETS.with(|all| {
        let mut all = all.borrow_mut();
        let layers = all.entry(key).or_default();
        while layers.len() > caret.carets.len() {
            if let Some(l) = layers.pop() {
                l.removeFromSuperlayer();
            }
        }
        while layers.len() < caret.carets.len() {
            let l = CALayer::new();
            root.addSublayer(&l);
            layers.push(l);
        }
        let height = root.bounds().size.height;
        let flipped = root.contentsAreFlipped();
        // Our frames have no color space of their own, so they're shown in
        // the window's: the same numbers there give the same color.
        let space = ns_window.colorSpace();
        for (l, (r, c)) in layers.iter().zip(&caret.carets) {
            let r = crate::zoom::rect_to_os(*r);
            let (x, y, w, h) = (r.x as f64, r.y as f64, r.w as f64, r.h as f64);
            let y = if flipped { y } else { height - y - h };
            l.setFrame(CGRect::new(CGPoint::new(x, y), CGSize::new(w, h)));
            if let Some(space) = &space {
                let parts = [c.r as f64, c.g as f64, c.b as f64, c.a as f64];
                // SAFETY: four components, as an RGB space with alpha has.
                let color = unsafe {
                    NSColor::colorWithColorSpace_components_count(
                        space,
                        std::ptr::NonNull::from(&parts).cast(),
                        4,
                    )
                };
                l.setBackgroundColor(Some(&color.CGColor()));
            }
            l.setHidden(!caret.on);
        }
    });
    CATransaction::commit();
}

/// What a double-click on the title bar does (D-351), as System Settings
/// says ("Double-click a window's title bar to").
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DoubleClick {
    /// Zoom (the default) or Fill: to the screen's visible frame and back.
    Zoom,
    Minimize,
    Nothing,
}

pub fn title_bar_double_click() -> DoubleClick {
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2_foundation::NSString;
    let Some(c) = AnyClass::get(c"NSUserDefaults") else {
        return DoubleClick::Zoom;
    };
    // SAFETY: `+[NSUserDefaults standardUserDefaults]`, `-stringForKey:`
    // and `-boolForKey:`.
    let defaults: Option<Retained<AnyObject>> = unsafe { msg_send![c, standardUserDefaults] };
    let Some(defaults) = defaults else {
        return DoubleClick::Zoom;
    };
    let key = NSString::from_str("AppleActionOnDoubleClick");
    let value: Option<Retained<NSString>> = unsafe { msg_send![&*defaults, stringForKey: &*key] };
    let legacy = NSString::from_str("AppleMiniaturizeOnDoubleClick");
    let minimize: bool = unsafe { msg_send![&*defaults, boolForKey: &*legacy] };
    match value.map(|v| v.to_string()).as_deref() {
        Some("Minimize") => DoubleClick::Minimize,
        Some("None") | Some("Do Nothing") => DoubleClick::Nothing,
        None if minimize => DoubleClick::Minimize,
        _ => DoubleClick::Zoom,
    }
}

pub fn minimize(window: &winit::window::Window) {
    if let Some(w) = ns_window(window) {
        w.performMiniaturize(None);
    }
}

/// A window's frame in screen points (AppKit's: origin at the bottom left
/// of the main screen): x, y, width, height.
pub type ScreenFrame = [f64; 4];

thread_local! {
    /// Each window's frame before it was zoomed (D-356), to go back to.
    static UNZOOMED: std::cell::RefCell<std::collections::HashMap<usize, ScreenFrame>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// Where a zoom goes from and to (D-356): to the screen's visible frame,
/// or, already there, back to the frame before (else a smaller one,
/// centred). We animate it ourselves, so the content keeps up.
pub fn zoom_frames(window: &winit::window::Window) -> Option<(ScreenFrame, ScreenFrame)> {
    let w = ns_window(window)?;
    let screen = w.screen()?;
    let f = w.frame();
    let v = screen.visibleFrame();
    let from = [f.origin.x, f.origin.y, f.size.width, f.size.height];
    let full = [v.origin.x, v.origin.y, v.size.width, v.size.height];
    let key = window_key(&w);
    let zoomed = from.iter().zip(&full).all(|(a, b)| (a - b).abs() < 2.0);
    let to = if zoomed {
        UNZOOMED.with(|u| u.borrow_mut().remove(&key)).unwrap_or([
            full[0] + full[2] * 0.125,
            full[1] + full[3] * 0.125,
            full[2] * 0.75,
            full[3] * 0.75,
        ])
    } else {
        UNZOOMED.with(|u| u.borrow_mut().insert(key, from));
        full
    };
    Some((from, to))
}

/// Put the window at `frame` (screen points), drawing it at once.
pub fn set_window_frame(window: &winit::window::Window, frame: ScreenFrame) {
    use objc2_core_foundation::{CGPoint, CGRect, CGSize};
    if let Some(w) = ns_window(window) {
        let r = CGRect::new(
            CGPoint::new(frame[0], frame[1]),
            CGSize::new(frame[2], frame[3]),
        );
        // Not displayed by AppKit: the host draws it (D-358).
        w.setFrame_display(r, false);
    }
}

thread_local! {
    /// Sounds by file, kept so a sound plays to its end and a repeat
    /// doesn't read the file again (D-377).
    static SOUNDS: std::cell::RefCell<std::collections::HashMap<std::path::PathBuf, objc2::rc::Retained<objc2_app_kit::NSSound>>> =
        Default::default();
}

/// Play the sound file at `path` (AIFF, CAF, M4A…) at `volume` (0 to 1),
/// through `NSSound`, from its start. False if it can't be read.
/// The system's alert sound (a terminal's bell, D-453), at the user's
/// alert volume.
pub fn beep() {
    objc2_app_kit::NSBeep();
}

/// Whether VoiceOver is on (D-916).
pub fn screen_reader_running() -> bool {
    objc2_app_kit::NSWorkspace::sharedWorkspace().isVoiceOverEnabled()
}

/// Whether the event AppKit is dispatching is a key press (D-851): a
/// menu item chosen by its key equivalent rather than with the mouse.
/// Asked from the menu's handler, which AppKit calls during that event.
pub fn current_event_is_key() -> bool {
    let Some(mtm) = objc2::MainThreadMarker::new() else {
        return false;
    };
    objc2_app_kit::NSApplication::sharedApplication(mtm)
        .currentEvent()
        .is_some_and(|e| e.r#type() == objc2_app_kit::NSEventType::KeyDown)
}

pub fn play_sound(path: &std::path::Path, volume: f32) -> bool {
    use objc2::AllocAnyThread;
    use objc2_app_kit::NSSound;
    use objc2_foundation::NSString;
    SOUNDS.with(|s| {
        let mut s = s.borrow_mut();
        if !s.contains_key(path) {
            let file = NSString::from_str(&path.to_string_lossy());
            let Some(sound) =
                NSSound::initWithContentsOfFile_byReference(NSSound::alloc(), &file, true)
            else {
                return false;
            };
            s.insert(path.to_path_buf(), sound);
        }
        let sound = &s[path];
        if sound.isPlaying() {
            sound.stop();
        }
        sound.setVolume(volume.clamp(0.0, 1.0));
        sound.play()
    })
}

/// The system's sounds: macOS's alert sounds, Messages' and the alert
/// tones, then the user's own (`~/Library/Sounds`). (file, name to show).
pub fn system_sounds() -> Vec<(std::path::PathBuf, String)> {
    use std::path::{Path, PathBuf};
    let mut out: Vec<(PathBuf, String)> = Vec::new();
    let list = |dir: &Path| -> Vec<PathBuf> {
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                    ["aiff", "aif", "caf", "wav", "m4a", "m4r", "mp3"]
                        .contains(&e.to_ascii_lowercase().as_str())
                })
            })
            .collect();
        files.sort();
        files
    };
    let stem = |p: &Path| {
        p.file_stem()
            .map(|s| {
                s.to_string_lossy()
                    .trim_end_matches("-EncoreInfinitum")
                    .to_string()
            })
            .unwrap_or_default()
    };
    for f in list(Path::new("/System/Library/Sounds")) {
        let name = stem(&f);
        out.push((f, name));
    }
    let messages = [
        (
            "/System/Library/PrivateFrameworks/ToneLibrary.framework/Versions/A/Resources/AlertTones/ReceivedMessage.caf",
            "Messages: Received",
        ),
        (
            "/System/Library/Components/CoreAudio.component/Contents/SharedSupport/SystemSounds/system/SentMessage.caf",
            "Messages: Sent",
        ),
    ];
    for (f, name) in messages {
        if Path::new(f).is_file() {
            out.push((PathBuf::from(f), name.to_string()));
        }
    }
    let tones = Path::new(
        "/System/Library/PrivateFrameworks/ToneLibrary.framework/Versions/A/Resources/AlertTones",
    );
    for (sub, group) in [
        ("Modern", "Alert tone"),
        ("EncoreInfinitum", "Alert tone"),
        ("Classic", "Classic alert tone"),
    ] {
        for f in list(&tones.join(sub)) {
            let name = format!("{group}: {}", stem(&f));
            out.push((f, name));
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        for f in list(&Path::new(&home).join("Library/Sounds")) {
            let name = format!("My sounds: {}", stem(&f));
            out.push((f, name));
        }
    }
    out
}

/// What the app does with folders and files the system hands it (ADR 0022).
static OPEN_PATHS: std::sync::OnceLock<Box<dyn Fn(Vec<String>) + Send + Sync>> =
    std::sync::OnceLock::new();

/// The projects the Dock icon's menu lists (D-1072): (title, path) each,
/// asked for each time the menu opens.
static DOCK_PROJECTS: std::sync::OnceLock<DockProjects> = std::sync::OnceLock::new();

/// What gives the Dock's projects: (title, path) each.
type DockProjects = Box<dyn Fn() -> Vec<(String, String)> + Send + Sync>;

/// The projects for the Dock icon's menu (D-1072): `f` gives each one's
/// title and path when the menu is opened, newest first; choosing one opens
/// it as the Finder's open does (`on_open_paths`'s `f`). Call before the
/// event loop runs; the menu is answered once `on_open_paths` has been
/// called.
pub fn set_dock_projects(f: DockProjects) {
    let _ = DOCK_PROJECTS.set(f);
}

/// `applicationDockMenu:` (the Dock icon's menu, above the system's list
/// of windows) and its items' action, on winit's delegate class, which
/// answers neither.
fn add_dock_menu(class: &objc2::runtime::AnyClass) {
    use objc2::MainThreadOnly;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
    use objc2_app_kit::{NSMenu, NSMenuItem};
    use objc2_foundation::{MainThreadMarker, NSString};
    extern "C-unwind" fn dock_menu(
        this: *const AnyObject,
        _sel: Sel,
        _app: *const AnyObject,
    ) -> *mut NSMenu {
        let Some(mtm) = MainThreadMarker::new() else {
            return std::ptr::null_mut();
        };
        let projects = DOCK_PROJECTS.get().map(|f| f()).unwrap_or_default();
        if projects.is_empty() {
            return std::ptr::null_mut();
        }
        let menu = NSMenu::new(mtm);
        // SAFETY: AppKit calls this on the delegate, alive while it asks.
        let target = unsafe { this.as_ref() };
        for (title, path) in projects {
            // SAFETY: a plain item, its action the method added beside
            // this one, its target the delegate.
            unsafe {
                let item = NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(mtm),
                    &NSString::from_str(&title),
                    Some(objc2::sel!(oxideOpenDockProject:)),
                    &NSString::from_str(""),
                );
                item.setTarget(target);
                let path = NSString::from_str(&path);
                item.setToolTip(Some(&path));
                item.setRepresentedObject(Some(&path));
                menu.addItem(&item);
            }
        }
        Retained::autorelease_return(menu)
    }
    extern "C-unwind" fn open_project(
        _this: *const AnyObject,
        _sel: Sel,
        sender: *const AnyObject,
    ) {
        use objc2::msg_send;
        // SAFETY: the sender is the menu item chosen; its represented
        // object is the path set above.
        let path: Option<Retained<AnyObject>> = unsafe {
            let Some(item) = sender.as_ref() else {
                return;
            };
            msg_send![item, representedObject]
        };
        let Some(path) = path.and_then(|p| p.downcast::<NSString>().ok()) else {
            return;
        };
        if let Some(f) = OPEN_PATHS.get() {
            f(vec![path.to_string()]);
        }
    }
    let class = class as *const AnyClass as *mut AnyClass;
    // SAFETY: methods winit's delegate class doesn't define (if it did,
    // adding fails and leaves its own), with their type encodings.
    unsafe {
        let menu: Imp = std::mem::transmute(
            dock_menu
                as extern "C-unwind" fn(*const AnyObject, Sel, *const AnyObject) -> *mut NSMenu,
        );
        let open: Imp = std::mem::transmute(
            open_project as extern "C-unwind" fn(*const AnyObject, Sel, *const AnyObject),
        );
        if !objc2::ffi::class_addMethod(
            class,
            objc2::sel!(applicationDockMenu:),
            menu,
            c"@@:@".as_ptr(),
        )
        .as_bool()
        {
            eprintln!("oxide: the app delegate already answers applicationDockMenu:");
        }
        let _ = objc2::ffi::class_addMethod(
            class,
            objc2::sel!(oxideOpenDockProject:),
            open,
            c"v@:@".as_ptr(),
        );
    }
}

/// Folders and files the Finder, the Dock or `open -a` hand the running app
/// (`application:openURLs:`, which winit's app delegate doesn't answer):
/// `f` gets their paths. Call once, after the event loop is made (it sets
/// the delegate) and before it runs (they come at launch too).
pub fn on_open_paths(f: Box<dyn Fn(Vec<String>) + Send + Sync>) {
    use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
    use objc2_foundation::{MainThreadMarker, NSArray, NSURL};
    if OPEN_PATHS.set(f).is_err() {
        return;
    }
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
    let Some(delegate) = app.delegate() else {
        eprintln!("oxide: no app delegate to take the system's opens");
        return;
    };
    extern "C-unwind" fn open(
        _this: *const AnyObject,
        _sel: Sel,
        _app: *const AnyObject,
        urls: *const NSArray<NSURL>,
    ) {
        // SAFETY: AppKit passes the array of URLs it opens.
        let Some(urls) = (unsafe { urls.as_ref() }) else {
            return;
        };
        let paths: Vec<String> = urls
            .iter()
            .filter_map(|u| u.path().map(|p| p.to_string()))
            .collect();
        if let Some(f) = OPEN_PATHS.get()
            && !paths.is_empty()
        {
            f(paths);
        }
    }
    let object: &AnyObject = delegate.as_ref();
    let class: &AnyClass = object.class();
    // SAFETY: a `-(void)application:openURLs:` method on winit's delegate
    // class, which doesn't define it (if it did, this fails and leaves
    // winit's).
    unsafe {
        let imp: Imp = std::mem::transmute(
            open as extern "C-unwind" fn(
                *const AnyObject,
                Sel,
                *const AnyObject,
                *const NSArray<NSURL>,
            ),
        );
        let added = objc2::ffi::class_addMethod(
            class as *const AnyClass as *mut AnyClass,
            objc2::sel!(application:openURLs:),
            imp,
            c"v@:@@".as_ptr(),
        );
        if !added.as_bool() {
            eprintln!("oxide: the app delegate already answers application:openURLs:");
        }
    }
    // The Dock icon's menu (D-1072), on the same delegate.
    add_dock_menu(class);
}

/// Start the system's dictation (Edit ▸ Start Dictation…), which types
/// what's said into the focused text through the input method (S21, voice
/// input's fallback). Whether it could be asked for.
pub fn start_system_dictation() -> bool {
    use objc2::runtime::AnyObject;
    use objc2::{msg_send, sel};
    use objc2_app_kit::NSApplication;
    use objc2_foundation::MainThreadMarker;
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let app = NSApplication::sharedApplication(mtm);
    let none: Option<&AnyObject> = None;
    unsafe { msg_send![&*app, sendAction: sel!(startDictation:), to: none, from: none] }
}

// MARK: Pictures and videos as thumbnails (D-1137)

/// A frame from the video at `path` (a second in, or a third of the way
/// through a shorter one), at most `max` px on its longer side, as
/// AVFoundation decodes it; `None` if it isn't a video it can read. Blocks
/// while it decodes: call it on a worker.
pub fn video_frame(path: &std::path::Path, max: u32) -> Option<oxide_render::Frame> {
    use objc2_av_foundation::{AVAsset, AVAssetImageGenerator};
    use objc2_core_foundation::CGSize;
    use objc2_core_media::CMTime;
    use objc2_foundation::{NSString, NSURL};

    let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
    // SAFETY: plain AVFoundation calls on objects made here; the actual
    // time's pointer may be null.
    let image = unsafe {
        let asset = AVAsset::assetWithURL(&url);
        let seconds = asset.duration().seconds();
        let at = if seconds.is_finite() && seconds > 0.0 {
            (seconds / 3.0).min(1.0)
        } else {
            0.0
        };
        let generator = AVAssetImageGenerator::assetImageGeneratorWithAsset(&asset);
        generator.setAppliesPreferredTrackTransform(true);
        generator.setMaximumSize(CGSize::new(max as f64, max as f64));
        #[allow(deprecated)]
        generator
            .copyCGImageAtTime_actualTime_error(CMTime::with_seconds(at, 600), std::ptr::null_mut())
            .ok()?
    };
    cg_pixels(&image)
}

/// A picture at `path` (any ImageIO reads: HEIC, TIFF and the rest), at
/// most `max` px on its longer side, turned as its orientation says;
/// `None` if ImageIO can't read it. Call it on a worker.
pub fn image_frame(path: &std::path::Path, max: u32) -> Option<oxide_render::Frame> {
    use objc2_core_foundation::{CFBoolean, CFDictionary, CFNumber, CFString, CFType, CFURL};
    use objc2_image_io::{
        CGImageSource, kCGImageSourceCreateThumbnailFromImageAlways,
        kCGImageSourceCreateThumbnailWithTransform, kCGImageSourceThumbnailMaxPixelSize,
    };

    let url = CFURL::from_file_path(path)?;
    // SAFETY: ImageIO's calls with a dictionary of its own keys and
    // values of the types they take.
    let image = unsafe {
        let source = CGImageSource::with_url(&url, None)?;
        let yes = CFBoolean::new(true);
        let size = CFNumber::new_i64(max as i64);
        let keys: [&CFString; 3] = [
            kCGImageSourceCreateThumbnailFromImageAlways,
            kCGImageSourceCreateThumbnailWithTransform,
            kCGImageSourceThumbnailMaxPixelSize,
        ];
        let values: [&CFType; 3] = [yes.as_ref(), yes.as_ref(), size.as_ref()];
        let options = CFDictionary::from_slices(&keys, &values);
        source.thumbnail_at_index(0, Some(options.as_opaque()))?
    };
    cg_pixels(&image)
}

/// A Core Graphics image's pixels, straight-alpha RGBA.
fn cg_pixels(image: &objc2_core_graphics::CGImage) -> Option<oxide_render::Frame> {
    use objc2_core_foundation::{CGPoint, CGRect, CGSize};
    use objc2_core_graphics::{
        CGBitmapContextCreate, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo,
        CGImageByteOrderInfo,
    };

    let (w, h) = (CGImage::width(Some(image)), CGImage::height(Some(image)));
    if w == 0 || h == 0 {
        return None;
    }
    let mut pixels = vec![0u8; w * h * 4];
    let space = CGColorSpace::with_name(Some(unsafe { objc2_core_graphics::kCGColorSpaceSRGB }))?;
    // SAFETY: `pixels` holds `h` rows of `w * 4` bytes and outlives the
    // context, which is dropped below, before it's read.
    let cx = unsafe {
        CGBitmapContextCreate(
            pixels.as_mut_ptr().cast(),
            w,
            h,
            8,
            w * 4,
            Some(&space),
            CGImageAlphaInfo::PremultipliedLast.0 | CGImageByteOrderInfo::Order32Big.0,
        )
    }?;
    let rect = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(w as f64, h as f64));
    CGContext::draw_image(Some(&cx), rect, Some(image));
    drop(cx);
    // Core Graphics draws premultiplied: undone.
    for p in pixels.as_chunks_mut::<4>().0 {
        let a = p[3] as u32;
        if a != 0 && a != 255 {
            for c in &mut p[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    Some(oxide_render::Frame {
        width: w as u32,
        height: h as u32,
        pixels: pixels.into(),
        dirty: None,
    })
}

// MARK: Playing a video (D-1797942146)

/// A video played by AVFoundation's `AVPlayer`, as the phone's gallery
/// plays one: its sound through the system, its frames read as pixels
/// (`AVPlayerItemVideoOutput`) for the UI to draw as any picture.
pub struct VideoPlayer {
    player: objc2::rc::Retained<objc2_av_foundation::AVPlayer>,
    item: objc2::rc::Retained<objc2_av_foundation::AVPlayerItem>,
    output: objc2::rc::Retained<objc2_av_foundation::AVPlayerItemVideoOutput>,
    /// Quarter turns clockwise the track asks to be shown at (a phone's
    /// portrait video is kept on its side).
    turns: u8,
}

impl VideoPlayer {
    /// A player for the video at `path`, paused at its start; `None` off
    /// the main thread (tests) or when AVFoundation has no video track in
    /// it.
    pub fn open(path: &std::path::Path) -> Option<Self> {
        use objc2::AnyThread;
        use objc2_av_foundation::{
            AVAsset, AVMediaTypeVideo, AVPlayer, AVPlayerActionAtItemEnd, AVPlayerItem,
            AVPlayerItemVideoOutput,
        };
        use objc2_foundation::{NSDictionary, NSNumber, NSString, NSURL};

        let mtm = objc2::MainThreadMarker::new()?;
        let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
        // SAFETY: AVFoundation's calls on objects made here, on the main
        // thread; the attributes are Core Video's key with an NSNumber.
        unsafe {
            let asset = AVAsset::assetWithURL(&url);
            #[allow(deprecated)]
            let tracks = asset.tracksWithMediaType(AVMediaTypeVideo?);
            let track = tracks.firstObject()?;
            let t = track.preferredTransform();
            let turns = super::quarter_turns(t.a, t.b, t.c, t.d);
            let item = AVPlayerItem::playerItemWithAsset(&asset, mtm);
            let key: &NSString = &*(objc2_core_video::kCVPixelBufferPixelFormatTypeKey
                as *const objc2_core_foundation::CFString)
                .cast::<NSString>();
            let format = NSNumber::new_u32(objc2_core_video::kCVPixelFormatType_32BGRA);
            let attributes =
                NSDictionary::from_slices(&[key], &[&*format as &objc2::runtime::AnyObject]);
            let output = AVPlayerItemVideoOutput::initWithPixelBufferAttributes(
                AVPlayerItemVideoOutput::alloc(),
                Some(&attributes),
            );
            item.addOutput(&output);
            let player = AVPlayer::playerWithPlayerItem(Some(&item), mtm);
            player.setActionAtItemEnd(AVPlayerActionAtItemEnd::Pause);
            Some(Self {
                player,
                item,
                output,
                turns,
            })
        }
    }

    pub fn play(&self) {
        // From the start again once it has ended, as Photos does.
        if self.ended() {
            self.seek(0.0, true);
        }
        // SAFETY: a plain call on the player.
        unsafe { self.player.play() }
    }

    pub fn pause(&self) {
        // SAFETY: a plain call on the player.
        unsafe { self.player.pause() }
    }

    /// Playing, or waiting for more to play.
    pub fn is_playing(&self) -> bool {
        // SAFETY: a plain call on the player.
        unsafe {
            self.player.timeControlStatus()
                != objc2_av_foundation::AVPlayerTimeControlStatus::Paused
        }
    }

    /// Where it is (seconds).
    pub fn position(&self) -> f64 {
        // SAFETY: plain calls on the item and its time.
        let s = unsafe { self.item.currentTime().seconds() };
        if s.is_finite() { s.max(0.0) } else { 0.0 }
    }

    /// How long it is (seconds), 0 until it's known.
    pub fn duration(&self) -> f64 {
        // SAFETY: plain calls on the item and its time.
        let s = unsafe { self.item.duration().seconds() };
        if s.is_finite() { s.max(0.0) } else { 0.0 }
    }

    /// Played to its end.
    pub fn ended(&self) -> bool {
        let d = self.duration();
        d > 0.0 && self.position() >= d - 0.05 && !self.is_playing()
    }

    /// Go to `seconds`: to the frame exactly, or (while a scrubber is
    /// dragged) to the nearest one quick to show.
    pub fn seek(&self, seconds: f64, exact: bool) {
        use objc2_core_media::{CMTime, kCMTimePositiveInfinity, kCMTimeZero};
        // SAFETY: plain calls on the player with Core Media's constants.
        unsafe {
            let to = CMTime::with_seconds(seconds.max(0.0), 600);
            let tolerance = if exact {
                kCMTimeZero
            } else {
                kCMTimePositiveInfinity
            };
            self.player
                .seekToTime_toleranceBefore_toleranceAfter(to, tolerance, tolerance);
        }
    }

    /// Why it can't be played, once AVFoundation has said.
    pub fn failed(&self) -> Option<String> {
        // SAFETY: plain calls on the item.
        unsafe {
            (self.item.status() == objc2_av_foundation::AVPlayerItemStatus::Failed).then(|| {
                self.item
                    .error()
                    .map(|e| e.localizedDescription().to_string())
                    .unwrap_or_else(|| "The video can't be played.".into())
            })
        }
    }

    /// The frame to show now, if it's a new one, upright and at most
    /// `max` px on its longer side.
    pub fn frame(&self, max: u32) -> Option<oxide_render::Frame> {
        use objc2_core_video::{
            CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow, CVPixelBufferGetHeight,
            CVPixelBufferGetPixelFormatType, CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress,
            CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress, kCVPixelFormatType_32BGRA,
        };
        // SAFETY: the output's calls with the item's time; the buffer's
        // memory is read only between its lock and unlock, within the
        // bounds Core Video gives for it.
        unsafe {
            let now = self.item.currentTime();
            if !self.output.hasNewPixelBufferForItemTime(now) {
                return None;
            }
            let buffer = self
                .output
                .copyPixelBufferForItemTime_itemTimeForDisplay(now, std::ptr::null_mut())?;
            if CVPixelBufferGetPixelFormatType(&buffer) != kCVPixelFormatType_32BGRA {
                return None;
            }
            if CVPixelBufferLockBaseAddress(&buffer, CVPixelBufferLockFlags::ReadOnly) != 0 {
                return None;
            }
            let (w, h) = (
                CVPixelBufferGetWidth(&buffer),
                CVPixelBufferGetHeight(&buffer),
            );
            let stride = CVPixelBufferGetBytesPerRow(&buffer);
            let base = CVPixelBufferGetBaseAddress(&buffer) as *const u8;
            let frame = (!base.is_null() && w > 0 && h > 0).then(|| {
                let bytes = std::slice::from_raw_parts(base, stride * h);
                super::bgra_frame(bytes, w, h, stride, self.turns, max)
            });
            CVPixelBufferUnlockBaseAddress(&buffer, CVPixelBufferLockFlags::ReadOnly);
            frame
        }
    }
}

impl Drop for VideoPlayer {
    fn drop(&mut self) {
        // SAFETY: plain calls on the player and its item.
        unsafe {
            self.player.pause();
            self.item.removeOutput(&self.output);
            self.player.replaceCurrentItemWithPlayerItem(None);
        }
    }
}
