//! Rust Glancer's options from the Cargo page (D-1071): what rust-analyzer
//! takes as its settings (`configure`), Rust Glancer takes as its
//! `initializationOptions`, read once at its start.

use serde_json::json;

/// Rust Glancer's options for the Cargo page's settings (D-599, D-125):
/// features (a list, or `all`), default features, the target, and the
/// external linter's check on save with its command, arguments and
/// environment.
pub fn glancer_options(
    features: &[String],
    no_default_features: bool,
    target: &str,
    check_on_save: bool,
    clippy: bool,
    args: &[String],
    env: &[(String, String)],
) -> serde_json::Value {
    let all = features.iter().any(|f| f == "all");
    let features: Vec<&String> = features.iter().filter(|f| *f != "all").collect();
    let target = target.trim();
    let mut cargo_arguments = vec!["--workspace".to_string()];
    cargo_arguments.extend(args.iter().cloned());
    let env: serde_json::Map<String, serde_json::Value> =
        env.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
    let mut cargo = json!({
        "allFeatures": all,
        "noDefaultFeatures": no_default_features,
        "features": features,
    });
    // A string or nothing: it refuses to start on `null` (this machine's
    // target is no key at all).
    if !target.is_empty() {
        cargo["target"] = json!(target);
    }
    json!({
        "cargo": cargo,
        "diagnostics": {
            "onSave": check_on_save,
            "command": if clippy { "clippy" } else { "check" },
            "cargoArguments": cargo_arguments,
            "extraEnv": env,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Cargo page's settings as Rust Glancer's options.
    #[test]
    fn cargo_settings_become_its_options() {
        let o = glancer_options(
            &["serde".into(), "tokio".into()],
            true,
            " wasm32-unknown-unknown ",
            true,
            false,
            &["--".into(), "-W".into(), "x".into()],
            &[("RUSTFLAGS".into(), "-Dwarnings".into())],
        );
        assert_eq!(o["cargo"]["features"], json!(["serde", "tokio"]));
        assert_eq!(o["cargo"]["allFeatures"], false);
        assert_eq!(o["cargo"]["noDefaultFeatures"], true);
        assert_eq!(o["cargo"]["target"], "wasm32-unknown-unknown");
        assert_eq!(o["diagnostics"]["onSave"], true);
        assert_eq!(o["diagnostics"]["command"], "check");
        assert_eq!(
            o["diagnostics"]["cargoArguments"],
            json!(["--workspace", "--", "-W", "x"])
        );
        assert_eq!(o["diagnostics"]["extraEnv"]["RUSTFLAGS"], "-Dwarnings");
        let all = glancer_options(&["all".into()], false, "", false, true, &[], &[]);
        assert_eq!(all["cargo"]["allFeatures"], true);
        assert_eq!(all["cargo"]["features"], json!([]));
        assert!(
            all["cargo"].get("target").is_none(),
            "no key: it refuses null"
        );
        assert_eq!(all["diagnostics"]["command"], "clippy");
    }
}
