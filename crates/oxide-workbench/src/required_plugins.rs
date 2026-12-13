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
    /// another OxIDE, a broken manifest, or needing such a plugin or one
    /// not installed. Another version is the remedy.
    pub broken: Vec<(String, String)>,
    /// Exactly the plugins Turn Them On turns on: those in `off` and what
    /// they need, as the notice names them.
    pub turn_on: Vec<String>,
}

/// What's wrong with `installed` for `required`.
pub fn missing(required: &[String], installed: &[PluginInfo]) -> Missing {
    let mut m = Missing::default();
    for id in required {
        let Some(p) = installed.iter().find(|p| p.id == *id) else {
            m.absent.push(id.clone());
            continue;
        };
        match &p.requires_off {
            // Turning plugins on can't help: it, or one it needs, can't
            // load.
            None => m.broken.push((
                p.name.clone(),
                p.error
                    .clone()
                    .unwrap_or_else(|| "it needs a plugin that's missing or can't load".into()),
            )),
            // On, nothing it needs is off, and still it can't load.
            Some(needs) if p.enabled && needs.is_empty() && p.error.is_some() => m
                .broken
                .push((p.name.clone(), p.error.clone().unwrap_or_default())),
            Some(needs) if !p.enabled || !needs.is_empty() => {
                let names: Vec<&str> = needs.iter().map(|(_, n)| n.as_str()).collect();
                let label = if names.is_empty() {
                    p.name.clone()
                } else {
                    format!("{} (needs {})", p.name, names.join(", "))
                };
                m.off.push((p.id.clone(), label));
                for id in (!p.enabled)
                    .then(|| p.id.clone())
                    .into_iter()
                    .chain(needs.iter().map(|(id, _)| id.clone()))
                {
                    if !m.turn_on.contains(&id) {
                        m.turn_on.push(id);
                    }
                }
            }
            Some(_) => {}
        }
    }
    m
}

/// Turning `m.turn_on` on together would give two plugins one full id
/// (each checked alone may not): Turn Them On isn't offered, and those
/// it would have turned on are named as plugins that can't load.
pub fn clashing(m: &mut Missing) {
    for (_, label) in m.off.drain(..) {
        m.broken.push((
            label,
            "turning it on with the others would give two plugins the same inspection or action id"
                .into(),
        ));
    }
    m.turn_on.clear();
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
            requires_off: Some(Vec::new()),
            removable: true,
            folder: "/p".into(),
            installed: None,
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
        child.requires_off = Some(vec![("base".into(), "Base".into())]);
        let m = missing(&["ok".into()], &[child.clone()]);
        assert_eq!(
            m.off,
            [("ok".to_string(), "ok plugin (needs Base)".to_string())]
        );
        assert!(m.broken.is_empty());
        // Turn Them On turns on exactly what the notice names.
        assert_eq!(m.turn_on, ["base"]);
        child.enabled = false;
        assert_eq!(missing(&["ok".into()], &[child]).turn_on, ["ok", "base"]);
        // Needing one that can't load: turning plugins on can't help.
        let mut chain = info("ok", true);
        chain.error = Some("needs B, which can't load".into());
        chain.requires_off = None;
        let m = missing(&["ok".into()], &[chain]);
        assert!(m.off.is_empty() && m.turn_on.is_empty());
        assert_eq!(
            m.broken,
            [(
                "ok plugin".to_string(),
                "needs B, which can't load".to_string()
            )]
        );
        // On, but made for another OxIDE: it can't load, and turning it on
        // wouldn't help, whether it's on or off.
        for enabled in [true, false] {
            let mut old = info("ok", enabled);
            old.error = Some("needs OxIDE <0.1".into());
            old.requires_off = None;
            let m = missing(&["ok".into()], &[old]);
            assert!(m.off.is_empty() && m.absent.is_empty());
            assert_eq!(
                notice(&m).unwrap(),
                "This project requires plugins\nCan't load ok plugin: needs OxIDE <0.1"
            );
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Two plugins each fine alone, clashing together: no Turn Them On,
    /// both named as unable to load.
    #[test]
    fn plugins_that_clash_together_aren_t_offered() {
        let mut m = missing(
            &["x".into(), "x.y".into()],
            &[info("x", false), info("x.y", false)],
        );
        assert_eq!(m.turn_on.len(), 2);
        clashing(&mut m);
        assert!(m.turn_on.is_empty() && m.off.is_empty());
        assert_eq!(m.broken.len(), 2);
        assert!(notice(&m).is_some_and(|t| t.contains("same inspection or action id")));
    }
}
