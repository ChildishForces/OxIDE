//! OxIDE's log and its internal errors (S21), as IntelliJ's `idea.log`
//! and its red status-bar indicator:
//!
//! - **The log:** everything written to the standard error stream (OxIDE's
//!   own messages and its libraries') also goes to `logs/oxide.log` in the
//!   data folder, each line stamped with the time. The previous runs' logs
//!   are kept as `oxide.1.log` and `oxide.2.log`.
//! - **Internal errors:** a panic on any thread is recorded (its message,
//!   where, the thread and a backtrace) in `logs/errors/`, so one that
//!   ends the app is still shown when it starts again. The status bar
//!   counts the ones not yet cleared; its dialog lists them, reports one
//!   (a GitHub issue, D-931) and clears them.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

/// Bumped when an error is recorded (the status bar asks again).
static ERRORS_VERSION: AtomicU64 = AtomicU64::new(0);
/// Woken when an error is recorded.
static WAKER: Mutex<Option<oxide_ui::Waker>> = Mutex::new(None);
/// Where errors are written (set by [`install_panic_hook`]).
static ERRORS_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

/// How many old logs are kept, and the size a log is rolled over at
/// startup.
const KEEP: usize = 2;
const ROLL_AT: u64 = 20 * 1024 * 1024;

/// The data folder's `logs/`.
pub fn logs_dir() -> Option<PathBuf> {
    crate::state::data_dir().map(|d| d.join("logs"))
}

/// The current log.
pub fn log_file() -> Option<PathBuf> {
    logs_dir().map(|d| d.join("oxide.log"))
}

fn errors_dir() -> Option<PathBuf> {
    ERRORS_DIR
        .lock()
        .ok()
        .and_then(|d| d.clone())
        .or_else(|| logs_dir().map(|d| d.join("errors")))
}

/// The logs kept from earlier runs moved along: `oxide.log` becomes
/// `oxide.1.log`, and so on; the oldest goes.
pub fn roll(dir: &Path) {
    let name = |i: usize| {
        if i == 0 {
            dir.join("oxide.log")
        } else {
            dir.join(format!("oxide.{i}.log"))
        }
    };
    let _ = std::fs::remove_file(name(KEEP));
    for i in (0..KEEP).rev() {
        let _ = std::fs::rename(name(i), name(i + 1));
    }
}

/// "2026-12-03 10:22:01.123" in local time.
pub fn now_stamp() -> String {
    let d = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let secs = d.as_secs() as i64 + i64::from(oxide_ui::local_utc_offset());
    let s = crate::diagnostics::stamp(secs);
    // YYYYMMDD-HHMMSS → YYYY-MM-DD HH:MM:SS
    format!(
        "{}-{}-{} {}:{}:{}.{:03}",
        &s[0..4],
        &s[4..6],
        &s[6..8],
        &s[9..11],
        &s[11..13],
        &s[13..15],
        d.subsec_millis()
    )
}

/// Lines of `bytes` stamped, the last unfinished one kept in `pending`.
fn stamp_lines(pending: &mut Vec<u8>, bytes: &[u8], stamp: &str) -> Vec<u8> {
    pending.extend_from_slice(bytes);
    let mut out = Vec::new();
    while let Some(i) = pending.iter().position(|&b| b == b'\n') {
        let line: Vec<u8> = pending.drain(..=i).collect();
        out.extend_from_slice(stamp.as_bytes());
        out.push(b' ');
        out.extend_from_slice(&line);
    }
    out
}

/// Start the log: the standard error stream copied into `logs/oxide.log`
/// (and still to wherever it went). Once a run; Unix only (a no-op on
/// Windows for now, where an app started from the shell has no stream).
pub fn start() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let Some(dir) = logs_dir() else { return };
        if std::fs::create_dir_all(&dir).is_err() {
            return;
        }
        let file = dir.join("oxide.log");
        if std::fs::metadata(&file).is_ok_and(|m| m.len() > 0) {
            roll(&dir);
        }
        let Ok(mut log) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&file)
        else {
            return;
        };
        let _ = writeln!(
            log,
            "{} OxIDE {} started ({} {})",
            now_stamp(),
            crate::diagnostics::app_version(),
            std::env::consts::OS,
            std::env::consts::ARCH
        );
        #[cfg(unix)]
        tee_stderr(log);
        #[cfg(not(unix))]
        drop(log);
    });
}

#[cfg(unix)]
fn tee_stderr(mut log: std::fs::File) {
    use std::os::fd::FromRawFd;
    // SAFETY: plain descriptor calls; each result is checked before use.
    unsafe {
        let mut fds = [0i32; 2];
        if libc::pipe(fds.as_mut_ptr()) != 0 {
            return;
        }
        let original = libc::dup(2);
        if original < 0 || libc::dup2(fds[1], 2) < 0 {
            libc::close(fds[0]);
            libc::close(fds[1]);
            return;
        }
        libc::close(fds[1]);
        let mut reader = std::fs::File::from_raw_fd(fds[0]);
        let mut original = std::fs::File::from_raw_fd(original);
        let _ = std::thread::Builder::new()
            .name("log".into())
            .spawn(move || {
                let mut buf = [0u8; 8192];
                let mut pending = Vec::new();
                let mut written: u64 = log.metadata().map_or(0, |m| m.len());
                loop {
                    let n = match reader.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    };
                    let _ = original.write_all(&buf[..n]);
                    // A runaway log stops growing (the stream still goes
                    // where it went).
                    if written < ROLL_AT * 2 {
                        let out = stamp_lines(&mut pending, &buf[..n], &now_stamp());
                        written += out.len() as u64;
                        let _ = log.write_all(&out);
                    }
                }
            });
    }
}

/// An internal error: a panic, as recorded.
#[derive(Clone, Debug, PartialEq)]
pub struct InternalError {
    /// Its file in `logs/errors/`.
    pub file: PathBuf,
    pub time: String,
    pub thread: String,
    pub message: String,
    pub location: String,
    pub backtrace: String,
}

impl InternalError {
    /// As written to its file.
    pub fn to_text(&self) -> String {
        format!(
            "time: {}\nthread: {}\nlocation: {}\nmessage: {}\n\n{}",
            self.time,
            self.thread,
            self.location,
            self.message.replace('\\', "\\\\").replace('\n', "\\n"),
            self.backtrace
        )
    }

    pub fn from_text(file: PathBuf, text: &str) -> Option<InternalError> {
        let (head, backtrace) = text.split_once("\n\n").unwrap_or((text, ""));
        let mut e = InternalError {
            file,
            time: String::new(),
            thread: String::new(),
            message: String::new(),
            location: String::new(),
            backtrace: backtrace.to_string(),
        };
        let mut seen = false;
        for line in head.lines() {
            let Some((k, v)) = line.split_once(": ") else {
                continue;
            };
            seen = true;
            match k {
                "time" => e.time = v.into(),
                "thread" => e.thread = v.into(),
                "location" => e.location = v.into(),
                "message" => e.message = unescape(v),
                _ => {}
            }
        }
        seen.then_some(e)
    }

    /// The first line of its message.
    pub fn summary(&self) -> &str {
        self.message.lines().next().unwrap_or("")
    }

    /// Where it was, short enough to read: a library's file from its
    /// package's folder (`name-1.2.0/src/a.rs:1:2`), not from the disk's
    /// root.
    pub fn place(&self) -> &str {
        let l = self.location.as_str();
        if let Some((_, rest)) = l.split_once("/registry/src/") {
            return rest.split_once('/').map_or(rest, |(_, r)| r);
        }
        if let Some(rest) = l.strip_prefix("/rustc/") {
            return rest.split_once('/').map_or(rest, |(_, r)| r);
        }
        l
    }
}

/// The same error, however often it happened: the same message at the
/// same place.
#[derive(Clone, Debug, PartialEq)]
pub struct ErrorGroup {
    /// The last time it happened (what's shown, copied and reported).
    pub latest: InternalError,
    /// When it first happened.
    pub first: String,
    pub count: usize,
}

/// `errors` (oldest first) by error, the one that happened last first.
pub fn groups(errors: Vec<InternalError>) -> Vec<ErrorGroup> {
    let mut out: Vec<ErrorGroup> = Vec::new();
    for e in errors.into_iter().rev() {
        match out
            .iter_mut()
            .find(|g| g.latest.location == e.location && g.latest.message == e.message)
        {
            Some(g) => {
                g.count += 1;
                g.first = e.time;
            }
            None => out.push(ErrorGroup {
                first: e.time.clone(),
                latest: e,
                count: 1,
            }),
        }
    }
    out
}

/// A message written on one line (`\n` and `\\`) read back.
fn unescape(v: &str) -> String {
    let mut out = String::new();
    let mut chars = v.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some(o) => out.push(o),
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

thread_local! {
    /// This thread is in [`contained`].
    static CONTAINED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Run `f`, whose panics are expected and recovered from (a library's
/// assertion on text it didn't foresee): `None` if it did. The panic goes
/// to the log, but isn't an internal error for the user to report
/// (D-1798401399). For panics on this thread only.
pub fn contained<R>(f: impl FnOnce() -> R) -> Option<R> {
    let outer = CONTAINED.replace(true);
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
    CONTAINED.set(outer);
    r.ok()
}

/// Record panics as internal errors (and still print them as Rust does),
/// waking `waker` when one is.
pub fn install_panic_hook(waker: Option<oxide_ui::Waker>) {
    if let Ok(mut w) = WAKER.lock() {
        *w = waker;
    }
    static INSTALLED: std::sync::Once = std::sync::Once::new();
    INSTALLED.call_once(|| {
        if let (Ok(mut d), Some(dir)) = (ERRORS_DIR.lock(), logs_dir()) {
            *d = Some(dir.join("errors"));
        }
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            previous(info);
            if CONTAINED.get() {
                return;
            }
            let message = info
                .payload()
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| info.payload().downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "panic".into());
            let location = info
                .location()
                .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
                .unwrap_or_default();
            let thread = std::thread::current()
                .name()
                .unwrap_or("unnamed")
                .to_string();
            let backtrace = std::backtrace::Backtrace::force_capture().to_string();
            record(&message, &location, &thread, &backtrace);
        }));
    });
}

/// Write an error down and wake the window.
pub fn record(message: &str, location: &str, thread: &str, backtrace: &str) -> Option<PathBuf> {
    let dir = errors_dir()?;
    std::fs::create_dir_all(&dir).ok()?;
    static N: AtomicU64 = AtomicU64::new(0);
    let time = now_stamp();
    let file = dir.join(format!(
        "{}-{}-{}.txt",
        time.replace([' ', ':', '.'], "-"),
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let e = InternalError {
        file: file.clone(),
        time,
        thread: thread.into(),
        message: message.into(),
        location: location.into(),
        backtrace: backtrace.into(),
    };
    std::fs::write(&file, e.to_text()).ok()?;
    ERRORS_VERSION.fetch_add(1, Ordering::SeqCst);
    if let Ok(w) = WAKER.lock()
        && let Some(w) = w.as_ref()
    {
        w.wake();
    }
    Some(file)
}

/// Bumped when an error is recorded or cleared.
pub fn errors_version() -> u64 {
    ERRORS_VERSION.load(Ordering::SeqCst)
}

/// The errors not yet cleared, oldest first.
pub fn errors() -> Vec<InternalError> {
    let Some(dir) = errors_dir() else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "txt"))
        .collect();
    files.sort();
    files
        .into_iter()
        .filter_map(|f| {
            let t = std::fs::read_to_string(&f).ok()?;
            InternalError::from_text(f, &t)
        })
        .collect()
}

/// Clear them all.
pub fn clear_errors() {
    for e in errors() {
        let _ = std::fs::remove_file(&e.file);
    }
    ERRORS_VERSION.fetch_add(1, Ordering::SeqCst);
}

/// The last `max` bytes of a file (a log for the diagnostic zip), from a
/// line's start.
pub fn tail(path: &Path, max: u64) -> Option<String> {
    use std::io::{Seek, SeekFrom};
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let from = len.saturating_sub(max);
    f.seek(SeekFrom::Start(from)).ok()?;
    let mut bytes = Vec::new();
    f.read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    Some(if from > 0 {
        text.split_once('\n')
            .map_or(text.clone(), |(_, rest)| rest.to_string())
    } else {
        text
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_stamped_whole() {
        let mut pending = Vec::new();
        assert_eq!(stamp_lines(&mut pending, b"half", "T"), b"");
        assert_eq!(
            stamp_lines(&mut pending, b" line\nnext\n", "T"),
            b"T half line\nT next\n"
        );
        assert!(pending.is_empty());
        let s = now_stamp();
        assert_eq!((s.len(), &s[4..5], &s[13..14]), (23, "-", ":"));
    }

    /// A contained panic is told apart while it unwinds, and only then.
    #[test]
    fn contained_panics_are_caught_and_marked() {
        struct Seen<'a>(&'a std::cell::Cell<bool>);
        impl Drop for Seen<'_> {
            fn drop(&mut self) {
                self.0.set(CONTAINED.get());
            }
        }
        let during = std::cell::Cell::new(false);
        let r = contained(|| {
            let _seen = Seen(&during);
            assert_eq!(contained(|| 1), Some(1));
            panic!("expected by this test");
        });
        assert_eq!(r, None::<()>);
        assert!(during.get());
        assert!(!CONTAINED.get(), "the next panic is an error again");
    }

    #[test]
    fn logs_roll_and_errors_round_trip() {
        let dir = std::env::temp_dir().join(format!("oxide-logs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for run in 0..4 {
            roll(&dir);
            std::fs::write(dir.join("oxide.log"), format!("run {run}")).unwrap();
        }
        let read = |n: &str| std::fs::read_to_string(dir.join(n)).unwrap();
        assert_eq!(
            (read("oxide.log"), read("oxide.1.log"), read("oxide.2.log")),
            ("run 3".into(), "run 2".into(), "run 1".into())
        );
        assert!(!dir.join("oxide.3.log").exists());
        let e = InternalError {
            file: dir.join("e.txt"),
            time: "2026-12-03 10:00:00.000".into(),
            thread: "worker".into(),
            message: "index out of bounds\nsecond line".into(),
            location: "src/a.rs:1:2".into(),
            backtrace: "0: main\n\n1: start".into(),
        };
        let back = InternalError::from_text(e.file.clone(), &e.to_text()).unwrap();
        assert_eq!(back.thread, "worker");
        assert_eq!(back.location, "src/a.rs:1:2");
        assert_eq!(back.backtrace, "0: main\n\n1: start");
        assert_eq!(back.summary(), "index out of bounds");
        assert_eq!(back.message, e.message);
        // The end of a log, from a line's start.
        std::fs::write(dir.join("big.log"), "aaaa\nbbbb\ncccc\n").unwrap();
        assert_eq!(tail(&dir.join("big.log"), 7).unwrap(), "cccc\n");
        assert_eq!(
            tail(&dir.join("big.log"), 100).unwrap(),
            "aaaa\nbbbb\ncccc\n"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An error that keeps happening is one, with how often and since when;
    /// the last to happen comes first.
    #[test]
    fn repeats_are_one_error() {
        let e = |time: &str, message: &str, location: &str| InternalError {
            file: time.into(),
            time: time.into(),
            thread: "main".into(),
            message: message.into(),
            location: location.into(),
            backtrace: String::new(),
        };
        let g = groups(vec![
            e("1", "a", "x.rs:1:1"),
            e("2", "b", "x.rs:1:1"),
            e("3", "a", "x.rs:1:1"),
            e("4", "a", "y.rs:1:1"),
            e("5", "a", "x.rs:1:1"),
        ]);
        let seen: Vec<_> = g
            .iter()
            .map(|g| (g.latest.time.as_str(), g.first.as_str(), g.count))
            .collect();
        assert_eq!(seen, [("5", "1", 3), ("4", "4", 1), ("2", "2", 1)]);
        let place = |l: &str| e("1", "a", l).place().to_string();
        assert_eq!(place("crates/a/src/b.rs:1:2"), "crates/a/src/b.rs:1:2");
        assert_eq!(
            place("/Users/me/registry/src/index-1/lib-1.2.0/src/b.rs:1:2"),
            "lib-1.2.0/src/b.rs:1:2"
        );
        assert_eq!(place("/rustc/20dd/library/a.rs:1:2"), "library/a.rs:1:2");
    }
}
