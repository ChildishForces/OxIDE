//! Share in Playground (S21, IntelliJ's Rust plugin): the selection (else
//! the file) posted to the Rust Playground, which keeps it as a public
//! GitHub gist, and its link given back. The platform shows what's posted
//! and where before anything is sent (D-932).

use oxide_workbench::language::{
    CommandCx, CommandRun, CommandsContribution, EditorCommand, ShareRun,
};

pub const SHARE: oxide_ui::kit::Action = oxide_ui::kit::Action::new("rust.shareInPlayground");

const API: &str = "https://play.rust-lang.org/meta/gist/";

pub fn commands() -> CommandsContribution {
    CommandsContribution {
        extensions: vec!["rs"],
        commands: vec![EditorCommand {
            action: SHARE,
            title: "Share in Playground",
            keys: None,
            icon: None,
            toolbar: None,
            insert: false,
            run: CommandRun::Share(ShareRun {
                service: "the Rust Playground (play.rust-lang.org), as a public GitHub gist",
                what,
                post,
            }),
            applies: None,
            menu: oxide_workbench::language::CommandMenu::None,
        }],
        hide_toolbar: None,
    }
}

/// The selection, else the whole file.
fn what(cx: &CommandCx) -> Result<String, String> {
    let text = if cx.selection.is_empty() {
        cx.text
    } else {
        cx.text.get(cx.selection.clone()).unwrap_or(cx.text)
    };
    if text.trim().is_empty() {
        return Err("Nothing to share".into());
    }
    Ok(text.to_string())
}

/// The Playground's link for a gist it made.
pub fn link(id: &str) -> String {
    format!("https://play.rust-lang.org/?version=stable&mode=debug&edition=2024&gist={id}")
}

/// Its answer read: the gist's id.
pub fn gist_id(answer: &str) -> Result<String, String> {
    let v: serde_json::Value =
        serde_json::from_str(answer).map_err(|e| format!("the Playground answered oddly: {e}"))?;
    v["id"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(String::from)
        .ok_or_else(|| "the Playground made no gist".into())
}

fn post(code: String) -> Result<String, String> {
    let body = serde_json::json!({ "code": code }).to_string().into_bytes();
    let r = oxide_net::Request::new("POST", API)
        .header("Content-Type", "application/json")
        .body(body)
        .timeout(Some(std::time::Duration::from_secs(30)))
        .send()
        .map_err(|e| e.to_string())?;
    if !r.ok() {
        return Err(format!("the Playground answered {}", r.status));
    }
    gist_id(&r.text()).map(|id| link(&id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_shared_and_the_link() {
        let settings = oxide_workbench::settings::Settings::new(Vec::new());
        let cx = |sel: std::ops::Range<usize>| CommandCx {
            path: std::path::Path::new("/p/main.rs"),
            root: std::path::Path::new("/p"),
            text: "fn main() {}\nfn other() {}\n",
            selection: sel,
            clipboard: None,
            settings: &settings,
        };
        assert_eq!(what(&cx(0..0)).unwrap(), "fn main() {}\nfn other() {}\n");
        assert_eq!(what(&cx(0..12)).unwrap(), "fn main() {}");
        assert_eq!(
            gist_id(r#"{"id":"abc123","url":"https://gist.github.com/abc123"}"#).unwrap(),
            "abc123"
        );
        assert!(gist_id("{}").is_err());
        assert!(link("abc").ends_with("gist=abc"));
    }
}
