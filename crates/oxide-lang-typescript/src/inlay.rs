//! Inlay hints for JavaScript and TypeScript (D-909), as IntelliJ's
//! Settings ▸ Editor ▸ Inlay Hints ▸ JavaScript/TypeScript: parameter
//! names (for literals by default), and on request the types of
//! variables, callbacks' parameters, properties and return values, and
//! enums' values. TypeScript's servers send none unless asked: these are
//! sent as both servers read them (`typescript-language-server`'s
//! `includeInlay…`, TypeScript 7's VS Code-style keys).

use oxide_workbench::language::LanguageServer;
use oxide_workbench::settings::{SettingDef, Settings};
use serde_json::{Value, json};

const PAGE: &str = "Editor/Inlay Hints/JavaScript and TypeScript";
const NAMES: &str = "typescript.inlay.parameter_names";
const SAME_NAME: &str = "typescript.inlay.parameter_names_matching";
const VARIABLES: &str = "typescript.inlay.variable_types";
const PARAMETERS: &str = "typescript.inlay.parameter_types";
const RETURNS: &str = "typescript.inlay.return_types";
const PROPERTIES: &str = "typescript.inlay.property_types";
const ENUMS: &str = "typescript.inlay.enum_values";

pub fn settings() -> Vec<SettingDef> {
    vec![
        SettingDef::choice(
            NAMES,
            "Parameter names",
            PAGE,
            &[
                ("none", "None"),
                ("literals", "For literal arguments"),
                ("all", "For all arguments"),
            ],
            "literals",
        )
        .help("`area(width: 3, height: 4)`: the parameter's name before each argument."),
        SettingDef::bool(
            SAME_NAME,
            "Also when the argument has the parameter's name",
            PAGE,
            false,
        ),
        SettingDef::bool(VARIABLES, "Variable types", PAGE, false)
            .help("`const size: number = area(3, 4)`, where the type isn't written."),
        SettingDef::bool(PARAMETERS, "Callback parameter types", PAGE, false)
            .help("`(n: number) => n * 2`, where the type comes from the call."),
        SettingDef::bool(RETURNS, "Function return types", PAGE, false),
        SettingDef::bool(PROPERTIES, "Property types", PAGE, false),
        SettingDef::bool(ENUMS, "Enum member values", PAGE, true)
            .help("`Red = 0`, where the value isn't written."),
    ]
}

/// The hints' settings as the servers read them.
fn hints(s: &Settings) -> Value {
    let names = match s.text(NAMES).as_str() {
        "all" => "all",
        "none" => "none",
        _ => "literals",
    };
    let (same, vars, params, rets, props, enums) = (
        s.bool(SAME_NAME),
        s.bool(VARIABLES),
        s.bool(PARAMETERS),
        s.bool(RETURNS),
        s.bool(PROPERTIES),
        s.bool(ENUMS),
    );
    json!({
        // typescript-language-server's (tsserver's preferences).
        "includeInlayParameterNameHints": names,
        "includeInlayParameterNameHintsWhenArgumentMatchesName": same,
        "includeInlayVariableTypeHints": vars,
        "includeInlayVariableTypeHintsWhenTypeMatchesName": false,
        "includeInlayFunctionParameterTypeHints": params,
        "includeInlayFunctionLikeReturnTypeHints": rets,
        "includeInlayPropertyDeclarationTypeHints": props,
        "includeInlayEnumMemberValueHints": enums,
        // VS Code's, which TypeScript 7's own server reads.
        "parameterNames": { "enabled": names, "suppressWhenArgumentMatchesName": !same },
        "variableTypes": { "enabled": vars, "suppressWhenTypeMatchesName": true },
        "parameterTypes": { "enabled": params },
        "functionLikeReturnTypes": { "enabled": rets },
        "propertyDeclarationTypes": { "enabled": props },
        "enumMemberValues": { "enabled": enums },
    })
}

/// Into the server's settings, for TypeScript and JavaScript alike.
pub fn configure(s: &Settings, server: &mut LanguageServer) {
    let h = hints(s);
    oxide_workbench::language::merge(
        &mut server.settings,
        &json!({
            "typescript": { "inlayHints": h.clone() },
            "javascript": { "inlayHints": h },
        }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hints_are_asked_for_as_set() {
        let mut defs = oxide_workbench::settings::platform();
        defs.extend(settings());
        let mut s = Settings::new(defs);
        let h = hints(&s);
        assert_eq!(h["includeInlayParameterNameHints"], "literals");
        assert_eq!(h["parameterNames"]["enabled"], "literals");
        assert_eq!(h["includeInlayEnumMemberValueHints"], true);
        assert_eq!(h["includeInlayVariableTypeHints"], false);
        s.set(
            VARIABLES,
            Some(json!(true)),
            oxide_workbench::settings::Scope::Global,
        );
        s.set(
            NAMES,
            Some(json!("none")),
            oxide_workbench::settings::Scope::Global,
        );
        let h = hints(&s);
        assert_eq!(h["includeInlayVariableTypeHints"], true);
        assert_eq!(h["variableTypes"]["enabled"], true);
        assert_eq!(h["includeInlayParameterNameHints"], "none");
    }
}
