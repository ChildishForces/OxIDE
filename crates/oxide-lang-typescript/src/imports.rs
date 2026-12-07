//! Auto-import for JavaScript and TypeScript (S25, IntelliJ's Auto Import
//! page for TypeScript): the platform's on-the-fly and paste imports
//! (D-601) through the server's "Add import from …" fixes, for the names
//! it says it can't find; and how imports are written.

use oxide_workbench::language::{ImportsContribution, LanguageServer};
use oxide_workbench::settings::{SettingDef, Settings};
use serde_json::json;

const PAGE: &str = "Editor/General/Auto Import";
pub const PATHS: &str = "typescript.imports.paths";
pub const ENDING: &str = "typescript.imports.ending";
pub const TYPE_ONLY: &str = "typescript.imports.type_only";
pub const QUOTES: &str = "typescript.imports.quotes";

pub fn contribution(extensions: Vec<&'static str>) -> ImportsContribution {
    ImportsContribution {
        extensions,
        title: "Organize Imports",
        add: &["Add import from", "Update import from", "Import '", "Add '"],
        // Cannot find name; … Did you mean; … a type; … a namespace.
        unresolved_codes: &["2304", "2552", "2503", "2582", "2583", "2591"],
        unused: None,
    }
}

pub fn settings() -> Vec<SettingDef> {
    vec![
        SettingDef::choice(
            PATHS,
            "Paths in imports",
            PAGE,
            &[
                ("shortest", "Shortest"),
                ("relative", "Relative"),
                ("non-relative", "Non-relative (from paths and baseUrl)"),
                ("project-relative", "Relative within a project"),
            ],
            "shortest",
        )
        .help("How an import added in JavaScript or TypeScript names the module.")
        .section("TypeScript/JavaScript"),
        SettingDef::choice(
            ENDING,
            "File endings in imports",
            PAGE,
            &[
                ("auto", "Automatic (as the project does)"),
                ("minimal", "None (./util)"),
                ("index", "None, and no /index"),
                ("js", "The .js ending (./util.js)"),
            ],
            "auto",
        )
        .section("TypeScript/JavaScript"),
        SettingDef::bool(TYPE_ONLY, "Use 'import type' for types", PAGE, false)
            .help("An import of something used only as a type is written `import type { … }`.")
            .section("TypeScript/JavaScript"),
        SettingDef::choice(
            QUOTES,
            "Quotes",
            PAGE,
            &[
                ("auto", "As the file does"),
                ("single", "Single"),
                ("double", "Double"),
            ],
            "auto",
        )
        .section("TypeScript/JavaScript"),
    ]
}

/// The settings into both servers: typescript-language-server's
/// preferences and the editor's `typescript.preferences`.
pub fn configure(s: &Settings, server: &mut LanguageServer) {
    let prefs = json!({
        "importModuleSpecifierPreference": s.text(PATHS),
        "importModuleSpecifierEnding": s.text(ENDING),
        "preferTypeOnlyAutoImports": s.bool(TYPE_ONLY),
        "quotePreference": s.text(QUOTES),
        "includeCompletionsForModuleExports": true,
        "includeCompletionsWithInsertText": true,
    });
    let mut init = server.init_options.clone().unwrap_or_else(|| json!({}));
    oxide_workbench::language::merge(&mut init, &json!({ "preferences": prefs }));
    server.init_options = Some(init);
    let vscode = json!({
        "importModuleSpecifier": s.text(PATHS),
        "importModuleSpecifierEnding": s.text(ENDING),
        "preferTypeOnlyAutoImports": s.bool(TYPE_ONLY),
        "quoteStyle": s.text(QUOTES),
    });
    oxide_workbench::language::merge(
        &mut server.settings,
        &json!({ "typescript": { "preferences": vscode.clone() }, "javascript": { "preferences": vscode } }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_reach_the_server() {
        use oxide_workbench::language::Language;
        let mut defs = oxide_workbench::settings::platform();
        defs.extend(settings());
        let mut st = Settings::new(defs);
        st.set(
            PATHS,
            Some(json!("relative")),
            oxide_workbench::settings::Scope::Global,
        );
        st.set(
            TYPE_ONLY,
            Some(json!(true)),
            oxide_workbench::settings::Scope::Global,
        );
        let mut server = crate::TypeScript.contributions().language_servers[0].clone();
        configure(&st, &mut server);
        let init = server.init_options.unwrap();
        assert_eq!(
            init["preferences"]["importModuleSpecifierPreference"],
            "relative"
        );
        assert_eq!(init["preferences"]["preferTypeOnlyAutoImports"], true);
        assert_eq!(
            server.settings["typescript"]["preferences"]["importModuleSpecifier"],
            "relative"
        );
        let c = contribution(vec!["ts"]);
        assert_eq!(
            oxide_workbench::language::unresolved_codes(&[c], std::path::Path::new("a.ts")),
            ["2304", "2552", "2503", "2582", "2583", "2591"]
        );
    }
}
