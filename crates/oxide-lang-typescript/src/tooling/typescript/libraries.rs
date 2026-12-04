//! JavaScript libraries (S25, IntelliJ's JavaScript Libraries): what the
//! Project view's External Libraries lists for a Node project: the
//! package's dependencies as installed (`name@version`), Node's own types
//! (`@types/node`) as Node.js Core, and folders added in Settings ▸
//! Languages & Frameworks ▸ JavaScript ▸ Libraries; packages turned off
//! there aren't listed.

use std::path::{Path, PathBuf};

use oxide_workbench::settings::{SettingDef, Settings};

pub const PAGE: &str = "Languages & Frameworks/JavaScript/Libraries";
pub const EXTRA: &str = "javascript.libraries.folders";
pub const HIDDEN: &str = "javascript.libraries.hidden";

pub fn settings() -> Vec<SettingDef> {
    vec![
        SettingDef::list(
            EXTRA,
            "Library folders",
            PAGE,
            oxide_ui::kit::widgets::ListItems::Folders,
        )
        .help("Folders of JavaScript (vendored scripts, a library's sources) listed under External Libraries.")
        .per_project(),
        SettingDef::list(HIDDEN, "Hidden libraries", PAGE, oxide_ui::kit::widgets::ListItems::Text)
            .help("Packages (by name) left out of External Libraries.")
            .per_project(),
    ]
}

/// The project's libraries: (shown name, folder).
pub fn libraries(root: &Path, s: &Settings) -> Vec<(String, PathBuf)> {
    let hidden = s.list(HIDDEN);
    let mut out = Vec::new();
    let modules = root.join("node_modules");
    if modules.join("@types/node").is_dir() && !hidden.iter().any(|h| h == "@types/node") {
        out.push(("Node.js Core".to_string(), modules.join("@types/node")));
    }
    if let Ok(text) = std::fs::read_to_string(root.join("package.json"))
        && let Ok(v) = serde_json::from_str::<serde_json::Value>(&text)
    {
        let mut names: Vec<String> = ["dependencies", "devDependencies", "peerDependencies"]
            .iter()
            .filter_map(|k| v[k].as_object())
            .flat_map(|o| o.keys().cloned())
            .collect();
        names.sort();
        names.dedup();
        for name in names {
            if name == "@types/node" || hidden.contains(&name) {
                continue;
            }
            let dir = modules.join(&name);
            if !dir.is_dir() {
                continue;
            }
            let version = std::fs::read_to_string(dir.join("package.json"))
                .ok()
                .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
                .and_then(|p| p["version"].as_str().map(str::to_string));
            let shown = match version {
                Some(v) => format!("{name}@{v}"),
                None => name.clone(),
            };
            out.push((shown, dir));
        }
    }
    for f in s.list(EXTRA) {
        let p = Path::new(&f);
        let p = if p.is_absolute() {
            p.to_path_buf()
        } else {
            root.join(p)
        };
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| f.clone());
        out.push((name, p));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn libraries_listed() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("oxide-jslibs-{stamp}"));
        for d in [
            "node_modules/@types/node",
            "node_modules/express",
            "node_modules/@scope/ui",
            "vendor",
        ] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        std::fs::write(
            root.join("node_modules/express/package.json"),
            r#"{"version":"5.1.0"}"#,
        )
        .unwrap();
        std::fs::write(
            root.join("package.json"),
            r#"{"dependencies":{"express":"^5","@scope/ui":"1","missing":"1"},"devDependencies":{"@types/node":"^24"}}"#,
        )
        .unwrap();
        let mut defs = oxide_workbench::settings::platform();
        defs.extend(settings());
        let mut s = Settings::new(defs);
        let names = |s: &Settings| {
            libraries(&root, s)
                .into_iter()
                .map(|l| l.0)
                .collect::<Vec<_>>()
        };
        assert_eq!(names(&s), ["Node.js Core", "@scope/ui", "express@5.1.0"]);
        s.set(
            EXTRA,
            Some(serde_json::json!(["vendor"])),
            oxide_workbench::settings::Scope::Global,
        );
        s.set(
            HIDDEN,
            Some(serde_json::json!(["@scope/ui"])),
            oxide_workbench::settings::Scope::Global,
        );
        assert_eq!(names(&s), ["Node.js Core", "express@5.1.0", "vendor"]);
        let _ = std::fs::remove_dir_all(&root);
    }
}
