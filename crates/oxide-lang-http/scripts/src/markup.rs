//! XML and HTML for scripts: a body read into a tree the prelude's DOM is
//! built from (`DOMParser`, an XML `response.body`), tolerant as browsers
//! are of HTML (void elements, unclosed ones closed by their parent's
//! end), and XPath 1.0 over XML (`xpath()`, through sxd-xpath).

use serde_json::{Value, json};

/// An element being read: its name, attributes and children so far.
type Open = (String, Vec<(String, String)>, Vec<Value>);

const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];
const RAW: &[&str] = &["script", "style"];

/// The tree of `text`: `{"type": "document", "children": [...]}` with
/// elements `{"type": "element", "name", "attrs": [[k, v]...],
/// "children"}`, `{"type": "text", "value"}`, `{"type": "comment",
/// "value"}`, `{"type": "cdata", "value"}`.
pub fn parse(text: &str, html: bool) -> Value {
    let mut stack: Vec<Open> = vec![("#document".into(), Vec::new(), Vec::new())];
    let b = text.as_bytes();
    let mut i = 0;
    let push = |stack: &mut Vec<Open>, v: Value| {
        stack.last_mut().expect("the document").2.push(v);
    };
    while i < text.len() {
        if b[i] == b'<' {
            let rest = &text[i..];
            if let Some(r) = rest.strip_prefix("<!--") {
                let end = r.find("-->").unwrap_or(r.len());
                push(&mut stack, json!({"type": "comment", "value": &r[..end]}));
                i += 4 + end + 3.min(r.len() - end);
                continue;
            }
            if let Some(r) = rest.strip_prefix("<![CDATA[") {
                let end = r.find("]]>").unwrap_or(r.len());
                push(&mut stack, json!({"type": "cdata", "value": &r[..end]}));
                i += 9 + end + 3.min(r.len() - end);
                continue;
            }
            if rest.starts_with("<!") || rest.starts_with("<?") {
                i += rest.find('>').map_or(rest.len(), |e| e + 1);
                continue;
            }
            if let Some(r) = rest.strip_prefix("</") {
                let end = r.find('>').unwrap_or(r.len());
                let name = r[..end].trim();
                let name = if html {
                    name.to_ascii_lowercase()
                } else {
                    name.to_string()
                };
                // Close up to the matching open element; an end tag
                // without one is dropped.
                if let Some(pos) = stack.iter().rposition(|(n, _, _)| *n == name)
                    && pos > 0
                {
                    while stack.len() > pos {
                        close(&mut stack);
                    }
                }
                i += 2 + end + 1;
                continue;
            }
            let end = tag_end(rest);
            let Some(end) = end else {
                push(&mut stack, json!({"type": "text", "value": decode(rest)}));
                break;
            };
            let tag = &rest[1..end];
            let self_closing = tag.ends_with('/');
            let tag = tag.trim_end_matches('/');
            let (name, attrs) = tag_parts(tag, html);
            if name.is_empty() {
                push(&mut stack, json!({"type": "text", "value": "<"}));
                i += 1;
                continue;
            }
            i += end + 1;
            if self_closing || (html && VOID.contains(&name.as_str())) {
                push(&mut stack, element(&name, &attrs, Vec::new()));
                continue;
            }
            if html && RAW.contains(&name.as_str()) {
                let lower = text[i..].to_ascii_lowercase();
                let close_at = lower.find(&format!("</{name}")).unwrap_or(lower.len());
                let inner = &text[i..i + close_at];
                let children = if inner.is_empty() {
                    Vec::new()
                } else {
                    vec![json!({"type": "text", "value": inner})]
                };
                push(&mut stack, element(&name, &attrs, children));
                i += close_at;
                i += text[i..].find('>').map_or(text.len() - i, |e| e + 1);
                continue;
            }
            stack.push((name, attrs, Vec::new()));
        } else {
            let end = text[i..].find('<').map_or(text.len(), |e| i + e);
            push(
                &mut stack,
                json!({"type": "text", "value": decode(&text[i..end])}),
            );
            i = end;
        }
    }
    while stack.len() > 1 {
        close(&mut stack);
    }
    let (_, _, children) = stack.pop().expect("the document");
    json!({"type": "document", "children": children})
}

fn close(stack: &mut Vec<Open>) {
    let (name, attrs, children) = stack.pop().expect("an element");
    let e = element(&name, &attrs, children);
    stack.last_mut().expect("the document").2.push(e);
}

fn element(name: &str, attrs: &[(String, String)], children: Vec<Value>) -> Value {
    json!({"type": "element", "name": name, "attrs": attrs, "children": children})
}

/// Where a start tag ends (its `>`, outside quoted values).
fn tag_end(s: &str) -> Option<usize> {
    let mut q: Option<u8> = None;
    for (i, &c) in s.as_bytes().iter().enumerate().skip(1) {
        match (q, c) {
            (Some(x), c) if c == x => q = None,
            (Some(_), _) => {}
            (None, b'"' | b'\'') => q = Some(c),
            (None, b'>') => return Some(i),
            _ => {}
        }
    }
    None
}

fn tag_parts(tag: &str, html: bool) -> (String, Vec<(String, String)>) {
    let name_end = tag.find(|c: char| c.is_whitespace()).unwrap_or(tag.len());
    let mut name = tag[..name_end].to_string();
    if html {
        name = name.to_ascii_lowercase();
    }
    let mut attrs = Vec::new();
    let mut rest = tag[name_end..].trim_start();
    while !rest.is_empty() {
        let k_end = rest
            .find(|c: char| c == '=' || c.is_whitespace())
            .unwrap_or(rest.len());
        let key = rest[..k_end].to_string();
        rest = rest[k_end..].trim_start();
        let mut value = String::new();
        if let Some(r) = rest.strip_prefix('=') {
            let r = r.trim_start();
            if let Some(q) = r.chars().next().filter(|c| *c == '"' || *c == '\'') {
                let end = r[1..].find(q).map_or(r.len(), |e| e + 1);
                value = decode(&r[1..end.min(r.len())]);
                rest = r.get(end + 1..).unwrap_or("").trim_start();
            } else {
                let end = r.find(char::is_whitespace).unwrap_or(r.len());
                value = decode(&r[..end]);
                rest = r[end..].trim_start();
            }
        }
        if !key.is_empty() {
            attrs.push((if html { key.to_ascii_lowercase() } else { key }, value));
        } else {
            break;
        }
    }
    (name, attrs)
}

/// Character references: the XML five, numeric ones, and HTML's common
/// named ones.
pub fn decode(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let r = &rest[i + 1..];
        let end = r.find(';').filter(|&e| e <= 10);
        let decoded = end.and_then(|e| {
            let name = &r[..e];
            let c = if let Some(n) = name.strip_prefix("#x").or_else(|| name.strip_prefix("#X")) {
                u32::from_str_radix(n, 16).ok().and_then(char::from_u32)
            } else if let Some(n) = name.strip_prefix('#') {
                n.parse().ok().and_then(char::from_u32)
            } else {
                Some(match name {
                    "lt" => '<',
                    "gt" => '>',
                    "amp" => '&',
                    "quot" => '"',
                    "apos" => '\'',
                    "nbsp" => '\u{a0}',
                    "copy" => '©',
                    "reg" => '®',
                    "hellip" => '…',
                    "mdash" => '—',
                    "ndash" => '–',
                    _ => return None,
                })
            }?;
            Some((c, e))
        });
        match decoded {
            Some((c, e)) => {
                out.push(c);
                rest = &r[e + 1..];
            }
            None => {
                out.push('&');
                rest = r;
            }
        }
    }
    out.push_str(rest);
    out
}

/// XPath 1.0 `expr` over the XML `xml`: a string, number or boolean as
/// itself; a node-set as its first node's string value (XPath's
/// `string()`), or `null` when it's empty.
pub fn xpath(xml: &str, expr: &str) -> Result<Value, String> {
    let package = sxd_document::parser::parse(xml)
        .map_err(|e| format!("The XML isn't well-formed: {e:?}"))?;
    let doc = package.as_document();
    let value = sxd_xpath::evaluate_xpath(&doc, expr).map_err(|e| format!("XPath {expr}: {e}"))?;
    Ok(match value {
        sxd_xpath::Value::Boolean(b) => json!(b),
        sxd_xpath::Value::Number(n) => {
            serde_json::Number::from_f64(n).map_or(Value::Null, Value::Number)
        }
        sxd_xpath::Value::String(s) => json!(s),
        sxd_xpath::Value::Nodeset(ns) => ns
            .document_order_first()
            .map_or(Value::Null, |n| json!(n.string_value())),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_and_html_trees() {
        let t = parse("<a x='1'><b>hi &amp; bye</b><c/></a>", false);
        let a = &t["children"][0];
        assert_eq!(a["name"], "a");
        assert_eq!(a["attrs"][0], json!(["x", "1"]));
        assert_eq!(a["children"][0]["children"][0]["value"], "hi & bye");
        assert_eq!(a["children"][1]["name"], "c");
        let h = parse(
            "<P>one<br>two<p>three</div><script>if (a<b) x()</script>",
            true,
        );
        assert_eq!(h["children"][0]["name"], "p");
        assert_eq!(h["children"][0]["children"][1]["name"], "br");
        let script = &h["children"][0]["children"][3]["children"][1];
        assert_eq!(script["name"], "script");
        assert_eq!(script["children"][0]["value"], "if (a<b) x()");
    }

    #[test]
    fn xpaths() {
        let xml = r#"<slideshow><slide type="all"><title>Wake up</title></slide><slide type="x"><title>Overview</title></slide></slideshow>"#;
        assert_eq!(
            xpath(xml, r#"//slide[@type="all"][1]/title/text()"#).unwrap(),
            json!("Wake up")
        );
        assert_eq!(xpath(xml, "count(//slide)").unwrap(), json!(2.0));
        assert_eq!(xpath(xml, "//nothing").unwrap(), Value::Null);
        assert!(xpath("<a>", "/a").is_err());
    }
}
