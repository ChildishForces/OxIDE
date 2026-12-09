//! Files a server asks the client to watch for it (D-1122):
//! `client/registerCapability` for `workspace/didChangeWatchedFiles`, with
//! LSP's glob patterns. TypeScript 7 relies on them: its own watcher misses
//! packages installed after it started.

use std::path::{Path, PathBuf};

use serde_json::Value;

/// What happened to a file on disk, as `didChangeWatchedFiles` says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DiskChange {
    Created,
    Changed,
    Deleted,
}

impl DiskChange {
    /// LSP's `DiskChangeType`.
    pub(crate) fn code(self) -> u8 {
        match self {
            Self::Created => 1,
            Self::Changed => 2,
            Self::Deleted => 3,
        }
    }

    /// LSP's `WatchKind` bit for it.
    fn bit(self) -> u8 {
        match self {
            Self::Created => 1,
            Self::Changed => 2,
            Self::Deleted => 4,
        }
    }
}

/// One watcher a server registered: a glob, the folder it starts from (its
/// literal part), and the kinds of change it wants.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Watcher {
    /// Normalized: `/` separators, lowercase where the file system ignores
    /// case.
    glob: String,
    base: Option<PathBuf>,
    kinds: u8,
}

/// The file system ignores case (macOS's and Windows' defaults): TypeScript
/// 7 lowercases the paths it asks for there.
fn fold(s: &str) -> String {
    let s = s.replace('\\', "/");
    if cfg!(any(target_os = "macos", windows)) {
        s.to_lowercase()
    } else {
        s
    }
}

impl Watcher {
    /// From a `FileSystemWatcher`: `globPattern` a string, or a relative
    /// pattern (`baseUri`, a URI or a workspace folder, and `pattern`).
    pub(crate) fn parse(v: &Value) -> Option<Self> {
        let kinds = v["kind"].as_u64().map_or(7, |k| k as u8);
        let g = &v["globPattern"];
        let glob = match g {
            Value::String(s) => s.clone(),
            Value::Object(_) => {
                let base = g["baseUri"]
                    .as_str()
                    .or_else(|| g["baseUri"]["uri"].as_str())?;
                let base = crate::uri_to_path(base)?;
                let base = base.to_string_lossy();
                format!(
                    "{}/{}",
                    base.trim_end_matches(['/', '\\']),
                    g["pattern"].as_str()?
                )
            }
            _ => return None,
        };
        let glob = fold(&glob);
        let base = literal_base(&glob);
        Some(Self { glob, base, kinds })
    }

    pub(crate) fn matches(&self, path: &Path, change: DiskChange) -> bool {
        self.kinds & change.bit() != 0
            && glob_match(
                self.glob.as_bytes(),
                fold(&path.to_string_lossy()).as_bytes(),
            )
    }

    /// The folder the glob is rooted in, if it names one (`/p/node_modules`
    /// for `/p/node_modules/**/*`; none for `**/*.ts`).
    pub(crate) fn base(&self) -> Option<&Path> {
        self.base.as_deref()
    }
}

/// Whether `path` is `folder` or inside it, ignoring case where the file
/// system does (a watcher's folder may come lowercased).
pub fn path_within(path: &Path, folder: &Path) -> bool {
    let (p, f) = (
        fold(&path.to_string_lossy()),
        fold(&folder.to_string_lossy()),
    );
    let f = f.trim_end_matches('/');
    p == f || p.strip_prefix(f).is_some_and(|rest| rest.starts_with('/'))
}

/// The folders before a glob's first wildcard, if it's absolute.
fn literal_base(glob: &str) -> Option<PathBuf> {
    let wild = glob.find(['*', '?', '[', '{']).unwrap_or(glob.len());
    let dir = &glob[..glob[..wild].rfind('/')?];
    let absolute = dir.starts_with('/') || dir.as_bytes().get(1) == Some(&b':');
    (absolute && !dir.is_empty()).then(|| PathBuf::from(dir))
}

/// LSP's glob syntax: `*` (within a path segment), `**` (any segments),
/// `?`, `{a,b}` and `[a-z]` / `[!a-z]`.
fn glob_match(p: &[u8], s: &[u8]) -> bool {
    match p.first() {
        None => s.is_empty(),
        Some(b'*') if p.get(1) == Some(&b'*') => {
            // `**/` matches no segments too.
            let rest = &p[2..];
            if let Some(after) = rest.strip_prefix(b"/")
                && glob_match(after, s)
            {
                return true;
            }
            (0..=s.len()).any(|i| glob_match(rest, &s[i..]))
        }
        Some(b'*') => {
            let rest = &p[1..];
            for i in 0..=s.len() {
                if glob_match(rest, &s[i..]) {
                    return true;
                }
                if s.get(i) == Some(&b'/') {
                    break;
                }
            }
            false
        }
        Some(b'?') => s.first().is_some_and(|&c| c != b'/') && glob_match(&p[1..], &s[1..]),
        Some(b'{') => {
            let Some(close) = p.iter().position(|&c| c == b'}') else {
                return s.first() == Some(&b'{') && glob_match(&p[1..], &s[1..]);
            };
            let rest = &p[close + 1..];
            p[1..close].split(|&c| c == b',').any(|alt| {
                let mut q = alt.to_vec();
                q.extend_from_slice(rest);
                glob_match(&q, s)
            })
        }
        Some(b'[') => {
            let Some(close) = p.iter().skip(1).position(|&c| c == b']').map(|i| i + 1) else {
                return s.first() == Some(&b'[') && glob_match(&p[1..], &s[1..]);
            };
            let Some(&c) = s.first() else { return false };
            let mut set = &p[1..close];
            let negated = matches!(set.first(), Some(b'!' | b'^'));
            if negated {
                set = &set[1..];
            }
            let mut hit = false;
            let mut i = 0;
            while i < set.len() {
                if i + 2 < set.len() && set[i + 1] == b'-' {
                    hit |= (set[i]..=set[i + 2]).contains(&c);
                    i += 3;
                } else {
                    hit |= set[i] == c;
                    i += 1;
                }
            }
            hit != negated && c != b'/' && glob_match(&p[close + 1..], &s[1..])
        }
        Some(&c) => s.first() == Some(&c) && glob_match(&p[1..], &s[1..]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn m(glob: &str, path: &str) -> bool {
        glob_match(glob.as_bytes(), path.as_bytes())
    }

    #[test]
    fn globs_match_as_lsp_says() {
        assert!(m("/p/**/*", "/p/src/a.ts"));
        assert!(m("/p/**/*", "/p/a.ts"));
        assert!(!m("/p/**/*", "/q/a.ts"));
        assert!(m("**/*.ts", "/p/src/a.ts"));
        assert!(!m("**/*.ts", "/p/src/a.tsx"));
        assert!(m("**/*.{ts,tsx}", "/p/src/a.tsx"));
        assert!(m("/p/*.json", "/p/tsconfig.json"));
        assert!(!m("/p/*.json", "/p/sub/tsconfig.json"));
        assert!(m("/p/a?.ts", "/p/ab.ts"));
        assert!(!m("/p/a?.ts", "/p/a/.ts"));
        assert!(m("/p/[a-c].ts", "/p/b.ts"));
        assert!(!m("/p/[!a-c].ts", "/p/b.ts"));
        assert!(m("/p/node_modules/**/*", "/p/node_modules/lib/index.d.ts"));
        assert!(m("**/tsconfig.json", "/p/tsconfig.json"));
    }

    #[test]
    fn watchers_parse_with_their_kinds_and_bases() {
        let w =
            Watcher::parse(&json!({ "globPattern": "/p/node_modules/**/*", "kind": 1 })).unwrap();
        assert_eq!(w.base(), Some(Path::new("/p/node_modules")));
        assert!(w.matches(Path::new("/p/node_modules/x/a.d.ts"), DiskChange::Created));
        assert!(!w.matches(Path::new("/p/node_modules/x/a.d.ts"), DiskChange::Changed));

        let w = Watcher::parse(&json!({ "globPattern": "**/*.ts" })).unwrap();
        assert_eq!(w.base(), None);
        assert!(w.matches(Path::new("/p/a.ts"), DiskChange::Deleted));

        let w = Watcher::parse(&json!({
            "globPattern": { "baseUri": "file:///p/app", "pattern": "**/*.json" },
        }))
        .unwrap();
        assert_eq!(w.base(), Some(Path::new("/p/app")));
        assert!(w.matches(Path::new("/p/app/tsconfig.json"), DiskChange::Changed));
        assert!(!w.matches(Path::new("/p/other/tsconfig.json"), DiskChange::Changed));

        let w = Watcher::parse(&json!({
            "globPattern": { "baseUri": { "uri": "file:///p", "name": "p" }, "pattern": "*.json" },
        }))
        .unwrap();
        assert!(w.matches(Path::new("/p/package.json"), DiskChange::Created));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn case_is_ignored_where_the_file_system_ignores_it() {
        // TypeScript 7 asks for `/users/…` on macOS.
        let w = Watcher::parse(&json!({ "globPattern": "/users/me/p/**/*" })).unwrap();
        assert!(w.matches(Path::new("/Users/me/p/src/a.ts"), DiskChange::Changed));
    }
}
