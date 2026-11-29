//! What the Python Packages window shows, read from files (D-524): the
//! project's environment (`pyvenv.cfg`, its `site-packages`' `.dist-info`
//! folders) and its declared dependencies (`pyproject.toml`'s PEP 621,
//! PEP 735 and Poetry tables, `requirements*.txt`). No Python runs.

use std::path::{Path, PathBuf};

/// A virtual environment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Environment {
    pub dir: PathBuf,
    pub python: PathBuf,
    /// Python's version (`3.13.1`), from `pyvenv.cfg`.
    pub version: Option<String>,
    /// What made it: `uv 0.5.1`, `virtualenv 20.26`, else `venv`.
    pub made_by: String,
    pub installed: Vec<Installed>,
}

/// An installed distribution.
#[derive(Clone, Debug, PartialEq)]
pub struct Installed {
    pub name: String,
    pub version: String,
}

/// A declared dependency.
#[derive(Clone, Debug, PartialEq)]
pub struct Dependency {
    pub name: String,
    /// The requirement as written (`requests>=2.31`, `^2.31`).
    pub spec: String,
    /// Where: `project`, `dev`, `optional: docs`, `requirements.txt`.
    pub group: String,
    pub file: PathBuf,
}

/// The tool that manages the project's environment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Manager {
    Uv,
    Poetry,
    Pip,
}

/// PEP 503's normal form: lower case, runs of `-`, `_` and `.` as one `-`.
pub fn normalize(name: &str) -> String {
    let mut out = String::new();
    let mut sep = false;
    for c in name.trim().chars() {
        if matches!(c, '-' | '_' | '.') {
            sep = true;
        } else {
            if sep && !out.is_empty() {
                out.push('-');
            }
            sep = false;
            out.extend(c.to_lowercase());
        }
    }
    out
}

fn pyproject(root: &Path) -> Option<toml::Table> {
    std::fs::read_to_string(root.join("pyproject.toml"))
        .ok()?
        .parse()
        .ok()
}

/// Which tool manages the project: uv (`uv.lock`, `[tool.uv]`), Poetry
/// (`poetry.lock`, `[tool.poetry]`), else pip.
pub fn manager(root: &Path) -> Manager {
    let tool = pyproject(root).and_then(|p| p.get("tool").and_then(|t| t.as_table()).cloned());
    let has = |k: &str| tool.as_ref().is_some_and(|t| t.contains_key(k));
    if root.join("uv.lock").is_file() || has("uv") {
        Manager::Uv
    } else if root.join("poetry.lock").is_file() || has("poetry") {
        Manager::Poetry
    } else {
        Manager::Pip
    }
}

/// The environment at `dir` (a folder with `pyvenv.cfg`), with what's
/// installed in it.
pub fn environment(dir: &Path) -> Option<Environment> {
    let cfg = std::fs::read_to_string(dir.join("pyvenv.cfg")).ok()?;
    let value = |key: &str| {
        cfg.lines().find_map(|l| {
            let (k, v) = l.split_once('=')?;
            (k.trim() == key).then(|| v.trim().to_string())
        })
    };
    let python = if cfg!(windows) {
        dir.join("Scripts/python.exe")
    } else {
        dir.join("bin/python")
    };
    let made_by = ["uv", "virtualenv"]
        .iter()
        .find_map(|t| value(t).map(|v| format!("{t} {v}")))
        .unwrap_or_else(|| "venv".into());
    let mut installed = Vec::new();
    for site in site_packages(dir) {
        let Ok(entries) = std::fs::read_dir(&site) else {
            continue;
        };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(stem) = name.strip_suffix(".dist-info") else {
                continue;
            };
            // `Name-Version.dist-info`; METADATA has the name as written.
            let (n, v) = stem.rsplit_once('-').unwrap_or((stem, ""));
            let meta = std::fs::read_to_string(e.path().join("METADATA")).unwrap_or_default();
            let field = |k: &str| {
                meta.lines()
                    .take_while(|l| !l.is_empty())
                    .find_map(|l| l.strip_prefix(k).map(|v| v.trim().to_string()))
            };
            installed.push(Installed {
                name: field("Name:").unwrap_or_else(|| n.to_string()),
                version: field("Version:").unwrap_or_else(|| v.to_string()),
            });
        }
    }
    installed.sort_by_key(|i| normalize(&i.name));
    installed.dedup_by_key(|i| normalize(&i.name));
    Some(Environment {
        dir: dir.to_path_buf(),
        python,
        version: value("version_info").or_else(|| value("version")),
        made_by,
        installed,
    })
}

/// An environment's `site-packages` folders.
fn site_packages(env: &Path) -> Vec<PathBuf> {
    let mut out = vec![env.join("Lib/site-packages")];
    if let Ok(d) = std::fs::read_dir(env.join("lib")) {
        out.extend(d.flatten().map(|e| e.path().join("site-packages")));
    }
    out.retain(|p| p.is_dir());
    out
}

/// A PEP 508 requirement's name (`requests[socks]>=2 ; python_version…`).
fn requirement_name(req: &str) -> Option<String> {
    let name: String = req
        .trim()
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .collect();
    (!name.is_empty()).then_some(name)
}

/// The project's declared dependencies, in its files' order.
pub fn dependencies(root: &Path) -> Vec<Dependency> {
    let mut out = Vec::new();
    let file = root.join("pyproject.toml");
    let mut push = |req: &str, group: &str, file: &Path| {
        if let Some(name) = requirement_name(req) {
            out.push(Dependency {
                name,
                spec: req.trim().to_string(),
                group: group.to_string(),
                file: file.to_path_buf(),
            });
        }
    };
    if let Some(p) = pyproject(root) {
        let strings = |v: Option<&toml::Value>| -> Vec<String> {
            v.and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default()
        };
        let project = p.get("project").and_then(|v| v.as_table());
        for r in strings(project.and_then(|t| t.get("dependencies"))) {
            push(&r, "project", &file);
        }
        if let Some(extras) = project
            .and_then(|t| t.get("optional-dependencies"))
            .and_then(|v| v.as_table())
        {
            for (extra, reqs) in extras {
                for r in strings(Some(reqs)) {
                    push(&r, &format!("optional: {extra}"), &file);
                }
            }
        }
        // PEP 735 groups (uv's `dev`).
        if let Some(groups) = p.get("dependency-groups").and_then(|v| v.as_table()) {
            for (group, reqs) in groups {
                for r in strings(Some(reqs)) {
                    push(&r, group, &file);
                }
            }
        }
        // Poetry's tables: names and their constraints.
        let poetry = p
            .get("tool")
            .and_then(|t| t.get("poetry"))
            .and_then(|v| v.as_table());
        let table =
            |t: Option<&toml::Value>, group: &str, push: &mut dyn FnMut(&str, &str, &Path)| {
                if let Some(t) = t.and_then(|v| v.as_table()) {
                    for (name, spec) in t {
                        if name == "python" {
                            continue;
                        }
                        let spec = match spec {
                            toml::Value::String(s) => s.clone(),
                            toml::Value::Table(t) => t
                                .get("version")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                            _ => String::new(),
                        };
                        push(&format!("{name} {spec}"), group, &file);
                    }
                }
            };
        table(
            poetry.and_then(|t| t.get("dependencies")),
            "project",
            &mut push,
        );
        if let Some(groups) = poetry
            .and_then(|t| t.get("group"))
            .and_then(|v| v.as_table())
        {
            for (group, g) in groups {
                table(g.get("dependencies"), group, &mut push);
            }
        }
    }
    // requirements*.txt at the root.
    let mut files: Vec<PathBuf> = std::fs::read_dir(root)
        .map(|d| {
            d.flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with("requirements") && n.ends_with(".txt"))
                })
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    for f in files {
        let group = f
            .file_name()
            .map_or(String::new(), |n| n.to_string_lossy().into_owned());
        for line in std::fs::read_to_string(&f).unwrap_or_default().lines() {
            let l = line.split(" #").next().unwrap_or("").trim();
            if l.is_empty() || l.starts_with('#') || l.starts_with('-') {
                continue;
            }
            push(l, &group, &f);
        }
    }
    out
}

/// The project's virtual environment folder (`.venv`, `venv` or `env`).
pub fn in_project(root: &Path) -> Option<PathBuf> {
    [".venv", "venv", "env"]
        .iter()
        .map(|v| root.join(v))
        .find(|d| d.join("pyvenv.cfg").is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("oxide-profile-python-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn names_normalize() {
        assert_eq!(normalize("Typing_Extensions"), "typing-extensions");
        assert_eq!(normalize("zope.interface"), "zope-interface");
        assert_eq!(normalize("a--b__c"), "a-b-c");
    }

    #[test]
    fn declared_dependencies_from_every_table() {
        let dir = scratch("deps");
        std::fs::write(
            dir.join("pyproject.toml"),
            r#"
[project]
name = "app"
dependencies = ["requests[socks]>=2.31 ; python_version >= '3.9'", "Flask"]
[project.optional-dependencies]
docs = ["mkdocs"]
[dependency-groups]
dev = ["pytest>=8", { include-group = "lint" }]
lint = ["ruff"]
[tool.poetry.dependencies]
python = "^3.12"
httpx = "^0.27"
rich = { version = "^13" }
[tool.poetry.group.test.dependencies]
hypothesis = "*"
"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("requirements-dev.txt"),
            "# tools\n-r requirements.txt\nblack==24.1 # formatter\n\n",
        )
        .unwrap();
        let got: Vec<(String, String)> = dependencies(&dir)
            .into_iter()
            .map(|d| (d.name, d.group))
            .collect();
        let want = [
            ("requests", "project"),
            ("Flask", "project"),
            ("mkdocs", "optional: docs"),
            ("pytest", "dev"),
            ("ruff", "lint"),
            ("httpx", "project"),
            ("rich", "project"),
            ("hypothesis", "test"),
            ("black", "requirements-dev.txt"),
        ];
        assert_eq!(
            got,
            want.map(|(a, b)| (a.to_string(), b.to_string())).to_vec()
        );
        assert_eq!(manager(&dir), Manager::Poetry);
        std::fs::write(dir.join("uv.lock"), "").unwrap();
        assert_eq!(manager(&dir), Manager::Uv);
    }

    #[test]
    fn an_environment_and_what_it_has() {
        let dir = scratch("env");
        let venv = dir.join(".venv");
        let site = venv.join("lib/python3.13/site-packages");
        std::fs::create_dir_all(site.join("pytest-8.3.4.dist-info")).unwrap();
        std::fs::write(
            site.join("pytest-8.3.4.dist-info/METADATA"),
            "Metadata-Version: 2.1\nName: pytest\nVersion: 8.3.4\n\nBody: not a field\n",
        )
        .unwrap();
        std::fs::create_dir_all(site.join("typing_extensions-4.12.2.dist-info")).unwrap();
        std::fs::create_dir_all(site.join("pytest")).unwrap();
        assert_eq!(in_project(&dir), None, "no pyvenv.cfg yet");
        std::fs::write(
            venv.join("pyvenv.cfg"),
            "home = /usr/bin\nimplementation = CPython\nuv = 0.5.1\nversion_info = 3.13.1\n",
        )
        .unwrap();
        assert_eq!(in_project(&dir), Some(venv.clone()));
        let env = environment(&venv).unwrap();
        assert_eq!(env.version.as_deref(), Some("3.13.1"));
        assert_eq!(env.made_by, "uv 0.5.1");
        let got: Vec<(&str, &str)> = env
            .installed
            .iter()
            .map(|i| (i.name.as_str(), i.version.as_str()))
            .collect();
        assert_eq!(got, [("pytest", "8.3.4"), ("typing_extensions", "4.12.2")]);
    }
}
