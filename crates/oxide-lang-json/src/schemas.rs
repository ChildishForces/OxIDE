//! JSON Schemas (D-906): SchemaStore's whole catalog (a copy in the crate,
//! refreshed into the cache folder once a week), the project's own
//! mappings (Settings ▸ Languages & Frameworks ▸ JSON, IntelliJ's JSON
//! Schema Mappings), and which schema a file has, for the status bar's
//! widget, where another can be chosen for it.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, RwLock};
use std::time::{Duration, SystemTime};

use oxide_workbench::settings::{Scope, Settings};
use serde_json::{Value, json};

/// The project's mappings: `pattern -> schema` each (a URL, a path from
/// the project's folder, or `none`).
pub const MAPPINGS: &str = "json.schemas.mappings";
/// SchemaStore's catalog on or off.
pub const CATALOG: &str = "json.schemas.catalog";

const BUNDLED: &str = include_str!("../schemastore/catalog.json");
const CATALOG_URL: &str = "https://www.schemastore.org/api/json/catalog.json";
const REFRESH: Duration = Duration::from_secs(7 * 24 * 3600);

/// A schema: its name, URL and the file patterns it's for.
#[derive(Clone, Debug, PartialEq)]
pub struct Schema {
    pub name: String,
    pub url: String,
    pub patterns: Vec<String>,
}

fn parse_compact(text: &str) -> Option<Vec<Schema>> {
    let v: Value = serde_json::from_str(text).ok()?;
    Some(
        v["schemas"]
            .as_array()?
            .iter()
            .filter_map(|s| {
                Some(Schema {
                    name: s[0].as_str()?.to_string(),
                    url: s[1].as_str()?.to_string(),
                    patterns: s[2]
                        .as_array()?
                        .iter()
                        .filter_map(|p| p.as_str().map(str::to_string))
                        .collect(),
                })
            })
            .collect(),
    )
}

/// SchemaStore's catalog (its full form) as the compact one: JSON files'
/// patterns only.
fn compact(full: &Value) -> Option<Value> {
    let schemas: Vec<Value> = full["schemas"]
        .as_array()?
        .iter()
        .filter_map(|s| {
            let url = s["url"].as_str()?;
            let patterns: Vec<&str> = s["fileMatch"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .filter(|p| for_json(p))
                        .collect()
                })
                .unwrap_or_default();
            Some(json!([s["name"].as_str().unwrap_or(url), url, patterns]))
        })
        .collect();
    (!schemas.is_empty()).then(|| json!({ "source": CATALOG_URL, "schemas": schemas }))
}

/// Whether a catalog pattern is for JSON files (not YAML's, TOML's…):
/// `*.json`, `.babelrc`.
fn for_json(pattern: &str) -> bool {
    let base = pattern.rsplit('/').next().unwrap_or(pattern).to_lowercase();
    match base.trim_start_matches('.').rsplit_once('.') {
        Some((_, ext)) => ["json", "jsonc", "json5"].contains(&ext),
        None => true,
    }
}

fn cache_file() -> Option<PathBuf> {
    oxide_workbench::state::cache_dir().map(|d| d.join("json-schemastore-catalog.json"))
}

static LOADED: OnceLock<RwLock<Arc<Vec<Schema>>>> = OnceLock::new();

/// The catalog: the cached copy if there is one, else the crate's. The
/// first call starts a refresh when the cached one is over a week old.
pub fn catalog() -> Arc<Vec<Schema>> {
    let cell = LOADED.get_or_init(|| {
        let cached = cache_file()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .and_then(|t| parse_compact(&t));
        let list = cached.unwrap_or_else(|| parse_compact(BUNDLED).unwrap_or_default());
        refresh_if_old();
        RwLock::new(Arc::new(list))
    });
    cell.read().map(|c| c.clone()).unwrap_or_default()
}

/// Fetch the catalog again, on a thread, when the cached copy is missing
/// or a week old; servers started after take it. Not in tests.
fn refresh_if_old() {
    if cfg!(test) {
        return;
    }
    let Some(file) = cache_file() else { return };
    let fresh = std::fs::metadata(&file)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < REFRESH);
    if fresh {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("json-schemastore".into())
        .spawn(move || {
            let got = oxide_net::Request::get(CATALOG_URL)
                .header("Accept", "application/json")
                .timeout(Some(Duration::from_secs(30)))
                .send();
            let Ok(r) = got else { return };
            if r.status != 200 {
                return;
            }
            let Some(c) = serde_json::from_slice::<Value>(&r.body)
                .ok()
                .and_then(|v| compact(&v))
            else {
                return;
            };
            let text = c.to_string();
            if let Some(dir) = file.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(&file, &text);
            if let (Some(list), Some(cell)) = (parse_compact(&text), LOADED.get())
                && let Ok(mut c) = cell.write()
            {
                *c = Arc::new(list);
            }
        });
}

/// A mapping: the pattern (a path from the project's folder or a glob) and
/// the schema (`None`: no schema).
#[derive(Clone, Debug, PartialEq)]
pub struct Mapping {
    pub pattern: String,
    pub schema: Option<String>,
}

/// The project's mappings, as the setting lists them.
pub fn mappings(s: &Settings) -> Vec<Mapping> {
    s.list(MAPPINGS)
        .iter()
        .filter_map(|line| {
            let (pattern, schema) = line.split_once("->")?;
            let (pattern, schema) = (pattern.trim(), schema.trim());
            (!pattern.is_empty()).then(|| Mapping {
                pattern: pattern.to_string(),
                schema: (!schema.is_empty() && schema != "none").then(|| schema.to_string()),
            })
        })
        .collect()
}

/// A mapping's schema as the server takes it: a URL as it is, a path
/// (from the project's folder) as a file URL.
fn schema_url(schema: &str, root: Option<&Path>) -> String {
    if schema.contains("://") {
        return schema.to_string();
    }
    let p = Path::new(schema);
    let p = match root {
        Some(r) if p.is_relative() => r.join(p),
        _ => p.to_path_buf(),
    };
    format!("file://{}", p.display())
}

/// The server's `json.schemas`: the project's mappings first, then the
/// catalog's (with the mapped patterns left out of it, so a mapping
/// decides: VS Code's `!` exclusions).
pub fn server_schemas(s: &Settings) -> Value {
    let maps = mappings(s);
    let root = s.root();
    let mut out: Vec<Value> = maps
        .iter()
        .filter_map(|m| {
            let schema = m.schema.as_ref()?;
            Some(json!({ "fileMatch": [m.pattern], "url": schema_url(schema, root) }))
        })
        .collect();
    if s.bool(CATALOG) {
        let excluded: Vec<String> = maps.iter().map(|m| format!("!{}", m.pattern)).collect();
        out.extend(
            catalog()
                .iter()
                .filter(|c| !c.patterns.is_empty())
                .map(|c| {
                    let mut patterns = c.patterns.clone();
                    patterns.extend(excluded.iter().cloned());
                    json!({ "fileMatch": patterns, "url": c.url })
                }),
        );
    }
    Value::Array(out)
}

/// `pattern` (a glob: `*`, `**`, `?`) matches `rel` (a path from the
/// project's folder, `/`-separated): a pattern without `/` matches the
/// file name; one with matches the path's end.
pub fn matches(pattern: &str, rel: &str) -> bool {
    let p = pattern.trim_start_matches("./");
    if !p.contains('/') {
        let name = rel.rsplit('/').next().unwrap_or(rel);
        return glob(p.as_bytes(), name.as_bytes(), false);
    }
    let p = p.trim_start_matches('/');
    let p = if p.starts_with("**/") {
        p.to_string()
    } else {
        format!("**/{p}")
    };
    glob(p.as_bytes(), rel.as_bytes(), true) || glob(&p.as_bytes()[3..], rel.as_bytes(), true)
}

fn glob(p: &[u8], s: &[u8], paths: bool) -> bool {
    match p.first() {
        None => s.is_empty(),
        Some(b'*') if p.get(1) == Some(&b'*') => {
            let rest = p[2..].strip_prefix(b"/").unwrap_or(&p[2..]);
            (0..=s.len()).any(|i| (i == 0 || s[i - 1] == b'/') && glob(rest, &s[i..], paths))
        }
        Some(b'*') => (0..=s.len())
            .take_while(|&i| i == 0 || !(paths && s[i - 1] == b'/'))
            .any(|i| glob(&p[1..], &s[i..], paths)),
        Some(b'?') => !s.is_empty() && s[0] != b'/' && glob(&p[1..], &s[1..], paths),
        Some(c) => !s.is_empty() && s[0].eq_ignore_ascii_case(c) && glob(&p[1..], &s[1..], paths),
    }
}

/// Which schema a file has, as IntelliJ's widget says it.
#[derive(Clone, Debug, PartialEq)]
pub enum Applies {
    /// The file names one itself (`$schema`).
    InFile(String),
    /// A mapping or the catalog's: its name and URL.
    Schema(String, String),
    /// A mapping says none.
    NoneChosen,
    None,
}

/// The `$schema` a file names at its start, if any.
fn in_file(path: &Path) -> Option<String> {
    use std::io::Read;
    let mut head = vec![0u8; 4096];
    let n = std::fs::File::open(path).ok()?.read(&mut head).ok()?;
    let text = String::from_utf8_lossy(&head[..n]);
    let at = text.find("\"$schema\"")?;
    let rest = text[at + 9..].trim_start().strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    Some(rest[..rest.find('"')?].to_string())
}

/// The schema `path` has: its own `$schema`, else the project's mapping,
/// else the catalog's.
pub fn applies(s: &Settings, path: &Path) -> Applies {
    if let Some(url) = in_file(path) {
        return Applies::InFile(url);
    }
    let rel = s
        .root()
        .and_then(|r| path.strip_prefix(r).ok())
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/");
    if let Some(m) = mappings(s).into_iter().find(|m| matches(&m.pattern, &rel)) {
        return match m.schema {
            Some(url) => {
                let name = catalog().iter().find(|c| c.url == url).map_or_else(
                    || url.rsplit('/').next().unwrap_or(&url).to_string(),
                    |c| c.name.clone(),
                );
                Applies::Schema(name, url)
            }
            None => Applies::NoneChosen,
        };
    }
    if s.bool(CATALOG)
        && let Some(c) = catalog()
            .iter()
            .find(|c| c.patterns.iter().any(|p| matches(p, &rel)))
    {
        return Applies::Schema(c.name.clone(), c.url.clone());
    }
    Applies::None
}

/// Mappings that cover `path` with different schemas (S19: IntelliJ
/// warns of conflicting mappings): their patterns, the first (the one
/// that wins) first; empty when there's no conflict.
pub fn conflicts(s: &Settings, path: &Path) -> Vec<String> {
    let rel = s
        .root()
        .and_then(|r| path.strip_prefix(r).ok())
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/");
    let hits: Vec<Mapping> = mappings(s)
        .into_iter()
        .filter(|m| matches(&m.pattern, &rel))
        .collect();
    let mut schemas: Vec<&Option<String>> = hits.iter().map(|m| &m.schema).collect();
    schemas.dedup();
    if schemas.len() < 2 {
        return Vec::new();
    }
    hits.into_iter().map(|m| m.pattern).collect()
}

/// Whether the status bar's widget is for `path`: JSON files.
fn is_json(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("json" | "jsonc" | "json5")
    )
}

/// The status bar's widget (IntelliJ's "JSON: Package"): the schema the
/// active JSON file has; choosing another maps the file to it.
pub fn file_status() -> oxide_workbench::language::FileStatus {
    use std::rc::Rc;
    const NONE: &str = "-";
    oxide_workbench::language::FileStatus {
        label: Rc::new(|s, path| {
            if !is_json(path) || !s.bool("json.schemas.enabled") {
                return None;
            }
            // Mappings that disagree (S19): said, the first one winning.
            let clash = conflicts(s, path);
            let note = if clash.is_empty() {
                String::new()
            } else {
                format!(" \u{26a0} {} mappings", clash.len())
            };
            Some(
                match applies(s, path) {
                    Applies::InFile(url) => {
                        let name = catalog()
                            .iter()
                            .find(|c| c.url == url)
                            .map(|c| c.name.clone())
                            .unwrap_or_else(|| "$schema".to_string());
                        format!("JSON: {name}")
                    }
                    Applies::Schema(name, _) => format!("JSON: {name}"),
                    Applies::NoneChosen | Applies::None => "No JSON schema".to_string(),
                } + &note,
            )
        }),
        choices: Rc::new(|s, path| {
            let now = match applies(s, path) {
                Applies::Schema(_, url) | Applies::InFile(url) => Some(url),
                _ => None,
            };
            let mut rows = vec![(NONE.to_string(), "No JSON schema".to_string())];
            let mut all: Vec<(String, String)> = catalog()
                .iter()
                .map(|c| (c.url.clone(), c.name.clone()))
                .collect();
            all.sort_by_key(|(_, n)| n.to_lowercase());
            all.dedup_by(|a, b| a.0 == b.0);
            rows.extend(all);
            let at = match &now {
                Some(u) => rows.iter().position(|(v, _)| v == u),
                None => Some(0),
            };
            (rows, at)
        }),
        choose: Rc::new(|s, path, value| {
            let rel = s
                .root()
                .and_then(|r| path.strip_prefix(r).ok())
                .unwrap_or(path)
                .to_string_lossy()
                .replace('\\', "/");
            let schema = if value == NONE { "none" } else { value };
            let mut list: Vec<String> = s
                .list(MAPPINGS)
                .into_iter()
                .filter(|l| l.split_once("->").is_none_or(|(p, _)| p.trim() != rel))
                .collect();
            list.insert(0, format!("{rel} -> {schema}"));
            let list = Value::Array(list.into_iter().map(Value::String).collect());
            s.set(MAPPINGS, Some(list), Scope::Project);
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs_match_as_the_catalog_means_them() {
        assert!(matches("package.json", "web/package.json"));
        assert!(matches("*.schema.json", "a/b/x.schema.json"));
        assert!(!matches("*.schema.json", "a/b/x.json"));
        assert!(matches(
            "**/.github/workflows/*.json",
            ".github/workflows/ci.json"
        ));
        assert!(matches(
            ".github/workflows/*.json",
            "repo/.github/workflows/ci.json"
        ));
        assert!(!matches(".github/*.json", ".github/workflows/ci.json"));
        assert!(matches("config/app.json", "config/app.json"));
        assert!(matches("tsconfig.*.json", "tsconfig.app.json"));
        assert!(for_json(".babelrc") && for_json("*.jsonc") && !for_json("*.yml"));
    }

    /// The bundled catalog reads; a mapping decides over it, `none`
    /// included; the status widget says so and maps the file it's asked
    /// for.
    #[test]
    fn mappings_and_the_catalog_say_which_schema_a_file_has() {
        let all = parse_compact(BUNDLED).unwrap();
        assert!(all.len() > 1000, "{}", all.len());
        assert!(
            all.iter()
                .any(|c| c.patterns.iter().any(|p| p == "package.json"))
        );
        let dir = std::env::temp_dir().join(format!(
            "oxide-json-schemas-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(dir.join("conf")).unwrap();
        let (pkg, app, own) = (
            dir.join("package.json"),
            dir.join("conf/app.json"),
            dir.join("own.json"),
        );
        std::fs::write(&pkg, "{}").unwrap();
        std::fs::write(&app, "{}").unwrap();
        std::fs::write(&own, "{ \"$schema\": \"https://x.test/s.json\" }").unwrap();
        let mut defs = oxide_workbench::settings::platform();
        defs.extend(crate::settings());
        let mut s = Settings::new(defs);
        s.set_root(Some(dir.clone()));
        assert!(matches!(applies(&s, &pkg), Applies::Schema(n, _) if n.contains("package")));
        assert_eq!(applies(&s, &app), Applies::None);
        assert_eq!(
            applies(&s, &own),
            Applies::InFile("https://x.test/s.json".into())
        );
        let w = file_status();
        assert_eq!((w.label)(&s, &app).as_deref(), Some("No JSON schema"));
        assert_eq!((w.label)(&s, &dir.join("a.rs")), None);
        // Chosen for the file: a mapping, which wins over the catalog.
        (w.choose)(&mut s, &app, "schemas/app.json");
        (w.choose)(&mut s, &pkg, "-");
        assert_eq!(
            s.list(MAPPINGS),
            ["package.json -> none", "conf/app.json -> schemas/app.json"]
        );
        assert_eq!(applies(&s, &pkg), Applies::NoneChosen);
        assert!(matches!(applies(&s, &app), Applies::Schema(n, _) if n == "app.json"));
        // Two mappings that disagree (S19): the first wins, the label warns.
        assert!(conflicts(&s, &app).is_empty());
        let mut list = s.list(MAPPINGS);
        list.push("conf/*.json -> schemas/other.json".into());
        s.set(
            MAPPINGS,
            Some(Value::Array(list.into_iter().map(Value::String).collect())),
            oxide_workbench::settings::Scope::Project,
        );
        assert_eq!(conflicts(&s, &app), ["conf/app.json", "conf/*.json"]);
        assert_eq!(
            (w.label)(&s, &app).as_deref(),
            Some("JSON: app.json \u{26a0} 2 mappings")
        );
        let server = server_schemas(&s);
        assert_eq!(
            server[0],
            json!({ "fileMatch": ["conf/app.json"], "url": format!("file://{}", dir.join("schemas/app.json").display()) })
        );
        let pkg_entry = server
            .as_array()
            .unwrap()
            .iter()
            .find(|e| {
                e["fileMatch"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|p| p == "package.json")
            })
            .unwrap();
        assert!(
            pkg_entry["fileMatch"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p == "!package.json")
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
