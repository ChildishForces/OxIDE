//! Thumbnails of pictures and videos (D-1137): AVFoundation's and
//! ImageIO's on macOS, none elsewhere. Tests run in the crate's folder.

use std::path::Path;

fn video() -> &'static Path {
    Path::new("tests/data/red-64x48.mp4")
}

fn tiff() -> &'static Path {
    Path::new("tests/data/blue-64x48.tiff")
}

#[cfg(target_os = "macos")]
#[test]
fn a_frame_of_the_video_at_most_the_size_asked() {
    let f = oxide_ui::video_frame(video(), 512).expect("a frame");
    assert_eq!((f.width, f.height), (64, 48));
    // The middle pixel: the video's red (H.264 shifts colours slightly).
    let i = ((24 * 64 + 32) * 4) as usize;
    let p = &f.pixels[i..i + 4];
    assert!(p[0] > 170 && p[1] < 70 && p[2] < 70 && p[3] == 255, "{p:?}");
    // Shrunk to fit the size asked, its shape kept.
    let small = oxide_ui::video_frame(video(), 32).expect("a frame");
    assert_eq!((small.width, small.height), (32, 24));
}

#[test]
fn not_a_video_has_no_frame() {
    assert!(oxide_ui::video_frame(tiff(), 64).is_none());
    assert!(oxide_ui::video_frame(Path::new("/nonexistent/clip.mp4"), 64).is_none());
}

#[cfg(target_os = "macos")]
#[test]
fn a_picture_the_rust_decoders_cant_read_through_image_io() {
    let f = oxide_ui::image_frame(tiff(), 512).expect("a picture");
    assert_eq!((f.width, f.height), (64, 48));
    let p = &f.pixels[0..4];
    assert!(p[2] > 170 && p[0] < 70 && p[3] == 255, "{p:?}");
    let small = oxide_ui::image_frame(tiff(), 32).expect("a picture");
    assert_eq!((small.width, small.height), (32, 24));
    assert!(oxide_ui::image_frame(Path::new("tests/data"), 64).is_none());
    assert!(oxide_ui::image_frame(Path::new("/nonexistent/a.heic"), 64).is_none());
}
