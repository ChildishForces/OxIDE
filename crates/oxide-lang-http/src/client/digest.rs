//! HTTP Digest authentication (RFC 7616, as IntelliJ's HTTP Client does
//! it for `Authorization: Digest user password`): the server's challenge
//! read from `WWW-Authenticate`, answered with MD5 or SHA-256 (and their
//! `-sess` forms), `qop=auth` or `auth-int`, or neither (RFC 2069).

use md5::Digest as _;

/// A server's `Digest` challenge.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Challenge {
    pub realm: String,
    pub nonce: String,
    pub opaque: Option<String>,
    /// The protection the server offers (`auth`, `auth-int`).
    pub qop: Vec<String>,
    /// `MD5` when not said.
    pub algorithm: String,
    pub userhash: bool,
}

impl Challenge {
    /// The `Digest` challenge in a `WWW-Authenticate` value (which may
    /// hold other schemes' too).
    pub fn parse(header: &str) -> Option<Self> {
        let lower = header.to_ascii_lowercase();
        let start = lower
            .match_indices("digest")
            .find(|(i, _)| {
                (*i == 0 || header[..*i].trim_end().ends_with(',') || header[..*i].ends_with(' '))
                    && header[i + 6..].starts_with([' ', '\t'])
            })?
            .0;
        let mut c = Challenge {
            algorithm: "MD5".into(),
            ..Default::default()
        };
        let mut rest = header[start + 6..].trim_start();
        let mut seen_nonce = false;
        while !rest.is_empty() {
            let Some(eq) = rest.find('=') else { break };
            let key = rest[..eq].trim().trim_start_matches(',').trim();
            if key.contains(char::is_whitespace) {
                // The next scheme's name: this challenge ended.
                break;
            }
            rest = rest[eq + 1..].trim_start();
            let value;
            if let Some(q) = rest.strip_prefix('"') {
                let mut v = String::new();
                let mut chars = q.char_indices();
                let mut end = q.len();
                while let Some((i, ch)) = chars.next() {
                    match ch {
                        '\\' => {
                            if let Some((_, n)) = chars.next() {
                                v.push(n);
                            }
                        }
                        '"' => {
                            end = i + 1;
                            break;
                        }
                        _ => v.push(ch),
                    }
                }
                value = v;
                rest = &q[end.min(q.len())..];
            } else {
                let end = rest.find(',').unwrap_or(rest.len());
                value = rest[..end].trim().to_string();
                rest = &rest[end..];
            }
            rest = rest.trim_start().trim_start_matches(',').trim_start();
            match key.to_ascii_lowercase().as_str() {
                "realm" => c.realm = value,
                "nonce" => {
                    c.nonce = value;
                    seen_nonce = true;
                }
                "opaque" => c.opaque = Some(value),
                "qop" => {
                    c.qop = value
                        .split(',')
                        .map(|q| q.trim().to_ascii_lowercase())
                        .filter(|q| !q.is_empty())
                        .collect()
                }
                "algorithm" => c.algorithm = value,
                "userhash" => c.userhash = value.eq_ignore_ascii_case("true"),
                _ => {}
            }
        }
        seen_nonce.then_some(c)
    }

    /// The `Authorization` value answering it; `None` for an algorithm
    /// it doesn't know.
    pub fn answer(
        &self,
        user: &str,
        pass: &str,
        method: &str,
        uri: &str,
        cnonce: &str,
        body: Option<&[u8]>,
    ) -> Option<String> {
        let alg = self.algorithm.to_ascii_uppercase();
        let (h, sess): (fn(&[u8]) -> String, bool) = match alg.as_str() {
            "MD5" => (md5_hex, false),
            "MD5-SESS" => (md5_hex, true),
            "SHA-256" => (sha256_hex, false),
            "SHA-256-SESS" => (sha256_hex, true),
            _ => return None,
        };
        let nc = "00000001";
        let mut ha1 = h(format!("{user}:{}:{pass}", self.realm).as_bytes());
        if sess {
            ha1 = h(format!("{ha1}:{}:{cnonce}", self.nonce).as_bytes());
        }
        // `auth` when offered (or nothing said), else `auth-int`.
        let qop = if self.qop.is_empty() {
            None
        } else if self.qop.iter().any(|q| q == "auth") {
            Some("auth")
        } else if self.qop.iter().any(|q| q == "auth-int") {
            Some("auth-int")
        } else {
            return None;
        };
        let ha2 = match qop {
            Some("auth-int") => {
                h(format!("{method}:{uri}:{}", h(body.unwrap_or_default())).as_bytes())
            }
            _ => h(format!("{method}:{uri}").as_bytes()),
        };
        let response = match qop {
            Some(q) => h(format!("{ha1}:{}:{nc}:{cnonce}:{q}:{ha2}", self.nonce).as_bytes()),
            None => h(format!("{ha1}:{}:{ha2}", self.nonce).as_bytes()),
        };
        let username = if self.userhash {
            h(format!("{user}:{}", self.realm).as_bytes())
        } else {
            user.to_string()
        };
        let mut s = format!(
            "Digest username=\"{}\", realm=\"{}\", nonce=\"{}\", uri=\"{}\", algorithm={}, response=\"{response}\"",
            quote(&username),
            quote(&self.realm),
            quote(&self.nonce),
            quote(uri),
            self.algorithm,
        );
        if let Some(q) = qop {
            s.push_str(&format!(", qop={q}, nc={nc}, cnonce=\"{cnonce}\""));
        }
        if let Some(o) = &self.opaque {
            s.push_str(&format!(", opaque=\"{}\"", quote(o)));
        }
        if self.userhash {
            s.push_str(", userhash=true");
        }
        Some(s)
    }
}

fn quote(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

pub fn md5_hex(b: &[u8]) -> String {
    hex(&md5::Md5::digest(b))
}

pub fn sha256_hex(b: &[u8]) -> String {
    hex(&sha2::Sha256::digest(b))
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// The URI a Digest answer names: the request's path and query.
pub fn request_uri(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    match rest.find('/') {
        Some(i) => rest[i..].split('#').next().unwrap_or("/").to_string(),
        None => "/".into(),
    }
}

/// A client nonce: 16 hex digits from the clock and the address space.
pub fn cnonce() -> String {
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    let x = t ^ ((&t as *const u64 as u64).rotate_left(29));
    format!("{:016x}", x.wrapping_mul(0x2545_f491_4f6c_dd1d))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 7616 §3.9.1's example, MD5 and SHA-256.
    #[test]
    fn rfc_7616_examples() {
        let header = r#"Digest realm="http-auth@example.org", qop="auth, auth-int", algorithm=SHA-256, nonce="7ypf/xlj9XXwfDPEoM4URrv/xwf94BcCAzFZH4GiTo0v", opaque="FQhe/qaU925kfnzjCev0ciny7QMkPqMAFRtzCUYo5tdS""#;
        let c = Challenge::parse(header).unwrap();
        assert_eq!(c.realm, "http-auth@example.org");
        assert_eq!(c.qop, vec!["auth", "auth-int"]);
        let a = c
            .answer(
                "Mufasa",
                "Circle of Life",
                "GET",
                "/dir/index.html",
                "f2/wE4q74E6zIJEtWaHKaf5wv/H5QzzpXusqGemxURZJ",
                None,
            )
            .unwrap();
        assert!(
            a.contains(
                "response=\"753927fa0e85d155564e2e272a28d1802ca10daf4496794697cf8db5856cb6c1\""
            ),
            "{a}"
        );
        let md5 = Challenge {
            algorithm: "MD5".into(),
            ..c
        };
        let a = md5
            .answer(
                "Mufasa",
                "Circle of Life",
                "GET",
                "/dir/index.html",
                "f2/wE4q74E6zIJEtWaHKaf5wv/H5QzzpXusqGemxURZJ",
                None,
            )
            .unwrap();
        assert!(
            a.contains("response=\"8ca523f5e9506fed4657c9700eebdbec\""),
            "{a}"
        );
        assert!(a.contains("qop=auth, nc=00000001"), "{a}");
        assert!(
            a.contains("opaque=\"FQhe/qaU925kfnzjCev0ciny7QMkPqMAFRtzCUYo5tdS\""),
            "{a}"
        );
    }

    #[test]
    fn challenges_among_others() {
        let c =
            Challenge::parse(r#"Basic realm="b", Digest realm="d", nonce=abc, qop=auth"#).unwrap();
        assert_eq!((c.realm.as_str(), c.nonce.as_str()), ("d", "abc"));
        assert!(Challenge::parse(r#"Basic realm="b""#).is_none());
        assert_eq!(request_uri("http://h:1/a/b?c=d#e"), "/a/b?c=d");
        assert_eq!(request_uri("http://h"), "/");
    }
}
