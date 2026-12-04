//! `{{variables}}` (http-client-variables): in-place variables first
//! (which may use others), then the environment's, then dynamic ones
//! (`$uuid`, `$timestamp`, `$random.integer(1, 10)`…) and the system's
//! (`$env.NAME`, or `$processEnv.NAME` as older versions wrote it). A
//! name nothing resolves is an error naming it: IntelliJ stops with a
//! notification rather than send `{{name}}`.

use std::cell::Cell;
use std::ops::Range;

use super::parse::HttpFile;

/// The dynamic variables, as completion offers them, with what they are.
pub const DYNAMIC: &[(&str, &str)] = &[
    ("$uuid", "A random UUID"),
    ("$random.uuid", "A random UUID"),
    ("$timestamp", "The current UNIX timestamp"),
    ("$isoTimestamp", "The current time, ISO-8601, UTC"),
    ("$randomInt", "A random integer from 0 to 1000"),
    (
        "$random.integer()",
        "A random integer from `from` to `to` (exclusive)",
    ),
    ("$random.float()", "A random float from `from` to `to`"),
    (
        "$random.alphabetic()",
        "A random string of letters of a length",
    ),
    (
        "$random.alphanumeric()",
        "A random string of letters, digits and _ of a length",
    ),
    (
        "$random.hexadecimal()",
        "A random hexadecimal string of a length",
    ),
    ("$random.email", "A random email address"),
    ("$env.", "A system environment variable"),
    ("$projectRoot", "The project's folder"),
    ("$historyFolder", "The folder responses are kept in"),
];

/// Looks up the system's environment variables (a test gives its own).
pub type EnvLookup = Box<dyn Fn(&str) -> Option<String>>;

/// Resolves a request's variables.
pub struct Resolver {
    file: Vec<(String, String)>,
    env: Vec<(String, String)>,
    /// `client.global`'s (D-830).
    globals: Vec<(String, String)>,
    /// The request's own (`request.variables.set` in its pre-request
    /// script).
    request: Vec<(String, String)>,
    system: EnvLookup,
    /// `$projectRoot`, `$historyFolder` and the like.
    predefined: Vec<(String, String)>,
    seed: Cell<u64>,
    /// What the run should say about values it changed (a clamped
    /// length).
    notes: std::cell::RefCell<Vec<String>>,
    /// Where OAuth 2.0 tokens are kept for (the project and environment):
    /// `$auth.token(…)` gives one kept; `None`: never.
    auth_scope: Option<String>,
    /// `$auth.token(…)` names asked for that had no token (the run
    /// acquires them and resolves again).
    auth_wanted: std::cell::RefCell<Vec<String>>,
}

/// The longest random string a dynamic variable makes (a typo's
/// `$random.alphabetic(9999999999)` would take gigabytes).
pub const MAX_RANDOM_LEN: usize = 100_000;

impl Resolver {
    /// For a file's in-place variables and an environment's.
    pub fn new(file: &HttpFile, env: Vec<(String, String)>, system: EnvLookup) -> Self {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0x9e37_79b9, |d| d.as_nanos() as u64)
            ^ ((&0u8 as *const u8 as u64) << 16);
        Self {
            file: file
                .vars
                .iter()
                .map(|v| (v.name.clone(), v.value.clone()))
                .collect(),
            env,
            globals: Vec::new(),
            request: Vec::new(),
            system,
            predefined: Vec::new(),
            seed: Cell::new(seed | 1),
            notes: Default::default(),
            auth_scope: None,
            auth_wanted: Default::default(),
        }
    }

    /// OAuth 2.0 tokens kept for `scope` are given for `$auth.token(…)`.
    pub fn with_auth_scope(mut self, scope: impl Into<String>) -> Self {
        self.auth_scope = Some(scope.into());
        self
    }

    /// The `$auth.token(…)` / `$auth.idToken(…)` names asked for with no
    /// token to give, by [`super::oauth::name`].
    pub fn auth_wanted(&self) -> Vec<String> {
        self.auth_wanted.borrow().clone()
    }

    /// The environment's variables.
    pub fn env_vars(&self) -> &[(String, String)] {
        &self.env
    }

    /// Give a predefined variable's value (a token acquired).
    pub fn add(&mut self, name: &str, value: impl Into<String>) {
        self.predefined.retain(|(k, _)| k != name);
        self.predefined.push((name.to_string(), value.into()));
    }

    /// The system's environment as it is.
    pub fn system_env() -> EnvLookup {
        Box::new(|k| std::env::var(k).ok())
    }

    /// Scripts' global variables (`client.global.set`).
    pub fn with_globals(mut self, globals: Vec<(String, String)>) -> Self {
        self.globals = globals;
        self
    }

    /// The request's own variables (`request.variables.set`).
    pub fn set_request_vars(&mut self, vars: Vec<(String, String)>) {
        self.request = vars;
    }

    /// Whether `name` is a variable it knows (not a dynamic one).
    pub fn knows(&self, name: &str) -> bool {
        [&self.env, &self.globals, &self.file, &self.request]
            .iter()
            .any(|l| l.iter().any(|(k, _)| k == name))
    }

    /// Add a predefined variable (`$projectRoot`).
    pub fn with(mut self, name: &str, value: impl Into<String>) -> Self {
        self.predefined.push((name.to_string(), value.into()));
        self
    }

    /// What resolving had to change, once each (for the run to say).
    pub fn take_notes(&self) -> Vec<String> {
        std::mem::take(&mut *self.notes.borrow_mut())
    }

    fn length(&self, func: &str, n: Option<i64>) -> Option<usize> {
        let n = n?.max(1);
        if n as u64 > MAX_RANDOM_LEN as u64 {
            let note = format!("${func}({n}): made {MAX_RANDOM_LEN} characters, the most it makes");
            let mut notes = self.notes.borrow_mut();
            if !notes.contains(&note) {
                notes.push(note);
            }
            return Some(MAX_RANDOM_LEN);
        }
        Some(n as usize)
    }

    /// A fixed seed for random values (tests).
    pub fn seeded(self, seed: u64) -> Self {
        self.seed.set(seed | 1);
        self
    }

    fn next(&self) -> u64 {
        // xorshift64*
        let mut x = self.seed.get();
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.seed.set(x);
        x.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    /// `text` with its `{{variables}}` replaced; else the names nothing
    /// resolves.
    pub fn resolve(&self, text: &str) -> Result<String, Vec<String>> {
        let mut missing = Vec::new();
        let out = self.substitute(text, 0, &mut missing);
        if missing.is_empty() {
            Ok(out)
        } else {
            missing.dedup();
            Err(missing)
        }
    }

    /// `text` with the variables it knows replaced and the others left
    /// as written (`tryGetSubstituted`, D-830).
    pub fn resolve_known(&self, text: &str) -> String {
        self.substitute(text, 0, &mut Vec::new())
    }

    /// The variables `text` names (`{{name}}`), in order, once each.
    pub fn names_in(text: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut rest = text;
        while let Some(open) = rest.find("{{") {
            let Some(close) = rest[open + 2..].find("}}") else {
                break;
            };
            let name = rest[open + 2..open + 2 + close].trim().to_string();
            if !out.contains(&name) {
                out.push(name);
            }
            rest = &rest[open + 4 + close..];
        }
        out
    }

    fn substitute(&self, text: &str, depth: usize, missing: &mut Vec<String>) -> String {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(open) = rest.find("{{") {
            let Some(close) = rest[open + 2..].find("}}") else {
                break;
            };
            out.push_str(&rest[..open]);
            let name = rest[open + 2..open + 2 + close].trim();
            match self.value(name, depth, missing) {
                Some(v) => out.push_str(&v),
                None => {
                    if !missing.iter().any(|m| m == name) {
                        missing.push(name.to_string());
                    }
                    out.push_str(&rest[open..open + 4 + close]);
                }
            }
            rest = &rest[open + 4 + close..];
        }
        out.push_str(rest);
        out
    }

    fn value(&self, name: &str, depth: usize, missing: &mut Vec<String>) -> Option<String> {
        if let Some((id_token, id)) = super::oauth::reference(name) {
            let key = super::oauth::name(id_token, &id);
            if let Some((_, v)) = self.predefined.iter().find(|(k, _)| *k == key) {
                return Some(v.clone());
            }
            let kept = self.auth_scope.as_ref().and_then(|scope| {
                let c = super::oauth::config(&self.env, &id, &|s| self.resolve_known(s)).ok()?;
                super::oauth::kept(scope, &c, id_token)
            });
            if kept.is_none() && !self.auth_wanted.borrow().contains(&key) {
                self.auth_wanted.borrow_mut().push(key);
            }
            return kept;
        }
        if let Some(d) = name.strip_prefix('$') {
            if let Some((_, v)) = self.predefined.iter().find(|(k, _)| k == name) {
                return Some(v.clone());
            }
            return self.dynamic(d);
        }
        // IntelliJ's order (http-client-variables): the environment's,
        // then scripts' globals, then the file's in-place ones, then the
        // request's own.
        let raw = self
            .env
            .iter()
            .find(|(k, _)| k == name)
            .or_else(|| self.globals.iter().find(|(k, _)| k == name))
            .or_else(|| self.file.iter().rev().find(|(k, _)| k == name))
            .or_else(|| self.request.iter().find(|(k, _)| k == name))
            .map(|(_, v)| v.clone())?;
        // Values may use other variables (not forever).
        if depth > 16 {
            return Some(raw);
        }
        Some(self.substitute(&raw, depth + 1, missing))
    }

    fn random_below(&self, n: u64) -> u64 {
        if n == 0 { 0 } else { self.next() % n }
    }

    fn random_string(&self, n: usize, alphabet: &[u8]) -> String {
        (0..n)
            .map(|_| alphabet[self.random_below(alphabet.len() as u64) as usize] as char)
            .collect()
    }

    fn dynamic(&self, d: &str) -> Option<String> {
        const LETTERS: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
        const ALNUM: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_";
        const HEX: &[u8] = b"0123456789abcdef";
        if let Some(var) = d
            .strip_prefix("env.")
            .or_else(|| d.strip_prefix("processEnv."))
        {
            return (self.system)(var);
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        let (func, args) = match d.split_once('(') {
            Some((f, a)) => {
                let a = a.strip_suffix(')')?;
                let args: Vec<&str> = a
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .collect();
                (f.trim(), args)
            }
            None => (d, Vec::new()),
        };
        let int = |i: usize| args.get(i).and_then(|a| a.parse::<i64>().ok());
        let float = |i: usize| args.get(i).and_then(|a| a.parse::<f64>().ok());
        Some(match func {
            "uuid" | "random.uuid" => self.uuid(),
            "timestamp" => now.as_secs().to_string(),
            "isoTimestamp" => iso_utc(now.as_secs() as i64, now.subsec_millis()),
            "randomInt" => self.random_below(1001).to_string(),
            "random.integer" => {
                let (from, to) = (int(0).unwrap_or(0), int(1).unwrap_or(1000));
                if to <= from {
                    return Some(from.to_string());
                }
                // In i128: `to - from` may not fit an i64.
                let span = (i128::from(to) - i128::from(from)) as u128;
                let r = if span > u128::from(u64::MAX) {
                    u128::from(self.next())
                } else {
                    u128::from(self.random_below(span as u64))
                };
                (i128::from(from) + r as i128).to_string()
            }
            "random.float" => {
                let (from, to) = (float(0).unwrap_or(0.0), float(1).unwrap_or(1000.0));
                let u = (self.next() >> 11) as f64 / (1u64 << 53) as f64;
                (from + u * (to - from)).to_string()
            }
            "random.alphabetic" => self.random_string(self.length(func, int(0))?, LETTERS),
            "random.alphanumeric" => self.random_string(self.length(func, int(0))?, ALNUM),
            "random.hexadecimal" => self.random_string(self.length(func, int(0))?, HEX),
            "random.email" => format!(
                "{}@{}.com",
                self.random_string(8, &LETTERS[..26]),
                self.random_string(6, &LETTERS[..26])
            ),
            _ => return None,
        })
    }

    fn uuid(&self) -> String {
        let (a, b) = (self.next(), self.next());
        let mut bytes = [0u8; 16];
        bytes[..8].copy_from_slice(&a.to_be_bytes());
        bytes[8..].copy_from_slice(&b.to_be_bytes());
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        let h: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        format!(
            "{}-{}-{}-{}-{}",
            &h[..8],
            &h[8..12],
            &h[12..16],
            &h[16..20],
            &h[20..]
        )
    }
}

/// `2024-01-02T03:04:05.678Z`.
pub fn iso_utc(secs: i64, millis: u32) -> String {
    let (y, mo, d, h, mi, s) = civil(secs);
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}.{millis:03}Z")
}

/// Year, month, day, hour, minute, second of a UNIX time (UTC).
pub fn civil(secs: i64) -> (i64, u32, u32, u32, u32, u32) {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Howard Hinnant's days-to-civil.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (
        y,
        m,
        d,
        (rem / 3600) as u32,
        (rem % 3600 / 60) as u32,
        (rem % 60) as u32,
    )
}

/// What completion offers in `{{ }}`: in-place variables, the
/// environment's, then the dynamic ones: (name, detail).
pub fn completions(file: &HttpFile, env_vars: &[(String, String)]) -> Vec<(String, String)> {
    completions_with(file, env_vars, &[])
}

/// [`completions`] with variables scripts set (D-830): their names and
/// what they are.
pub fn completions_with(
    file: &HttpFile,
    env_vars: &[(String, String)],
    scripted: &[(String, String)],
) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for (k, d) in scripted {
        if !out.iter().any(|(n, _)| n == k) {
            out.push((k.clone(), d.clone()));
        }
    }
    for v in &file.vars {
        if !out.iter().any(|(n, _)| *n == v.name) {
            out.push((v.name.clone(), format!("File variable: {}", v.value)));
        }
    }
    for id in super::oauth::ids(env_vars) {
        out.push((
            super::oauth::name(false, &id),
            format!("OAuth 2.0 access token of '{id}'"),
        ));
        out.push((
            super::oauth::name(true, &id),
            format!("OAuth 2.0 ID token of '{id}'"),
        ));
    }
    for (k, v) in env_vars {
        if k == "Security" || k == super::ssl::KEY {
            continue;
        }
        if !out.iter().any(|(n, _)| n == k) {
            out.push((k.clone(), format!("Environment: {v}")));
        }
    }
    for (k, d) in DYNAMIC {
        out.push((k.to_string(), d.to_string()));
    }
    out
}

/// The variable name being typed at byte `at`: inside `{{` on the same
/// line with no `}}` before `at`. Its range (after the `{{` and any
/// spaces, up to `at`) and the text so far.
pub fn variable_at(text: &str, at: usize) -> Option<(Range<usize>, String)> {
    let at = at.min(text.len());
    let line_start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let before = &text[line_start..at];
    let open = before.rfind("{{")?;
    let inside = &before[open + 2..];
    if inside.contains("}}") {
        return None;
    }
    let lead = inside.len() - inside.trim_start().len();
    let name = &inside[lead..];
    if !name
        .chars()
        .all(|c| c.is_alphanumeric() || "_-.$()".contains(c) || c == ',' || c == ' ')
    {
        return None;
    }
    let start = line_start + open + 2 + lead;
    Some((start..at, name.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::parse::parse;

    fn resolver(text: &str, env: &[(&str, &str)]) -> Resolver {
        let f = parse(text);
        Resolver::new(
            &f,
            env.iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            Box::new(|k| (k == "HOME_X").then(|| "/home/x".to_string())),
        )
        .seeded(42)
    }

    /// IntelliJ's order: environment, globals, in-place, per-request.
    #[test]
    fn env_then_globals_then_file_then_request() {
        let r = resolver(
            "@host = {{scheme}}://example.org\n@id = 7\n@g = file\n@r = file\nGET {{host}}\n",
            &[("scheme", "https"), ("id", "8"), ("token", "t")],
        )
        .with_globals(vec![
            ("g".into(), "global".into()),
            ("id".into(), "9".into()),
        ]);
        let mut r = r;
        r.set_request_vars(vec![
            ("r".into(), "request".into()),
            ("only".into(), "mine".into()),
        ]);
        assert_eq!(
            r.resolve("{{host}}/u/{{ id }}?t={{token}}&g={{g}}&r={{r}}&o={{only}}")
                .unwrap(),
            "https://example.org/u/8?t=t&g=global&r=file&o=mine"
        );
        assert!(r.knows("only") && !r.knows("$uuid"));
        assert_eq!(r.resolve("{{$env.HOME_X}}").unwrap(), "/home/x");
        assert_eq!(r.resolve("{{$processEnv.HOME_X}}").unwrap(), "/home/x");
        assert_eq!(
            r.resolve("{{nope}} {{$env.NOPE}} {{nope}}"),
            Err(vec!["nope".to_string(), "$env.NOPE".to_string()])
        );
        let r = r.with("$projectRoot", "/p");
        assert_eq!(r.resolve("{{$projectRoot}}/x").unwrap(), "/p/x");
    }

    /// Lengths are clamped (and the run told); extreme bounds don't
    /// overflow.
    #[test]
    fn dynamic_values_are_bounded() {
        let r = resolver("GET x\n", &[]);
        let v = r.resolve("{{$random.alphabetic(9999999999)}}").unwrap();
        assert_eq!(v.len(), MAX_RANDOM_LEN);
        let notes = r.take_notes();
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].contains("100000"), "{notes:?}");
        assert!(r.take_notes().is_empty());
        let v = r.resolve("{{$random.hexadecimal(12)}}").unwrap();
        assert_eq!(v.len(), 12);
        let n: i128 = r
            .resolve(&format!(
                "{{{{$random.integer({}, {})}}}}",
                i64::MIN,
                i64::MAX
            ))
            .unwrap()
            .parse()
            .unwrap();
        assert!((i128::from(i64::MIN)..=i128::from(i64::MAX)).contains(&n));
    }

    #[test]
    fn dynamic_values() {
        let r = resolver("GET x\n", &[]);
        let u = r.resolve("{{$uuid}}").unwrap();
        assert_eq!(u.len(), 36);
        assert_eq!(&u[14..15], "4");
        assert_ne!(u, r.resolve("{{$random.uuid}}").unwrap());
        let t: u64 = r.resolve("{{$timestamp}}").unwrap().parse().unwrap();
        assert!(t > 1_700_000_000);
        assert!(r.resolve("{{$isoTimestamp}}").unwrap().ends_with('Z'));
        for _ in 0..50 {
            let n: i64 = r
                .resolve("{{$random.integer(5, 8)}}")
                .unwrap()
                .parse()
                .unwrap();
            assert!((5..8).contains(&n));
            let n: u64 = r.resolve("{{$randomInt}}").unwrap().parse().unwrap();
            assert!(n <= 1000);
            let f: f64 = r
                .resolve("{{$random.float(1, 2)}}")
                .unwrap()
                .parse()
                .unwrap();
            assert!((1.0..2.0).contains(&f));
        }
        let s = r.resolve("{{$random.alphabetic(10)}}").unwrap();
        assert!(s.len() == 10 && s.chars().all(|c| c.is_ascii_alphabetic()));
        let s = r.resolve("{{$random.hexadecimal(6)}}").unwrap();
        assert!(s.len() == 6 && s.chars().all(|c| c.is_ascii_hexdigit()));
        assert!(r.resolve("{{$random.email}}").unwrap().contains('@'));
        assert!(r.resolve("{{$random.nothing}}").is_err());
    }

    #[test]
    fn dates() {
        assert_eq!(iso_utc(0, 0), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso_utc(1_704_164_645, 5), "2024-01-02T03:04:05.005Z");
    }

    #[test]
    fn completion_places_and_items() {
        let t = "GET {{ho";
        let (r, n) = variable_at(t, t.len()).unwrap();
        assert_eq!((r, n.as_str()), (6..8, "ho"));
        let t = "GET {{ $ra";
        assert_eq!(variable_at(t, t.len()).unwrap().1, "$ra");
        assert!(variable_at("GET {{a}} x", 11).is_none());
        assert!(variable_at("GET x", 5).is_none());
        let f = parse("@a = 1\nGET x\n");
        let c = completions(&f, &[("b".into(), "2".into())]);
        assert_eq!(c[0].0, "a");
        assert_eq!(c[1], ("b".to_string(), "Environment: 2".to_string()));
        assert!(c.iter().any(|(n, _)| n == "$uuid"));
    }
}
