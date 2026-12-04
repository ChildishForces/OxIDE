//! The TypeScript language service's settings (S25, IntelliJ's
//! Languages & Frameworks ▸ TypeScript): the TypeScript package to use
//! (else the automatic choice), options for files outside any tsconfig,
//! the messages' language, and the service's memory.

use std::path::{Path, PathBuf};
use std::sync::RwLock;

use oxide_workbench::language::LanguageServer;
use oxide_workbench::settings::{SettingDef, Settings};
use serde_json::json;

pub const PAGE: &str = "Languages & Frameworks/TypeScript";
pub const PACKAGE: &str = "typescript.package";
pub const CHECK_JS: &str = "typescript.implicit.check_js";
pub const STRICT_NULL: &str = "typescript.implicit.strict_null_checks";
pub const TARGET: &str = "typescript.implicit.target";
pub const LOCALE: &str = "typescript.locale";
pub const MEMORY: &str = "typescript.max_memory";

pub fn settings() -> Vec<SettingDef> {
    vec![
        SettingDef::text(PACKAGE, "TypeScript package", PAGE, "")
            .help("A TypeScript package folder to use (…/node_modules/typescript, or TypeScript 7's): its version serves every project. Empty: the project's own, else a global one.")
            .section("Language Service"),
        SettingDef::choice(
            LOCALE,
            "Messages' language",
            PAGE,
            &[
                ("auto", "Automatic"),
                ("en", "English"),
                ("de", "German"),
                ("es", "Spanish"),
                ("fr", "French"),
                ("it", "Italian"),
                ("ja", "Japanese"),
                ("ko", "Korean"),
                ("pt-br", "Portuguese (Brazil)"),
                ("ru", "Russian"),
                ("zh-cn", "Chinese (Simplified)"),
                ("zh-tw", "Chinese (Traditional)"),
            ],
            "auto",
        )
        .help("The language TypeScript's errors and suggestions are written in.")
        .section("Language Service"),
        SettingDef::int(MEMORY, "Memory for the service (MB)", PAGE, 3072, 512, 16384)
            .help("The most memory TypeScript 6 and earlier's service may use; past it, it restarts. TypeScript 7 manages its own.")
            .section("Language Service"),
        SettingDef::bool(CHECK_JS, "Check JavaScript files", PAGE, false)
            .help("Type-check JavaScript files that no tsconfig.json or jsconfig.json covers.")
            .section("Files outside a project"),
        SettingDef::bool(STRICT_NULL, "Strict null checks", PAGE, true)
            .help("`strictNullChecks` for files that no tsconfig.json covers.")
            .section("Files outside a project"),
        SettingDef::choice(
            TARGET,
            "Target",
            PAGE,
            &[("es2020", "ES2020"), ("es2022", "ES2022"), ("esnext", "ESNext")],
            "esnext",
        )
        .help("The JavaScript version assumed for files that no tsconfig.json covers.")
        .section("Files outside a project"),
    ]
}

/// The package chosen in the settings, if any (read by the server's
/// launch).
static PACKAGE_CHOSEN: RwLock<Option<PathBuf>> = RwLock::new(None);

pub fn chosen_package() -> Option<PathBuf> {
    PACKAGE_CHOSEN.read().ok()?.clone()
}

/// A package's major version.
pub fn major(package: &Path) -> Option<u32> {
    let text = std::fs::read_to_string(package.join("package.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    v["version"].as_str()?.split('.').next()?.parse().ok()
}

/// The settings over a TypeScript server: `typescript-language-server`'s
/// options (TypeScript 6 and earlier: the package's `tsserver.js`, the
/// memory, the locale, files outside projects), and the native server's
/// locale.
pub fn configure(s: &Settings, server: &mut LanguageServer) {
    let pkg = s.text(PACKAGE);
    let pkg = pkg.trim();
    *PACKAGE_CHOSEN.write().unwrap_or_else(|e| e.into_inner()) =
        (!pkg.is_empty()).then(|| PathBuf::from(pkg));
    let locale = s.text(LOCALE);
    let mut init = server.init_options.clone().unwrap_or_else(|| json!({}));
    if locale != "auto" && !locale.is_empty() {
        init["locale"] = json!(locale);
    }
    // TypeScript 7 serves itself (the launch the profile gives); the rest
    // is typescript-language-server's.
    if server.launch_for.is_none() {
        init["maxTsServerMemory"] = json!(s.int(MEMORY));
        if !pkg.is_empty() && major(Path::new(pkg)).is_some_and(|m| m < 7) {
            let tsserver = Path::new(pkg).join("lib/tsserver.js");
            init["tsserver"] = json!({ "path": tsserver.to_string_lossy() });
        }
        let implicit = json!({
            "checkJs": s.bool(CHECK_JS),
            "strictNullChecks": s.bool(STRICT_NULL),
            "target": s.text(TARGET).to_uppercase(),
        });
        oxide_workbench::language::merge(
            &mut server.settings,
            &json!({ "implicitProjectConfiguration": implicit }),
        );
    }
    server.init_options = Some(init);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TypeScript's servers as the language gives them: the native one
    /// (with its launch) or typescript-language-server.
    fn server(native: bool) -> LanguageServer {
        use oxide_workbench::language::Language;
        crate::TypeScript
            .contributions()
            .language_servers
            .into_iter()
            .find(|s| s.launch_for.is_some() == native)
            .expect("both servers")
    }

    #[test]
    fn settings_reach_the_servers() {
        let mut defs = oxide_workbench::settings::platform();
        defs.extend(settings());
        let mut st = Settings::new(defs);
        st.set(
            LOCALE,
            Some(json!("de")),
            oxide_workbench::settings::Scope::Global,
        );
        st.set(
            CHECK_JS,
            Some(json!(true)),
            oxide_workbench::settings::Scope::Global,
        );
        let mut tsls = server(false);
        configure(&st, &mut tsls);
        let init = tsls.init_options.unwrap();
        assert_eq!(init["locale"], "de");
        assert_eq!(init["maxTsServerMemory"], 3072);
        assert_eq!(
            tsls.settings["implicitProjectConfiguration"]["checkJs"],
            true
        );
        assert_eq!(
            tsls.settings["implicitProjectConfiguration"]["target"],
            "ESNEXT"
        );
        let mut native = server(true);
        configure(&st, &mut native);
        let init = native.init_options.unwrap();
        assert_eq!(init["locale"], "de");
        assert!(init.get("maxTsServerMemory").is_none());
        assert!(chosen_package().is_none());
    }
}
