//! Platform-specific window/layer tweaks.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::*;

/// Start the system's own dictation into the focused text (macOS: Edit ▸
/// Start Dictation…). Elsewhere there's none to start (Windows' Win+H is
/// the user's to press): `false`.
#[cfg(not(target_os = "macos"))]
pub fn start_system_dictation() -> bool {
    false
}

/// The system's country (ISO 3166, `GB`), for its date formats (S21):
/// macOS's locale, elsewhere `LC_ALL`, `LC_TIME` or `LANG` (`en_GB.UTF-8`).
pub fn system_country() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let l = objc2_foundation::NSLocale::currentLocale();
        if let Some(c) = l.regionCode() {
            return Some(c.to_string());
        }
    }
    ["LC_ALL", "LC_TIME", "LANG"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .find(|v| !v.is_empty())
        .and_then(|v| country_of_locale(&v))
}

/// The system's preferred language as a BCP 47 tag (`en-GB`, `de`):
/// macOS's first preferred language, elsewhere `LC_ALL`, `LC_MESSAGES` or
/// `LANG` (`en_GB.UTF-8`). `None` when it can't be told (`C`, `POSIX`).
pub fn system_language() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let langs = objc2_foundation::NSLocale::preferredLanguages();
        if let Some(first) = langs.iter().next() {
            return language_of_locale(&first.to_string());
        }
    }
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .find(|v| !v.is_empty())
        .and_then(|v| language_of_locale(&v))
}

/// `en_GB.UTF-8`'s `en-GB`; macOS's `en-GB` and `zh-Hans-CN` as they are.
fn language_of_locale(locale: &str) -> Option<String> {
    let base = locale.split(['.', '@']).next()?.replace('_', "-");
    let lang = base.split('-').next()?;
    if lang.len() < 2
        || !lang.chars().all(|c| c.is_ascii_alphabetic())
        || lang.eq_ignore_ascii_case("posix")
    {
        return None;
    }
    let mut parts = base.split('-');
    let mut out = parts.next()?.to_ascii_lowercase();
    for p in parts {
        out.push('-');
        // A region upper case (`GB`), a script title case (`Hans`).
        if p.len() == 2 {
            out.push_str(&p.to_ascii_uppercase());
        } else {
            out.push_str(p);
        }
    }
    Some(out)
}

/// `en_GB.UTF-8`'s `GB`.
fn country_of_locale(locale: &str) -> Option<String> {
    let base = locale.split(['.', '@']).next()?;
    let c = base.split(['_', '-']).nth(1)?;
    (c.len() == 2 && c.chars().all(|c| c.is_ascii_alphabetic())).then(|| c.to_ascii_uppercase())
}

#[cfg(test)]
#[test]
fn countries_of_locales() {
    assert_eq!(country_of_locale("en_GB.UTF-8").as_deref(), Some("GB"));
    assert_eq!(country_of_locale("de-AT").as_deref(), Some("AT"));
    assert_eq!(country_of_locale("C"), None);
}

#[cfg(test)]
#[test]
fn languages_of_locales() {
    assert_eq!(language_of_locale("en_GB.UTF-8").as_deref(), Some("en-GB"));
    assert_eq!(language_of_locale("en-us").as_deref(), Some("en-US"));
    assert_eq!(language_of_locale("de").as_deref(), Some("de"));
    assert_eq!(
        language_of_locale("zh-Hans-CN").as_deref(),
        Some("zh-Hans-CN")
    );
    assert_eq!(language_of_locale("C"), None);
    assert_eq!(language_of_locale("POSIX"), None);
}

/// Open a file in the app the system opens it with (a video in its
/// player; D-1137). `OXIDE_OPEN_URLS_TO=file` writes its `file://` URL
/// there instead, as [`open_url`] does.
pub fn open_file(path: &std::path::Path) -> bool {
    if let Some(log) = std::env::var_os("OXIDE_OPEN_URLS_TO") {
        use std::io::Write;
        return std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log)
            .and_then(|mut f| writeln!(f, "file://{}", path.display()))
            .is_ok();
    }
    #[cfg(target_os = "macos")]
    let r = std::process::Command::new("open").arg(path).spawn();
    #[cfg(target_os = "windows")]
    return shell_open(path.as_os_str());
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let r = std::process::Command::new("xdg-open").arg(path).spawn();
    #[cfg(not(target_os = "windows"))]
    r.is_ok()
}

/// Windows: `target` (a web page, a file) opened as Explorer would open it,
/// through `ShellExecuteW` (D-1162). Never through `cmd /C start`, which
/// reads `&`, `|` and `^` in a URL or a file's name as commands of its own.
#[cfg(target_os = "windows")]
fn shell_open(target: &std::ffi::OsStr) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let wide = |s: &std::ffi::OsStr| s.encode_wide().chain(Some(0)).collect::<Vec<u16>>();
    let (verb, file) = (wide("open".as_ref()), wide(target));
    // SAFETY: both strings are NUL-terminated UTF-16 that outlive the
    // call; the other pointers may be null.
    let r = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    // Success is a value over 32 (the call's old HINSTANCE convention).
    r as isize > 32
}

/// Open a web page in the user's browser. Only `http`/`https` (links in
/// documentation popups); anything else is refused.
pub fn open_url(url: &str) -> bool {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return false;
    }
    // Verification (D-605): `OXIDE_OPEN_URLS_TO=file` writes each URL
    // there, a line each, instead of opening a browser.
    if let Some(log) = std::env::var_os("OXIDE_OPEN_URLS_TO") {
        use std::io::Write;
        return std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log)
            .and_then(|mut f| writeln!(f, "{url}"))
            .is_ok();
    }
    #[cfg(target_os = "macos")]
    let r = std::process::Command::new("open").arg(url).spawn();
    #[cfg(target_os = "windows")]
    return shell_open(url.as_ref());
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let r = std::process::Command::new("xdg-open").arg(url).spawn();
    #[cfg(not(target_os = "windows"))]
    r.is_ok()
}

/// Show `path` in the platform's file manager, selected (D-230): Finder
/// on macOS, Explorer on Windows, the folder holding it elsewhere.
pub fn reveal_in_file_manager(path: &std::path::Path) -> bool {
    #[cfg(target_os = "macos")]
    let r = std::process::Command::new("open")
        .arg("-R")
        .arg(path)
        .spawn();
    #[cfg(target_os = "windows")]
    let r = std::process::Command::new("explorer")
        .arg(format!("/select,{}", path.display()))
        .spawn();
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let r = std::process::Command::new("xdg-open")
        .arg(path.parent().unwrap_or(path))
        .spawn();
    r.is_ok()
}

/// How far into a transparent title bar its own controls reach from the
/// left (macOS's traffic lights), for widgets put there (D-257).
pub fn title_bar_leading_inset() -> f32 {
    if cfg!(target_os = "macos") { 78.0 } else { 8.0 }
}

/// Move a file or folder to the Trash (D-244); false if it couldn't be
/// (or this platform's isn't supported yet: nothing is deleted outright).
pub fn move_to_trash(path: &std::path::Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        macos::trash(path)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
        false
    }
}

/// The local time zone's offset from UTC now, in seconds (for showing
/// times, D-219). UTC where the platform isn't asked yet.
pub fn local_utc_offset() -> i32 {
    #[cfg(target_os = "macos")]
    {
        macos::utc_offset()
    }
    #[cfg(not(target_os = "macos"))]
    {
        0
    }
}

/// No-ops elsewhere.
#[cfg(not(target_os = "macos"))]
mod other {
    /// The window's own cursor is enough here.
    pub fn show_cursor(_icon: winit::window::CursorIcon) {}
    /// Folders and files the system hands the running app (macOS's open
    /// event): none elsewhere yet.
    pub fn on_open_paths(_f: Box<dyn Fn(Vec<String>) + Send + Sync>) {}

    /// The Dock icon's menu (D-1072): macOS's; none elsewhere.
    pub fn set_dock_projects(_f: Box<dyn Fn() -> Vec<(String, String)> + Send + Sync>) {}

    /// Not yet here (D-285): nothing chosen.
    pub fn choose_files(
        _window: &winit::window::Window,
        _prompt: &str,
        _types: &[&str],
        done: impl FnOnce(Vec<std::path::PathBuf>) + 'static,
    ) {
        done(Vec::new());
    }

    /// Not yet here (D-375): nothing chosen.
    pub fn choose_folder(
        _window: &winit::window::Window,
        _prompt: &str,
        done: impl FnOnce(Option<std::path::PathBuf>) + 'static,
    ) {
        done(None);
    }

    /// Not yet here (D-667): nothing chosen.
    pub fn choose_save_file(
        _window: &winit::window::Window,
        _prompt: &str,
        _name: &str,
        done: impl FnOnce(Option<std::path::PathBuf>) + 'static,
    ) {
        done(None);
    }

    /// Not yet here (D-285).
    pub fn clipboard_png() -> Option<Vec<u8>> {
        None
    }

    /// Not yet here (D-1797977211): a drag stays in the window.
    pub fn drag_files(_window: &winit::window::Window, _files: &[std::path::PathBuf]) -> bool {
        false
    }
    pub fn pointer_over(_window: &winit::window::Window) -> bool {
        true
    }
    pub fn own_file_drag() -> bool {
        false
    }
    /// Where dragged files are isn't told here until they drop.
    pub fn file_drag_held() -> bool {
        false
    }

    /// Unknown here: the last cursor position stands (D-277).
    pub fn mouse_in_window(_window: &winit::window::Window) -> Option<(f32, f32)> {
        None
    }

    pub fn configure_layer(_surface: &wgpu::Surface<'_>) {}
    pub fn configure_window(_window: &winit::window::Window) -> f32 {
        0.0
    }
    pub fn set_title_bar(_window: &winit::window::Window, _height: f32) -> f32 {
        0.0
    }
    pub fn configure_popup(_window: &winit::window::Window) {}
    pub fn configure_overlay(
        _window: &winit::window::Window,
        _owner: &winit::window::Window,
        _child: bool,
    ) {
    }
    pub fn forget_overlay(_window: &winit::window::Window) {}
    /// Elsewhere: the window's monitor, through winit.
    pub fn screen_around(window: &winit::window::Window) -> Option<oxide_render::Rect> {
        let m = window.current_monitor()?;
        let s = window.scale_factor();
        let p = m.position().to_logical::<f64>(s);
        let z = m.size().to_logical::<f64>(s);
        let o = window.inner_position().ok()?.to_logical::<f64>(s);
        Some(oxide_render::Rect::new(
            (p.x - o.x) as f32,
            (p.y - o.y) as f32,
            z.width as f32,
            z.height as f32,
        ))
    }
    /// Elsewhere the system's title bar handles it.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub enum DoubleClick {
        Zoom,
        Minimize,
        Nothing,
    }
    pub fn title_bar_double_click() -> DoubleClick {
        DoubleClick::Nothing
    }
    pub fn minimize(_window: &winit::window::Window) {}
    pub type ScreenFrame = [f64; 4];
    pub fn zoom_frames(_window: &winit::window::Window) -> Option<(ScreenFrame, ScreenFrame)> {
        None
    }
    pub fn set_window_frame(_window: &winit::window::Window, _frame: ScreenFrame) {}
    /// Not here yet (D-347): previews send frames instead.
    pub fn native_layers_supported() -> bool {
        false
    }
    /// Not here yet (ADR 0030): carets blink through frames.
    pub fn native_caret_supported() -> bool {
        false
    }
    pub fn sync_caret(
        _window: &winit::window::Window,
        _caret: Option<&crate::kit::caret::NativeCaret>,
    ) {
    }
    pub fn sync_native_layers(
        _window: &winit::window::Window,
        _layers: &[crate::kit::PlacedLayer],
    ) {
    }
    pub fn forget_title_bar(_window: &winit::window::Window) {}
    pub fn invalidate_shadow(_window: &winit::window::Window) {}
    /// Not here yet: a windowed overlay fades its content instead (D-1139).
    pub fn set_window_alpha(_window: &winit::window::Window, _alpha: f32) -> bool {
        false
    }
    pub fn set_corner_radius(_window: &winit::window::Window, _radius: Option<f32>) {}
    pub fn forget_corner_radius(_window: &winit::window::Window) {}
    pub fn order_above(_window: &winit::window::Window, _owner: &winit::window::Window) {}
    pub fn set_presents_with_transaction(_surface: &wgpu::Surface<'_>, _on: bool) {}
    /// No sounds yet off macOS (D-377).
    /// No alert sound off macOS yet (D-453).
    pub fn beep() {}
    /// Not asked off macOS yet (D-916).
    pub fn screen_reader_running() -> bool {
        false
    }
    /// Not told elsewhere yet (D-851): a menu item is taken as clicked.
    pub fn current_event_is_key() -> bool {
        false
    }
    pub fn play_sound(_path: &std::path::Path, _volume: f32) -> bool {
        false
    }
    pub fn system_sounds() -> Vec<(std::path::PathBuf, String)> {
        Vec::new()
    }
    /// Not here yet (D-1137): a video shows as a tile, without a frame.
    pub fn video_frame(_path: &std::path::Path, _max: u32) -> Option<oxide_render::Frame> {
        None
    }
    /// Not here yet (D-1137): only what the pure Rust decoders read.
    pub fn image_frame(_path: &std::path::Path, _max: u32) -> Option<oxide_render::Frame> {
        None
    }

    /// Not here yet (D-1797942146): a video's gallery page shows its
    /// frame, and opens it in the system's app.
    pub struct VideoPlayer;

    impl VideoPlayer {
        pub fn open(_path: &std::path::Path) -> Option<Self> {
            None
        }
        pub fn play(&self) {}
        pub fn pause(&self) {}
        pub fn is_playing(&self) -> bool {
            false
        }
        pub fn position(&self) -> f64 {
            0.0
        }
        pub fn duration(&self) -> f64 {
            0.0
        }
        pub fn ended(&self) -> bool {
            false
        }
        pub fn seek(&self, _seconds: f64, _exact: bool) {}
        pub fn failed(&self) -> Option<String> {
            None
        }
        pub fn frame(&self, _max: u32) -> Option<oxide_render::Frame> {
            None
        }
    }
}
#[cfg(not(target_os = "macos"))]
pub use other::*;

/// Quarter turns clockwise a video track's transform (`a b c d` of its
/// affine matrix) shows it at: 0 to 3 (D-1797942146).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn quarter_turns(a: f64, b: f64, c: f64, d: f64) -> u8 {
    let near = |x: f64, y: f64| (x - y).abs() < 0.01;
    if near(a, 0.0) && near(b, 1.0) && near(c, -1.0) && near(d, 0.0) {
        1
    } else if near(a, -1.0) && near(d, -1.0) && near(b, 0.0) && near(c, 0.0) {
        2
    } else if near(a, 0.0) && near(b, -1.0) && near(c, 1.0) && near(d, 0.0) {
        3
    } else {
        0
    }
}

/// A frame from `h` rows of BGRA pixels `stride` bytes apart (a video's,
/// opaque), turned `turns` quarter turns clockwise and, when it's at least
/// twice `max` px on its longer side, every `n`th pixel taken so it's
/// under that.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn bgra_frame(
    src: &[u8],
    w: usize,
    h: usize,
    stride: usize,
    turns: u8,
    max: u32,
) -> oxide_render::Frame {
    let step = (w.max(h) / (max.max(1) as usize)).max(1);
    let (sw, sh) = (w.div_ceil(step), h.div_ceil(step));
    let (ow, oh) = if turns % 2 == 1 { (sh, sw) } else { (sw, sh) };
    let mut out = vec![0u8; ow * oh * 4];
    for y in 0..sh {
        let row = &src[y * step * stride..];
        for x in 0..sw {
            let p = &row[x * step * 4..x * step * 4 + 4];
            // Where it goes once turned.
            let (ox, oy) = match turns % 4 {
                1 => (sh - 1 - y, x),
                2 => (sw - 1 - x, sh - 1 - y),
                3 => (y, sw - 1 - x),
                _ => (x, y),
            };
            let o = (oy * ow + ox) * 4;
            out[o..o + 4].copy_from_slice(&[p[2], p[1], p[0], 255]);
        }
    }
    oxide_render::Frame {
        width: ow as u32,
        height: oh as u32,
        pixels: out.into(),
        dirty: None,
    }
}

/// The app bundle this program runs from (`…/OxIDE.app`), if it does.
pub fn app_bundle() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let macos = exe.parent()?;
    let contents = macos.parent()?;
    let bundle = contents.parent()?;
    (macos.file_name()? == "MacOS"
        && contents.file_name()? == "Contents"
        && bundle.extension()? == "app")
        .then(|| bundle.to_path_buf())
}

/// Open `folder` in another copy of the app (File ▸ Open…, D-375): a new
/// instance of the bundle through LaunchServices (`open -n`), else the
/// program started again.
pub fn open_instance(folder: &std::path::Path) -> std::io::Result<()> {
    open_instance_with(&[folder.as_os_str()])
}

/// Start another copy of the app with `args` (a folder, or `--welcome`
/// for the welcome screen, D-376).
pub fn open_instance_with(args: &[&std::ffi::OsStr]) -> std::io::Result<()> {
    use std::process::{Command, Stdio};
    let mut cmd = match app_bundle() {
        Some(bundle) if cfg!(target_os = "macos") => {
            let mut c = Command::new("/usr/bin/open");
            c.arg("-n").arg(bundle).arg("--args").args(args);
            c
        }
        _ => {
            let mut c = Command::new(std::env::current_exe()?);
            c.args(args);
            c
        }
    };
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
}

/// A video's BGRA frame comes out RGBA, turned as its track says, and
/// thinned when it's far bigger than it's shown (D-1797942146).
#[cfg(test)]
#[test]
fn video_frames_turn_and_thin() {
    // 3×2, each pixel's blue its index, a padded stride of 16 bytes.
    let mut src = vec![0u8; 16 * 2];
    for y in 0..2 {
        for x in 0..3 {
            let o = y * 16 + x * 4;
            src[o..o + 4].copy_from_slice(&[(y * 3 + x) as u8, 7, 9, 0]);
        }
    }
    let blue = |f: &oxide_render::Frame| -> Vec<u8> {
        f.pixels.as_chunks::<4>().0.iter().map(|p| p[2]).collect()
    };
    let f = bgra_frame(&src, 3, 2, 16, 0, 100);
    assert_eq!((f.width, f.height), (3, 2));
    assert_eq!(&f.pixels[..4], &[9, 7, 0, 255], "RGBA, opaque");
    assert_eq!(blue(&f), vec![0, 1, 2, 3, 4, 5]);
    // A quarter turn clockwise: the left column becomes the top row.
    let f = bgra_frame(&src, 3, 2, 16, 1, 100);
    assert_eq!((f.width, f.height), (2, 3));
    assert_eq!(blue(&f), vec![3, 0, 4, 1, 5, 2]);
    let f = bgra_frame(&src, 3, 2, 16, 2, 100);
    assert_eq!(blue(&f), vec![5, 4, 3, 2, 1, 0]);
    let f = bgra_frame(&src, 3, 2, 16, 3, 100);
    assert_eq!(blue(&f), vec![2, 5, 1, 4, 0, 3]);
    // Twice as big as wanted: every other pixel.
    let f = bgra_frame(&src, 3, 2, 16, 0, 1);
    assert_eq!((f.width, f.height), (1, 1));
    assert_eq!(quarter_turns(0.0, 1.0, -1.0, 0.0), 1);
    assert_eq!(quarter_turns(1.0, 0.0, 0.0, 1.0), 0);
    assert_eq!(quarter_turns(-1.0, 0.0, 0.0, -1.0), 2);
    assert_eq!(quarter_turns(0.0, -1.0, 1.0, 0.0), 3);
}
