//! The Cargo project as agents see it (D-692): `get_project_modules`
//! lists the workspace's packages (their folders and targets) and
//! `get_project_dependencies` the packages they depend on, resolved, from
//! `cargo metadata`. Run on a worker.

use std::path::Path;

use oxide_workbench::profile::ProjectModel;
use serde_json::Value;

pub fn project_model() -> ProjectModel {
    ProjectModel {
        modules: |root| metadata(root, true).map(|m| modules(&m, root)),
        dependencies: |root| metadata(root, false).map(|m| dependencies(&m)),
    }
}

fn metadata(root: &Path, no_deps: bool) -> Result<Value, String> {
    let mut args = vec!["metadata", "--format-version", "1"];
    if no_deps {
        args.push("--no-deps");
    }
    let out = std::process::Command::new(
        oxide_workbench::agents::find_program("cargo").ok_or("Cargo isn't installed")?,
    )
    .args(&args)
    .current_dir(root)
    .stdin(std::process::Stdio::null())
    .output()
    .map_err(|e| format!("can't run cargo: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "cargo metadata failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    serde_json::from_slice(&out.stdout).map_err(|e| format!("cargo metadata answered oddly: {e}"))
}

/// The workspace's packages: name, version, folder (relative), edition
/// and targets.
pub fn modules(m: &Value, root: &Path) -> String {
    let members: Vec<&str> = m["workspace_members"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let mut out = String::from("Cargo packages:\n");
    for p in m["packages"].as_array().into_iter().flatten() {
        if !members.is_empty() && !members.contains(&p["id"].as_str().unwrap_or("")) {
            continue;
        }
        let dir = Path::new(p["manifest_path"].as_str().unwrap_or(""))
            .parent()
            .map(|d| d.strip_prefix(root).unwrap_or(d).display().to_string())
            .unwrap_or_default();
        let targets: Vec<String> = p["targets"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|t| {
                let kinds: Vec<&str> = t["kind"]
                    .as_array()
                    .map(|k| k.iter().filter_map(Value::as_str).collect())
                    .unwrap_or_default();
                format!(
                    "{} ({})",
                    t["name"].as_str().unwrap_or("?"),
                    kinds.join(", ")
                )
            })
            .collect();
        out.push_str(&format!(
            "- {} {} in {}, edition {}; targets: {}\n",
            p["name"].as_str().unwrap_or("?"),
            p["version"].as_str().unwrap_or(""),
            if dir.is_empty() { "." } else { &dir },
            p["edition"].as_str().unwrap_or("?"),
            targets.join(", ")
        ));
    }
    out
}

/// Each workspace package's dependencies as resolved: name, version and
/// kind (normal, dev, build).
pub fn dependencies(m: &Value) -> String {
    let by_id: std::collections::HashMap<&str, &Value> = m["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| Some((p["id"].as_str()?, p)))
        .collect();
    let name = |id: &str| -> String {
        by_id.get(id).map_or_else(
            || id.to_string(),
            |p| {
                format!(
                    "{} {}",
                    p["name"].as_str().unwrap_or("?"),
                    p["version"].as_str().unwrap_or("")
                )
            },
        )
    };
    let members: Vec<&str> = m["workspace_members"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let mut out = String::new();
    for node in m["resolve"]["nodes"].as_array().into_iter().flatten() {
        let id = node["id"].as_str().unwrap_or("");
        if !members.contains(&id) {
            continue;
        }
        out.push_str(&format!("{}:\n", name(id)));
        let deps = node["deps"].as_array().cloned().unwrap_or_default();
        if deps.is_empty() {
            out.push_str("  (no dependencies)\n");
        }
        for d in deps {
            let kinds: Vec<&str> = d["dep_kinds"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|k| k["kind"].as_str().unwrap_or("normal"))
                .collect();
            let kinds = if kinds.is_empty() {
                "normal".to_string()
            } else {
                kinds.join(", ")
            };
            out.push_str(&format!(
                "  - {} [{kinds}]\n",
                name(d["pkg"].as_str().unwrap_or(""))
            ));
        }
    }
    if out.is_empty() {
        out = "No dependencies resolved (is the project a Cargo workspace?).".into();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packages_and_dependencies_read_from_metadata() {
        let m = serde_json::json!({
            "workspace_members": ["app 0.1.0 (path+file:///w/app)"],
            "packages": [
                { "id": "app 0.1.0 (path+file:///w/app)", "name": "app", "version": "0.1.0", "edition": "2024",
                  "manifest_path": "/w/app/Cargo.toml",
                  "targets": [{ "name": "app", "kind": ["bin"] }] },
                { "id": "serde 1.0.1 (registry+x)", "name": "serde", "version": "1.0.1", "edition": "2018",
                  "manifest_path": "/r/serde/Cargo.toml", "targets": [] },
            ],
            "resolve": { "nodes": [
                { "id": "app 0.1.0 (path+file:///w/app)", "deps": [
                    { "pkg": "serde 1.0.1 (registry+x)", "dep_kinds": [{ "kind": null }, { "kind": "dev" }] } ] },
                { "id": "serde 1.0.1 (registry+x)", "deps": [] },
            ] },
        });
        let mods = modules(&m, Path::new("/w"));
        assert!(
            mods.contains("- app 0.1.0 in app, edition 2024; targets: app (bin)"),
            "{mods}"
        );
        assert!(!mods.contains("serde"));
        let deps = dependencies(&m);
        assert!(
            deps.starts_with("app 0.1.0:\n  - serde 1.0.1 [normal, dev]"),
            "{deps}"
        );
    }
}
