//! Environments (http-client-variables): `http-client.env.json` and
//! `http-client.private.env.json`, each an object of environments, each
//! an object of variables. For a request file, an environment is read
//! from the files in its folder, else its parent's, and so on up to the
//! project's root (the nearest folder that has it wins); private values
//! override public ones; `$shared`'s variables are under every
//! environment's. Environments in other folders of the project are
//! offered too (IntelliJ's "From Whole Project"), from their own files.

use std::path::{Path, PathBuf};

use serde_json::Value;

pub const PUBLIC: &str = "http-client.env.json";
pub const PRIVATE: &str = "http-client.private.env.json";
/// The environment whose variables every other one has.
pub const SHARED: &str = "$shared";

/// An environment: its name and variables, in the order written.
pub type Env = (String, Vec<(String, String)>);

/// One folder's environment files, read.
#[derive(Clone, Debug, Default)]
struct Folder {
    dir: PathBuf,
    /// (environment, variables) from the public file, then the private.
    public: Vec<Env>,
    private: Vec<Env>,
    /// Variables whose values are arrays (collections: a request using
    /// one is sent for each element, D-833), as (environment, name).
    arrays: Vec<(String, String)>,
}

impl Folder {
    fn read(dir: &Path) -> Option<Self> {
        let public = read_file(&dir.join(PUBLIC));
        let private = read_file(&dir.join(PRIVATE));
        let mut arrays = Vec::new();
        for name in [PUBLIC, PRIVATE] {
            if let Ok(text) = std::fs::read_to_string(dir.join(name)) {
                arrays.extend(array_vars(&text));
            }
        }
        (public.is_some() || private.is_some()).then(|| Folder {
            dir: dir.to_path_buf(),
            public: public.unwrap_or_default(),
            private: private.unwrap_or_default(),
            arrays,
        })
    }

    fn has(&self, env: &str) -> bool {
        self.public
            .iter()
            .chain(&self.private)
            .any(|(n, _)| n == env)
    }

    /// `env`'s variables here: `$shared`'s, then its own, private over
    /// public.
    fn vars(&self, env: &str) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        let mut put = |list: &[(String, Vec<(String, String)>)], name: &str| {
            for (n, vars) in list {
                if n == name {
                    for (k, v) in vars {
                        match out.iter_mut().find(|(o, _)| o == k) {
                            // OAuth 2.0's configurations: the private
                            // file's secrets join the public file's.
                            Some(e) if k == "Security" => e.1 = merge_json(&e.1, v),
                            Some(e) => e.1 = v.clone(),
                            None => out.push((k.clone(), v.clone())),
                        }
                    }
                }
            }
        };
        put(&self.public, SHARED);
        put(&self.private, SHARED);
        put(&self.public, env);
        put(&self.private, env);
        out
    }
}

/// `over` merged into `base` (objects key by key), as JSON text.
fn merge_json(base: &str, over: &str) -> String {
    fn merge(a: &mut Value, b: Value) {
        match (a, b) {
            (Value::Object(a), Value::Object(b)) => {
                for (k, v) in b {
                    match a.get_mut(&k) {
                        Some(x) => merge(x, v),
                        None => {
                            a.insert(k, v);
                        }
                    }
                }
            }
            (a, b) => *a = b,
        }
    }
    match (
        serde_json::from_str::<Value>(base),
        serde_json::from_str::<Value>(over),
    ) {
        (Ok(mut a), Ok(b)) => {
            merge(&mut a, b);
            a.to_string()
        }
        _ => over.to_string(),
    }
}

fn read_file(path: &Path) -> Option<Vec<Env>> {
    let text = std::fs::read_to_string(path).ok()?;
    parse_env(&text)
}

/// An environment file's text: environments and their variables, in the
/// order written; a value that isn't a string is its JSON text.
pub fn parse_env(text: &str) -> Option<Vec<Env>> {
    let v: Value = serde_json::from_str(text).ok()?;
    let obj = v.as_object()?;
    // serde_json's map is sorted; keep the file's order by finding keys.
    let mut envs: Vec<(usize, Env)> = obj
        .iter()
        .filter_map(|(name, vars)| {
            let vars = vars.as_object()?;
            let mut list: Vec<(usize, String, String)> = vars
                .iter()
                .map(|(k, v)| {
                    let value = match v {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    };
                    (key_pos(text, k), k.clone(), value)
                })
                .collect();
            list.sort_by_key(|e| e.0);
            Some((
                key_pos(text, name),
                (
                    name.clone(),
                    list.into_iter().map(|(_, k, v)| (k, v)).collect(),
                ),
            ))
        })
        .collect();
    envs.sort_by_key(|e| e.0);
    Some(envs.into_iter().map(|(_, e)| e).collect())
}

/// An environment file's variables whose values are arrays.
pub fn array_vars(text: &str) -> Vec<(String, String)> {
    let Ok(Value::Object(o)) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    o.iter()
        .filter_map(|(env, vars)| Some((env, vars.as_object()?)))
        .flat_map(|(env, vars)| {
            vars.iter()
                .filter(|(_, v)| v.is_array())
                .map(move |(k, _)| (env.clone(), k.clone()))
        })
        .collect()
}

fn key_pos(text: &str, key: &str) -> usize {
    text.find(&format!("\"{key}\"")).unwrap_or(usize::MAX)
}

/// A request file's project, run from the command line: the nearest
/// folder above it with version control or an environment file, else its
/// own folder.
pub fn project_root_of(file: &Path) -> PathBuf {
    let dir = file.parent().unwrap_or(Path::new("/"));
    dir.ancestors()
        .find(|d| d.join(".git").exists() || d.join(".oxide").is_dir())
        .unwrap_or(dir)
        .to_path_buf()
}

/// The environments a request file can use.
#[derive(Clone, Debug, Default)]
pub struct Environments {
    /// Its folder's, then its parents' up to the root (nearest first).
    chain: Vec<Folder>,
    /// Others in the project.
    others: Vec<Folder>,
}

/// Folders not searched for environment files elsewhere in the project.
const SKIP: &[&str] = &["node_modules", "target", "build", "dist", "out", "vendor"];
const DEPTH: usize = 6;

impl Environments {
    /// For the request file `file`, in the project at `project_root`.
    pub fn load(file: &Path, project_root: Option<&Path>) -> Self {
        let mut chain = Vec::new();
        let mut dir = file.parent();
        while let Some(d) = dir {
            if let Some(f) = Folder::read(d) {
                chain.push(f);
            }
            if project_root.is_none_or(|r| d == r)
                || project_root.is_some_and(|r| !d.starts_with(r))
            {
                break;
            }
            dir = d.parent();
        }
        let mut others = Vec::new();
        if let Some(root) = project_root {
            let mut found = Vec::new();
            scan(root, 0, &mut found);
            for d in found {
                if !chain.iter().any(|f| f.dir == d)
                    && let Some(f) = Folder::read(&d)
                {
                    others.push(f);
                }
            }
        }
        Self { chain, others }
    }

    /// For `file`: its folder's and its parents' up to the root only
    /// (no search of the rest of the project; Copy as cURL, D-837).
    pub fn load_near(file: &Path, project_root: Option<&Path>) -> Self {
        let mut chain = Vec::new();
        let mut dir = file.parent();
        while let Some(d) = dir {
            if let Some(f) = Folder::read(d) {
                chain.push(f);
            }
            if project_root.is_none_or(|r| d == r)
                || project_root.is_some_and(|r| !d.starts_with(r))
            {
                break;
            }
            dir = d.parent();
        }
        Self {
            chain,
            others: Vec::new(),
        }
    }

    /// The environments' names (not `$shared`): the nearest folders'
    /// first, then the rest of the project's.
    pub fn names(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for f in self.chain.iter().chain(&self.others) {
            for (n, _) in f.public.iter().chain(&f.private) {
                if n != SHARED && !out.contains(n) {
                    out.push(n.clone());
                }
            }
        }
        out
    }

    /// An environment's variables (none chosen: `$shared`'s only, from
    /// the nearest folder that has any).
    pub fn vars(&self, env: Option<&str>) -> Vec<(String, String)> {
        let name = env.unwrap_or(SHARED);
        self.chain
            .iter()
            .chain(&self.others)
            .find(|f| f.has(name))
            .map(|f| f.vars(name))
            .unwrap_or_default()
    }

    /// The environment's variables that are collections (arrays), with
    /// their elements.
    pub fn collections(&self, env: Option<&str>) -> Vec<(String, Vec<Value>)> {
        let name = env.unwrap_or(SHARED);
        let Some(f) = self.chain.iter().chain(&self.others).find(|f| f.has(name)) else {
            return Vec::new();
        };
        f.vars(name)
            .into_iter()
            .filter(|(k, _)| {
                f.arrays
                    .iter()
                    .any(|(e, n)| n == k && (e == name || e == SHARED))
            })
            .filter_map(|(k, v)| match serde_json::from_str::<Value>(&v) {
                Ok(Value::Array(a)) => Some((k, a)),
                _ => None,
            })
            .collect()
    }

    /// The files read (to know when to read them again).
    pub fn files(&self) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for f in self.chain.iter().chain(&self.others) {
            for name in [PUBLIC, PRIVATE] {
                let p = f.dir.join(name);
                if p.is_file() {
                    out.push(p);
                }
            }
        }
        out
    }
}

fn scan(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut has = false;
    let mut subdirs = Vec::new();
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name == PUBLIC || name == PRIVATE {
            has = true;
        } else if depth < DEPTH
            && e.file_type().is_ok_and(|t| t.is_dir())
            && !name.starts_with('.')
            && !SKIP.contains(&name.as_str())
        {
            subdirs.push(e.path());
        }
    }
    if has {
        out.push(dir.to_path_buf());
    }
    subdirs.sort();
    for d in subdirs {
        scan(&d, depth + 1, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "oxide-http-env-{name}-{}",
            format!("{}-{:?}", std::process::id(), std::thread::current().id())
                .replace(|c: char| !c.is_ascii_digit(), "")
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn nearest_private_shared() {
        let root = temp("chain");
        let api = root.join("api");
        std::fs::create_dir_all(&api).unwrap();
        let other = root.join("other");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(
            root.join(PUBLIC),
            r#"{"$shared": {"agent": "x", "n": 1}, "prod": {"host": "https://prod"}, "dev": {"host": "root-dev"}}"#,
        )
        .unwrap();
        std::fs::write(
            api.join(PUBLIC),
            r#"{"dev": {"host": "http://localhost", "port": 8080}}"#,
        )
        .unwrap();
        std::fs::write(
            api.join(PRIVATE),
            r#"{"dev": {"token": "secret", "port": 9090}}"#,
        )
        .unwrap();
        std::fs::write(other.join(PUBLIC), r#"{"staging": {"host": "s"}}"#).unwrap();
        let e = Environments::load(&api.join("a.http"), Some(&root));
        assert_eq!(e.names(), vec!["dev", "prod", "staging"]);
        assert_eq!(
            e.vars(Some("dev")),
            vec![
                ("host".to_string(), "http://localhost".to_string()),
                ("port".to_string(), "9090".to_string()),
                ("token".to_string(), "secret".to_string()),
            ]
        );
        assert_eq!(
            e.vars(Some("prod")),
            vec![
                ("agent".to_string(), "x".to_string()),
                ("n".to_string(), "1".to_string()),
                ("host".to_string(), "https://prod".to_string()),
            ]
        );
        assert_eq!(e.vars(Some("staging"))[0].1, "s");
        assert_eq!(e.vars(None)[0].0, "agent");
        assert_eq!(e.files().len(), 4);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn bad_json_is_no_environment() {
        assert!(parse_env("{nope").is_none());
        assert_eq!(
            parse_env(r#"{"a": {"x": true}}"#).unwrap()[0].1[0].1,
            "true"
        );
    }
}
