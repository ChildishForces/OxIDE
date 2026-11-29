//! rust-analyzer's own requests, as actions (D-595): Expand Macro
//! Recursively (`rust-analyzer/expandMacro`) and External Documentation
//! (`experimental/externalDocs`, docs.rs or the standard library's pages).

use oxide_ui::kit::Action;
use oxide_workbench::language::{ServerAnswer, ServerRequest, position_params};
use serde_json::Value;

/// Expand Macro Recursively, RustRover's.
pub const EXPAND_MACRO: Action = Action::new("rust.expandMacro");
/// External Documentation (⇧F1), IntelliJ's ExternalJavaDoc.
pub const EXTERNAL_DOCS: Action = Action::new("editor.externalDocumentation");

pub fn requests() -> Vec<ServerRequest> {
    vec![
        ServerRequest {
            extensions: vec!["rs"],
            action: EXPAND_MACRO,
            title: "Expand Macro Recursively",
            keys: None,
            method: "rust-analyzer/expandMacro",
            params: position_params,
            answer: expansion,
        },
        ServerRequest {
            extensions: vec!["rs"],
            action: EXTERNAL_DOCS,
            title: "External Documentation",
            keys: Some("shift+f1"),
            method: "experimental/externalDocs",
            params: position_params,
            answer: external_docs,
        },
    ]
}

/// `{ name, expansion }` as Rust in a popup (`name` is `vec!` for a call).
pub fn expansion(v: &Value) -> ServerAnswer {
    match (v["name"].as_str(), v["expansion"].as_str()) {
        (Some(name), Some(code)) => {
            ServerAnswer::Markdown(format!("Expansion of **{name}**\n\n```rust\n{code}\n```"))
        }
        _ => ServerAnswer::Nothing("No macro call here to expand".into()),
    }
}

/// A page's URL (or `{ web, local }`): the web page.
pub fn external_docs(v: &Value) -> ServerAnswer {
    let url = v
        .as_str()
        .or_else(|| v["web"].as_str())
        .or_else(|| v["local"].as_str());
    match url {
        Some(u) => ServerAnswer::Open(u.to_string()),
        None => ServerAnswer::Nothing("No external documentation for this".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn answers_become_popups_pages_or_messages() {
        assert_eq!(
            expansion(&json!({ "name": "vec!", "expansion": "<[_]>::into_vec(...)" })),
            ServerAnswer::Markdown(
                "Expansion of **vec!**\n\n```rust\n<[_]>::into_vec(...)\n```".into()
            )
        );
        assert!(matches!(expansion(&Value::Null), ServerAnswer::Nothing(_)));
        assert_eq!(
            external_docs(&json!("https://docs.rs/serde")),
            ServerAnswer::Open("https://docs.rs/serde".into())
        );
        assert_eq!(
            external_docs(&json!({ "web": "https://doc.rust-lang.org/std/vec/struct.Vec.html" })),
            ServerAnswer::Open("https://doc.rust-lang.org/std/vec/struct.Vec.html".into())
        );
        assert!(matches!(
            external_docs(&Value::Null),
            ServerAnswer::Nothing(_)
        ));
    }
}
