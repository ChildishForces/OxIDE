//! OxIDE's XML server (S25, the maintainer's choice: built in Rust), run in
//! process (`oxide_lsp::register_in_process`): what isn't well-formed;
//! the document checked against its XSD or DTD, completed and described
//! from it, its declarations a ⌘-click away; namespaces, external schemas
//! (Fetch or Ignore External Resource) and Unwrap Tag as quick fixes;
//! Reformat Code; and XSLT's templates and variables.

use std::collections::HashMap;
use std::io::{BufReader, Read, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};

use oxide_lsp::{path_to_uri, read_message, uri_to_path, write_message};
use serde_json::{Value, json};

use crate::check::{self, Problem};
use crate::dom::{self, Doc};
use crate::resources::{self, Resources};
use crate::schema::Schema;
use crate::{format, xslt};

pub const COMMAND: &str = "oxide-xml";
pub const FETCH: &str = "xml.fetchResource";
pub const IGNORE: &str = "xml.ignoreResource";

/// Namespaces known by their usual prefixes, for Create Namespace
/// Declaration.
const KNOWN: &[(&str, &str)] = &[
    ("xsi", "http://www.w3.org/2001/XMLSchema-instance"),
    ("xs", "http://www.w3.org/2001/XMLSchema"),
    ("xsd", "http://www.w3.org/2001/XMLSchema"),
    ("xsl", "http://www.w3.org/1999/XSL/Transform"),
    ("xlink", "http://www.w3.org/1999/xlink"),
    ("svg", "http://www.w3.org/2000/svg"),
    ("xhtml", "http://www.w3.org/1999/xhtml"),
    ("soap", "http://schemas.xmlsoap.org/soap/envelope/"),
    ("android", "http://schemas.android.com/apk/res/android"),
];

/// Serve one client until it says `exit` or its input ends.
pub fn serve(input: Box<dyn Read + Send>, output: Box<dyn Write + Send>) {
    let mut r = BufReader::new(input);
    let mut w = output;
    let mut s = Server::default();
    let mut next_id = 1_000_000i64;
    while let Ok(Some(msg)) = read_message(&mut r) {
        let Some(method) = msg["method"].as_str() else {
            continue;
        };
        if method == "exit" {
            return;
        }
        let answer = s.handle(method, &msg["params"]);
        if let Some(id) = msg.get("id") {
            let reply = match answer {
                Some(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
                None => json!({
                    "jsonrpc": "2.0", "id": id,
                    "error": { "code": -32601, "message": format!("{method} isn't supported") },
                }),
            };
            if write_message(&mut w, &reply).is_err() {
                return;
            }
        }
        // Diagnostics to ask for again (a resource fetched).
        if std::mem::take(&mut s.refresh) {
            next_id += 1;
            let _ = write_message(
                &mut w,
                &json!({ "jsonrpc": "2.0", "id": next_id, "method": "workspace/diagnostic/refresh" }),
            );
        }
    }
}

#[derive(Default)]
pub struct Server {
    docs: HashMap<String, String>,
    resources: Resources,
    refresh: bool,
}

/// The UTF-16 position of byte `at`.
pub fn position(text: &str, at: usize) -> Value {
    let at = at.min(text.len());
    let line_start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let line = text[..at].matches('\n').count();
    let character: usize = text[line_start..at].chars().map(char::len_utf16).sum();
    json!({ "line": line, "character": character })
}

pub fn offset(text: &str, pos: &Value) -> usize {
    let line = pos["line"].as_u64().unwrap_or(0) as usize;
    let ch = pos["character"].as_u64().unwrap_or(0) as usize;
    let start = text
        .split_inclusive('\n')
        .take(line)
        .map(str::len)
        .sum::<usize>()
        .min(text.len());
    let mut units = 0;
    for (i, c) in text[start..].char_indices() {
        if units >= ch || c == '\n' {
            return start + i;
        }
        units += c.len_utf16();
    }
    text.len()
}

pub fn range_json(text: &str, r: Range<usize>) -> Value {
    json!({ "start": position(text, r.start), "end": position(text, r.end) })
}

fn diagnostic(text: &str, p: &Problem, code: Option<String>) -> Value {
    let mut d = json!({
        "range": range_json(text, p.range.clone()),
        "severity": if p.error { 1 } else { 2 },
        "source": "XML",
        "message": p.message,
    });
    if let Some(c) = code {
        d["code"] = json!(c);
    }
    d
}

impl Server {
    fn configure(&mut self, settings: &Value) {
        let x = &settings["xml"];
        let lines = x["resources"].as_str().unwrap_or("");
        let folder = x["folder"]
            .as_str()
            .map(PathBuf::from)
            .or_else(|| oxide_workbench::state::cache_dir().map(|d| d.join("xml-resources")));
        self.resources = Resources::from_setting(lines, folder);
    }

    /// The document's schema (read again each time: schemas are small,
    /// and an edited one is seen at once) and those it couldn't read.
    fn schema(
        &mut self,
        doc: &Doc,
        text: &str,
        path: &Path,
    ) -> (Option<Schema>, Vec<resources::Missing>) {
        let key = {
            let mut k = String::new();
            if let Some(r) = doc.root() {
                for a in &doc.nodes[r].attrs {
                    if a.name.ends_with("chemaLocation") {
                        k.push_str(&a.value);
                    }
                }
            }
            if let Some(dt) = &doc.doctype {
                k.push_str(&text[dt.range.clone()]);
            }
            k
        };
        if key.is_empty() {
            return (None, Vec::new());
        }
        resources::schema_for(doc, text, path, &self.resources)
    }

    fn text(&self, params: &Value) -> Option<(String, PathBuf, String)> {
        let uri = params["textDocument"]["uri"].as_str()?.to_string();
        let text = self.docs.get(&uri)?.clone();
        let path = uri_to_path(&uri)?;
        Some((uri, path, text))
    }

    pub fn handle(&mut self, method: &str, p: &Value) -> Option<Value> {
        match method {
            "initialize" => {
                self.configure(&p["initializationOptions"]);
                Some(json!({
                    "capabilities": {
                        "textDocumentSync": 1,
                        "completionProvider": { "triggerCharacters": ["<", " ", "\"", "'", "$", "/", ":"] },
                        "hoverProvider": true,
                        "definitionProvider": true,
                        "documentFormattingProvider": true,
                        "codeActionProvider": true,
                        "executeCommandProvider": { "commands": [FETCH, IGNORE] },
                        "diagnosticProvider": { "interFileDependencies": true, "workspaceDiagnostics": false },
                    },
                    "serverInfo": { "name": "OxIDE XML" },
                }))
            }
            "workspace/didChangeConfiguration" => {
                self.configure(&p["settings"]);
                self.refresh = true;
                None
            }
            "textDocument/didOpen" => {
                let d = &p["textDocument"];
                if let (Some(u), Some(t)) = (d["uri"].as_str(), d["text"].as_str()) {
                    self.docs.insert(u.to_string(), t.to_string());
                }
                None
            }
            "textDocument/didChange" => {
                let u = p["textDocument"]["uri"].as_str()?.to_string();
                if let Some(t) = p["contentChanges"]
                    .as_array()
                    .and_then(|c| c.last())
                    .and_then(|c| c["text"].as_str())
                {
                    self.docs.insert(u, t.to_string());
                }
                None
            }
            "textDocument/didClose" => {
                if let Some(u) = p["textDocument"]["uri"].as_str() {
                    self.docs.remove(u);
                }
                None
            }
            "textDocument/diagnostic" => {
                let (_, path, text) = self.text(p)?;
                Some(json!({ "kind": "full", "items": self.diagnostics(&path, &text) }))
            }
            "textDocument/completion" => {
                let (_, path, text) = self.text(p)?;
                let at = offset(&text, &p["position"]);
                Some(json!(self.complete(&path, &text, at)))
            }
            "textDocument/hover" => {
                let (_, path, text) = self.text(p)?;
                let at = offset(&text, &p["position"]);
                let doc = dom::parse(&text);
                let (s, _) = self.schema(&doc, &text, &path);
                let s = s?;
                let (_, decls) = check::validate(&doc, &text, &s);
                let md = check::hover(&doc, at, &s, &decls)?;
                Some(json!({ "contents": { "kind": "markdown", "value": md } }))
            }
            "textDocument/definition" => {
                let (_, path, text) = self.text(p)?;
                let at = offset(&text, &p["position"]);
                Some(self.definition(&path, &text, at).unwrap_or(Value::Null))
            }
            "textDocument/formatting" => {
                let (_, _, text) = self.text(p)?;
                let tab = p["options"]["tabSize"].as_u64().unwrap_or(4) as usize;
                let indent = if p["options"]["insertSpaces"].as_bool() == Some(false) {
                    "\t".to_string()
                } else {
                    " ".repeat(tab)
                };
                let Some(new) = format::format(&text, &indent) else {
                    return Some(json!([]));
                };
                if new == text {
                    return Some(json!([]));
                }
                Some(json!([{ "range": range_json(&text, 0..text.len()), "newText": new }]))
            }
            "textDocument/codeAction" => {
                let (uri, _, text) = self.text(p)?;
                Some(json!(self.code_actions(&uri, &text, p)))
            }
            "workspace/executeCommand" => {
                let cmd = p["command"].as_str()?;
                let uri = p["arguments"][0].as_str().unwrap_or("").to_string();
                let r = match cmd {
                    FETCH => self.resources.fetch(&uri).map(|_| ()),
                    IGNORE => self.resources.ignore(&uri),
                    _ => return None,
                };
                self.refresh = true;
                Some(match r {
                    Ok(()) => Value::Null,
                    Err(e) => json!({ "error": e }),
                })
            }
            "shutdown" => Some(Value::Null),
            _ if method.starts_with("$/") || method == "initialized" => None,
            _ => None,
        }
    }

    pub fn diagnostics(&mut self, path: &Path, text: &str) -> Vec<Value> {
        let doc = dom::parse(text);
        let mut out: Vec<Value> = doc
            .errors
            .iter()
            .map(|(r, m)| {
                diagnostic(
                    text,
                    &Problem {
                        range: r.clone(),
                        message: m.clone(),
                        error: true,
                    },
                    None,
                )
            })
            .collect();
        for (r, prefix) in check::unbound_prefixes(&doc) {
            out.push(diagnostic(
                text,
                &Problem {
                    range: r,
                    message: format!("Namespace prefix '{prefix}' isn't bound"),
                    error: true,
                },
                Some(format!("unbound:{prefix}")),
            ));
        }
        if xslt::is_stylesheet(&doc) {
            out.extend(
                xslt::problems(&doc)
                    .iter()
                    .map(|p| diagnostic(text, p, None)),
            );
            return out;
        }
        let (schema, missing) = self.schema(&doc, text, path);
        for m in &missing {
            out.push(diagnostic(
                text,
                &Problem {
                    range: m.range.clone(),
                    message: m.message.clone(),
                    error: !m.fetchable,
                },
                m.fetchable.then(|| format!("fetch:{}", m.uri)),
            ));
        }
        // Checked only when it's well-formed and its schema is all there.
        if doc.errors.is_empty()
            && missing.is_empty()
            && let Some(s) = schema
        {
            for e in &s.errors {
                out.push(diagnostic(
                    text,
                    &Problem {
                        range: doc.root().map_or(0..0, |r| doc.nodes[r].name_range.clone()),
                        message: e.clone(),
                        error: false,
                    },
                    None,
                ));
            }
            let (problems, _) = check::validate(&doc, text, &s);
            out.extend(problems.iter().map(|p| diagnostic(text, p, None)));
        }
        out
    }

    fn complete(&mut self, path: &Path, text: &str, at: usize) -> Vec<Value> {
        let doc = dom::parse(text);
        if xslt::is_stylesheet(&doc)
            && let Some((names, r)) = xslt::complete(&doc, text, at)
        {
            return names
                .into_iter()
                .map(|n| {
                    json!({
                        "label": n, "kind": 6,
                        "textEdit": { "range": range_json(text, r.clone()), "newText": n },
                    })
                })
                .collect();
        }
        let (s, _) = self.schema(&doc, text, path);
        let Some(s) = s else { return Vec::new() };
        let (_, decls) = check::validate(&doc, text, &s);
        check::complete(&doc, text, at, &s, &decls)
            .into_iter()
            .enumerate()
            .map(|(i, it)| {
                let mut v = json!({
                    "label": it.label,
                    "kind": it.kind,
                    "detail": it.detail,
                    "sortText": format!("{i:04}"),
                    "insertTextFormat": if it.snippet { 2 } else { 1 },
                    "textEdit": { "range": range_json(text, it.replace.clone()), "newText": it.insert },
                });
                if !it.doc.is_empty() {
                    v["documentation"] = json!({ "kind": "markdown", "value": it.doc });
                }
                v
            })
            .collect()
    }

    fn definition(&mut self, path: &Path, text: &str, at: usize) -> Option<Value> {
        let doc = dom::parse(text);
        let here =
            |r: Range<usize>| json!({ "uri": path_to_uri(path), "range": range_json(text, r) });
        if xslt::is_stylesheet(&doc) {
            return xslt::declaration(&doc, at).map(here);
        }
        // In a schema: `type`, `ref`, `base` to the declaration here.
        if doc.root().is_some_and(|r| doc.nodes[r].local() == "schema") {
            for n in &doc.nodes {
                for a in &n.attrs {
                    if matches!(a.name.as_str(), "type" | "ref" | "base" | "itemType")
                        && a.value_range.start <= at
                        && at <= a.value_range.end
                    {
                        let name = dom::local(&a.value);
                        let decl = doc.nodes.iter().find_map(|d| {
                            let na = d.attr("name")?;
                            (na.value == name && d.parent == doc.root())
                                .then(|| na.value_range.clone())
                        })?;
                        return Some(here(decl));
                    }
                }
            }
            return None;
        }
        let (s, _) = self.schema(&doc, text, path);
        let s = s?;
        let (_, decls) = check::validate(&doc, text, &s);
        let (file, r) = check::declaration(&doc, at, &s, &decls)?;
        let t = std::fs::read_to_string(&file).ok()?;
        Some(json!({ "uri": path_to_uri(&file), "range": range_json(&t, r) }))
    }

    fn code_actions(&mut self, uri: &str, text: &str, p: &Value) -> Vec<Value> {
        let mut out = Vec::new();
        for d in p["context"]["diagnostics"].as_array().into_iter().flatten() {
            let code = d["code"].as_str().unwrap_or("");
            if let Some(url) = code.strip_prefix("fetch:") {
                out.push(json!({
                    "title": "Fetch External Resource",
                    "kind": "quickfix",
                    "diagnostics": [d],
                    "command": { "title": "Fetch External Resource", "command": FETCH, "arguments": [url] },
                }));
                out.push(json!({
                    "title": "Ignore External Resource",
                    "kind": "quickfix",
                    "diagnostics": [d],
                    "command": { "title": "Ignore External Resource", "command": IGNORE, "arguments": [url] },
                }));
            }
            if let Some(prefix) = code.strip_prefix("unbound:") {
                let doc = dom::parse(text);
                if let Some(root) = doc.root() {
                    let ns = KNOWN
                        .iter()
                        .find(|(k, _)| *k == prefix)
                        .map_or("", |(_, u)| u);
                    let at = doc.nodes[root].name_range.end;
                    out.push(json!({
                        "title": format!("Create Namespace Declaration for '{prefix}'"),
                        "kind": "quickfix",
                        "diagnostics": [d],
                        "edit": { "changes": { uri: [{
                            "range": range_json(text, at..at),
                            "newText": format!(" xmlns:{prefix}=\"{ns}\""),
                        }] } },
                    }));
                }
            }
        }
        // Unwrap Tag: the element at the caret's tags taken away, its
        // content kept.
        let at = offset(text, &p["range"]["start"]);
        let doc = dom::parse(text);
        if let Some(n) = doc.element_at(at)
            && let Some(end) = doc.nodes[n].end.clone()
            && doc.nodes[n].start.start <= at
            && at <= doc.nodes[n].start.end
        {
            let name = doc.nodes[n].name.clone();
            let start = doc.nodes[n].start.clone();
            out.push(json!({
                "title": format!("Unwrap Tag <{name}>"),
                "kind": "refactor.rewrite",
                "edit": { "changes": { uri: [
                    { "range": range_json(text, end), "newText": "" },
                    { "range": range_json(text, start), "newText": "" },
                ] } },
            }));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serves() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("oxide-xml-srv-{stamp}"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("shop.xsd"), crate::schema::tests_xsd()).unwrap();
        let mut s = Server::default();
        s.handle(
            "initialize",
            &json!({ "initializationOptions": { "xml": { "folder": dir.join("cache").display().to_string() } } }),
        );
        let path = dir.join("a.xml");
        let uri = path_to_uri(&path);
        let text = "<shop xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" xsi:noNamespaceSchemaLocation=\"shop.xsd\"><name>A</name><item/></shop>";
        s.handle(
            "textDocument/didOpen",
            &json!({ "textDocument": { "uri": uri, "text": text } }),
        );
        let d = s
            .handle(
                "textDocument/diagnostic",
                &json!({ "textDocument": { "uri": uri } }),
            )
            .unwrap();
        let msgs: Vec<&str> = d["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["message"].as_str().unwrap())
            .collect();
        assert_eq!(
            msgs,
            [
                "Element 'shop' needs attribute 'open'",
                "Element 'item' isn't complete; expected 'id'"
            ]
        );
        // Completion of the open element's attributes.
        let at = text.find("<shop").unwrap() + 6;
        let c = s.handle(
            "textDocument/completion",
            &json!({ "textDocument": { "uri": uri }, "position": position(text, at) }),
        );
        let labels: Vec<&str> = c
            .as_ref()
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["label"].as_str().unwrap())
            .collect();
        assert_eq!(labels, ["open"]);
        // Go to the schema.
        let def = s
            .handle(
                "textDocument/definition",
                &json!({ "textDocument": { "uri": uri }, "position": position(text, text.find("<item").unwrap() + 2) }),
            )
            .unwrap();
        assert!(def["uri"].as_str().unwrap().ends_with("shop.xsd"));
        // An unbound prefix, its fix; Unwrap Tag.
        let t2 = "<r><x:a/></r>";
        let uri2 = path_to_uri(&dir.join("b.xml"));
        s.handle(
            "textDocument/didOpen",
            &json!({ "textDocument": { "uri": uri2, "text": t2 } }),
        );
        let d2 = s
            .handle(
                "textDocument/diagnostic",
                &json!({ "textDocument": { "uri": uri2 } }),
            )
            .unwrap();
        let diag = d2["items"][0].clone();
        assert_eq!(diag["code"], "unbound:x");
        let acts = s
            .handle(
                "textDocument/codeAction",
                &json!({ "textDocument": { "uri": uri2 }, "range": { "start": position(t2, 1), "end": position(t2, 1) }, "context": { "diagnostics": [diag] } }),
            )
            .unwrap();
        let titles: Vec<&str> = acts
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["title"].as_str().unwrap())
            .collect();
        assert_eq!(
            titles,
            ["Create Namespace Declaration for 'x'", "Unwrap Tag <r>"]
        );
        // Formatting.
        let f = s
            .handle(
                "textDocument/formatting",
                &json!({ "textDocument": { "uri": uri2 }, "options": { "tabSize": 2, "insertSpaces": true } }),
            )
            .unwrap();
        assert_eq!(f[0]["newText"], "<r>\n  <x:a/>\n</r>");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
