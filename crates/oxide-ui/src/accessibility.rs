//! Screen reader support (D-916), IntelliJ's "Support screen readers":
//! while it's on, hover tooltips don't show (a screen reader reads a
//! control's name from its accessibility node instead). The workbench
//! turns it on from its setting, and asks [`screen_reader_running`] to
//! offer it.

use std::sync::atomic::{AtomicBool, Ordering};

static SUPPORT: AtomicBool = AtomicBool::new(false);

/// Turn screen reader support on or off; whether that changed.
pub fn set_screen_reader_support(on: bool) -> bool {
    SUPPORT.swap(on, Ordering::Relaxed) != on
}

/// Whether screen reader support is on.
pub fn screen_reader_support() -> bool {
    SUPPORT.load(Ordering::Relaxed)
}

/// Whether a screen reader is running (VoiceOver on macOS; not known
/// elsewhere yet).
pub fn screen_reader_running() -> bool {
    crate::platform::screen_reader_running()
}
