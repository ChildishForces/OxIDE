//! A Cargo manifest read for its dependencies and features (D-720), with
//! every name and value's place (bytes), forgiving of text being typed: a
//! line that doesn't parse is skipped, not the file. Dependency tables are
//! `[dependencies]`, `[dev-dependencies]`, `[build-dependencies]`, their
//! `[target.….…]` forms and `[workspace.dependencies]`, in each of the
//! forms Cargo takes (`name = "1"`, an inline table, a dotted key, a
//! `[dependencies.name]` table).

use std::ops::Range;

/// A value, with its place: a string's is its contents' (inside the
/// quotes).
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Str(String, Range<usize>),
    Bool(bool),
    /// An array's strings (each with its contents' place), and the place
    /// of the whole array (brackets included).
    Array(Vec<(String, Range<usize>)>, Range<usize>),
    Table(Vec<Field>),
    Other,
}

/// `key = value` in an entry.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub key: String,
    pub key_span: Range<usize>,
    pub value: Value,
}

/// A dependency or a feature.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub key: String,
    pub key_span: Range<usize>,
    /// Its table (`dependencies`, `target.'cfg(unix)'.dependencies`,
    /// `features`…).
    pub table: String,
    /// What it says: `version`, `path`, `features`… (a bare string is its
    /// `version`); for a feature, `value` (its array).
    pub fields: Vec<Field>,
    /// From its first byte to the end of its last line, newline included
    /// (what removing it removes).
    pub span: Range<usize>,
    /// The end of its last value on its line (where a hint goes).
    pub end: usize,
}

impl Entry {
    pub fn field(&self, key: &str) -> Option<&Field> {
        self.fields.iter().find(|f| f.key == key)
    }

    pub fn str(&self, key: &str) -> Option<(&str, Range<usize>)> {
        match &self.field(key)?.value {
            Value::Str(s, r) => Some((s.as_str(), r.clone())),
            _ => None,
        }
    }

    pub fn bool(&self, key: &str) -> bool {
        matches!(self.field(key).map(|f| &f.value), Some(Value::Bool(true)))
    }

    pub fn array(&self, key: &str) -> &[(String, Range<usize>)] {
        match self.field(key).map(|f| &f.value) {
            Some(Value::Array(a, _)) => a,
            _ => &[],
        }
    }

    /// The crate's name on the registry (`package = …`, else the key).
    pub fn package(&self) -> &str {
        self.str("package").map_or(self.key.as_str(), |(s, _)| s)
    }

    /// From the registry: not a path, git or workspace dependency.
    pub fn is_registry(&self) -> bool {
        self.field("path").is_none()
            && self.field("git").is_none()
            && !self.bool("workspace")
            && self.field("registry").is_none()
    }
}

/// Whether a table holds dependencies.
pub fn is_dependency_table(table: &str) -> bool {
    let last = table.rsplit('.').next().unwrap_or(table);
    matches!(
        last,
        "dependencies"
            | "dev-dependencies"
            | "build-dependencies"
            | "dev_dependencies"
            | "build_dependencies"
    )
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Manifest {
    pub dependencies: Vec<Entry>,
    pub features: Vec<Entry>,
    /// `[package] name`.
    pub package: Option<String>,
    /// Every table header: (its name, the header's place).
    pub tables: Vec<(String, Range<usize>)>,
}

struct Cursor<'a> {
    text: &'a str,
    at: usize,
}

impl<'a> Cursor<'a> {
    fn peek(&self) -> Option<char> {
        self.text[self.at..].chars().next()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.at += c.len_utf8();
        Some(c)
    }

    /// Spaces and tabs (and, with `lines`, newlines and comments).
    fn skip(&mut self, lines: bool) {
        while let Some(c) = self.peek() {
            match c {
                ' ' | '\t' => {
                    self.bump();
                }
                '\n' | '\r' if lines => {
                    self.bump();
                }
                '#' if lines => {
                    while self.peek().is_some_and(|c| c != '\n') {
                        self.bump();
                    }
                }
                _ => break,
            }
        }
    }

    fn rest_of_line(&mut self) {
        while self.peek().is_some_and(|c| c != '\n') {
            self.bump();
        }
        if self.peek() == Some('\n') {
            self.bump();
        }
    }

    /// A key: bare (`a-z0-9_-`) or quoted; its text and place.
    fn key(&mut self) -> Option<(String, Range<usize>)> {
        match self.peek()? {
            '"' | '\'' => {
                let (s, r) = self.string()?;
                Some((s, r))
            }
            c if c.is_ascii_alphanumeric() || c == '_' || c == '-' => {
                let start = self.at;
                while self
                    .peek()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                {
                    self.bump();
                }
                Some((self.text[start..self.at].to_string(), start..self.at))
            }
            _ => None,
        }
    }

    /// A dotted key: its parts.
    fn dotted(&mut self) -> Option<Vec<(String, Range<usize>)>> {
        let mut parts = vec![self.key()?];
        loop {
            self.skip(false);
            if self.peek() != Some('.') {
                return Some(parts);
            }
            self.bump();
            self.skip(false);
            parts.push(self.key()?);
        }
    }

    /// A string (basic or literal, one line); its contents and their
    /// place. An unclosed one runs to the end of its line.
    fn string(&mut self) -> Option<(String, Range<usize>)> {
        let q = self.bump()?;
        let start = self.at;
        let mut out = String::new();
        loop {
            match self.peek() {
                None | Some('\n') => return Some((out, start..self.at)),
                Some(c) if c == q => {
                    let end = self.at;
                    self.bump();
                    return Some((out, start..end));
                }
                Some('\\') if q == '"' => {
                    self.bump();
                    if let Some(c) = self.bump() {
                        out.push(c);
                    }
                }
                Some(c) => {
                    out.push(c);
                    self.bump();
                }
            }
        }
    }

    fn value(&mut self) -> Value {
        match self.peek() {
            Some('"' | '\'') => match self.string() {
                Some((s, r)) => Value::Str(s, r),
                None => Value::Other,
            },
            Some('[') => {
                let start = self.at;
                self.bump();
                let mut items = Vec::new();
                loop {
                    self.skip(true);
                    match self.peek() {
                        None => break,
                        Some(']') => {
                            self.bump();
                            break;
                        }
                        Some(',') => {
                            self.bump();
                        }
                        Some('"' | '\'') => {
                            if let Some(s) = self.string() {
                                items.push(s);
                            }
                        }
                        // A table header: the array was never closed.
                        Some('[') if self.text[..self.at].ends_with('\n') => break,
                        Some(_) => {
                            let _ = self.value();
                            if self.at == start {
                                self.bump();
                            }
                        }
                    }
                }
                Value::Array(items, start..self.at)
            }
            Some('{') => {
                self.bump();
                let mut fields = Vec::new();
                loop {
                    self.skip(false);
                    match self.peek() {
                        None | Some('\n') => break,
                        Some('}') => {
                            self.bump();
                            break;
                        }
                        Some(',') => {
                            self.bump();
                        }
                        _ => {
                            let Some(parts) = self.dotted() else {
                                self.bump();
                                continue;
                            };
                            self.skip(false);
                            if self.peek() != Some('=') {
                                continue;
                            }
                            self.bump();
                            self.skip(false);
                            let value = self.value();
                            let (key, key_span) = parts.last().cloned().unwrap_or_default();
                            fields.push(Field {
                                key,
                                key_span,
                                value,
                            });
                        }
                    }
                }
                Value::Table(fields)
            }
            _ => {
                let start = self.at;
                while self
                    .peek()
                    .is_some_and(|c| !matches!(c, ',' | '}' | ']' | '\n' | '\r' | '#' | ' ' | '\t'))
                {
                    self.bump();
                }
                match &self.text[start..self.at] {
                    "true" => Value::Bool(true),
                    "false" => Value::Bool(false),
                    _ => Value::Other,
                }
            }
        }
    }
}

/// A manifest's `[lib] name`, if it gives one (D-728: the name its
/// dependents' sources use).
pub fn lib_name(text: &str) -> Option<String> {
    let mut in_lib = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            in_lib = t.split('#').next().map(str::trim) == Some("[lib]");
            continue;
        }
        if !in_lib {
            continue;
        }
        if let Some((k, v)) = t.split_once('=')
            && k.trim() == "name"
        {
            let v = v.split('#').next().unwrap_or("").trim();
            let v = v.trim_matches(|c| c == '"' || c == '\'');
            return (!v.is_empty()).then(|| v.to_string());
        }
    }
    None
}

/// Read a manifest.
pub fn parse(text: &str) -> Manifest {
    let mut m = Manifest::default();
    let mut c = Cursor { text, at: 0 };
    let mut table = String::new();
    // A `[dependencies.name]` table being read: its entry's index.
    let mut sub: Option<usize> = None;
    loop {
        c.skip(true);
        let Some(ch) = c.peek() else { break };
        let line_start = text[..c.at].rfind('\n').map_or(0, |i| i + 1);
        if ch == '[' {
            let start = c.at;
            c.bump();
            let array = c.peek() == Some('[');
            if array {
                c.bump();
            }
            c.skip(false);
            let parts = c.dotted().unwrap_or_default();
            let name = parts
                .iter()
                .map(|(p, _)| p.as_str())
                .collect::<Vec<_>>()
                .join(".");
            c.rest_of_line();
            m.tables.push((name.clone(), start..c.at));
            sub = None;
            // `[dependencies.serde]`: an entry of its own.
            let (prefix, last) = match parts.split_last() {
                Some((l, p)) => (
                    p.iter()
                        .map(|(s, _)| s.as_str())
                        .collect::<Vec<_>>()
                        .join("."),
                    Some(l.clone()),
                ),
                None => (String::new(), None),
            };
            if !array
                && is_dependency_table(&prefix)
                && let Some((key, key_span)) = last
            {
                m.dependencies.push(Entry {
                    key,
                    key_span,
                    table: prefix,
                    fields: Vec::new(),
                    span: start..c.at,
                    end: c.at.saturating_sub(1),
                });
                sub = Some(m.dependencies.len() - 1);
                table = name;
            } else {
                table = if array { String::new() } else { name };
            }
            continue;
        }
        let Some(parts) = c.dotted() else {
            c.rest_of_line();
            continue;
        };
        c.skip(false);
        if c.peek() != Some('=') {
            // A key being typed (no `=` yet): an entry with no fields.
            if is_dependency_table(&table) && sub.is_none() && parts.len() == 1 {
                let (key, key_span) = parts[0].clone();
                let end = c.at;
                c.rest_of_line();
                m.dependencies.push(Entry {
                    key,
                    key_span,
                    table: table.clone(),
                    fields: Vec::new(),
                    span: line_start..c.at,
                    end,
                });
            } else {
                c.rest_of_line();
            }
            continue;
        }
        c.bump();
        c.skip(false);
        let value = c.value();
        let end = c.at;
        c.rest_of_line();
        let span = line_start..c.at;
        if let Some(i) = sub {
            // A field of `[dependencies.name]`.
            let (key, key_span) = parts.last().cloned().unwrap_or_default();
            let e = &mut m.dependencies[i];
            e.fields.push(Field {
                key,
                key_span,
                value,
            });
            e.span.end = span.end;
            e.end = end;
            continue;
        }
        if table == "package" && parts.len() == 1 && parts[0].0 == "name" {
            if let Value::Str(s, _) = &value {
                m.package = Some(s.clone());
            }
            continue;
        }
        if table == "features" && parts.len() == 1 {
            let (key, key_span) = parts[0].clone();
            m.features.push(Entry {
                key,
                key_span,
                table: table.clone(),
                fields: vec![Field {
                    key: "value".into(),
                    key_span: 0..0,
                    value,
                }],
                span,
                end,
            });
            continue;
        }
        if !is_dependency_table(&table) {
            continue;
        }
        let (key, key_span) = parts[0].clone();
        let fields = match (parts.len(), value) {
            // `serde = "1"`.
            (1, Value::Str(s, r)) => vec![Field {
                key: "version".into(),
                key_span: key_span.clone(),
                value: Value::Str(s, r),
            }],
            (1, Value::Table(f)) => f,
            // `serde.workspace = true`, `serde.version = "1"`.
            (2, v) => vec![Field {
                key: parts[1].0.clone(),
                key_span: parts[1].1.clone(),
                value: v,
            }],
            _ => Vec::new(),
        };
        // Dotted keys of one dependency on several lines join it.
        if parts.len() == 2
            && let Some(e) = m
                .dependencies
                .iter_mut()
                .rev()
                .find(|e| e.key == key && e.table == table)
        {
            e.fields.extend(fields);
            e.span.end = span.end;
            e.end = end;
            continue;
        }
        m.dependencies.push(Entry {
            key,
            key_span,
            table: table.clone(),
            fields,
            span,
            end,
        });
    }
    m
}

/// Where the caret is, for completion and navigation.
#[derive(Clone, Debug, PartialEq)]
pub enum Spot {
    /// A dependency's name (being typed): the key's place.
    DependencyName { entry: usize, span: Range<usize> },
    /// Inside a dependency's version string: its contents' place.
    Version { entry: usize, span: Range<usize> },
    /// Inside a string of a dependency's `features`.
    DependencyFeature { entry: usize, span: Range<usize> },
    /// Inside a dependency's `path` string.
    Path { entry: usize, span: Range<usize> },
    /// Inside a string of `[features]`' arrays.
    FeatureValue { feature: usize, span: Range<usize> },
    /// On a feature's name in `[features]`.
    FeatureName { feature: usize },
}

/// What's at byte `at` of a manifest.
pub fn spot(m: &Manifest, at: usize) -> Option<Spot> {
    let inside = |r: &Range<usize>| r.start <= at && at <= r.end;
    for (i, e) in m.dependencies.iter().enumerate() {
        if !(e.span.start <= at && at <= e.span.end) {
            continue;
        }
        if inside(&e.key_span) {
            return Some(Spot::DependencyName {
                entry: i,
                span: e.key_span.clone(),
            });
        }
        for f in &e.fields {
            match (&f.key[..], &f.value) {
                ("version", Value::Str(_, r)) if inside(r) => {
                    return Some(Spot::Version {
                        entry: i,
                        span: r.clone(),
                    });
                }
                ("path", Value::Str(_, r)) if inside(r) => {
                    return Some(Spot::Path {
                        entry: i,
                        span: r.clone(),
                    });
                }
                ("features", Value::Array(items, whole)) if inside(whole) => {
                    if let Some((_, r)) = items.iter().find(|(_, r)| inside(r)) {
                        return Some(Spot::DependencyFeature {
                            entry: i,
                            span: r.clone(),
                        });
                    }
                }
                _ => {}
            }
        }
    }
    for (i, f) in m.features.iter().enumerate() {
        if inside(&f.key_span) {
            return Some(Spot::FeatureName { feature: i });
        }
        if let Some((_, r)) = f.array("value").iter().find(|(_, r)| inside(r)) {
            return Some(Spot::FeatureValue {
                feature: i,
                span: r.clone(),
            });
        }
    }
    None
}

/// The packages Cargo.lock pins: (name, version).
pub fn locked(lock: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut name: Option<String> = None;
    for line in lock.lines() {
        let line = line.trim();
        if line == "[[package]]" {
            name = None;
        } else if let Some(v) = line.strip_prefix("name = ") {
            name = Some(v.trim_matches('"').to_string());
        } else if let Some(v) = line.strip_prefix("version = ")
            && let Some(n) = name.take()
        {
            out.push((n, v.trim_matches('"').to_string()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOML: &str = r#"[package]
name = "app"

[dependencies]
serde = { version = "1.0", features = ["derive", "rc"] }
tokio = "1"   # runtime
local = { path = "../local" }
rand.workspace = true
ty

[dependencies.axum]
version = "0.7"
features = [
    "macros",
]

[target.'cfg(unix)'.dev-dependencies]
libc = "0.2"

[features]
default = ["fast"]
fast = ["serde/rc", "dep:tokio"]
"#;

    #[test]
    fn reads_dependencies_in_every_form() {
        let m = parse(TOML);
        assert_eq!(m.package.as_deref(), Some("app"));
        let keys: Vec<&str> = m.dependencies.iter().map(|e| e.key.as_str()).collect();
        assert_eq!(
            keys,
            ["serde", "tokio", "local", "rand", "ty", "axum", "libc"]
        );
        let serde = &m.dependencies[0];
        assert_eq!(serde.str("version").unwrap().0, "1.0");
        assert_eq!(serde.array("features").len(), 2);
        let (v, r) = m.dependencies[1].str("version").unwrap();
        assert_eq!((v, &TOML[r]), ("1", "1"));
        assert!(!m.dependencies[2].is_registry() && !m.dependencies[3].is_registry());
        let axum = &m.dependencies[5];
        assert_eq!(axum.str("version").unwrap().0, "0.7");
        assert_eq!(axum.array("features")[0].0, "macros");
        assert!(TOML[axum.span.clone()].ends_with("]\n"));
        assert_eq!(m.dependencies[6].table, "target.cfg(unix).dev-dependencies");
        assert_eq!(m.features.len(), 2);
        assert_eq!(m.features[1].array("value")[1].0, "dep:tokio");
        // The line removed with an entry.
        assert_eq!(
            &TOML[m.dependencies[1].span.clone()],
            "tokio = \"1\"   # runtime\n"
        );
    }

    #[test]
    fn spots_at_the_caret() {
        let m = parse(TOML);
        let at = |s: &str, k: usize| TOML.find(s).unwrap() + k;
        assert!(matches!(
            spot(&m, at("\"1.0\"", 2)),
            Some(Spot::Version { entry: 0, .. })
        ));
        assert!(matches!(
            spot(&m, at("\"rc\"", 1)),
            Some(Spot::DependencyFeature { entry: 0, .. })
        ));
        assert!(matches!(
            spot(&m, at("../local", 2)),
            Some(Spot::Path { entry: 2, .. })
        ));
        assert!(matches!(
            spot(&m, at("ty\n", 2)),
            Some(Spot::DependencyName { entry: 4, .. })
        ));
        assert!(matches!(
            spot(&m, at("tokio = ", 2)),
            Some(Spot::DependencyName { entry: 1, .. })
        ));
        assert!(matches!(
            spot(&m, at("serde/rc", 3)),
            Some(Spot::FeatureValue { feature: 1, .. })
        ));
        assert_eq!(spot(&m, at("[package]", 2)), None);
    }

    #[test]
    fn crlf_and_lib_names() {
        // D-728: a file with Windows line endings, as read from disk.
        let m = parse(
            "[dependencies.foo]\r\nversion = \"1\"\r\noptional = true\r\n\r\n[features]\r\nx = [\"dep:foo\"]\r\n",
        );
        assert!(m.dependencies[0].bool("optional"));
        assert_eq!(m.dependencies[0].str("version").unwrap().0, "1");
        assert_eq!(m.features[0].array("value")[0].0, "dep:foo");
        assert_eq!(
            lib_name("[package]\nname = \"md-5\"\n\n[lib] # here\nname = \"md5\"\n").as_deref(),
            Some("md5")
        );
        assert_eq!(lib_name("[package]\nname = \"a\"\n"), None);
    }

    #[test]
    fn the_lock_file() {
        let lock = "[[package]]\nname = \"serde\"\nversion = \"1.0.219\"\nsource = \"x\"\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\n";
        assert_eq!(
            locked(lock),
            [
                ("serde".into(), "1.0.219".into()),
                ("app".into(), "0.1.0".into())
            ]
        );
    }
}
