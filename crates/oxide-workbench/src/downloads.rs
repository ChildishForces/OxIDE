//! Servers' downloads (D-463): an archive a language names
//! ([`ServerDownload`]) fetched into the cache once the user agrees, on a
//! worker: `curl` (macOS, Linux and Windows 10+ ship it; Rust's HTTP
//! clients need a C TLS library), checked against its SHA-256, unpacked
//! (zip, or tar.gz) into a folder beside the final one, a lone top folder
//! flattened, unused parts pruned, then moved into place and marked
//! complete. Analysis starts the server on the wake after it's done.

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
    let mut child = std::process::Command::new("curl")
        .args([
            "--fail",
            "--location",
            "--silent",
            "--show-error",
            "--output",
        ])
        .arg(&archive)
        .arg(file.url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("can't run curl: {e}"))?;
    // Progress from the file's size, twice a second.
    let ok = loop {
        if let Some(code) = child.try_wait().map_err(|e| e.to_string())? {
            break code.success();
        }
        if file.bytes > 0 {
            let got = std::fs::metadata(&archive).map_or(0, |m| m.len());
            if let Ok(mut s) = status.lock() {
                *s = Status::Running(Some((got as f32 / file.bytes as f32).min(1.0)));
            }
            tick();
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    };
    if !ok {
        let mut err = String::new();
        if let Some(mut e) = child.stderr.take() {
            let _ = e.read_to_string(&mut err);
        }
        let _ = std::fs::remove_file(&archive);
        return Err(format!("downloading {} failed: {}", file.url, err.trim()));
    }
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

/// Unpack `archive` (named by `url`'s ending) into `into`, keeping Unix
/// permissions (launchers and runtimes must stay executable).
pub fn unpack(archive: &Path, url: &str, into: &Path) -> Result<(), String> {
    std::fs::create_dir_all(into).map_err(|e| e.to_string())?;
    let f = std::fs::File::open(archive).map_err(|e| e.to_string())?;
    if url.ends_with(".tar.gz") || url.ends_with(".tgz") {
        let mut a = tar::Archive::new(flate2::read::GzDecoder::new(f));
        a.set_preserve_permissions(true);
        a.unpack(into)
            .map_err(|e| format!("couldn't unpack {}: {e}", archive.display()))
    } else {
        let mut z = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
        z.extract(into)
            .map_err(|e| format!("couldn't unpack {}: {e}", archive.display()))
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

    /// The whole way, through curl (a `file://` URL): fetched, checked,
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
