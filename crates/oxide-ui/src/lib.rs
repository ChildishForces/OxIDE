//! OxIDE UI layer (Phase 0).
//!
//! - [`host`]: window, surface, frame loop, redraw-on-demand, accessibility
//!   adapter, snapshots.
//! - [`anim`]: springs and momentum.
//! - [`tree`]: virtualized file tree with speed search.
//! - [`text_input`]: single-line input with IME composition.
//!
//! This is deliberately not a framework yet (D-020): views are
//! plain structs with explicit layout. The spikes built on it tell us what
//! the real `oxide-ui` needs.

pub mod accessibility;
pub mod anim;
pub mod clipboard;
pub mod color;
mod frame;
pub mod fuzzy;
pub mod host;
pub mod i18n;
pub mod icons;
pub mod instance;
pub mod kit;
mod platform;
pub mod remote;
pub mod stats;
pub mod text_input;
pub mod theme;
pub mod tree;
pub mod zoom;

pub use frame::TopFrame;
pub use host::{
    App, Cx, HostOptions, OpenRequest, OpenSender, Opened, PaintCx, TopId, View, Waker, run,
    run_app,
};
pub use platform::{
    VideoPlayer, app_bundle, beep, choose_files, choose_folder, choose_save_file, clipboard_png,
    image_frame, local_utc_offset, move_to_trash, open_file, open_instance, open_instance_with,
    open_url, play_sound, reveal_in_file_manager, set_dock_projects, start_system_dictation,
    system_sounds, title_bar_leading_inset, video_frame,
};
