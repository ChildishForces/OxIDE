//! Pictures and videos a phone uploads for a prompt (D-1797355232).
//!
//! An upload is written under the data folder's `media/incoming/` as its
//! chunks arrive, hashed as it goes, and held for its connection by its
//! SHA-256. A prompt's act, once every other check has passed, claims the
//! uploads it names: each moves to `media/<hash>/<name>`, where the
//! session's message links it. Uploads never claimed are deleted when
//! the connection ends. Uploads aren't signed (the act that names them
//! is), so one connection holds at most [`MAX_HELD`] bytes of them.

use std::collections::HashMap;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};

use oxide_companion_proto::MediaRef;

/// Bytes of unclaimed uploads one connection may hold: 256 MiB.
pub const MAX_HELD: u64 = 256 << 20;

/// A picture or video a prompt carries, where the Mac keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Media {
    pub path: PathBuf,
    /// The name the phone gave it.
    pub name: String,
    pub media_type: String,
}

/// One connection's uploads.
pub(crate) struct Uploads {
    dir: PathBuf,
    conn: u64,
    open: Option<Open>,
    done: HashMap<[u8; 32], Done>,
    /// Why the last upload failed, for the prompt's refusal.
    failed: Option<String>,
}

struct Open {
    upload: u64,
    file: File,
    path: PathBuf,
    name: String,
    media_type: String,
    size: u64,
    written: u64,
    hash: ring::digest::Context,
}

struct Done {
    path: PathBuf,
    name: String,
    media_type: String,
    size: u64,
}

impl Uploads {
    /// `dir` is the data folder's `media`.
    pub(crate) fn new(dir: PathBuf, conn: u64) -> Self {
        Self {
            dir,
            conn,
            open: None,
            done: HashMap::new(),
            failed: None,
        }
    }

    fn incoming(&self) -> PathBuf {
        self.dir.join("incoming")
    }

    fn held(&self) -> u64 {
        self.done.values().map(|d| d.size).sum::<u64>() + self.open.as_ref().map_or(0, |o| o.size)
    }

    fn fail(&mut self, why: &str) {
        if let Some(o) = self.open.take() {
            drop(o.file);
            let _ = std::fs::remove_file(&o.path);
        }
        self.failed = Some(why.to_string());
    }

    /// An upload begins (dropping one left unfinished).
    pub(crate) fn start(&mut self, upload: u64, name: &str, media_type: &str, size: u64) {
        if self.open.is_some() {
            self.fail("A picture or video was cut short. Send it again.");
        }
        if self.held() + size > MAX_HELD {
            self.fail("Too many pictures and videos at once. Send fewer.");
            return;
        }
        let path = self.incoming().join(format!("{}-{upload}.part", self.conn));
        let file = std::fs::create_dir_all(self.incoming()).and_then(|_| File::create(&path));
        match file {
            Ok(file) => {
                self.open = Some(Open {
                    upload,
                    file,
                    path,
                    name: name.to_string(),
                    media_type: media_type.to_string(),
                    size,
                    written: 0,
                    hash: ring::digest::Context::new(&ring::digest::SHA256),
                });
            }
            Err(e) => self.fail(&format!("The Mac couldn't keep it ({e}).")),
        }
    }

    /// Whether `len` more bytes of `upload` are what's awaited.
    pub(crate) fn expects(&self, upload: u64, len: usize) -> bool {
        self.open
            .as_ref()
            .is_some_and(|o| o.upload == upload && o.written + len as u64 <= o.size)
    }

    /// The next bytes of `upload`. Bytes for an upload that isn't open
    /// (one that failed) are dropped.
    pub(crate) fn chunk(&mut self, upload: u64, data: &[u8]) {
        let Some(o) = self.open.as_mut().filter(|o| o.upload == upload) else {
            return;
        };
        if o.written + data.len() as u64 > o.size {
            return self.fail("A picture or video was longer than it said.");
        }
        if let Err(e) = o.file.write_all(data) {
            return self.fail(&format!("The Mac couldn't keep it ({e})."));
        }
        o.hash.update(data);
        o.written += data.len() as u64;
        if o.written < o.size {
            return;
        }
        let o = self.open.take().expect("open above");
        drop(o.file);
        let sha: [u8; 32] = o
            .hash
            .finish()
            .as_ref()
            .try_into()
            .expect("SHA-256 is 32 bytes");
        if self.done.contains_key(&sha) {
            let _ = std::fs::remove_file(&o.path);
            return;
        }
        let path = self.incoming().join(format!("{}-{}", self.conn, hex(&sha)));
        if let Err(e) = std::fs::rename(&o.path, &path) {
            let _ = std::fs::remove_file(&o.path);
            return self.fail(&format!("The Mac couldn't keep it ({e})."));
        }
        self.done.insert(
            sha,
            Done {
                path,
                name: o.name,
                media_type: o.media_type,
                size: o.size,
            },
        );
    }

    /// The uploads `refs` name, moved to where the session keeps them; or
    /// why not, when any isn't here whole (nothing is moved then).
    pub(crate) fn claim(&mut self, refs: &[MediaRef]) -> Result<Vec<Media>, String> {
        if refs.iter().any(|r| !self.done.contains_key(&r.sha256)) {
            return Err(self.failed.clone().unwrap_or_else(|| {
                "A picture or video didn't reach the Mac whole. Send it again.".into()
            }));
        }
        let mut out = Vec::new();
        for r in refs {
            let d = self.done.remove(&r.sha256).expect("checked above");
            let folder = self.dir.join(hex(&r.sha256));
            let path = folder.join(file_name(&d.name, &d.media_type));
            let kept = std::fs::create_dir_all(&folder).and_then(|_| {
                if path.exists() {
                    // The same picture sent before.
                    std::fs::remove_file(&d.path)
                } else {
                    std::fs::rename(&d.path, &path)
                }
            });
            if let Err(e) = kept {
                let _ = std::fs::remove_file(&d.path);
                return Err(format!("The Mac couldn't keep it ({e})."));
            }
            out.push(Media {
                path,
                name: d.name,
                media_type: d.media_type,
            });
        }
        Ok(out)
    }
}

impl Drop for Uploads {
    fn drop(&mut self) {
        if let Some(o) = self.open.take() {
            drop(o.file);
            let _ = std::fs::remove_file(&o.path);
        }
        for d in self.done.values() {
            let _ = std::fs::remove_file(&d.path);
        }
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

/// A safe file name from the phone's: no folders, no hidden or reserved
/// names, no control characters, and an extension from its type when it
/// has none.
pub(crate) fn file_name(name: &str, media_type: &str) -> String {
    let base = Path::new(name)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    let mut clean: String = base
        .chars()
        .filter(|c| !c.is_control() && !"/\\:*?\"<>|".contains(*c))
        .take(100)
        .collect();
    clean = clean.trim().trim_start_matches('.').trim().to_string();
    let kind = media_type.split('/').next().unwrap_or("");
    if clean.is_empty() {
        clean = if kind == "video" { "video" } else { "picture" }.into();
    }
    if Path::new(&clean).extension().is_none() {
        let ext = match media_type {
            "image/jpeg" => "jpg",
            "image/png" => "png",
            "image/heic" => "heic",
            "image/gif" => "gif",
            "image/webp" => "webp",
            "video/quicktime" => "mov",
            "video/mp4" => "mp4",
            _ => media_type
                .split('/')
                .nth(1)
                .unwrap_or("bin")
                .trim_start_matches("x-"),
        };
        clean = format!("{clean}.{ext}");
    }
    clean
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sha(data: &[u8]) -> [u8; 32] {
        ring::digest::digest(&ring::digest::SHA256, data)
            .as_ref()
            .try_into()
            .unwrap()
    }

    /// A fresh folder of the test's own.
    fn dir() -> PathBuf {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let d = std::env::temp_dir().join(format!(
            "oxide-media-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn an_upload_in_chunks_is_claimed_by_its_hash_and_moved() {
        let d = dir();
        let mut u = Uploads::new(d.join("media"), 3);
        u.start(1, "IMG_0001.HEIC", "image/heic", 6);
        u.chunk(1, b"abc");
        u.chunk(1, b"def");
        let got = u
            .claim(&[MediaRef {
                sha256: sha(b"abcdef"),
            }])
            .unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].name, "IMG_0001.HEIC");
        assert_eq!(std::fs::read(&got[0].path).unwrap(), b"abcdef");
        assert!(got[0].path.ends_with("IMG_0001.HEIC"));
        // Claimed once.
        assert!(
            u.claim(&[MediaRef {
                sha256: sha(b"abcdef")
            }])
            .is_err()
        );
    }

    #[test]
    fn what_is_cut_short_too_long_or_too_much_is_not_kept() {
        let d = dir();
        let mut u = Uploads::new(d.join("media"), 3);
        u.start(1, "a.png", "image/png", 4);
        u.chunk(1, b"abcde");
        let e = u.claim(&[MediaRef {
            sha256: sha(b"abcde"),
        }]);
        assert!(e.unwrap_err().contains("longer"));
        u.start(2, "b.png", "image/png", 4);
        u.chunk(2, b"ab");
        u.start(3, "c.png", "image/png", 2);
        let e = u.claim(&[MediaRef { sha256: sha(b"ab") }]);
        assert!(e.unwrap_err().contains("cut short"));
        u.start(4, "d.mov", "video/quicktime", MAX_HELD + 1);
        assert!(u.open.is_none());
        // Nothing is left behind once the connection ends.
        drop(u);
        let left: Vec<_> = std::fs::read_dir(d.join("media/incoming"))
            .unwrap()
            .collect();
        assert!(left.is_empty(), "{left:?}");
    }

    #[test]
    fn unclaimed_uploads_are_deleted_with_the_connection() {
        let d = dir();
        let mut u = Uploads::new(d.join("media"), 3);
        u.start(1, "a.png", "image/png", 2);
        u.chunk(1, b"ab");
        assert_eq!(
            std::fs::read_dir(d.join("media/incoming")).unwrap().count(),
            1
        );
        drop(u);
        assert_eq!(
            std::fs::read_dir(d.join("media/incoming")).unwrap().count(),
            0
        );
    }

    #[test]
    fn names_from_the_phone_are_made_safe() {
        assert_eq!(file_name("../../etc/passwd", "image/png"), "passwd.png");
        assert_eq!(file_name(".hidden", "image/jpeg"), "hidden.jpg");
        assert_eq!(file_name("", "video/quicktime"), "video.mov");
        assert_eq!(file_name("a\u{7}b:c.mp4", "video/mp4"), "abc.mp4");
        assert_eq!(file_name("clip", "video/x-matroska"), "clip.matroska");
    }
}
