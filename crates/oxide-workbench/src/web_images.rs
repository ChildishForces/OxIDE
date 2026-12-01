//! Images from the web for previews (D-766, D-768): what a Markdown
//! preview's `![](https://…)` and `<img src="https://…">` name, fetched as
//! IntelliJ's browser-based preview fetches them, through OxIDE's HTTP
//! client on workers (at most four at once), never on the UI thread.
//!
//! - **What's sent:** a GET of the image's URL with OxIDE's generic
//!   User-Agent; nothing about the user or the document.
//! - **Limits:** 16 MB an image, 30 s a request, ten redirects.
//! - **Kept:** in memory for the session (64 MB at most, the oldest let go
//!   first), and on disk in the cache folder (`cache/web-images/`, 32 MB at
//!   most, the oldest removed first) for an hour, or for as long as it's
//!   there when the network fails (offline, a README shows the images it
//!   showed before).
//! - **Off** until the app turns it on ([`set_enabled`]): tests and
//!   headless snapshots don't fetch, unless a snapshot asks
//!   (`OXIDE_WEB_IMAGES=1`).
//! - **Safe Mode** doesn't stop it: fetching and decoding an image runs
//!   none of the project's code.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime};

/// The largest image fetched.
pub const MAX_BYTES: u64 = 16 << 20;
/// How long a request may take.
const TIMEOUT: Duration = Duration::from_secs(30);
/// What the session keeps in memory.
const MEMORY_BYTES: usize = 64 << 20;
/// What the disk cache keeps.
const DISK_BYTES: u64 = 32 << 20;
/// How long a copy on disk is used without asking again.
const FRESH: Duration = Duration::from_secs(3600);
/// Fetches at once.
const WORKERS: usize = 4;

static ENABLED: AtomicBool = AtomicBool::new(false);

/// Turn fetching on or off (off to start).
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// The URL an image's `src` names on the web: `http(s)://…`, or `//host/…`
/// (as HTTPS); `None` for anything else (a file, `data:`).
pub fn web_url(src: &str) -> Option<String> {
    let t = src.trim();
    let lower = t.get(..8).unwrap_or(t).to_ascii_lowercase();
    if lower.starts_with("https://") || lower.starts_with("http://") {
        Some(t.to_string())
    } else if let Some(rest) = t.strip_prefix("//") {
        (!rest.is_empty()).then(|| format!("https://{rest}"))
    } else {
        None
    }
}

/// Whether `bytes` are an SVG (its text) rather than a raster image.
pub fn looks_svg(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(1024)];
    let text = String::from_utf8_lossy(head);
    let t = text.trim_start_matches('\u{feff}').trim_start();
    (t.starts_with("<?xml")
        || t.starts_with("<svg")
        || t.starts_with("<!--")
        || t.starts_with("<!DOCTYPE"))
        && text.contains("<svg")
}

/// Fetch `url`'s bytes: `Err` says why not.
pub type Fetcher = Arc<dyn Fn(&str) -> Result<Vec<u8>, String> + Send + Sync>;

/// The HTTP client's fetch of an image.
fn http(url: &str) -> Result<Vec<u8>, String> {
    oxide_net::Request::get(url)
        .header("Accept", "image/*,*/*;q=0.8")
        .timeout(Some(TIMEOUT))
        .max_bytes(MAX_BYTES)
        .bytes()
        .map_err(|e| e.to_string())
}

/// Fetches images, keeping them in memory and on disk.
pub struct WebImages {
    fetch: Fetcher,
    disk: Option<PathBuf>,
    memory: Mutex<Memory>,
    queue: Mutex<(VecDeque<Job>, usize)>,
}

type Job = (String, Box<dyn FnOnce(Result<Arc<Vec<u8>>, String>) + Send>);

#[derive(Default)]
struct Memory {
    images: HashMap<String, Arc<Vec<u8>>>,
    order: VecDeque<String>,
    bytes: usize,
}

impl WebImages {
    pub fn new(fetch: Fetcher, disk: Option<PathBuf>) -> Self {
        Self {
            fetch,
            disk,
            memory: Mutex::default(),
            queue: Mutex::default(),
        }
    }

    /// The app's: the HTTP client, kept in the cache folder.
    pub fn shared() -> &'static WebImages {
        static SHARED: OnceLock<WebImages> = OnceLock::new();
        SHARED.get_or_init(|| {
            WebImages::new(
                Arc::new(http),
                crate::state::cache_dir().map(|d| d.join("web-images")),
            )
        })
    }

    /// `url`'s bytes, on a worker: `done` is called there with them.
    pub fn request(
        &'static self,
        url: String,
        done: impl FnOnce(Result<Arc<Vec<u8>>, String>) + Send + 'static,
    ) {
        let mut q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        q.0.push_back((url, Box::new(done)));
        if q.1 >= WORKERS {
            return;
        }
        q.1 += 1;
        drop(q);
        let spawned = std::thread::Builder::new()
            .name("web-image".into())
            .spawn(move || {
                loop {
                    let job = {
                        let mut q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
                        match q.0.pop_front() {
                            Some(j) => j,
                            None => {
                                q.1 -= 1;
                                return;
                            }
                        }
                    };
                    let (url, done) = job;
                    done(self.get(&url));
                }
            });
        if spawned.is_err() {
            self.queue.lock().unwrap_or_else(|e| e.into_inner()).1 -= 1;
        }
    }

    /// `url`'s bytes (blocking): from memory, a fresh copy on disk, the
    /// network, or (the network failing) any copy on disk.
    pub fn get(&self, url: &str) -> Result<Arc<Vec<u8>>, String> {
        if let Some(b) = self
            .memory
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .images
            .get(url)
        {
            return Ok(b.clone());
        }
        let path = self.disk.as_ref().map(|d| d.join(key(url)));
        let fresh = path.as_ref().and_then(|p| read_cached(p, Some(FRESH)));
        let bytes = match fresh {
            Some(b) => b,
            None => match (self.fetch)(url) {
                Ok(b) if b.len() as u64 > MAX_BYTES => {
                    return Err(format!("{url} is larger than 16 MB"));
                }
                Ok(b) => {
                    if let (Some(dir), Some(p)) = (&self.disk, &path) {
                        keep(dir, p, &b);
                    }
                    b
                }
                Err(e) => match path.as_ref().and_then(|p| read_cached(p, None)) {
                    Some(b) => b,
                    None => return Err(e),
                },
            },
        };
        let bytes = Arc::new(bytes);
        self.remember(url, bytes.clone());
        Ok(bytes)
    }

    fn remember(&self, url: &str, bytes: Arc<Vec<u8>>) {
        let mut m = self.memory.lock().unwrap_or_else(|e| e.into_inner());
        if bytes.len() > MEMORY_BYTES || m.images.contains_key(url) {
            return;
        }
        m.bytes += bytes.len();
        m.images.insert(url.to_string(), bytes);
        m.order.push_back(url.to_string());
        while m.bytes > MEMORY_BYTES {
            let Some(old) = m.order.pop_front() else {
                break;
            };
            if let Some(b) = m.images.remove(&old) {
                m.bytes -= b.len();
            }
        }
    }
}

/// A URL's file name in the cache: its SHA-256.
fn key(url: &str) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(url.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A cached copy, if there and (with `fresh`) younger than that.
fn read_cached(path: &Path, fresh: Option<Duration>) -> Option<Vec<u8>> {
    let m = std::fs::metadata(path).ok()?;
    if let Some(f) = fresh {
        let age = SystemTime::now().duration_since(m.modified().ok()?).ok()?;
        if age >= f {
            return None;
        }
    }
    std::fs::read(path).ok()
}

/// Keep `bytes` at `path` in `dir` (written whole, then renamed), then
/// remove the oldest copies until the folder is within [`DISK_BYTES`].
fn keep(dir: &Path, path: &Path, bytes: &[u8]) {
    if bytes.len() as u64 > DISK_BYTES || std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    if std::fs::write(&tmp, bytes).is_err() || std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return;
    }
    let mut files: Vec<(SystemTime, u64, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            m.is_file().then(|| {
                (
                    m.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                    m.len(),
                    e.path(),
                )
            })
        })
        .collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    files.sort_by_key(|f| f.0);
    for (_, len, p) in files {
        if total <= DISK_BYTES {
            break;
        }
        if p != path && std::fs::remove_file(&p).is_ok() {
            total -= len;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("oxide-webimg-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn web_urls_and_svg() {
        assert_eq!(
            web_url("https://a/b.png").as_deref(),
            Some("https://a/b.png")
        );
        assert_eq!(web_url(" HTTP://a/b").as_deref(), Some("HTTP://a/b"));
        assert_eq!(web_url("//a/b.svg").as_deref(), Some("https://a/b.svg"));
        assert_eq!(web_url("docs/a.png"), None);
        assert_eq!(web_url("data:image/png;base64,xx"), None);
        assert!(looks_svg(
            b"\xef\xbb\xbf <?xml version=\"1.0\"?>\n<svg xmlns=\"x\"/>"
        ));
        assert!(looks_svg(b"<svg width=\"1\"></svg>"));
        assert!(!looks_svg(b"\x89PNG\r\n\x1a\n"));
        assert!(!looks_svg(b"<html><body>portal</body></html>"));
    }

    /// Fetched once a session; kept on disk, used again while fresh and
    /// when the network fails; the disk kept within its size.
    #[test]
    fn fetches_once_and_keeps() {
        let dir = temp("keep");
        let calls = Arc::new(AtomicUsize::new(0));
        let online = Arc::new(AtomicBool::new(true));
        let (c, o) = (calls.clone(), online.clone());
        let fetch: Fetcher = Arc::new(move |url: &str| {
            c.fetch_add(1, Ordering::SeqCst);
            if o.load(Ordering::SeqCst) {
                Ok(url.as_bytes().to_vec())
            } else {
                Err("offline".into())
            }
        });
        let a = WebImages::new(fetch.clone(), Some(dir.clone()));
        assert_eq!(&**a.get("https://x/1").unwrap(), b"https://x/1");
        assert_eq!(&**a.get("https://x/1").unwrap(), b"https://x/1");
        assert_eq!(calls.load(Ordering::SeqCst), 1, "kept in memory");
        // Another session: from the disk while fresh.
        let b = WebImages::new(fetch.clone(), Some(dir.clone()));
        assert_eq!(&**b.get("https://x/1").unwrap(), b"https://x/1");
        assert_eq!(calls.load(Ordering::SeqCst), 1, "kept on disk");
        // Stale and offline: the old copy.
        let f = dir.join(key("https://x/1"));
        let old = SystemTime::now() - Duration::from_secs(7200);
        std::fs::File::options()
            .write(true)
            .open(&f)
            .unwrap()
            .set_modified(old)
            .unwrap();
        online.store(false, Ordering::SeqCst);
        let c2 = WebImages::new(fetch.clone(), Some(dir.clone()));
        assert_eq!(&**c2.get("https://x/1").unwrap(), b"https://x/1");
        assert_eq!(
            calls.load(Ordering::SeqCst),
            2,
            "asked, failed, used the copy"
        );
        assert_eq!(c2.get("https://x/2").unwrap_err(), "offline");
        // Bounded: a big file pushes the oldest out.
        let big = vec![1u8; (DISK_BYTES - 10) as usize];
        keep(&dir, &dir.join("big"), &big);
        assert!(!f.exists(), "the oldest went");
        assert!(dir.join("big").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Requests run on workers, at most four at once, each answered.
    #[test]
    fn requests_run_on_workers() {
        let running = Arc::new(AtomicUsize::new(0));
        let most = Arc::new(AtomicUsize::new(0));
        let (r, m) = (running.clone(), most.clone());
        let fetch: Fetcher = Arc::new(move |url: &str| {
            let now = r.fetch_add(1, Ordering::SeqCst) + 1;
            m.fetch_max(now, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(20));
            r.fetch_sub(1, Ordering::SeqCst);
            Ok(url.as_bytes().to_vec())
        });
        let w: &'static WebImages = Box::leak(Box::new(WebImages::new(fetch, None)));
        let (tx, rx) = std::sync::mpsc::channel();
        for i in 0..12 {
            let tx = tx.clone();
            w.request(format!("https://x/{i}"), move |r| {
                let _ = tx.send(r.map(|b| b.len()));
            });
        }
        let got: Vec<_> = (0..12)
            .map(|_| rx.recv_timeout(Duration::from_secs(10)).unwrap())
            .collect();
        assert!(got.iter().all(|r| r.is_ok()));
        assert!(most.load(Ordering::SeqCst) <= WORKERS);
    }
}
