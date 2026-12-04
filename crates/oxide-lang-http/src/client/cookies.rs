//! The cookie jar (S26, IntelliJ's `http-client.cookies`): cookies the
//! servers set are kept for the project and sent back with later requests
//! to the same site (by RFC 6265's domain, path, `Secure` and expiry
//! rules), unless a request says `# @no-cookie-jar`. A request's own
//! `Cookie` header goes first. Kept in the project's history folder, a
//! line per cookie as IntelliJ writes the file (domain, path, name,
//! value, expiry, tab-separated); session cookies are kept until OxIDE
//! quits and never written.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const FILE: &str = "http-client.cookies";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cookie {
    pub domain: String,
    /// Sent to the domain's subdomains too (it named a `Domain`).
    pub subdomains: bool,
    pub path: String,
    pub name: String,
    pub value: String,
    /// UNIX seconds; `None`: until OxIDE quits.
    pub expires: Option<i64>,
    pub secure: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Jar {
    pub cookies: Vec<Cookie>,
}

/// `(https, host, path)` of a URL.
fn parts(url: &str) -> Option<(bool, String, String)> {
    let (scheme, rest) = url.split_once("://")?;
    let https = scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("wss");
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = rest[..end].rsplit('@').next()?;
    let host = if let Some(v6) = authority.strip_prefix('[') {
        v6.split(']').next()?.to_string()
    } else {
        authority.split(':').next()?.to_string()
    };
    let path = rest[end..].split(['?', '#']).next().unwrap_or("");
    let path = if path.is_empty() { "/" } else { path };
    Some((https, host.to_ascii_lowercase(), path.to_string()))
}

/// RFC 6265 §5.1.4's default path: the request path up to its last `/`.
fn default_path(path: &str) -> String {
    match path.rfind('/') {
        Some(0) | None => "/".into(),
        Some(i) => path[..i].to_string(),
    }
}

fn path_matches(cookie: &str, request: &str) -> bool {
    request == cookie
        || (request.starts_with(cookie)
            && (cookie.ends_with('/') || request[cookie.len()..].starts_with('/')))
}

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

/// Days from 1970-01-01 to a date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(m);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// An `Expires` date (`Wed, 21 Oct 2015 07:28:00 GMT`, and the older
/// forms with dashes), as RFC 6265 §5.1.1 reads them: UNIX seconds.
pub fn parse_date(s: &str) -> Option<i64> {
    let (mut time, mut day, mut month, mut year) = (None, None, None, None);
    for tok in s.split(|c: char| !c.is_ascii_alphanumeric() && c != ':') {
        if tok.is_empty() {
            continue;
        }
        if time.is_none() && tok.contains(':') {
            let p: Vec<u32> = tok.split(':').filter_map(|x| x.parse().ok()).collect();
            if p.len() == 3 {
                time = Some((p[0], p[1], p[2]));
                continue;
            }
        }
        if day.is_none()
            && tok.len() <= 2
            && let Ok(d) = tok.parse::<u32>()
        {
            day = Some(d);
            continue;
        }
        if month.is_none()
            && let Some(m) = MONTHS
                .iter()
                .position(|m| tok.len() >= 3 && tok[..3].eq_ignore_ascii_case(m))
        {
            month = Some(m as u32 + 1);
            continue;
        }
        if year.is_none()
            && (2..=4).contains(&tok.len())
            && let Ok(y) = tok.parse::<i64>()
        {
            year = Some(match y {
                0..=69 => y + 2000,
                70..=99 => y + 1900,
                _ => y,
            });
        }
    }
    let (h, mi, sec) = time?;
    let days = days_from_civil(year?, month?, day?);
    Some(days * 86_400 + i64::from(h) * 3600 + i64::from(mi) * 60 + i64::from(sec))
}

/// The date as IntelliJ's file writes it.
fn http_date(secs: i64) -> String {
    let (y, mo, d, h, mi, s) = super::vars::civil(secs);
    let days = secs.div_euclid(86_400);
    let wd = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][days.rem_euclid(7) as usize];
    let mon = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ][mo as usize - 1];
    format!("{wd}, {d:02} {mon} {y} {h:02}:{mi:02}:{s:02} GMT")
}

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

impl Jar {
    /// Read a jar's file (none: empty).
    pub fn read(path: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        let cookies = text
            .lines()
            .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
            .filter_map(|l| {
                let f: Vec<&str> = l.split('\t').collect();
                if f.len() < 5 {
                    return None;
                }
                let (subdomains, domain) = match f[0].strip_prefix('.') {
                    Some(d) => (true, d),
                    None => (false, f[0]),
                };
                Some(Cookie {
                    domain: domain.to_string(),
                    subdomains,
                    path: f[1].to_string(),
                    name: f[2].to_string(),
                    value: f[3].to_string(),
                    expires: parse_date(f[4]),
                    secure: f.get(5).is_some_and(|s| *s == "secure"),
                })
            })
            .collect();
        Self { cookies }
    }

    /// The file's text: the cookies that last beyond OxIDE.
    pub fn text(&self) -> String {
        let mut out = String::from("# domain\tpath\tname\tvalue\tdate\n");
        for c in &self.cookies {
            let Some(e) = c.expires else { continue };
            let dot = if c.subdomains { "." } else { "" };
            out.push_str(&format!(
                "{dot}{}\t{}\t{}\t{}\t{}{}\n",
                c.domain,
                c.path,
                c.name,
                c.value,
                http_date(e),
                if c.secure { "\tsecure" } else { "" }
            ));
        }
        out
    }

    /// The `Cookie` header's value for a request to `url`.
    pub fn header_for(&self, url: &str, now: i64) -> Option<String> {
        let (https, host, path) = parts(url)?;
        let mut hits: Vec<&Cookie> = self
            .cookies
            .iter()
            .filter(|c| c.expires.is_none_or(|e| e > now))
            .filter(|c| !c.secure || https)
            .filter(|c| {
                host == c.domain || (c.subdomains && host.ends_with(&format!(".{}", c.domain)))
            })
            .filter(|c| path_matches(&c.path, &path))
            .collect();
        if hits.is_empty() {
            return None;
        }
        // Longer paths first (RFC 6265 §5.4).
        hits.sort_by_key(|c| std::cmp::Reverse(c.path.len()));
        Some(
            hits.iter()
                .map(|c| format!("{}={}", c.name, c.value))
                .collect::<Vec<_>>()
                .join("; "),
        )
    }

    /// Keep what a response to `url` set (`Set-Cookie` values). Whether
    /// anything changed.
    pub fn store(&mut self, url: &str, set_cookies: &[&str], now: i64) -> bool {
        let Some((_, host, path)) = parts(url) else {
            return false;
        };
        let mut changed = false;
        for sc in set_cookies {
            let mut attrs = sc.split(';');
            let Some((name, value)) = attrs.next().and_then(|nv| nv.split_once('=')) else {
                continue;
            };
            let (name, value) = (name.trim().to_string(), value.trim().to_string());
            if name.is_empty() {
                continue;
            }
            let mut c = Cookie {
                domain: host.clone(),
                subdomains: false,
                path: default_path(&path),
                name,
                value,
                expires: None,
                secure: false,
            };
            let mut max_age = None;
            for a in attrs {
                let (k, v) = a.split_once('=').unwrap_or((a, ""));
                let (k, v) = (k.trim().to_ascii_lowercase(), v.trim());
                match k.as_str() {
                    "expires" => {
                        if c.expires.is_none() {
                            c.expires = parse_date(v);
                        }
                    }
                    "max-age" => max_age = v.parse::<i64>().ok(),
                    "domain" => {
                        let d = v.trim_start_matches('.').to_ascii_lowercase();
                        // Only the host or a domain above it (no public
                        // suffix list: a one-label domain is refused).
                        if !d.is_empty()
                            && (host == d || host.ends_with(&format!(".{d}")))
                            && (d.contains('.') || d == host)
                        {
                            c.domain = d;
                            c.subdomains = true;
                        } else {
                            c.name.clear();
                        }
                    }
                    "path" if v.starts_with('/') => c.path = v.to_string(),
                    "secure" => c.secure = true,
                    _ => {}
                }
            }
            if c.name.is_empty() {
                continue;
            }
            if let Some(m) = max_age {
                c.expires = Some(now + m);
            }
            self.cookies
                .retain(|o| !(o.name == c.name && o.domain == c.domain && o.path == c.path));
            // An expiry past is how a server deletes one.
            if c.expires.is_none_or(|e| e > now) {
                self.cookies.push(c);
            }
            changed = true;
        }
        changed
    }
}

/// Jars by their file, read once, kept until OxIDE quits.
static JARS: Mutex<Option<HashMap<PathBuf, Jar>>> = Mutex::new(None);

/// The project's jar (`path`: its file), used through `f`, written back
/// when `f` says it changed.
pub fn with_jar<R>(path: &Path, f: impl FnOnce(&mut Jar) -> (R, bool)) -> R {
    let mut all = JARS.lock().unwrap_or_else(|e| e.into_inner());
    let jar = all
        .get_or_insert_with(HashMap::new)
        .entry(path.to_path_buf())
        .or_insert_with(|| Jar::read(path));
    let (r, changed) = f(jar);
    if changed {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, jar.text());
    }
    r
}

/// Forget a jar's cookies (and its file).
pub fn clear(path: &Path) {
    let mut all = JARS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(m) = all.as_mut() {
        m.remove(path);
    }
    let _ = std::fs::remove_file(path);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(
            parse_date("Wed, 21 Oct 2015 07:28:00 GMT"),
            Some(1_445_412_480)
        );
        assert_eq!(
            parse_date("Wednesday, 21-Oct-15 07:28:00 GMT"),
            Some(1_445_412_480)
        );
        assert_eq!(http_date(1_445_412_480), "Wed, 21 Oct 2015 07:28:00 GMT");
        assert_eq!(parse_date("nonsense"), None);
    }

    #[test]
    fn kept_and_sent_by_the_rules() {
        let now = 1_700_000_000;
        let mut j = Jar::default();
        assert!(j.store(
            "https://api.example.org/v1/login",
            &[
                "sid=abc; Path=/; Secure; HttpOnly",
                "pref=dark; Domain=example.org; Max-Age=3600; Path=/",
                "local=1",
                "evil=1; Domain=other.org",
                "gone=1; Max-Age=0",
            ],
            now
        ));
        assert_eq!(j.cookies.len(), 3);
        assert_eq!(
            j.header_for("https://api.example.org/v1/items", now)
                .as_deref(),
            Some("local=1; sid=abc; pref=dark")
        );
        // Not Secure, another path, a sibling subdomain.
        assert_eq!(
            j.header_for("http://api.example.org/", now).as_deref(),
            Some("pref=dark")
        );
        assert_eq!(
            j.header_for("https://www.example.org/", now).as_deref(),
            Some("pref=dark")
        );
        assert_eq!(j.header_for("https://example.com/", now), None);
        // Expired.
        assert_eq!(j.header_for("http://www.example.org/", now + 7200), None);
        // Replaced, then deleted.
        j.store("https://api.example.org/", &["sid=new; Path=/"], now);
        assert!(
            j.header_for("https://api.example.org/", now)
                .unwrap()
                .contains("sid=new")
        );
        j.store(
            "https://api.example.org/",
            &["sid=x; Path=/; Max-Age=-1"],
            now,
        );
        assert!(
            !j.header_for("https://api.example.org/", now)
                .unwrap()
                .contains("sid")
        );
    }

    #[test]
    fn the_file_keeps_lasting_cookies() {
        let mut j = Jar::default();
        j.store(
            "https://a.org/",
            &[
                "s=1",
                "p=2; Domain=a.org; Expires=Wed, 21 Oct 2037 07:28:00 GMT; Secure",
            ],
            1_700_000_000,
        );
        let text = j.text();
        assert!(
            text.ends_with(".a.org\t/\tp\t2\tWed, 21 Oct 2037 07:28:00 GMT\tsecure\n"),
            "{text}"
        );
        let dir = std::env::temp_dir().join(format!("oxide-jar-{}", now()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(FILE), &text).unwrap();
        let back = Jar::read(&dir.join(FILE));
        assert_eq!(back.cookies.len(), 1);
        assert_eq!(back.cookies[0].name, "p");
        assert!(back.cookies[0].secure && back.cookies[0].subdomains);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
