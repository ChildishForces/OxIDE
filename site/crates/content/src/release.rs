//! The build offered for download: `content/release.json`, which
//! `cargo xtask site pack` writes from a release's disk image (its name,
//! size and SHA-256, and the app's version and minimum macOS from its
//! `Info.plist`) and `npm run content` puts in place.

use std::sync::LazyLock;

pub use crate::types::Release;

pub const SOURCE: &str = include_str!("../../../content/release.json");

static RELEASE: LazyLock<Release> = LazyLock::new(|| {
    serde_json::from_str(SOURCE).unwrap_or_else(|e| panic!("content/release.json: {e}"))
});

pub fn current() -> &'static Release {
    &RELEASE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_release_reads() {
        let r = current();
        assert!(!r.version.is_empty() && r.file.ends_with(".dmg"), "{r:?}");
        assert_eq!(r.sha256.len(), 64, "{r:?}");
        assert!(r.size > 0);
    }
}
