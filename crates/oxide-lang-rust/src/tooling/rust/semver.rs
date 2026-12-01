//! Cargo's version requirements (D-720), enough to tell which published
//! versions a dependency's `version = "…"` allows: caret (the default),
//! tilde, exact, comparisons, wildcards, and comma-separated sets, as
//! Cargo reads them (the `semver` crate's rules).

use std::cmp::Ordering;

/// A version: major, minor, patch, and its pre-release (empty: none).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: String,
}

impl Version {
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        let s = s.split('+').next()?;
        let (nums, pre) = match s.split_once('-') {
            Some((n, p)) => (n, p.to_string()),
            None => (s, String::new()),
        };
        let mut it = nums.split('.');
        let major = it.next()?.parse().ok()?;
        let minor = it.next()?.parse().ok()?;
        let patch = it.next()?.parse().ok()?;
        if it.next().is_some() {
            return None;
        }
        Some(Self {
            major,
            minor,
            patch,
            pre,
        })
    }

    pub fn is_pre(&self) -> bool {
        !self.pre.is_empty()
    }
}

impl Ord for Version {
    fn cmp(&self, o: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(o.major, o.minor, o.patch))
            .then_with(|| match (self.pre.is_empty(), o.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => cmp_pre(&self.pre, &o.pre),
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

fn cmp_pre(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.split('.'), b.split('.'));
    loop {
        match (x.next(), y.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(p), Some(q)) => {
                let o = match (p.parse::<u64>(), q.parse::<u64>()) {
                    (Ok(m), Ok(n)) => m.cmp(&n),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    _ => p.cmp(q),
                };
                if o != Ordering::Equal {
                    return o;
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Caret,
    Tilde,
    Exact,
    Greater,
    GreaterEq,
    Less,
    LessEq,
    Wild,
}

/// One comparator: an operator and a partial version (`1`, `1.2`,
/// `1.2.3`, with `*`/`x` parts cut off).
#[derive(Clone, Debug, PartialEq)]
struct Comparator {
    op: Op,
    major: Option<u64>,
    minor: Option<u64>,
    patch: Option<u64>,
    pre: String,
}

/// A requirement: every comparator must hold.
#[derive(Clone, Debug, PartialEq)]
pub struct Req(Vec<Comparator>);

impl Req {
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        if s.is_empty() || s == "*" {
            return Some(Req(vec![Comparator {
                op: Op::Wild,
                major: None,
                minor: None,
                patch: None,
                pre: String::new(),
            }]));
        }
        let mut out = Vec::new();
        for part in s.split(',') {
            let p = part.trim();
            let (op, rest) = [
                (">=", Op::GreaterEq),
                ("<=", Op::LessEq),
                (">", Op::Greater),
                ("<", Op::Less),
                ("=", Op::Exact),
                ("^", Op::Caret),
                ("~", Op::Tilde),
            ]
            .iter()
            .find_map(|(t, o)| p.strip_prefix(t).map(|r| (*o, r.trim())))
            .unwrap_or((Op::Caret, p));
            let (nums, pre) = match rest.split_once('-') {
                Some((n, pr)) => (n, pr.to_string()),
                None => (rest, String::new()),
            };
            let mut parts = nums.split('.');
            let mut num = |required: bool| -> Option<Option<u64>> {
                match parts.next() {
                    None if !required => Some(None),
                    None => None,
                    Some("*" | "x" | "X") => Some(None),
                    Some(n) => n.parse().ok().map(Some),
                }
            };
            let major = num(true)?;
            let minor = if major.is_some() { num(false)? } else { None };
            let patch = if minor.is_some() { num(false)? } else { None };
            if parts.next().is_some() {
                return None;
            }
            let op = if major.is_none() { Op::Wild } else { op };
            out.push(Comparator {
                op,
                major,
                minor,
                patch,
                pre,
            });
        }
        Some(Req(out))
    }

    /// Whether `v` meets it. A pre-release only meets a comparator naming
    /// a pre-release of the same version, as Cargo has it.
    pub fn matches(&self, v: &Version) -> bool {
        if v.is_pre()
            && !self.0.iter().any(|c| {
                !c.pre.is_empty()
                    && c.major == Some(v.major)
                    && c.minor == Some(v.minor)
                    && c.patch == Some(v.patch)
            })
        {
            return false;
        }
        self.0.iter().all(|c| c.matches(v))
    }
}

impl Comparator {
    fn lower(&self) -> Version {
        Version {
            major: self.major.unwrap_or(0),
            minor: self.minor.unwrap_or(0),
            patch: self.patch.unwrap_or(0),
            pre: self.pre.clone(),
        }
    }

    fn matches(&self, v: &Version) -> bool {
        let lower = self.lower();
        let (maj, min, pat) = (self.major, self.minor, self.patch);
        match self.op {
            Op::Wild => true,
            Op::Exact => {
                maj.is_none_or(|m| m == v.major)
                    && min.is_none_or(|m| m == v.minor)
                    && pat.is_none_or(|p| p == v.patch)
                    && (pat.is_none() || self.pre == v.pre)
            }
            Op::Greater => match (min, pat) {
                (None, _) => v.major > lower.major,
                (Some(_), None) => (v.major, v.minor) > (lower.major, lower.minor),
                _ => *v > lower,
            },
            Op::GreaterEq => *v >= lower,
            Op::Less => *v < lower,
            Op::LessEq => match (min, pat) {
                (None, _) => v.major <= lower.major,
                (Some(_), None) => (v.major, v.minor) <= (lower.major, lower.minor),
                _ => *v <= lower,
            },
            Op::Tilde => {
                *v >= lower && v.major == lower.major && (min.is_none() || v.minor == lower.minor)
            }
            Op::Caret => {
                if *v < lower {
                    return false;
                }
                match (maj, min, pat) {
                    (Some(0), Some(0), Some(_)) => {
                        v.major == 0 && v.minor == 0 && v.patch == lower.patch
                    }
                    (Some(0), Some(m), _) => v.major == 0 && v.minor == m,
                    (Some(0), None, _) => v.major == 0,
                    (Some(m), ..) => v.major == m,
                    _ => true,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(req: &str, v: &str) -> bool {
        Req::parse(req)
            .unwrap()
            .matches(&Version::parse(v).unwrap())
    }

    #[test]
    fn cargos_requirements() {
        assert!(m("1.2", "1.9.0") && !m("1.2", "2.0.0") && !m("1.2", "1.1.9"));
        assert!(m("0.3", "0.3.9") && !m("0.3", "0.4.0"));
        assert!(m("0.0.3", "0.0.3") && !m("0.0.3", "0.0.4"));
        assert!(m("~1.2", "1.2.9") && !m("~1.2", "1.3.0"));
        assert!(m("=1.2.3", "1.2.3") && !m("=1.2.3", "1.2.4"));
        assert!(m(">=1.2, <1.5", "1.4.0") && !m(">=1.2, <1.5", "1.5.0"));
        assert!(m("*", "9.9.9") && m("1.*", "1.7.0") && !m("1.*", "2.0.0"));
        assert!(!m("1", "1.1.0-beta.1") && m("1.1.0-beta.1", "1.1.0-beta.2"));
        assert!(Version::parse("1.0.0-alpha").unwrap() < Version::parse("1.0.0").unwrap());
        assert!(Req::parse("1.x.y.z").is_none() && Req::parse("abc").is_none());
    }
}
