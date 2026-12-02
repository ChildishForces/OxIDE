//! One app (ADR 0022): a launch hands its arguments to the copy already
//! running, over a local socket in the app's data folder, and exits; the
//! running copy listens there. Unix sockets on macOS and Linux; elsewhere a
//! launch always runs (nothing to hand over to yet).

use std::path::Path;

/// The argument that makes a launch wait until what it opened is closed
/// (as `$EDITOR`); the listening copy turns it into [`WAIT_TOKEN`].
pub const WAIT: &str = "--wait";

/// What the listening copy passes on in place of [`WAIT`]: `--wait-token=N`,
/// `N` for [`release`].
pub const WAIT_TOKEN: &str = "--wait-token=";

/// Launches waiting (`--wait`), by token: their connections, answered when
/// released.
#[cfg(unix)]
static WAITING: std::sync::Mutex<Vec<(u64, std::os::unix::net::UnixStream)>> =
    std::sync::Mutex::new(Vec::new());

/// The launch waiting under `token` is done waiting: it exits.
pub fn release(token: u64) {
    #[cfg(unix)]
    {
        use std::io::Write;
        let Ok(mut waiting) = WAITING.lock() else {
            return;
        };
        if let Some(i) = waiting.iter().position(|(t, _)| *t == token) {
            let (_, mut s) = waiting.swap_remove(i);
            let _ = s.write_all(b"closed\n");
        }
    }
    #[cfg(not(unix))]
    let _ = token;
}

/// Hand `args` to the copy listening at `socket`, if one is: whether it took
/// them (then this launch is done).
pub fn forward(socket: &Path, args: &[String]) -> bool {
    #[cfg(unix)]
    {
        use std::io::{BufRead, BufReader, Write};
        let Ok(mut s) = std::os::unix::net::UnixStream::connect(socket) else {
            return false;
        };
        let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(2)));
        // One line: the arguments, NUL apart; the reply says it's taken.
        let line = format!("{}\n", args.join("\0"));
        if s.write_all(line.as_bytes()).is_err() {
            return false;
        }
        let mut reader = BufReader::new(s);
        let mut reply = String::new();
        if reader.read_line(&mut reply).is_err() || reply.trim() != "ok" {
            return false;
        }
        // `--wait`: until the running copy says its files closed (or it
        // quits and the socket closes).
        if args.iter().any(|a| a == WAIT) {
            let _ = reader.get_ref().set_read_timeout(None);
            let mut done = String::new();
            let _ = reader.read_line(&mut done);
        }
        true
    }
    #[cfg(not(unix))]
    {
        let _ = (socket, args);
        false
    }
}

/// Listen at `socket` on a thread: `f` gets each launch's arguments. A stale
/// socket (no copy behind it) is replaced.
pub fn listen(socket: &Path, f: impl Fn(Vec<String>) + Send + 'static) {
    #[cfg(unix)]
    {
        use std::io::{BufRead, BufReader, Write};
        let _ = std::fs::remove_file(socket);
        if let Some(dir) = socket.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let listener = match std::os::unix::net::UnixListener::bind(socket) {
            Ok(l) => l,
            Err(e) => {
                eprintln!(
                    "oxide: not taking other launches ({}): {e}",
                    socket.display()
                );
                return;
            }
        };
        let _ = std::thread::Builder::new()
            .name("instance".into())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    let mut line = String::new();
                    let mut reader = BufReader::new(&stream);
                    if reader.read_line(&mut line).is_err() {
                        continue;
                    }
                    let mut args: Vec<String> = line
                        .trim_end_matches('\n')
                        .split('\0')
                        .filter(|a| !a.is_empty())
                        .map(str::to_string)
                        .collect();
                    let _ = (&stream).write_all(b"ok\n");
                    // A waiting launch: its connection kept, under a token.
                    if let Some(w) = args.iter_mut().find(|a| *a == WAIT)
                        && let Ok(kept) = stream.try_clone()
                    {
                        static NEXT: std::sync::atomic::AtomicU64 =
                            std::sync::atomic::AtomicU64::new(1);
                        let token = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if let Ok(mut waiting) = WAITING.lock() {
                            waiting.push((token, kept));
                        }
                        *w = format!("{WAIT_TOKEN}{token}");
                    }
                    f(args);
                }
            });
    }
    #[cfg(not(unix))]
    {
        let _ = (socket, f);
    }
}

/// Stop listening (quitting): the socket goes, so the next launch runs.
pub fn stop(socket: &Path) {
    let _ = std::fs::remove_file(socket);
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// A launch's arguments reach the listening copy, which answers; with
    /// no copy listening (or once stopped), a launch runs itself.
    #[test]
    fn a_launch_hands_its_arguments_over() {
        let dir = std::env::temp_dir().join(format!("oxide-instance-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("i.sock");
        assert!(!forward(&socket, &["/a".into()]), "nobody listening");
        let (tx, rx) = std::sync::mpsc::channel();
        listen(&socket, move |args| {
            let _ = tx.send(args);
        });
        assert!(forward(&socket, &["/a b".into(), "--welcome".into()]));
        assert_eq!(
            rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap(),
            ["/a b", "--welcome"]
        );
        // `--wait`: the launch blocks until its token is released.
        let waiter = {
            let socket = socket.clone();
            std::thread::spawn(move || forward(&socket, &["/f".into(), WAIT.into()]))
        };
        let args = rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
        let token: u64 = args[1].strip_prefix(WAIT_TOKEN).unwrap().parse().unwrap();
        assert_eq!(args[0], "/f");
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(!waiter.is_finished(), "still waiting");
        release(token);
        assert!(waiter.join().unwrap());
        stop(&socket);
        assert!(!forward(&socket, &["/a".into()]));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
