//! Platform-specific window/layer tweaks.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::*;

/// No-ops elsewhere.
#[cfg(not(target_os = "macos"))]
mod other {
    pub fn configure_layer(_surface: &wgpu::Surface<'_>) {}
    pub fn set_presents_with_transaction(_surface: &wgpu::Surface<'_>, _on: bool) {}
}
#[cfg(not(target_os = "macos"))]
pub use other::*;
