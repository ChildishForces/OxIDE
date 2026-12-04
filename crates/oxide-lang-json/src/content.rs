//! Schemas the JSON server reads through OxIDE (S25): it asks for each
//! schema's text (`vscode/content`, every scheme, as VS Code serves it), and
//! OxIDE reads the file or fetches the address (through its HTTP client:
//! the proxy and certificates the rest of OxIDE uses), turning IntelliJ's
//! `x-intellij-html-description` into the `markdownDescription` the server
//! shows in hovers and completion, so schemas written for IntelliJ read as
//! they do there.

use std::time::Duration;

use serde_json::Value;

/// The request's method.
pub const METHOD: &str = "vscode/content";

/// The schema `params` names (its URI, alone or first in a list), its
/// HTML descriptions as Markdown.
pub fn answer(params: &Value) -> Result<Value, String> {
    let uri = params
        .as_str()
        .or_else(|| params.get(0).and_then(Value::as_str))
        .ok_or("no schema named")?;
    let text = read(uri)?;
    Ok(Value::String(with_markdown(&text)))
}

fn read(uri: &str) -> Result<String, String> {
    if uri.starts_with("https://") || uri.starts_with("http://") {
        let r = oxide_net::Request::get(uri)
            .header("Accept", "application/json, application/schema+json, */*")
            .timeout(Some(Duration::from_secs(30)))
            .send()
            .map_err(|e| e.to_string())?;
        if r.status != 200 {
            return Err(format!("{uri}: HTTP {}", r.status));
        }
        return String::from_utf8(r.body).map_err(|e| e.to_string());
    }
    if uri.starts_with("file:") {
        let path = oxide_lsp::uri_to_path(uri).ok_or_else(|| format!("{uri}: not a path"))?;
        return std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()));
    }
    Err(format!("{uri}: can't read that kind of address"))
}

/// The schema with each `x-intellij-html-description` given as a
/// `markdownDescription` (unless it has one); the text as it was if it
/// has none (or isn't JSON).
pub fn with_markdown(text: &str) -> String {
    if !text.contains("x-intellij-html-description") {
        return text.to_string();
    }
    let Ok(mut v) = serde_json::from_str::<Value>(text) else {
        return text.to_string();
    };
    convert(&mut v);
    v.to_string()
}

fn convert(v: &mut Value) {
    match v {
        Value::Object(map) => {
            if let Some(html) = map
                .get("x-intellij-html-description")
                .and_then(Value::as_str)
                .map(str::to_string)
                && !map.contains_key("markdownDescription")
            {
                map.insert(
                    "markdownDescription".into(),
                    Value::String(html_to_markdown(&html)),
                );
            }
            for child in map.values_mut() {
                convert(child);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(convert),
        _ => {}
    }
}

/// A description's HTML as Markdown: emphasis, code, links, paragraphs,
/// line breaks, lists and preformatted blocks; other tags dropped,
/// entities decoded.
pub fn html_to_markdown(html: &str) -> String {
    let mut out = String::new();
    let mut links: Vec<String> = Vec::new();
    let mut pre = false;
    let mut rest = html;
    while let Some(lt) = rest.find('<') {
        text_into(&mut out, &rest[..lt], pre);
        let Some(gt) = rest[lt..].find('>') else {
            text_into(&mut out, &rest[lt..], pre);
            rest = "";
            break;
        };
        let tag = &rest[lt + 1..lt + gt];
        rest = &rest[lt + gt + 1..];
        let closing = tag.starts_with('/');
        let name: String = tag
            .trim_start_matches('/')
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase();
        match (name.as_str(), closing) {
            ("b" | "strong", _) => out.push_str("**"),
            ("i" | "em", _) => out.push('*'),
            ("code" | "tt", _) if !pre => out.push('`'),
            ("a", false) => {
                links.push(attr(tag, "href").unwrap_or_default());
                out.push('[');
            }
            ("a", true) => {
                let href = links.pop().unwrap_or_default();
                out.push_str(&format!("]({href})"));
            }
            ("br", _) => out.push_str("  \n"),
            ("p" | "div", _) => paragraph(&mut out),
            ("ul" | "ol", _) => paragraph(&mut out),
            ("li", false) => {
                if !out.ends_with('\n') && !out.is_empty() {
                    out.push('\n');
                }
                out.push_str("- ");
            }
            ("pre", false) => {
                paragraph(&mut out);
                out.push_str("```\n");
                pre = true;
            }
            ("pre", true) => {
                if !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str("```");
                paragraph(&mut out);
                pre = false;
            }
            _ => {}
        }
    }
    text_into(&mut out, rest, pre);
    out.trim().to_string()
}

fn paragraph(out: &mut String) {
    let trimmed = out.trim_end_matches([' ', '\n']).len();
    out.truncate(trimmed);
    if !out.is_empty() {
        out.push_str("\n\n");
    }
}

/// Text between tags: entities decoded, its runs of spaces one (outside
/// `<pre>`).
fn text_into(out: &mut String, text: &str, pre: bool) {
    let decoded = text
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&nbsp;", "\u{a0}")
        .replace("&amp;", "&");
    if pre {
        out.push_str(&decoded);
        return;
    }
    for c in decoded.chars() {
        let c = if c == '\n' || c == '\t' { ' ' } else { c };
        if c == ' ' && (out.ends_with(' ') || out.ends_with('\n') || out.is_empty()) {
            continue;
        }
        out.push(c);
    }
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let at = lower.find(&format!("{name}="))? + name.len() + 1;
    let v = &tag[at..];
    let q = v.chars().next()?;
    if q == '"' || q == '\'' {
        let end = v[1..].find(q)?;
        Some(v[1..1 + end].to_string())
    } else {
        Some(v.split_whitespace().next()?.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_descriptions_become_markdown() {
        assert_eq!(
            html_to_markdown(
                "The <b>port</b> to use,<br>e.g. <code>8080</code>. See <a href=\"https://x.org/p\">the docs</a>.<p>Second &amp; last.</p>"
            ),
            "The **port** to use,  \ne.g. `8080`. See [the docs](https://x.org/p).\n\nSecond & last."
        );
        assert_eq!(
            html_to_markdown("<ul><li>one</li><li><em>two</em></li></ul><pre>a  b\n c</pre>"),
            "- one\n- *two*\n\n```\na  b\n c\n```"
        );
        let schema = r#"{"properties":{"port":{"type":"number","x-intellij-html-description":"The <b>port</b>"},"host":{"markdownDescription":"kept","x-intellij-html-description":"<i>not used</i>"}}}"#;
        let v: Value = serde_json::from_str(&with_markdown(schema)).unwrap();
        assert_eq!(
            v["properties"]["port"]["markdownDescription"],
            "The **port**"
        );
        assert_eq!(v["properties"]["host"]["markdownDescription"], "kept");
        assert_eq!(with_markdown("{\"a\":1}"), "{\"a\":1}");
        // A file's schema, read and converted.
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let f = std::env::temp_dir().join(format!("oxide-schema-{stamp}.json"));
        std::fs::write(&f, schema).unwrap();
        let uri = format!("file://{}", f.display());
        let got = answer(&serde_json::json!([uri])).unwrap();
        assert!(
            got.as_str()
                .unwrap()
                .contains("\"markdownDescription\":\"The **port**\"")
        );
        assert!(answer(&serde_json::json!("ftp://x")).is_err());
        let _ = std::fs::remove_file(&f);
    }
}
