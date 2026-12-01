//! Servers' downloads (D-463): an archive a language names
//! ([`ServerDownload`]) fetched into the cache once the user agrees, on a
//! worker: through OxIDE's HTTP client (`oxide-net`, D-767; `curl` before),
//! streamed to a file with its progress, checked against its SHA-256, unpacked
//! (zip, tar, tar.gz or tar.bz2) into a folder beside the final one, a
//! lone top folder flattened, unused parts pruned, then moved into place
//! and marked complete. Analysis starts the server on the wake after it's done.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use oxide_ui::Waker;

use crate::language::{DownloadFile, ServerDownload};

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    /// Under way: how much of it has come (0 to 1), if its size is known.
    Running(Option<f32>),
    Done,
    Failed(String),
}

/// The downloads under way or finished in this session, by folder.
#[derive(Default)]
pub struct Downloads {
    jobs: HashMap<&'static str, Arc<Mutex<Status>>>,
}

impl Downloads {
    /// `d`'s status, if it's been started.
    pub fn status(&self, d: &ServerDownload) -> Option<Status> {
        self.jobs
            .get(d.folder)
            .map(|s| s.lock().map(|s| s.clone()).unwrap_or(Status::Running(None)))
    }

    /// Start `d` (once); `waker` wakes the UI as it goes and when it ends.
    pub fn start(&mut self, d: &ServerDownload, waker: &Waker) {
        if self.jobs.contains_key(d.folder) {
            return;
        }
        let status = Arc::new(Mutex::new(Status::Running(None)));
        self.jobs.insert(d.folder, status.clone());
        let (d, w) = (d.clone(), waker.clone());
        let _ = std::thread::Builder::new()
            .name("server-download".into())
            .spawn(move || {
                let tick = || w.wake();
                let result = match (d.file(), d.dir()) {
                    (Some(file), Some(dir)) => fetch(&d, file, &dir, &status, &tick),
                    (None, _) => Err(format!(
                        "{} isn't available for this machine ({} {})",
                        d.what,
                        std::env::consts::OS,
                        std::env::consts::ARCH
                    )),
                    (_, None) => Err("there's no data folder to keep it in".into()),
                };
                if let Ok(mut s) = status.lock() {
                    *s = match result {
                        Ok(()) => Status::Done,
                        Err(e) => Status::Failed(e),
                    };
                }
                w.wake();
            });
    }
}

/// Download, check, unpack and place `d` in `dir`.
fn fetch(
    d: &ServerDownload,
    file: &DownloadFile,
    dir: &Path,
    status: &Arc<Mutex<Status>>,
    tick: &dyn Fn(),
) -> Result<(), String> {
    let parent = dir.parent().ok_or("no folder for downloads")?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let archive = parent.join(format!("{}.download", d.folder));
    // Progress from the size the server gives, else the one the language
    // gives; the UI woken at most twice a second.
    let mut shown: Option<std::time::Instant> = None;
    download(file.url)
        .download(&archive, &mut |p| {
            let total = p.total.or((file.bytes > 0).then_some(file.bytes));
            let Some(total) = total.filter(|t| *t > 0) else {
                return;
            };
            if shown.is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(500))
                && p.got < total
            {
                return;
            }
            shown = Some(std::time::Instant::now());
            if let Ok(mut s) = status.lock() {
                *s = Status::Running(Some((p.got as f32 / total as f32).min(1.0)));
            }
            tick();
        })
        .map_err(|e| format!("downloading {} failed: {e}", file.url))?;
    let digest = digest(&archive, file.checksum.len() == 128)?;
    if !digest.eq_ignore_ascii_case(file.checksum) {
        let _ = std::fs::remove_file(&archive);
        return Err(format!(
            "{} didn't match its checksum (got {digest})",
            file.url
        ));
    }
    let staging = parent.join(format!("{}.unpacking", d.folder));
    let _ = std::fs::remove_dir_all(&staging);
    unpack(&archive, file.url, &staging)?;
    let _ = std::fs::remove_file(&archive);
    let top = flattened(&staging);
    for p in &d.prune {
        let path = top.join(p);
        let _ = std::fs::remove_dir_all(&path).or_else(|_| std::fs::remove_file(&path));
    }
    let _ = std::fs::remove_dir_all(dir);
    std::fs::rename(&top, dir).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::write(dir.join(".complete"), file.checksum).map_err(|e| e.to_string())
}

/// A download's request (servers, components, agents): redirects
/// followed, no overall limit but a minute without a byte ends it, 4 GB
/// at most; a `file://` URL read (local mirrors, tests).
pub fn download(url: &str) -> oxide_net::Request {
    oxide_net::Request::get(url)
        .allow_file(true)
        .timeout(None)
        .stall_timeout(Some(std::time::Duration::from_secs(60)))
        .max_bytes(4 << 30)
}

/// The file's SHA-256, in lower-case hex.
pub fn sha256(path: &Path) -> Result<String, String> {
    digest(path, false)
}

/// The file's SHA-256, or SHA-512 if `long`, in lower-case hex.
pub fn digest(path: &Path, long: bool) -> Result<String, String> {
    use sha2::Digest;
    fn hash<D: sha2::Digest>(mut h: D, f: &mut std::fs::File) -> Result<String, String> {
        let mut buf = vec![0u8; 1 << 20];
        loop {
            let n = f.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
        }
        Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
    }
    let mut f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    if long {
        hash(sha2::Sha512::new(), &mut f)
    } else {
        hash(sha2::Sha256::new(), &mut f)
    }
}

/// The kinds of archive [`unpack`] knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Zip,
    TarGz,
    TarBz2,
    Tar,
}

/// What `archive` is: by `url`'s ending, else by its first bytes (a zip's
/// `PK`, gzip's `1f 8b`, bzip2's `BZh`, a tar's `ustar` at 257). `None`:
/// not an archive (a program on its own).
pub fn kind(archive: &Path, url: &str) -> Option<Kind> {
    let u = url
        .split(['?', '#'])
        .next()
        .unwrap_or(url)
        .to_ascii_lowercase();
    if u.ends_with(".zip") {
        return Some(Kind::Zip);
    }
    if u.ends_with(".tar.gz") || u.ends_with(".tgz") {
        return Some(Kind::TarGz);
    }
    if u.ends_with(".tar.bz2") || u.ends_with(".tbz2") || u.ends_with(".tbz") {
        return Some(Kind::TarBz2);
    }
    if u.ends_with(".tar") {
        return Some(Kind::Tar);
    }
    let mut head = [0u8; 262];
    let n = std::fs::File::open(archive)
        .and_then(|mut f| {
            let mut n = 0;
            while n < head.len() {
                match f.read(&mut head[n..])? {
                    0 => break,
                    k => n += k,
                }
            }
            Ok(n)
        })
        .unwrap_or(0);
    let head = &head[..n];
    if head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06") {
        Some(Kind::Zip)
    } else if head.starts_with(&[0x1f, 0x8b]) {
        Some(Kind::TarGz)
    } else if head.starts_with(b"BZh") {
        Some(Kind::TarBz2)
    } else if head.len() >= 262 && &head[257..262] == b"ustar" {
        Some(Kind::Tar)
    } else {
        None
    }
}

/// Whether `archive` is one [`unpack`] knows (else it's a lone program).
pub fn is_archive(archive: &Path, url: &str) -> bool {
    kind(archive, url).is_some()
}

/// Unpack `archive` (named by `url`'s ending, else known by its first
/// bytes: zip, tar, tar.gz, tar.bz2) into `into`, keeping Unix
/// permissions (launchers and runtimes must stay executable).
pub fn unpack(archive: &Path, url: &str, into: &Path) -> Result<(), String> {
    std::fs::create_dir_all(into).map_err(|e| e.to_string())?;
    let f = std::fs::File::open(archive).map_err(|e| e.to_string())?;
    let fail = |e: std::io::Error| format!("couldn't unpack {}: {e}", archive.display());
    let untar = |r: Box<dyn Read>| {
        let mut a = tar::Archive::new(r);
        a.set_preserve_permissions(true);
        a.unpack(into).map_err(fail)
    };
    match kind(archive, url) {
        Some(Kind::TarGz) => untar(Box::new(flate2::read::GzDecoder::new(f))),
        Some(Kind::TarBz2) => untar(Box::new(bzip2::read::BzDecoder::new(f))),
        Some(Kind::Tar) => untar(Box::new(f)),
        Some(Kind::Zip) | None => {
            let mut z = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
            z.extract(into)
                .map_err(|e| format!("couldn't unpack {}: {e}", archive.display()))
        }
    }
}

/// The folder whose contents are the server: `dir` itself, or its one
/// subfolder when that's all it holds (`kotlin-server-271/…`).
fn flattened(dir: &Path) -> PathBuf {
    let entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().is_some_and(|n| n != "__MACOSX"))
        .collect();
    match entries.as_slice() {
        [only] if only.is_dir() => only.clone(),
        _ => dir.to_path_buf(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let d = std::env::temp_dir().join(format!("oxide-dl-{name}-{nanos}"));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A zip with one top folder unpacks flattened, an executable stays
    /// executable, and the checksum is the file's.
    #[test]
    fn unpacks_and_flattens() {
        use std::io::Write;
        let dir = temp("zip");
        let zip_path = dir.join("server.zip");
        {
            let f = std::fs::File::create(&zip_path).unwrap();
            let mut z = zip::ZipWriter::new(f);
            let exec = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
            z.start_file("server-1.0/bin/run", exec).unwrap();
            z.write_all(b"#!/bin/sh\n").unwrap();
            z.start_file(
                "server-1.0/lib/a.jar",
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
            z.write_all(b"jar").unwrap();
            z.finish().unwrap();
        }
        let out = dir.join("out");
        unpack(&zip_path, "https://x/server.zip", &out).unwrap();
        let top = flattened(&out);
        assert!(top.ends_with("server-1.0"));
        assert!(top.join("lib/a.jar").is_file());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(top.join("bin/run"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o111, 0o111, "still executable");
        }
        let empty = dir.join("empty");
        std::fs::write(&empty, b"").unwrap();
        assert_eq!(
            sha256(&empty).unwrap(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// The whole way, through the HTTP client (a `file://` URL): fetched, checked,
    /// unpacked, flattened, pruned, placed and marked complete; a wrong
    /// checksum leaves nothing behind.
    #[test]
    fn fetches_checks_and_places() {
        use std::io::Write;
        let dir = temp("fetch");
        let archive = dir.join("srv.zip");
        {
            let mut z = zip::ZipWriter::new(std::fs::File::create(&archive).unwrap());
            let o = zip::write::SimpleFileOptions::default();
            z.start_file("srv-2/bin/run", o).unwrap();
            z.write_all(b"run").unwrap();
            z.start_file("srv-2/docs/big.txt", o).unwrap();
            z.write_all(b"unused").unwrap();
            z.finish().unwrap();
        }
        let sha = sha256(&archive).unwrap();
        let url: &'static str = Box::leak(format!("file://{}", archive.display()).into_boxed_str());
        let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
        let d = |sha: &str| ServerDownload {
            what: "srv",
            folder: "srv-2",
            files: vec![DownloadFile {
                os: "any",
                arch: "any",
                url,
                checksum: leak(sha.to_string()),
                bytes: 0,
            }],
            prune: vec!["docs"],
        };
        let status = Arc::new(Mutex::new(Status::Running(None)));
        let place = dir.join("downloads/srv-2");
        let good = d(&sha);
        fetch(&good, good.file().unwrap(), &place, &status, &|| {}).unwrap();
        assert!(place.join("bin/run").is_file());
        assert!(!place.join("docs").exists(), "pruned");
        assert!(place.join(".complete").is_file());
        assert!(
            !dir.join("downloads/srv-2.download").exists(),
            "archive removed"
        );

        let other = dir.join("downloads/other");
        let bad = d("00");
        let e = fetch(&bad, bad.file().unwrap(), &other, &status, &|| {}).unwrap_err();
        assert!(e.contains("checksum"), "{e}");
        assert!(!other.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// tar.bz2 (by its name or its first bytes) unpacks, executables kept;
    /// a lone program isn't taken for an archive (D-707).
    #[test]
    fn unpacks_bzip2_tars_and_knows_programs() {
        let dir = temp("bz2");
        let path = dir.join("a.tar.bz2");
        {
            let f = std::fs::File::create(&path).unwrap();
            let bz = bzip2::write::BzEncoder::new(f, bzip2::Compression::default());
            let mut t = tar::Builder::new(bz);
            let mut h = tar::Header::new_gnu();
            h.set_size(3);
            h.set_mode(0o755);
            h.set_cksum();
            t.append_data(&mut h, "goose/bin/goose", &b"run"[..])
                .unwrap();
            t.into_inner().unwrap().finish().unwrap();
        }
        assert_eq!(kind(&path, "https://x/a.tar.bz2"), Some(Kind::TarBz2));
        // By its bytes, its name saying nothing.
        assert_eq!(kind(&path, "https://x/download"), Some(Kind::TarBz2));
        let out = dir.join("out");
        unpack(&path, "https://x/download", &out).unwrap();
        assert_eq!(std::fs::read(out.join("goose/bin/goose")).unwrap(), b"run");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(out.join("goose/bin/goose"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o111, 0o111);
        }
        let program = dir.join("muse");
        std::fs::write(&program, b"\x7fELF\x02\x01 a program").unwrap();
        assert!(!is_archive(&program, "https://x/muse-code-darwin-arm64"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn picks_the_file_for_this_machine() {
        let d = ServerDownload {
            what: "x",
            folder: "x-1",
            files: vec![
                DownloadFile {
                    os: "plan9",
                    arch: "any",
                    url: "a",
                    checksum: "",
                    bytes: 0,
                },
                DownloadFile {
                    os: "any",
                    arch: "any",
                    url: "b",
                    checksum: "",
                    bytes: 0,
                },
            ],
            prune: Vec::new(),
        };
        assert_eq!(d.file().unwrap().url, "b");
    }

    /// SHA-512 too (JetBrains Runtime's checksums, D-477).
    #[test]
    fn sha512_digests() {
        let dir = temp("sha512");
        let empty = dir.join("empty");
        std::fs::write(&empty, b"").unwrap();
        assert_eq!(
            digest(&empty, true).unwrap(),
            "cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce\
             47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
