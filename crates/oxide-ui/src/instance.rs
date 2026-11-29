//! One app (ADR 0022): a launch hands its arguments to the copy already
//! running, over a local socket in the app's data folder, and exits; the
//! running copy listens there. Unix sockets on macOS and Linux; elsewhere a
//! launch always runs (nothing to hand over to yet).

use std::path::Path;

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
        let mut reply = String::new();
        BufReader::new(s).read_line(&mut reply).is_ok() && reply.trim() == "ok"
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
                    let args: Vec<String> = line
                        .trim_end_matches('\n')
                        .split('\0')
                        .filter(|a| !a.is_empty())
                        .map(str::to_string)
                        .collect();
                    let _ = (&stream).write_all(b"ok\n");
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
        stop(&socket);
        assert!(!forward(&socket, &["/a".into()]));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
