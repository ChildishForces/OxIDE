//! Responses kept, as IntelliJ keeps them under `.idea/httpRequests/`
//! (the folder is the caller's): each body in a file named for when it
//! came and its status (`2024-01-02T030405.200.json`), and the last 50
//! requests in `http-requests-log.http`, newest first, each with a
//! `<> file` reference to its response; older responses' files go with
//! their entries. In a scratch request file, a `<> file` reference goes
//! under the request too, newest first, and its gutter icon or ⌥Enter
//! compares it with the one before.

use std::ops::Range;
use std::path::Path;

use super::exec::Exchange;
use super::format;
use super::parse::{is_separator, parse};
use super::vars::civil;

pub const LOG_FILE: &str = "http-requests-log.http";
/// How many requests the log keeps.
pub const KEEP: usize = 50;

/// A moment: UNIX seconds and the local time's offset from UTC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub unix_secs: i64,
    pub offset_secs: i32,
}

impl Stamp {
    /// Now, with the local offset the caller knows.
    pub fn now(offset_secs: i32) -> Self {
        Self {
            unix_secs: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs() as i64),
            offset_secs,
        }
    }

    /// `2024-01-02T030405`, local time.
    pub fn file_part(&self) -> String {
        let (y, mo, d, h, mi, s) = civil(self.unix_secs + i64::from(self.offset_secs));
        format!("{y:04}-{mo:02}-{d:02}T{h:02}{mi:02}{s:02}")
    }

    /// `2024-01-02T030405` as the log's comment writes it
    /// (`2024-01-02T03:04:05`).
    pub fn readable(&self) -> String {
        let (y, mo, d, h, mi, s) = civil(self.unix_secs + i64::from(self.offset_secs));
        format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}")
    }
}

/// A response file's name: when, the status, its kind's extension.
pub fn response_name(now: Stamp, status: u16, ext: &str) -> String {
    format!("{}.{status}.{ext}", now.file_part())
}

/// Write a response's body into `dir` under a new name (`-1`, `-2`…
/// added when one's taken). Gives the name.
pub fn save_response(dir: &Path, ex: &Exchange, now: Stamp) -> std::io::Result<String> {
    std::fs::create_dir_all(dir)?;
    let kind = format::kind(ex.content_type.as_deref(), &ex.body);
    let ext = format::extension(kind);
    let base = now.file_part();
    let mut name = format!("{base}.{}.{ext}", ex.status);
    let mut n = 1;
    while dir.join(&name).exists() {
        name = format!("{base}-{n}.{}.{ext}", ex.status);
        n += 1;
    }
    std::fs::write(dir.join(&name), &ex.body)?;
    Ok(name)
}

/// The log's entry for a request: what was sent (as a request file
/// writes it), when, and its response's file.
pub fn log_entry(ex: &Exchange, saved: Option<&str>, now: Stamp) -> String {
    let r = &ex.request;
    let mut s = format!("# {} ({})\n", r.title, now.readable());
    s.push_str(&format!("{} {}", r.method, r.url));
    if let Some(v) = &r.http_version {
        s.push(' ');
        s.push_str(v);
    }
    s.push('\n');
    for (k, v) in &r.headers {
        s.push_str(&format!("{k}: {v}\n"));
    }
    if let Some(b) = &r.body_text {
        s.push('\n');
        s.push_str(b.trim_end());
        s.push('\n');
    }
    if let Some(name) = saved {
        s.push_str(&format!("\n<> {name}\n"));
    }
    s
}

/// Add `ex` to the top of `dir`'s log, keeping the last [`KEEP`]; the
/// response files of entries dropped are removed.
pub fn append_log(
    dir: &Path,
    ex: &Exchange,
    saved: Option<&str>,
    now: Stamp,
) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(LOG_FILE);
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    let mut entries: Vec<String> = split_entries(&old);
    entries.insert(0, log_entry(ex, saved, now));
    if entries.len() > KEEP {
        let dropped: Vec<String> = entries.split_off(KEEP);
        let kept_refs: Vec<String> = entries.iter().flat_map(|e| refs(e)).collect();
        for e in dropped {
            for r in refs(&e) {
                if !kept_refs.contains(&r) && !r.contains(['/', '\\']) {
                    let _ = std::fs::remove_file(dir.join(&r));
                }
            }
        }
    }
    let text = entries
        .iter()
        .map(|e| e.trim_end().to_string())
        .collect::<Vec<_>>()
        .join("\n\n###\n\n");
    std::fs::write(&path, format!("{text}\n\n###\n\n"))
}

fn split_entries(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for l in text.lines() {
        if is_separator(l) {
            if !cur.trim().is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            cur.clear();
        } else {
            cur.push_str(l);
            cur.push('\n');
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur);
    }
    out
}

fn refs(entry: &str) -> Vec<String> {
    entry
        .lines()
        .filter_map(|l| l.trim().strip_prefix("<>").map(|f| f.trim().to_string()))
        .collect()
}

/// Byte offset of line `n`'s start (or the text's end).
fn line_start(text: &str, n: usize) -> usize {
    if n == 0 {
        return 0;
    }
    text.match_indices('\n')
        .nth(n - 1)
        .map_or(text.len(), |(i, _)| i + 1)
}

/// The edit putting `<> file` under request `index` of `text`: above its
/// other references (newest first), else after its body with a blank
/// line between.
pub fn insert_ref(text: &str, index: usize, file: &str) -> Option<(Range<usize>, String)> {
    let f = parse(text);
    let r = f.requests.iter().find(|r| r.index == index)?;
    if let Some((line, _)) = r.response_refs.first() {
        let at = line_start(text, *line);
        return Some((at..at, format!("<> {file}\n")));
    }
    // After the request's last line.
    let last = r.content_end_line;
    let at = line_start(text, last + 1);
    let lines: Vec<&str> = text.split('\n').collect();
    let at_end = last + 1 >= lines.len();
    let (at, mut insert) = if at_end || (at == text.len() && !text.ends_with('\n')) {
        (text.len(), format!("\n\n<> {file}"))
    } else {
        (at, format!("\n<> {file}\n"))
    };
    // A separator straight after: a blank line before it.
    if lines.get(last + 1).is_some_and(|l| is_separator(l)) {
        insert.push('\n');
    }
    Some((at..at, insert))
}

/// For a `<> file` line (0-based): its file and the one before it in
/// time (the next reference below it, in the same request).
pub fn previous_ref(text: &str, line: usize) -> Option<(String, String)> {
    let f = parse(text);
    let r = f.request_at_line(line)?;
    let i = r.response_refs.iter().position(|(l, _)| *l == line)?;
    let next = r.response_refs.get(i + 1)?;
    Some((r.response_refs[i].1.clone(), next.1.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::exec::{BodySource, Prepared};
    use std::time::Duration;

    fn exchange(status: u16, body: &str) -> Exchange {
        Exchange {
            request: Prepared {
                index: 0,
                title: "get".into(),
                method: "POST".into(),
                url: "http://x/y".into(),
                http_version: None,
                headers: vec![("Accept".into(), "*/*".into())],
                body: Some(b"{}".to_vec()),
                body_source: BodySource::Inline,
                body_text: Some("{}".into()),
                follow_redirects: true,
                no_log: false,
                timeout: Duration::from_secs(1),
                connection_timeout: Duration::from_secs(1),
                redirect: None,
            },
            status,
            reason: "OK".into(),
            version: "HTTP/1.1".into(),
            headers: vec![],
            body: body.as_bytes().to_vec(),
            content_type: Some("application/json".into()),
            elapsed: Duration::from_millis(3),
            url: "http://x/y".into(),
        }
    }

    fn temp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!(
            "oxide-http-hist-{name}-{}",
            format!("{:?}", std::thread::current().id()).replace(|c: char| !c.is_ascii_digit(), "")
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    const T: Stamp = Stamp {
        unix_secs: 1_704_164_645,
        offset_secs: 3600,
    };

    #[test]
    fn files_and_log() {
        let dir = temp("log");
        let ex = exchange(200, "{\"a\":1}");
        let a = save_response(&dir, &ex, T).unwrap();
        assert_eq!(a, "2024-01-02T040405.200.json");
        let b = save_response(&dir, &ex, T).unwrap();
        assert_eq!(b, "2024-01-02T040405-1.200.json");
        for i in 0..KEEP + 2 {
            let name = save_response(
                &dir,
                &ex,
                Stamp {
                    unix_secs: T.unix_secs + 10 + i as i64,
                    ..T
                },
            )
            .unwrap();
            append_log(&dir, &ex, Some(&name), T).unwrap();
        }
        let log = std::fs::read_to_string(dir.join(LOG_FILE)).unwrap();
        assert_eq!(split_entries(&log).len(), KEEP);
        assert!(log.starts_with("# get (2024-01-02T04:04:05)\nPOST http://x/y\nAccept: */*\n\n{}\n\n<> 2024-01-02T040506.200.json"), "{log}");
        // The two oldest logged responses are gone.
        assert!(!dir.join("2024-01-02T040415.200.json").exists());
        assert!(!dir.join("2024-01-02T040416.200.json").exists());
        assert!(dir.join("2024-01-02T040417.200.json").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn apply(text: &str, e: (Range<usize>, String)) -> String {
        let mut s = text.to_string();
        s.replace_range(e.0, &e.1);
        s
    }

    #[test]
    fn references() {
        let t = "GET http://a\n\n###\nPOST http://b\n\n{}\n";
        let t1 = apply(t, insert_ref(t, 0, "one.json").unwrap());
        assert_eq!(
            t1,
            "GET http://a\n\n<> one.json\n\n###\nPOST http://b\n\n{}\n"
        );
        let t2 = apply(&t1, insert_ref(&t1, 0, "two.json").unwrap());
        assert_eq!(
            t2,
            "GET http://a\n\n<> two.json\n<> one.json\n\n###\nPOST http://b\n\n{}\n"
        );
        let t3 = apply(&t2, insert_ref(&t2, 1, "b.json").unwrap());
        assert_eq!(
            t3,
            "GET http://a\n\n<> two.json\n<> one.json\n\n###\nPOST http://b\n\n{}\n\n<> b.json\n"
        );
        let t = "GET http://a\n###\nGET http://b";
        assert_eq!(
            apply(t, insert_ref(t, 0, "x").unwrap()),
            "GET http://a\n\n<> x\n\n###\nGET http://b"
        );
        assert_eq!(
            apply(t, insert_ref(t, 1, "y").unwrap()),
            "GET http://a\n###\nGET http://b\n\n<> y"
        );
        assert_eq!(
            previous_ref(&t3, 2),
            Some(("two.json".into(), "one.json".into()))
        );
        assert_eq!(previous_ref(&t3, 3), None);
        assert_eq!(previous_ref(&t3, 0), None);
    }
}
