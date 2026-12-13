//! Required plugins (S21), IntelliJ's Settings ▸ Build ▸ Required Plugins:
//! a project names the plugins it needs in `.oxide/plugins.toml`
//! (`required = ["zig", …]`, their ids), shared through version control.
//! When it opens, a notification names those not installed, turned off or
//! unable to load (made for another OxIDE), offering to turn them on (the
//! window built again with them) when that would help, and the Plugins page.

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

/// What keeps a project's required plugins from working.
#[derive(Debug, Default, PartialEq)]
pub struct Missing {
    /// The ids not installed.
    pub absent: Vec<String>,
    /// Those turned off, or on but needing plugins that are off (id, what
    /// to say): turning them on, which turns on what they need, is the
    /// remedy.
    pub off: Vec<(String, String)>,
    /// Those that can't load whether on or not (name, why): made for
    /// another OxIDE, or a broken manifest. Another version is the remedy.
    pub broken: Vec<(String, String)>,
}

/// What's wrong with `installed` for `required`.
pub fn missing(required: &[String], installed: &[PluginInfo]) -> Missing {
    let mut m = Missing::default();
    for id in required {
        match installed.iter().find(|p| p.id == *id) {
            None => m.absent.push(id.clone()),
            Some(p) if p.enabled && !p.requires_off.is_empty() => m.off.push((
                p.id.clone(),
                format!("{} (needs {})", p.name, p.requires_off.join(", ")),
            )),
            Some(p) if p.error.is_some() => m
                .broken
                .push((p.name.clone(), p.error.clone().unwrap_or_default())),
            Some(p) if !p.enabled => m.off.push((p.id.clone(), p.name.clone())),
            Some(_) => {}
        }
    }
    m
}

/// The notification's text, if anything is missing.
pub fn notice(m: &Missing) -> Option<String> {
    let mut lines = Vec::new();
    if !m.off.is_empty() {
        let names: Vec<&str> = m.off.iter().map(|(_, n)| n.as_str()).collect();
        lines.push(format!("Turned off: {}", names.join(", ")));
    }
    if !m.absent.is_empty() {
        lines.push(format!("Not installed: {}", m.absent.join(", ")));
    }
    for (name, why) in &m.broken {
        lines.push(format!("Can't load {name}: {why}"));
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
            requires_off: Vec::new(),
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
        let m = missing(&req, &[info("zig", false), info("ok", true)]);
        assert_eq!(m.absent, ["gleam"]);
        assert_eq!(m.off, [("zig".to_string(), "zig plugin".to_string())]);
        assert!(m.broken.is_empty());
        let n = notice(&m).unwrap();
        assert!(n.contains("Turned off: zig plugin") && n.contains("Not installed: gleam"));
        assert!(notice(&Missing::default()).is_none());
        // On, but a plugin it needs is off: turning it on turns that on.
        let mut child = info("ok", true);
        child.error = Some("needs Base, which is turned off".into());
        child.requires_off = vec!["Base".into()];
        let m = missing(&["ok".into()], &[child]);
        assert_eq!(
            m.off,
            [("ok".to_string(), "ok plugin (needs Base)".to_string())]
        );
        assert!(m.broken.is_empty());
        // On, but made for another OxIDE: it can't load, and turning it on
        // wouldn't help, whether it's on or off.
        for enabled in [true, false] {
            let mut old = info("ok", enabled);
            old.error = Some("needs OxIDE <0.1".into());
            let m = missing(&["ok".into()], &[old]);
            assert!(m.off.is_empty() && m.absent.is_empty());
            assert_eq!(
                notice(&m).unwrap(),
                "This project requires plugins\nCan't load ok plugin: needs OxIDE <0.1"
            );
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}
