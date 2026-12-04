//! cURL commands both ways, as IntelliJ's HTTP Client converts them: a
//! command pasted into a request file becomes a request (the command
//! kept above it as a comment), and Convert to cURL and Copy writes a
//! request as `curl -X POST --location "…"` with a line per option.
//!
//! Read: `-X/--request`, `-H/--header`, `-d/--data`, `--data-raw`,
//! `--data-binary`, `--data-ascii`, `--data-urlencode` (a POST unless
//! said, joined with `&`; `@file` read from the file), `--json`, `-G/--get`
//! (the data in the query), `-I/--head`, `-u/--user` (Basic, or Digest
//! with `--digest`), `-F/--form` (multipart, `@file` uploaded and `<file`
//! as the value), `-A/--user-agent`, `-e/--referer`, `-b/--cookie`,
//! `--url`; `-L`, `-k`, `-i`, `-v`, `-s`, `--compressed` and other
//! switches are ignored, as are options IntelliJ doesn't take (with
//! their values).

use super::exec::{BodySource, FormValue, Prepared};

/// Options that take a value and mean nothing to a request file.
const SKIPPED_WITH_VALUE: &[&str] = &[
    "-o",
    "--output",
    "-m",
    "--max-time",
    "--connect-timeout",
    "-w",
    "--write-out",
    "--retry",
    "-x",
    "--proxy",
    "--cacert",
    "--cert",
    "--key",
    "-E",
    "-c",
    "--cookie-jar",
    "-T",
    "--upload-file",
    "-r",
    "--range",
    "--resolve",
    "--max-redirs",
    "-K",
    "--config",
    "--limit-rate",
    "--interface",
    "--proxy-user",
    "-U",
    "-D",
    "--dump-header",
    "--trace",
    "--trace-ascii",
];

/// The multipart boundary IntelliJ writes.
pub const BOUNDARY: &str = "WebAppBoundary";

/// Whether pasted text is a cURL command.
pub fn looks_like_curl(text: &str) -> bool {
    let t = text.trim_start();
    let t = t.strip_prefix("$ ").unwrap_or(t);
    t.starts_with("curl ") || t.starts_with("curl\t") || t.starts_with("curl\\\n")
}

/// Shell words, as a POSIX shell splits them: `'…'`, `"…"` (with `\`
/// escapes), `$'…'` (C escapes), `\` escapes and line continuations.
pub fn shell_words(cmd: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut has = false;
    let c: Vec<char> = cmd.chars().collect();
    let mut i = 0;
    while i < c.len() {
        match c[i] {
            '\\' if i + 1 < c.len() && (c[i + 1] == '\n' || c[i + 1] == '\r') => {
                i += 2;
                if c.get(i - 1) == Some(&'\r') && c.get(i) == Some(&'\n') {
                    i += 1;
                }
                continue;
            }
            '\\' if i + 1 < c.len() => {
                cur.push(c[i + 1]);
                has = true;
                i += 2;
                continue;
            }
            '\'' => {
                i += 1;
                while i < c.len() && c[i] != '\'' {
                    cur.push(c[i]);
                    i += 1;
                }
                if i >= c.len() {
                    return Err("A quote isn't closed".into());
                }
                has = true;
            }
            '$' if c.get(i + 1) == Some(&'\'') => {
                i += 2;
                while i < c.len() && c[i] != '\'' {
                    if c[i] == '\\' && i + 1 < c.len() {
                        i += 1;
                        cur.push(match c[i] {
                            'n' => '\n',
                            't' => '\t',
                            'r' => '\r',
                            '0' => '\0',
                            other => other,
                        });
                    } else {
                        cur.push(c[i]);
                    }
                    i += 1;
                }
                if i >= c.len() {
                    return Err("A quote isn't closed".into());
                }
                has = true;
            }
            '"' => {
                i += 1;
                while i < c.len() && c[i] != '"' {
                    if c[i] == '\\' && i + 1 < c.len() && "\"\\$`\n".contains(c[i + 1]) {
                        i += 1;
                        if c[i] != '\n' {
                            cur.push(c[i]);
                        }
                    } else {
                        cur.push(c[i]);
                    }
                    i += 1;
                }
                if i >= c.len() {
                    return Err("A quote isn't closed".into());
                }
                has = true;
            }
            ch if ch.is_whitespace() => {
                if has {
                    words.push(std::mem::take(&mut cur));
                    has = false;
                }
            }
            ch => {
                cur.push(ch);
                has = true;
            }
        }
        i += 1;
    }
    if has {
        words.push(cur);
    }
    Ok(words)
}

/// Base64 (RFC 4648, padded).
pub fn base64(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for k in 0..4 {
            if k <= chunk.len() {
                out.push(A[(n >> (18 - 6 * k) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// A data option's value as the body has it (`@file` a file to read,
/// written `< file`).
enum Data {
    Text(String),
    File(String),
}

/// The request a cURL command makes, as a request file writes it.
pub fn from_curl(cmd: &str) -> Result<String, String> {
    let t = cmd.trim();
    let t = t.strip_prefix("$ ").unwrap_or(t);
    let words = shell_words(t)?;
    if words.first().map(String::as_str) != Some("curl") {
        return Err("Not a cURL command".into());
    }
    let mut method: Option<String> = None;
    let mut url: Option<String> = None;
    let mut headers: Vec<(String, String)> = Vec::new();
    let mut data: Vec<Data> = Vec::new();
    let mut forms: Vec<String> = Vec::new();
    let mut get = false;
    let mut head = false;
    let mut user: Option<String> = None;
    let mut digest = false;
    let mut json = false;
    let mut i = 1;
    while i < words.len() {
        let w = words[i].as_str();
        // `--opt=value` and `-Xvalue`.
        let (opt, attached): (&str, Option<String>) = if w.starts_with("--") {
            match w.split_once('=') {
                Some((o, v)) => (o, Some(v.to_string())),
                None => (w, None),
            }
        } else if w.starts_with('-')
            && w.len() > 2
            && w.is_char_boundary(2)
            && "XHdFuAebo".contains(&w[1..2])
        {
            (&w[..2], Some(w[2..].to_string()))
        } else {
            (w, None)
        };
        let takes = |o: &str| {
            matches!(
                o,
                "-X" | "--request"
                    | "-H"
                    | "--header"
                    | "-d"
                    | "--data"
                    | "--data-raw"
                    | "--data-binary"
                    | "--data-ascii"
                    | "--data-urlencode"
                    | "--json"
                    | "-F"
                    | "--form"
                    | "--form-string"
                    | "-u"
                    | "--user"
                    | "-A"
                    | "--user-agent"
                    | "-e"
                    | "--referer"
                    | "-b"
                    | "--cookie"
                    | "--url"
            ) || SKIPPED_WITH_VALUE.contains(&o)
        };
        let value = if takes(opt) {
            match attached {
                Some(v) => Some(v),
                None => {
                    i += 1;
                    Some(
                        words
                            .get(i)
                            .cloned()
                            .ok_or_else(|| format!("{opt} needs a value"))?,
                    )
                }
            }
        } else {
            None
        };
        let v = value.clone().unwrap_or_default();
        match opt {
            "-X" | "--request" => method = Some(v.to_ascii_uppercase()),
            "-H" | "--header" => {
                if let Some((k, val)) = v.split_once(':') {
                    headers.push((k.trim().to_string(), val.trim().to_string()));
                }
            }
            "-d" | "--data" | "--data-ascii" | "--data-binary" => match v.strip_prefix('@') {
                Some(f) => data.push(Data::File(f.to_string())),
                None => {
                    let v = if opt == "--data-binary" {
                        v
                    } else {
                        v.replace(['\r', '\n'], "")
                    };
                    data.push(Data::Text(v));
                }
            },
            "--data-raw" => data.push(Data::Text(v)),
            "--json" => {
                json = true;
                match v.strip_prefix('@') {
                    Some(f) => data.push(Data::File(f.to_string())),
                    None => data.push(Data::Text(v)),
                }
            }
            "--data-urlencode" => {
                let enc = match v.split_once('=') {
                    Some((name, val)) => format!("{name}={}", url_encode(val)),
                    None => url_encode(v.strip_prefix('=').unwrap_or(&v)),
                };
                data.push(Data::Text(enc));
            }
            "-F" | "--form" | "--form-string" => forms.push(v),
            "-u" | "--user" => user = Some(v),
            "--digest" => digest = true,
            "-A" | "--user-agent" => headers.push(("User-Agent".into(), v)),
            "-e" | "--referer" => headers.push(("Referer".into(), v)),
            "-b" | "--cookie" => headers.push(("Cookie".into(), v)),
            "--url" => url = Some(v),
            "-G" | "--get" => get = true,
            "-I" | "--head" => head = true,
            o if o.starts_with('-') => {}
            _ => {
                if url.is_none() {
                    url = Some(w.to_string());
                }
            }
        }
        i += 1;
    }
    let mut url = url.ok_or("The command has no URL")?;
    if !url.contains("://") {
        url = format!("http://{url}");
    }
    let has =
        |hs: &[(String, String)], name: &str| hs.iter().any(|(k, _)| k.eq_ignore_ascii_case(name));
    if json {
        if !has(&headers, "Content-Type") {
            headers.push(("Content-Type".into(), "application/json".into()));
        }
        if !has(&headers, "Accept") {
            headers.push(("Accept".into(), "application/json".into()));
        }
    }
    let mut body: Option<String> = None;
    if get && !data.is_empty() {
        let q: Vec<String> = data
            .iter()
            .map(|d| match d {
                Data::Text(t) => t.clone(),
                Data::File(f) => format!("@{f}"),
            })
            .collect();
        url.push(if url.contains('?') { '&' } else { '?' });
        url.push_str(&q.join("&"));
    } else if !data.is_empty() {
        let parts: Vec<String> = data
            .iter()
            .map(|d| match d {
                Data::Text(t) => t.clone(),
                Data::File(f) => format!("< {f}"),
            })
            .collect();
        // Files go on lines of their own.
        body = Some(if data.iter().any(|d| matches!(d, Data::File(_))) {
            parts.join("\n")
        } else {
            parts.join("&")
        });
        if !json && !has(&headers, "Content-Type") {
            headers.push((
                "Content-Type".into(),
                "application/x-www-form-urlencoded".into(),
            ));
        }
    } else if !forms.is_empty() {
        headers.retain(|(k, _)| !k.eq_ignore_ascii_case("content-type"));
        headers.push((
            "Content-Type".into(),
            format!("multipart/form-data; boundary={BOUNDARY}"),
        ));
        let mut b = String::new();
        for f in &forms {
            let (name, value) = f.split_once('=').unwrap_or((f.as_str(), ""));
            // `;type=…` and `;filename=…` after the value.
            let mut bits = value.split(';');
            let val = bits.next().unwrap_or("");
            let mut ctype = None;
            let mut fname = None;
            for a in bits {
                if let Some(t) = a.trim().strip_prefix("type=") {
                    ctype = Some(t.to_string());
                } else if let Some(n) = a.trim().strip_prefix("filename=") {
                    fname = Some(n.to_string());
                }
            }
            b.push_str(&format!("--{BOUNDARY}\n"));
            if let Some(path) = val.strip_prefix('@') {
                let file = fname
                    .unwrap_or_else(|| path.rsplit(['/', '\\']).next().unwrap_or(path).to_string());
                b.push_str(&format!(
                    "Content-Disposition: form-data; name=\"{name}\"; filename=\"{file}\"\n"
                ));
                if let Some(t) = ctype {
                    b.push_str(&format!("Content-Type: {t}\n"));
                }
                b.push_str(&format!("\n< {path}\n"));
            } else if let Some(path) = val.strip_prefix('<') {
                b.push_str(&format!(
                    "Content-Disposition: form-data; name=\"{name}\"\n"
                ));
                if let Some(t) = ctype {
                    b.push_str(&format!("Content-Type: {t}\n"));
                }
                b.push_str(&format!("\n< {path}\n"));
            } else {
                b.push_str(&format!(
                    "Content-Disposition: form-data; name=\"{name}\"\n"
                ));
                if let Some(t) = ctype {
                    b.push_str(&format!("Content-Type: {t}\n"));
                }
                b.push_str(&format!("\n{val}\n"));
            }
        }
        b.push_str(&format!("--{BOUNDARY}--"));
        body = Some(b);
    }
    if let Some(u) = user {
        if digest {
            let (name, pass) = u.split_once(':').unwrap_or((&u, ""));
            headers.push(("Authorization".into(), format!("Digest {name} {pass}")));
        } else {
            headers.push((
                "Authorization".into(),
                format!("Basic {}", base64(u.as_bytes())),
            ));
        }
    }
    let method = method.unwrap_or_else(|| {
        if head {
            "HEAD".into()
        } else if body.is_some() {
            "POST".into()
        } else {
            "GET".into()
        }
    });
    let mut out = format!("{method} {url}\n");
    for (k, v) in &headers {
        out.push_str(&format!("{k}: {v}\n"));
    }
    if let Some(b) = body {
        out.push('\n');
        out.push_str(&b);
        out.push('\n');
    }
    Ok(out)
}

/// A pasted cURL command as IntelliJ leaves it: the command as a
/// comment, then its request.
pub fn convert_pasted(cmd: &str) -> Result<String, String> {
    let req = from_curl(cmd)?;
    let mut out = String::new();
    for l in cmd.trim().lines() {
        out.push_str("# ");
        out.push_str(l);
        out.push('\n');
    }
    out.push_str(&req);
    Ok(out)
}

/// `s` in double quotes, for a shell.
fn dq(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        if "\"\\$`".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

/// `s` in single quotes, for a shell.
fn sq(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// A request as a cURL command (IntelliJ's Convert to cURL and Copy).
pub fn to_curl(p: &Prepared) -> String {
    let mut lines = vec![format!("curl -X {} --location {}", p.method, dq(&p.url))];
    for (k, v) in &p.headers {
        // curl writes a form's own Content-Type (with its boundary).
        if p.form.is_some() && k.eq_ignore_ascii_case("content-type") {
            continue;
        }
        lines.push(format!("-H {}", dq(&format!("{k}: {v}"))));
    }
    // A multipart body as curl's `-F` parts, files as `@path` (D-837).
    if let Some(form) = &p.form {
        for part in form {
            let arg = match &part.value {
                FormValue::Text(t) => format!("{}={t}", part.name),
                FormValue::File {
                    path,
                    filename,
                    content_type,
                } => {
                    let mut a = format!("{}=@{}", part.name, path.display());
                    if let Some(f) = filename {
                        a.push_str(&format!(";filename={f}"));
                    }
                    if let Some(t) = content_type {
                        a.push_str(&format!(";type={t}"));
                    }
                    a
                }
            };
            lines.push(format!("-F {}", dq(&arg)));
        }
        return lines.join(" \\\n    ");
    }
    // `Digest user password`: curl answers the challenge itself.
    if let Some((user, pass)) = &p.digest {
        lines.push(format!("--digest --user {}", dq(&format!("{user}:{pass}"))));
    }
    match (&p.body, &p.body_source) {
        (Some(_), BodySource::File(path)) => {
            lines.push(format!(
                "--data-binary {}",
                dq(&format!("@{}", path.display()))
            ));
        }
        (Some(b), BodySource::Inline) => match std::str::from_utf8(b) {
            Ok(t) => lines.push(format!("-d {}", sq(t))),
            Err(_) => lines.push(format!("--data-binary {}", sq(&String::from_utf8_lossy(b)))),
        },
        (None, _) => {}
    }
    lines.join(" \\\n    ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn words() {
        assert_eq!(
            shell_words("curl -H 'A: b c' \"x\\\"y\" $'l1\\nl2' a\\ b \\\n  --url u").unwrap(),
            vec![
                "curl", "-H", "A: b c", "x\"y", "l1\nl2", "a b", "--url", "u"
            ]
        );
        assert!(shell_words("curl 'open").is_err());
    }

    #[test]
    fn base64_rfc() {
        assert_eq!(base64(b"user:pass"), "dXNlcjpwYXNz");
        assert_eq!(base64(b"a"), "YQ==");
        assert_eq!(base64(b"ab"), "YWI=");
    }

    #[test]
    fn requests_from_commands() {
        assert!(looks_like_curl("  curl https://x"));
        assert!(looks_like_curl("$ curl https://x"));
        assert!(!looks_like_curl("curly"));
        assert_eq!(from_curl("curl https://x/y").unwrap(), "GET https://x/y\n");
        assert_eq!(
            from_curl(
                "curl -X PUT 'https://api.example.org/users/1' \\\n  -H 'Content-Type: application/json' \\\n  -H \"Authorization: Bearer t\" \\\n  --data-raw '{\"name\":\"Ada\"}'"
            )
            .unwrap(),
            "PUT https://api.example.org/users/1\nContent-Type: application/json\nAuthorization: Bearer t\n\n{\"name\":\"Ada\"}\n"
        );
        assert_eq!(
            from_curl("curl -d a=1 -d b=2 -u me:pw -A agent -L -k --compressed -o out.txt x.org/p")
                .unwrap(),
            "POST http://x.org/p\nUser-Agent: agent\nContent-Type: application/x-www-form-urlencoded\nAuthorization: Basic bWU6cHc=\n\na=1&b=2\n"
        );
        assert_eq!(
            from_curl("curl -G -d q=1 --data-urlencode 'name=a b' https://x/s").unwrap(),
            "GET https://x/s?q=1&name=a%20b\n"
        );
        assert_eq!(from_curl("curl -I https://x").unwrap(), "HEAD https://x\n");
        assert_eq!(
            from_curl("curl --json '{\"a\":1}' https://x").unwrap(),
            "POST https://x\nContent-Type: application/json\nAccept: application/json\n\n{\"a\":1}\n"
        );
        assert_eq!(
            from_curl("curl -XPOST -d @body.json -H 'Content-Type: application/json' https://x")
                .unwrap(),
            "POST https://x\nContent-Type: application/json\n\n< body.json\n"
        );
        assert_eq!(
            from_curl("curl -F 'file=@/tmp/a.png;type=image/png' -F name=Ada https://x/up")
                .unwrap(),
            "POST https://x/up\nContent-Type: multipart/form-data; boundary=WebAppBoundary\n\n--WebAppBoundary\nContent-Disposition: form-data; name=\"file\"; filename=\"a.png\"\nContent-Type: image/png\n\n< /tmp/a.png\n--WebAppBoundary\nContent-Disposition: form-data; name=\"name\"\n\nAda\n--WebAppBoundary--\n"
        );
        assert!(from_curl("curl -v").is_err());
        assert!(from_curl("wget x").is_err());
        assert_eq!(
            convert_pasted("curl https://x \\\n  -H 'A: b'").unwrap(),
            "# curl https://x \\\n#   -H 'A: b'\nGET https://x\nA: b\n"
        );
    }

    #[test]
    fn commands_from_requests() {
        let p = Prepared {
            index: 0,
            title: "#1".into(),
            method: "POST".into(),
            url: "https://x/y?a=$b".into(),
            http_version: None,
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: Some(b"{\"it's\": 1}".to_vec()),
            body_source: BodySource::Inline,
            body_text: None,
            follow_redirects: true,
            no_log: false,
            timeout: Duration::from_secs(1),
            connection_timeout: Duration::from_secs(1),
            redirect: None,
            digest: None,
            client_cert: None,
            insecure: false,
            form: None,
        };
        assert_eq!(
            to_curl(&p),
            "curl -X POST --location \"https://x/y?a=\\$b\" \\\n    -H \"Content-Type: application/json\" \\\n    -d '{\"it'\\''s\": 1}'"
        );
        // And back.
        let back = from_curl(&to_curl(&p)).unwrap();
        assert_eq!(
            back,
            "POST https://x/y?a=$b\nContent-Type: application/json\n\n{\"it's\": 1}\n"
        );
    }
}
