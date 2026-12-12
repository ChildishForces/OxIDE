//! Required plugins (S21), IntelliJ's Settings ▸ Build ▸ Required Plugins:
//! a project names the plugins it needs in `.oxide/plugins.toml`
//! (`required = ["zig", …]`, their ids), shared through version control.
//! When it opens, a notification names those not installed or turned off,
//! offering to turn them on (the window built again with them) or the
//! Plugins page.

use std::path::Path;

use crate::plugins_page::PluginInfo;

/// The plugins `root` names as required.
pub fn required(root: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(root.join(".oxide").join("plugins.toml")) else {
        return Vec::new();
    };
    let Ok(t) = text.parse::<toml::Table>() else {
        return Vec::new();
    };
    t.get("required")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(|s| s.trim().to_string()))
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// What's wrong: the ids not installed, and the plugins turned off (id,
/// name).
pub fn missing(
    required: &[String],
    installed: &[PluginInfo],
) -> (Vec<String>, Vec<(String, String)>) {
    let mut absent = Vec::new();
    let mut off = Vec::new();
    for id in required {
        match installed.iter().find(|p| p.id == *id) {
            None => absent.push(id.clone()),
            Some(p) if !p.enabled => off.push((p.id.clone(), p.name.clone())),
            Some(_) => {}
        }
    }
    (absent, off)
}

/// The notification's text, if anything is missing.
pub fn notice(absent: &[String], off: &[(String, String)]) -> Option<String> {
    let mut lines = Vec::new();
    if !off.is_empty() {
        let names: Vec<&str> = off.iter().map(|(_, n)| n.as_str()).collect();
        lines.push(format!("Turned off: {}", names.join(", ")));
    }
    if !absent.is_empty() {
        lines.push(format!("Not installed: {}", absent.join(", ")));
    }
    (!lines.is_empty()).then(|| format!("This project requires plugins\n{}", lines.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(id: &str, enabled: bool) -> PluginInfo {
        PluginInfo {
            id: id.into(),
            name: format!("{id} plugin"),
            version: "1".into(),
            description: String::new(),
            vendor: None,
            homepage: None,
            license: None,
            icon: None,
            contributes: String::new(),
            error: None,
            enabled,
            removable: true,
            folder: "/p".into(),
        }
    }

    #[test]
    fn required_plugins_found_missing_or_off() {
        let root = std::env::temp_dir().join(format!("oxide-req-plugins-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join(".oxide")).unwrap();
        assert!(required(&root).is_empty());
        std::fs::write(
            root.join(".oxide/plugins.toml"),
            "required = [\"zig\", \"gleam\", \"ok\"]\n",
        )
        .unwrap();
        let req = required(&root);
        assert_eq!(req, ["zig", "gleam", "ok"]);
        let (absent, off) = missing(&req, &[info("zig", false), info("ok", true)]);
        assert_eq!(absent, ["gleam"]);
        assert_eq!(off, [("zig".to_string(), "zig plugin".to_string())]);
        let n = notice(&absent, &off).unwrap();
        assert!(n.contains("Turned off: zig plugin") && n.contains("Not installed: gleam"));
        assert!(notice(&[], &[]).is_none());
        let _ = std::fs::remove_dir_all(&root);
    }
}
